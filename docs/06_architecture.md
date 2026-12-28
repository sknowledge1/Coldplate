# How Coldplate is put together

```mermaid
flowchart LR
    ui["coldplate"] <-->|JSON lines over Unix socket| service["coldplated"]
    ctl["coldplatectl"] <-->|local requests| service
    ctl <-->|direct commands| usb["USB devices"]
    service <-->|USB| usb
    pc["Linux sensors"] --> service
    browser["Web page"] <-->|optional HTTP| service
    ha["Home Assistant"] <-->|optional signed HTTP| service
    service -->|HTTPS when enabled| worker["Telemetry"]
```

## Which part does what

| Folder | What it holds |
|---|---|
| [`coldplate-proto`](../crates/coldplate-proto/src) | Each device's reports as bytes: decoding, checksums, write limits. No USB access. [`definitions/`](../crates/coldplate-proto/definitions) feeds `src/generated/` through `tools/regenerate.py`. |
| [`coldplate-device`](../crates/coldplate-device/src) | USB itself: hidraw, usbfs, locks, spacing and every raw write. |
| [`coldplate-ipc`](../crates/coldplate-ipc/src) | What the service and its clients share: messages, value IDs, automation blocks, the rules for checking an edit, folders and settings files. |
| [`coldplate-engine`](../crates/coldplate-engine/src) | The service `coldplated`: sampling, feeds, saves, recovery, automation, logs, web page, Home Assistant, tray and updates. |
| [`coldplate-ui`](../crates/coldplate-ui) | The window `coldplate`. Pages are in `ui/`, their behaviour in `src/controller/`, the made-up devices in `src/demo/`. |
| [`coldplate-views`](../crates/coldplate-views) | Compiles the `.slint` files of `coldplate-ui` on their own. Nothing to edit when a page changes. |
| [`coldplate-i18n`](../crates/coldplate-i18n/src) | Looks up translated texts. The translations are in [`lang/`](../lang). |
| [`coldplatectl`](../crates/coldplatectl/src) | The command line. |

| To change | Start in | Read |
|---|---|---|
| What a device's bytes mean, or what may be written | `coldplate-proto/src/<device>.rs`, `<device>/` or both | The device's page in [`devices/`](devices) |
| How a write is sent, spaced or locked | `coldplate-device/src` | [Writes to the device](#writes-to-the-device) and [who may write when](#who-may-write-when) |
| Whether an edit is allowed or asks first | `coldplate-ipc/src/<device>.rs` and `pumps.rs`. For the aquaero 4 `coldplate-engine/src/aquaero4/names.rs` | [OCTO edits](#octo-edits-profiles-and-backups) or [other controllers](#other-controllers) |
| How an OCTO edit, save or profile runs | `coldplate-engine/src/session/` | [OCTO edits, profiles and backups](#octo-edits-profiles-and-backups) |
| How another device is read or changed | `coldplate-engine/src/<device>.rs`, `reviews.rs`, `usb_readings.rs` | [Other controllers](#other-controllers) and [what the computer measures](#what-the-computer-measures) |
| What happens after a restart or a lost alarm | `coldplate-engine/src/guard.rs`, `session/recovery.rs`, `session/alarms.rs` | [Restarts](#the-device-is-watched-for-restarts) and [recovery](#alarm-and-state-recovery) |
| A request or event between window and service | `coldplate-ipc/src/messages/` | [Reports travel whole](#reports-travel-whole) |
| An automation block | `coldplate-ipc/src/graph/kind.rs` for the block, `graph/runner.rs` for what it calculates, `coldplate-ui/src/controller/play.rs` for its settings, `coldplate-ui/src/pages/sensor_import.rs` for files of the Windows software | [Automation](#automation-is-graphs-of-blocks) |
| When rules run and what an action does | `coldplate-engine/src/play.rs`, `effects.rs` | [Automation](#automation-is-graphs-of-blocks) |
| Data logs and exports | `coldplate-engine/src/datalog.rs`, `logwrite.rs`, `logread.rs`, `session/exports.rs` | [Data logs and exports](#data-logs-and-exports) |
| The web page | `coldplate-engine/src/web.rs` for its requests, `web/devices/` for devices other than the OCTO, `web/page.js` for the page | [Network access](#network-access) |
| Home Assistant's API | `coldplate-engine/src/web/api.rs` | [Home Assistant](04_home-assistant.md) |
| A window page | `coldplate-ui/ui/`, `src/controller/` | [Changes in the window](#the-window-shows-changes-before-they-are-confirmed) and [shared device controls](#shared-device-controls) |
| Tray, hotkeys, screen or sound sharing | `coldplate-engine/src/tray.rs`, `hotkeys.rs`, `capture.rs`, `audio.rs` | [The desktop is asked](#the-desktop-is-asked-not-assumed) |
| Updates and telemetry | `coldplate-engine/src/update.rs`, `telemetry.rs` | [Network access](#network-access) |
| The collector's download | `coldplate-engine/src/collector.rs` | [Device collector](#device-collector) |
| Files, folders and which package runs | `coldplate-ipc/src/folders.rs`, `settings.rs`, `package.rs` | [Where things are kept](#where-things-are-kept) |

## The service owns the device

[The server](../crates/coldplate-engine/src/server.rs) orders each OCTO’s requests
on its own thread. [The session](../crates/coldplate-engine/src/session.rs)
uses a `Port`, so tests and the demo can substitute a device.
Separate workers handle other controllers, log files and network deliveries.

From protocol 60, a client can send `open-octo` first on a new socket.
Wait for `done` before subscribing. Failure closes the connection.
The [instance manager](../crates/coldplate-engine/src/server/instances.rs)
binds that socket to one queue. It checks the selected serial and pending
recovery before opening a second controller. Reconnecting to the same
instance shares its queue. The usual connection check still applies.
The main service passes on sleep and wake. At shutdown each thread
finishes its own saves. Each additional OCTO keeps a settings folder,
profiles, state and backups under `octos/SERIAL/`. The `enabled` file
requests a restart when the device returns. Stopping that instance
removes the file. A fixed start or safe mode skips automatic starts.

[Other device requests](../crates/coldplate-engine/src/server/routing.rs)
stay on the main service. [Settings workers](../crates/coldplate-engine/src/reviews.rs)
track the USB interface, serial and client that reviewed a change.
Compatible reads can share a job. A conflicting write is refused.
Losing one device invalidates its reviews and late replies.

Every second the service samples the latest valid status and host readings,
feeds sensors, runs automation and queues logs and exports. Clients receive
15 minutes of history. Each queued edit finishes its read-back before the
next starts. Sleep and stop take priority after the current request.
After a stop's last events, the service waits 150 ms if a client is
subscribed or a quit was asked for. The clients' writer threads can then
pass those events on.
A client that leaves still gets the answers queued for it. If it does not
read them, its socket closes after 2 s. The service's loop never waits for it.
A full queue blocks socket readers and returns busy to the web page.
A lost reply leaves the change unconfirmed.

The service records when it receives an OCTO edit, before waiting for
queue space. A disconnect, a change of selection or a successful open cancels earlier edits,
even if the serial and both reports match. This covers the socket, web
page, Home Assistant commands, tray profile changes and hotkeys. Other
controllers keep their own queues. Saves for edits already applied follow
the rules below.

| OCTO state | Service response |
|---|---|
| New hidraw node | Check the selected serial on HID interface 1. Listen read-only for a full running status. Check again on the writable handle before claiming bulk USB. Match the query before reading settings or restoring alarms. |
| Several OCTOs | Follow the serial in `[service] octo` or the sole serial in the device history. Pin the verified choice before automatic writes. Retry a failed first save without interrupting cooling. Ambiguous history or unassigned settings need a choice. A new open needs a unique match. |
| Changing OCTO | `remember-octo` checks the previous selection, connection number and a digest of computer settings that follow the OCTO. It needs a present controller. With an OCTO open, from protocol 58, it also needs the reset code its preview showed. The code covers the open OCTO's run, the overrides it holds or was last sent, the outputs whose reset reaches a pump, and the outputs that lose the service's software sensor values with their fallback. A pending or held save refuses the change. In one request the service saves the choice, sends neutral overrides, reads status for up to 3 s and lets go. No sample runs in between. `reset-result` reports the outcome; an unconfirmed reset still switches. It drops queued untargeted profile writes. `set-service` preserves the serial. A fixed start never replaces it. |
| Identity changes | Close on a conflicting running status or a failed profile query. Check the USB paths again when reopening. |
| Invalid status | Suspend sampling, edits and saves immediately. Release after three consecutive failures. Resume only on running firmware. |
| Silence | Stop sending after 2.5 seconds. Notify after 7.5 seconds. |
| Query reports firmware below 1000 | Wait for reconnect, changed firmware or a retry after one minute. Double successive delays up to 15 minutes. |
| Firmware below 1017 | Suppress overrides. An unknown version alone does not block a read. |

## Reports travel whole

[IPC](../crates/coldplate-ipc/src/lib.rs) carries hexadecimal reports.
[Protocol code](../crates/coldplate-proto/src) owns the layouts.
A setting uses its `coldplatectl get` name and raw integer value.
Check `hello` against the relevant `*_SINCE` constant before offering an operation.

Each JSON message occupies one line. Except for `subscribe`, requests get
one `done` or `failed`. An accepted background read can deliver its result later.
A hotkey press gets `failed` if any of its own actions failed. Successful actions still send their events.
Match the client, serial, connection and query before using a reply.
An oversized request (over 4 MiB) gets `failed` and closes the socket.
Clients disconnect on events over 64 MiB.

From protocol 48, each socket keeps its first live OCTO connection.
Subscribing again refreshes the reports without changing the target.
A socket opened offline can wait for its first OCTO. Each open and
disconnect changes the connection number, even with the same serial.
To accept a new target, send `use-octo` with the `connection` from the
`device` event and the exact serial, or a null serial while offline.
A mismatch blocks edits and switching away from an open OCTO until a
match or a new socket. Offline choices and subscriptions stay available.

## Writes to the device

[Hidraw](../crates/coldplate-device/src/hidraw.rs) spaces control reports
per handle and across programs. Status and bulk transfers have separate
timing.

Programs share the device file's modification time in devtmpfs. Each
control report stamps it before and after under one of four gates
(open file description locks with random lengths). A live holder locks
its end stamp. Wait until 210 ms after a marked stamp. For unmarked
stamps under 6.2 s old, wait 210 ms from acquiring the gate.

Skip holders stuck for 6 s. If all stick, no gate opens within 7 s or
the clock fails, send nothing. Keep the OCTO connected.
Count real refresh failures through the next status check. A complete
read resets the count. The third failure in a row loses the device.
Ignore a busy clock when counting failures. A failed read of either
report, even the first refresh read, blocks edits and switches until
both reports can be checked. The demo follows the same rule.
A changed start count or unexpected checksum pauses periodic reads.
A read can also find new settings before the checksum changes.
Check both reports when the status settles, even at the old checksum.
After either report changes, refuse edits, profile saves and switches
queued before the check. Ask for a fresh request. After an external change, treat
an older checksum as a new change. A normal status alone cannot finish
a refused check or undo a confirmed restart.
Screen sharing can still be stopped.
Pause OCTO software sensor packets until both reports are known,
including when a lost reply requires reopening the device.
After about 15 seconds without a reading the device uses its fallback.
Overrides persist. Keep the values in the current status, except that
a missing linked input still returns its offset to zero or scale to one.
Keep the last feed in the switch preview during the pause. Show the
last checked fallback power when holding temperatures pause. Check remote
readings for age and safety against the new settings after the reads.

After retaking a gate, an aquaero edit rechecks the controller, editing
role, source and client. Cancellation or another pause prevents transfer.

Without device write access, `/proc` or permission to stamp, handles
warn once and keep 200 ms independently. Other programs cannot see
these requests. Logind removes udev access for inactive sessions.

| Operation | Interval or retry |
|---|---|
| Feature reads, writes and saves | At least 200 ms apart. Read back after 200 ms, or 500 ms on QUADRO and high flow NEXT. |
| Refused read | Retry once for EPIPE, EIO or EAGAIN after 200 ms, or 1 s on QUADRO. |
| Refused feature write | Retry the same report once for EPIPE or EAGAIN after that pause. Never retry a timeout, output write or aquaero edit. |

These delays follow the kernel driver, acm-quadro and rgb-studio.
See the [sources](../CREDITS.md#facts-taken-without-code) and
[OCTO notes](devices/octo-protocol.md#settings-report-0x03) for evidence and limits.

A delayed save follows a fresh check of the device and the report
written. A mismatch sends no save. In `coldplatectl` it fails, and a
second check follows the save. On the OCTO that check reads the status
only. The service reads both OCTO reports and holds the save.

In the service and `coldplatectl`, Clippy refuses each write in
`clippy.toml` outside places marked `#[expect]`. A listed name that fits no
write leaves a mark without a match, and Clippy refuses that too. Raw
report and packet writes are private to `coldplate-device`.

### Who may write when

Two kernel locks on the device file keep writers apart. A crash
releases both. Neither ever waits: a conflict fails busy. The shared
clock's gates are separate and wait.

| Lock | Holder | Effect |
|---|---|---|
| Write lock (`flock`) | Each writing handle, for its whole change | A second writer is refused. |
| Shared reservation (open file description lock on byte 0) | Service input readers, the QUADRO and aquaero feeds, settings and names reads and write jobs | A direct write is refused. The service's own writer shares the reservation. |
| Exclusive reservation, same byte | A direct `coldplatectl` write, before it reads pump marks or settings, until its last check | The service neither monitors, reads nor writes that device. It retries at its next look, every 5 s. |

Reading in `coldplatectl` takes no reservation. The aquastream XT status,
and `probe` on an aquastream XT, high flow USB or poweradjust 3, hold the
write lock for their one status request. They are refused during a write.
The OCTO listener takes neither lock. Its port reserves before it reads settings.
`override` takes the OCTO's write lock and reservation before
claiming bulk. The service's QUADRO feed keeps its monitor's handle.
Its aquaero feed opens its own handle and takes only the reservation.
It pauses while an edit of that aquaero runs.
The service's AMPINEL and farbwerk USB input readers share the
reservation too. Direct reads and feature status workers take none.
During a test, the [device collector](#device-collector)'s claim of a
LEAKSHIELD's interface excludes the service's feed. The device file is gone
until it ends.

A direct write that is stopped or hangs keeps its reservation. Until it
ends, that device has no monitoring, settings reads or software sensor feed. The
window reports the exclusive lock. A lock alone cannot identify the
program that holds it.

Host, Flatpak and AppImage share the device file in devtmpfs, so they
see each other's locks. A direct write refuses a device file elsewhere,
such as a container's own `/dev`. A service there is not seen. Older
versions take no reservation.

### OCTO edits, profiles and backups

- The CLI reads directly. `set` and `name` write only through the service.
  With a service, `restore --apply` goes through it too and refuses
  `--no-save`. Direct writes check recovery state.
  A restart or falling uptime stops writes.
- Pump marks in `engine.toml` follow serial and output. Check current and
  older settings. An unmarked name containing “pump” counts as a pump.
  The service records detected pumps and honours explicit exclusions.
  A service rename that would end a pump by its name marks it first.
  If the mark cannot be kept, the rename is refused.
  CLI protection extends to the fan a pump follows unless forced.
- Initialise all four profiles from the first settings read. Confirmed edits
  and imports update the active profile. The record made before the write names
  that profile, so **Retry Save** updates it after a lost answer. It needs
  the same settings and an unchanged profile. Selecting it normally writes nothing.
  While a restart question waits, selecting it restores the whole profile.
- [Import](../crates/coldplate-engine/src/session/apply.rs) waits for edits.
  Reject wrong formats, missing required data and bad checksums.
  A different serial or firmware prompts a warning. A checksum cannot prove origin.
  Ask again for lower output or immediate signal risks.
  Count a curve without minimum hold as zero at startup.
- `apply-octo` compares the reviewed device and both fresh reports.
  A stale review fails. If either report changed on the OCTO, show both
  reports and hold any pending save for **Retry Save**.
  Write changed settings first, then merge changed names
  once, preserving slot 25 and unknown bytes. Read back each write.
  Reread uncertain transfers. **Retry Save** saves the reviewed reports
  and cancels a waiting profile for this OCTO. Recheck USB identity at each save.
- Before changing settings or names, sync the OCTO identity, start count
  and uptime per serial. Temporary alarms have separate recovery.
  After interruption, require review even if the save arrived.
  A second instance cannot take over. Clear the record on save
  or confirmed device restart. For a change found before the save,
  keep fingerprints of the settings found and the names written.
  On service restart, matching settings allow profile recovery.
  Changed names keep the save on hold.
- For direct OCTO edits the service checks which pumps the change reaches,
  including followers, and whether the signal output could act at once.
  Since protocol 73 the offset of a temperature sensor counts as a change
  to the outputs that follow the sensor.
  Since protocol 63 it checks each required answer against the device,
  settings before and after, names, pump marks and current risks.
  Older clients can still send edits that need neither answer.
  An override that could slow a pump, or a fan it follows, also needs
  `confirmed`. The service refuses it without.
  The same holds for a new data source, multiplier or offset of a
  software sensor they read.
  Taking the source away names the fallback power, unless it is 100 %.
  Imports and restores keep their own checks.
  A device profile loaded by hand asks when it lets a marked pump run
  slower, and so does a global profile that loads one, if the request
  sets `ask`. Loaded by itself, it notes the pump in the event log.
- [Before each OCTO write](../crates/coldplate-engine/src/session/writes.rs)
  of settings or names, the service copies the old report under
  `before-write` (since protocol 62). Its view can be 5 s old,
  or older during a pending save. The file name ends in
  `-requested.bin` or `-automatic.bin`. Each group keeps 20 time-stamped
  copies per report. Direct and earlier files stay in place.
  Requested writes skip a match with the newest requested copy.
  Automatic writes skip matches in all three groups.
  Eight occupied file names prevent a copy.
  A failed copy blocks requested writes, including a device profile
  chosen in the window. Automatic writes and
  global profiles, from the window, tray, hotkeys or `coldplatectl profile`,
  go ahead and log it. The window previews this OCTO's names copies and
  its baseline for the current firmware. It sends changed names, except
  the second flow name, as one reviewed rename through the service.
- [Save](../crates/coldplate-engine/src/session/saves.rs) 3.8 seconds after
  the last settings edit, sooner on sleep or stop. A disk beside the OCTO
  marks a pending or held save. The service reports pending saves with
  live readings. Older services report held saves only. Wait while a restart or
  other settings are still being confirmed. Read both reports first.
  If the clock refuses a read or the save, wait another 3.8 seconds.
  At sleep, log the refusal and leave the save due for when the computer
  wakes. At a stop, report the failure. If the save may have reached the
  OCTO, hold it for **Retry Save** even after a reconnect.
  Before the deadline, refuse unrelated edits if either report differs
  from the pending write. Save only if both match at the deadline.
  Check both reports before answering a profile question or switching
  profiles with a save due. A stale switch or import leaves a matching
  save due. Bind the answer to the serial, settings and names in memory.
  Coldplate's own writes renew that copy, and a reconnect with the same
  settings renews the names. If either report changes otherwise, the old
  answer expires. Keep the mismatch
  in service state. Automatic profile changes wait for a verified match
  or a user decision, even after another restart.
  At sleep or stop, recheck both even after an interrupted import.
  Hold a mismatch for review. After reconnect, recognise a late
  checksum from a pending write only if both reports still match.
  Use the verified reports for the window and the next edit. A successful
  save clears the recovery question if the active profile matches again.
  A restart drops pending saves and holds. Compare the live settings
  with the active profile even if the checksum has yet to change.
  Automatic and requested recovery check remote sources and alarms on the
  profile to write. Unsafe live settings or other profiles cannot block a
  safe recovery. A refused source keeps the question and hold.
  Hold a pending save as soon as a read finds different names.
  Recovery can put the profile back without saving the new names.
  Require the same serial and both held reports, even after reconnect.
  A second change while the question is open cancels that permission.
  Review both reports before choosing **Retry Save**.
  After an unconfirmed edit or profile write, reread both reports.
  If either changed or cannot be read, hold the save and block
  further writes until review. A refused profile restore leaves
  a detected mismatch on hold.
  Keeping the settings leaves **Retry Save**. A parked save dropped at a
  reconnect is logged, and so is a save skipped at sleep or stop while a
  restart is unconfirmed.
  The 5-second refresh waits while a save is owed. Names trigger a save at
  the next control interval, including pending settings. With a save owed,
  the settings are read first, and a change holds both. Only settings have
  a status checksum. A missing match after five seconds warns without retry.

### Other controllers

Settings workers check identity and the reviewed report under the device
lock. A review belongs to one client. Discard stale replies and invalidate
reviews on sleep or connection loss. Never replay a write on reconnect.
Keep the original bytes before writing. Verify the result before saving.
A write goes on to its save after its window closes. Log a failure that
leaves no window to answer. A D5 NEXT, aquaero or aquaero 4 write not yet
sent stops instead.
Check the relevant [protocol version](../crates/coldplate-ipc/src/lib.rs)
for edits, imports and undo.

| Device | Its own rules |
|---|---|
| QUADRO | [Review, undo and save](devices/quadro-protocol.md#saving) |
| aquaero | [Service and window writes](devices/aquaero-protocol.md#service-and-window-writes) |
| aquaero 4 | [Checks, save and undo](devices/aquaero4-protocol.md#changing-an-aquaero-4). Names only, in the window only. |
| D5 NEXT | [Review, save and undo](devices/d5next-protocol.md#review-save-and-undo) |
| farbwerk 360 | [Review and undo](devices/farbwerk360-protocol.md#review-and-undo) |
| high flow NEXT | [Saving](devices/highflow-protocol.md#saving) |
| aquastream XT | [Fan power writes](devices/aquastream-xt-protocol.md#fan-power-writes) |
| LEAKSHIELD | Live feed only. Recheck revision and sources. A changed source identity stops the feed. A later status confirms it. Nothing persists. |

For D5 NEXT, farbwerk 360 and high flow NEXT, rebuild one page of JSON
changes against a fresh review. Check the serial, firmware, demo flag and
checksum. A fresh review is needed for the next page.
For farbwerk 360 and high flow NEXT, check the pending pair before the
last confirmed pair.
Before staging a new pair, keep a pending pair that still matches as the
confirmed one.
Offer undo only when the firmware and whole current report match and the
service can reverse the change exactly.
For D5 NEXT and aquaero, a synced `.pending` pair records both reports
before writing. Verification promotes it to `.bin`. Recovery checks the
pair against current hardware. D5 NEXT names have their own files,
`names-original.bin` and `names.pending`, `.interrupted` and `.bin`, so an
undo of names never touches one of settings.

## The device is watched for restarts

[The OCTO guard](../crates/coldplate-engine/src/guard.rs) tracks starts,
uptime and settings checksums per serial. Require two consistent reports
for a restart or unexpected settings. Discard older expected checksums
when a write appears. Status can lag behind a write.

1. Reopen after a USB reset. Read settings and names together before
   advancing the watch. Finish a confirmed restart check even if the
   uptime has caught up. An unfinished comparison is lost if the service
   exits before reading both reports. Resend overrides and software values.
   Resume a pending save only if both reports still match.
2. Compare with the stored active profile. Keep differing settings in
   `found/` first. A failed copy logs a warning. Flag pumps that could run lower.
3. Ask, restore or leave alone according to the Service setting.
   After three automatic restores in ten minutes, ask. An unanswered
   question survives restart and blocks further automatic restores.
   From protocol 54 an answer may name the serial and question it read.
   If that question changed or was answered, it is refused unwritten.

Before sleep the service holds a logind delay lock until it sends an
owed save. On wake check the whole profile, including RGBpx.
[Automation](02_automation-behaviour.md) has separate wake delays.

### Alarm and state recovery

**Forget** temporarily disables one enabled alarm raised earlier and
currently clear. Record the serial, alarm and expected settings synchronously
before switching it off. Hold saves. Recheck when cleared, after five
seconds, before another write, on sleep, stop or reconnect. At sleep
or stop, retry both reads after an interrupted refresh. If a possible
restart prevents restoration, keep the alarm for review and warn.

Record the attempt before re-enabling. Require matching settings and check
a lost reply by reading settings and names. Pause feeds until both
are verified. Never repeat an uncertain attempt automatically.
Block settings, names, profiles and saves during recovery. Keep the
open OCTO until alarm recovery and pending saves finish. On reconnect
or refresh, require two matching reads of settings and names with the
alarm enabled. The user can decide in the window or `coldplatectl alarm-recovery`.
Once both reads agree, resume sensor feeds. Keep saves blocked until
the cleared record reaches disk. If the alarm change was never sent,
clear the record and resume the earlier save on a match.

Only a missing state file means first start. Damage or lost access holds
writes, saves and automatic profile loads. `coldplatectl state-recovery`
can retry or confirm a decision. A reset preserves the reviewed bytes.
Saves stay held across restarts until the user accepts the live alarm switches.

## What the computer measures

[Host sampling](../crates/coldplate-engine/src/host.rs) keeps Linux and
direct USB readings separate. [Value IDs](../crates/coldplate-ipc/src/values.rs)
bind pages, logs, exports and automation to the same readings.
Prefer a unique device identity. A matching name alone cannot identify
a chip. Drive monitoring can keep disks awake.
The kernel driver reads temperatures below 0 °C unsigned, so 650.36 °C is
−5 °C ([issue 116](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/issues/116)). Coldplate corrects its chips.

[USB listeners](../crates/coldplate-engine/src/usb_readings.rs) require a
matching serial. Invalid reports, wake or over ten seconds of silence clear
readings. Unplugging removes them. For requested reports, one worker per
interface reads at most once per second and discards late results.

Each [aquaero listener](../crates/coldplate-engine/src/aquaero.rs) checks
serial, port and status interface before and after opening. Listeners retry
independently. `host/aquaero-usb/<id>/` follows one serial. Edits and
`host/aquaero/` follow `[service] aquaero` or the lowest reachable serial.
Ambiguity blocks both. The service saves and logs the default once the list
holds for 30 s and every listed unit has a status interface and has reported.

The service and demo copy the selected unit’s sample into the shared
columns before all serial-specific columns. Both IDs share a speed scale
for each fan or aquabus pump.

A fresh report gives the selected unit’s `aquaero` status and
`aquaero-source` prefix. Others use `aquaero-monitor`, with an update
hint for older windows in `reading`. For these, `aquaero-read-only`
allows settings reads without retaining edit reviews. Switching invalidates
pending reads and reviews on both units.

| aquaero choice | Service response |
|---|---|
| `follow-aquaero` | Checks the previous choice. Needs one live unit with that serial and no running settings job. Saves before switching. |
| `set-service` | Keeps the saved serial, so an older window cannot clear it. |

Match history by ID and leave new columns empty. Clear the shared history
and speed scale links when the selected controller changes.
Direct CLI selection verifies the chosen controller after each report.

| Feed | Constraints |
|---|---|
| OCTO | Scale and offset before conversion. Cut toward zero as [recorded](devices/octo-protocol.md#software-sensors-selector-0x04), after moving the value 1e-6 of a sent unit away from zero, so 0.29 does not lose a unit to binary rounding. Send `0x7FFF` for missing values or a controller source outside temperature and percentage. Expiry invokes fallback. |
| QUADRO | [Packet `0x04`](devices/quadro-protocol.md#software-sensor-packet-0x04) lists the checks and sources. |
| aquaero | [Report `0x07`](devices/aquaero-protocol.md#report-0x07-software-sensors) lists the checks and sources. A thread sends, so a stalled transfer cannot hold up sampling. |
| LEAKSHIELD | Require matching source identity. USB sources need firmware ≥1000 and age ≤3 seconds, counted from the request for polled reports. |

[Speed scales](../crates/coldplate-engine/src/session/scales.rs) affect
display only. Learn the highest minimum of ten fresh consecutive readings.
Stops, gaps, missing speed or OCTO boost interrupt the run.
Keep this and the preceding 604,800-sample week per output.

## Automation is graphs of blocks

[The runner](../crates/coldplate-engine/src/play.rs) evaluates graphs
once per second in wiring order. Cycles use the preceding sample.
[Effects](../crates/coldplate-engine/src/effects.rs) separate system actions
from simulation. Network deliveries report results asynchronously.
A `run-action` request gets `failed` on refusal. A `done` reply confirms
acceptance. The action can still fail later.

## Data logs and exports

[Log writes](../crates/coldplate-engine/src/logwrite.rs) run in order.
The separate export writer shares the same limits of 256 jobs or 8 MiB
per queue. Sampling continues on overflow. Loss and recovery are logged.
Sleep prioritises the device save. Shutdown allows five seconds to drain.
A crash can lose queued work.

CSV rows have one field per column. Empty means unavailable and `-` means
deleted. Reads wait for earlier writes and consume whole lines.
At most two historical exports run concurrently on different paths.
Automatic exports skip a destination busy with a historical export.
See [export rules](02_automation-behaviour.md#automatic-exports).

## The desktop is asked, not assumed

The service owns the tray and global shortcuts. A hotkey keeps its
portal id until its keys change. New hotkeys and new keys get fresh
random ids so an old shortcut cannot run a new action. A hotkey that
loads a device profile itself is saved only as stored, under its own id.
It can lose that action, but no hotkey can gain, move or copy one. A
save must keep any name or id that would run a direct device action
pointing to the same hotkey as before.

Opening the window from the tray waits up to 20 ms for the activation
token. The desktop may hand it over a moment after the click. A service that
started before the desktop has no display. It lets the user manager start the
window with the desktop's variables. The Flatpak cannot. The window
starts a missing service once. Without systemd it starts it again if the
last one ran for at least a minute. Closing the window leaves it running.
Safe mode persists disabled modules until individually restored.
See [desktop pages](03_page-editing.md).

[Screen sharing](../crates/coldplate-engine/src/capture.rs) needs an explicit
start. Profiles and imports cannot start it. Wayland asks through the portal.
X11 reads the root window. Only colours reach the device. Sleep, safe mode,
disconnect, losing the last effect or a transfer error ends sharing.
[Audio](../crates/coldplate-engine/src/audio.rs) starts disabled. A missing
named source must never silently select the microphone.

## The window shows changes before they are confirmed

[The controller](../crates/coldplate-ui/src/controller.rs) shows edits
immediately. It merges later edits while one settings request is pending.
Refusals restore the confirmed value and show the reason.
When the OCTO changes, the window discards pending edits and rebuilds
its editors so a focused field cannot submit a previous draft.
It acknowledges the new connection in the same queue as edits.
The window restores confirmed overrides on reconnect. It refuses global
profile edits, manual actions and hotkeys until the first device report
on a new socket. Requests for an old socket stay off the new one.
On a 240 Hz 4K display, `--bench` measured 240 fps on Fans and 120 fps
with eight copies of the sample dashboard.

| Part | How |
|---|---|
| Zoom | [`apply_zoom`](../crates/coldplate-ui/src/controller/keys.rs) sets Slint's scale factor, then resends the visible window's size as a resize. Slint keeps the logical size on a scale change, so the window would grow or shrink. Zooming in stops where `SMALLEST_WINDOW` no longer fits. It copies the minimum size in `ui/app.slint`: change both together. |
| First size | When the window opens, [placement](../crates/coldplate-ui/src/placement.rs) fits a window, or a maximised window's restore size, that is larger than the screen to 90% of it, then maximises it 300 ms later. KWin keeps the size from before maximising as the size to go back to. On Wayland, KWin learns a new size only when the window draws it, so the wait lets the fitted size be drawn first. On X11, KWin takes the new size as soon as it is asked. `PREFERRED_IN_APP_SLINT` copies the preferred size in `ui/app.slint`: change both together. |
| Charts | `PlotPath` in `ui/widgets.slint` moves its view box in by half the stroke width. Slint draws a stroked path inside a box shrunk by the stroke's width; the view box undoes that. |
| Rings | `RingElement` in `ui/elements.slint` caps the sweep at 359.9°. An arc cannot close on itself, so a full circle stops just short. |

`coldplate --demo` uses the real session with a
[firmware model](../crates/coldplate-ui/src/firmware.rs).
The hidden `--demo-config` starts from a settings file without its
exports, which would write to the paths the file names.
See [tested coverage](../TESTED.md) for hardware evidence.

### Device collector

The [device collector](https://github.com/sknowledge1/Coldplate_collector) is a program of its own with its own
repository and releases. It reads USB directly without starting the service.
Its requests share the 200 ms spacing with other programs. Its tests claim
the device, so neither the service nor the kernel driver sees it.

[The download](../crates/coldplate-engine/src/collector.rs) shares its requests
and signature check with [the updater](../crates/coldplate-engine/src/update/release.rs).
It runs only after a press in the window or with `coldplate --collect`:

| Part | How |
|---|---|
| Choice | The newest full release with an AppImage, checksums and their signature. Never one older than the copy on disk |
| Check | The signature of the checksums must come from [the release key](../packaging/release-key.pub), and its comment must name the collector and this version. Then the checksum must match. It is checked again before every start |
| [Folder](../crates/coldplate-ipc/src/collector.rs) | `collector/` in Coldplate's data folder. A lock lets one download run at a time across windows |
| Start | With the window's language, design, demo setting and the name of a page the user asks for. Coldplate's own AppImage variables are left out |
| Without GitHub | The copy on disk starts, and the page says why it is not newer |
| In a Flatpak | It unpacks and runs inside the sandbox. Nothing is asked of the host, so it is the same in the bundle and in a store's build. A start the window waits for and each `--status` question unpack into their own folder, which goes when they end |

A test's login start names the file it came from. So older files stay until
the newest collector says with `--status` that no test is unfinished. A file
also stays while a collector started from it runs. Coldplate's own starts
hold a shared lock on it. One started by hand is found in `/proc`.

Up to 0.9.0 the collector was built into Coldplate. Login starts from those
versions call `coldplate --collect` or `coldplatectl collect` with
`COLDPLATE_COLLECT_RESTORE`. Both hand the call on to the downloaded collector
with the same environment and exit status. Without one, `coldplate --collect`
downloads it. If that fails, a notification and the **Collector** page say that
settings still wait, and the error keeps the login start installed.
`coldplatectl` has no network code and passes this case to `coldplate --collect`.

`COLDPLATE_COLLECTOR=/path` opens that program instead, without a download or
a check.

### Shared device controls

The window binds a device's readings, limits and editing session to
[controls](../crates/coldplate-ui/ui/controller-controls.slint).
The controls return edits to the page. Only the page knows which
service request can apply them. Keep the warnings for that device there.

| To show | Use |
|---|---|
| Fan or pump, curve points and PID values | [Output editor](../crates/coldplate-ui/ui/controller-output.slint) and [curve](../crates/coldplate-ui/ui/controller-curve.slint) |
| Sensor choices | [Sensor picker](../crates/coldplate-ui/ui/controller-source.slint). Match the value ID even when names repeat. |
| Alarms and limits | [Alarm table and rows](../crates/coldplate-ui/ui/workflow-alarms.slint) |
| Effects, colours and LED ranges | [Lighting editor](../crates/coldplate-ui/ui/workflow-lighting.slint) |
| Profile actions | [Profile editor](../crates/coldplate-ui/ui/workflow-profiles.slint) |
| Backup, comparison and restore | [Settings transfer](../crates/coldplate-ui/ui/workflow-backups.slint) |
| Review, confirmation and recovery | [Review actions](../crates/coldplate-ui/ui/workflow-actions.slint). A new edit or session ends the review. |

Each file can be checked in a small Slint window that imports its
components. The application still builds from [one window](../crates/coldplate-ui/ui/app.slint).
It shares the same globals and generated Rust types across pages.
Compiling several window roots would give each its own state.

## Network access

[Web and API routes](../crates/coldplate-engine/src/web.rs) share a port
and 32 connections. Each switch opens only its own routes.
The web page accepts loopback, private and link-local IPv4.
To find its LAN address, the service connects a UDP socket towards
192.0.2.1 and reads the local address. The connect sends nothing.
It only asks the kernel which address leaves the machine.
The [Home Assistant API](04_home-assistant.md) has separate keys, sessions
and network checks. Neither encrypts traffic.

The [page](../crates/coldplate-engine/src/web/page.html) arrives with its
texts, icons and a fresh session, so its next request opens the event
stream. Browsers keep the script and styles under a hash of their
content. An open page reloads itself when that hash or the language
changes. The service prepares updates only while a page is open.
A page in the background closes its stream after ten seconds and
reconnects as soon as it is shown.
The stream is sent as gzip to a client that accepts it, and every update
leaves at once.

The web password stays in the URL fragment. Requests use HMAC-SHA256
over session, count, method, path and body. Accept each count once
within the last 64. Page changes follow the same service checks as
window requests.

The [other devices](../crates/coldplate-engine/src/web/devices.rs) of the page
use the requests the window sends. The service answers itself as one more
client. It reads settings only while a page is open or a change waits.
Each device gets one request at a time. A change that waited longer than
a minute is dropped.
Each question has a token. A change is written only when the page
returns every token its preview asks for.
After such a change the service sends `read-again` with the serial.
Windows that show the device then read it again, unless a change is under
review or being saved. A choice not yet reviewed can be lost.
The offset of **Quieter** and **Cooler** is never stored. It ends when the
page is switched off, and a normal stop sends the overrides without it.
The service keeps the last 20 page changes of each device for **Undo**.
It also remembers what controlled a fan before the page held it. Both
stay in memory only.

Only the service schedules [telemetry](05_telemetry.md). An unreadable
choice prevents collection. [The scheduler](../crates/coldplate-ipc/src/telemetry.rs)
locks the directory and reserves the retry time before collection.
[Delivery](../crates/coldplate-engine/src/telemetry.rs) rechecks opt-out
and refuses redirects. The [receiver](../tools/telemetry/worker.js)
updates separate totals in one batch.

The window and the service share one [updater](../crates/coldplate-engine/src/update.rs).
Only one downloads at a time. The other then finds the version in place
and skips the download. The service reads the window's update switch before
each check and again before it installs.

Once no client is connected and nothing [only it remembers](../crates/coldplate-engine/src/session/recovery.rs)
is active, a replaced service [switches](../crates/coldplate-engine/src/update/switch.rs)
to the new version. First the new program must report its version.
The AppImage runs the new file in the same process, so systemd sees no stop.
An update leaves the old AppImage beside the new one as `.<name>.previous`.
While that file exists, the [new version](../crates/coldplate-engine/src/update/trial.rs)
first runs its service as a child. The child must answer within 8 s, keep the
connection for 5 s and answer once more. Then the parent names it to systemd,
deletes the old file and ends. If the child fails, the parent puts back the
settings it held in memory and the old AppImage, and becomes the old version.
`.<name>.refused` keeps the new one from being installed by itself again. A stop
during the trial changes nothing. The next start tries it again.
The Flatpak starts the new version and waits up to 8 s for its first answer.
A start waits up to 10 s for the NVIDIA driver. After 4 s it answers that it
waits, so the old version does not take a slow driver for a failure.
Without an answer it notes the version in `update-refused` beside the socket
and lets its supervisor start the old service again. The old service leaves
the global profile, rule timers and input values in `state.json`. The next start in the
same boot takes them over without running the profile's actions. It skips the
start delay, because sensor feeds expire after 15 s.

## Where things are kept

[Folder selection](../crates/coldplate-ipc/src/folders.rs) defaults to
`Coldplate` under the user's Documents folder. An explicit `COLDPLATE_FOLDER`
overrides it. Missing access to an established folder blocks startup.
Each installation keeps `folder.toml` in its local Coldplate config folder.
That record lets it spot a missing Documents folder.
Flatpak without initial Documents access uses private storage.
The Flatpak asks the Background portal for login startup. The portal
writes the entry in the host's `~/.config/autostart`. The desktop does not
read the sandbox's own config folder.

| Location | Contents |
|---|---|
| `settings/` | `engine.toml`, `automation.json`, private `accounts.json`, pages, charts, UI and machine mark |
| `state/` | Service lock, window state, `crash.txt` with the last crash message and `state.json` with inputs, profile, recovery questions and shutdown guards |
| `profiles/`, `baselines/` | Per-device profiles and first reports per firmware |
| `found/`, `before-write/` | Unexpected settings. Copies made before service and direct writes, and undo records. |
| `octos/` | One full folder for each additional OCTO |
| `exports/` | Exported data files |
| `logs/`, `events/` | Data and event logs. Review before sharing. The service log can include the last three serial digits. |
| `state/telemetry/` | Next report time for this computer |
| `state/update-installed.json` | AppImage update to check on restart |
| `cache/` | Built-in sounds and notification icons |
| `screenshot/` | PNG files saved with the camera button |
| `kept/`, `settings/newer-settings/` | Displaced settings and copies from newer versions |

[Package selection](../crates/coldplate-ipc/src/package.rs) and the telemetry
opt-out must work even when Flatpak cannot reach Documents.
Both packages can read `~/.var/app/io.github.sknowledge1.Coldplate/config/coldplate/`.
It holds `package.toml` for the choice between installations and
`telemetry/off` when reporting is off.
The other installation stops its service and refuses writes.
A service started for that installation sends READY=1 before it exits.
Under systemd, an earlier exit counts as a failure and would restart it.
[Service start](../crates/coldplate-ipc/src/service_start.rs) runs the AppImage
and native service as the transient user unit `coldplated-app`. The unit
takes its settings from the packaged one. `KillMode=process` leaves an open window and
programs started by actions running. While either unit runs, stops or waits for a
restart, the window starts nothing. Only a safe-mode start replaces a unit that waits for its restart. The window tries again once a stop is over. A safe-mode start gets no automatic restart, which would apply safe mode again. A program left in an ended unit keeps its name, so the next unit adds a number. A socket or
runtime folder of its own and a computer without systemd get a direct start.
So do a container, the Flatpak and an AppImage run without its mount.
In the Flatpak, `coldplated run` first starts a small
[parent](../crates/coldplate-engine/src/supervise.rs). It starts the service
again under the packaged unit's limits and listens for the same messages.
Once asked to stop, it starts nothing more and ends a service that has not
begun to leave after 10 s. Otherwise a new version that hangs at its start
would keep the socket and the old one could not return.
systemd on the host cannot do this. A Flatpak runs in its own scope, which
neither a unit's stop nor its watchdog reaches.
A second service waits for the folder lock. A foreign machine mark
requires confirmation. A competing Coldplate device lock puts the OCTO
session on standby and suspends automation and exports.

[Migration](../crates/coldplate-ipc/src/taking.rs) verifies a complete
copy before removing sources. [Settings transactions](../crates/coldplate-ipc/src/settings.rs)
lock the directory, sync changed files and originals in `.coldplate-stage`,
then rename to `.coldplate-pending` before replacement. Pending recovery
blocks readers. Only the exclusive holder can roll back bytes and permissions.
Commit renames back to staging and syncs the parent. Refresh the backup
of newer settings before saving or refuse the change. A save replaces
`automation.json` first, as it holds the settings version. While that
file still names a newer version, every settings file is still the newer
build's.

Ordinary state changes sync after five seconds. Boot IDs, alarm recovery
and shutdown guards wait for synchronous storage.
