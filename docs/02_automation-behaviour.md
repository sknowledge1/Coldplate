# Automation, logs and exports

The service runs automation once a second, even with the window closed.
Before linking cooling to a computer value, check what happens
[without the service](01_user-guide.md#the-service).

With a systemd watchdog, the service reports progress as it works through
slow device requests. If the same pass takes two minutes, those reports
stop until the next pass. A stuck request cannot keep the service alive.

[Inputs](#input-values-and-their-user-controls) ·
[Virtual sensors](#blocks-of-virtual-sensors-and-output-actions) ·
[Fallback values](#choosing-a-fallback-value) ·
[Output actions](#output-actions) ·
[After a start or waking](#after-a-service-start-or-waking) ·
[Switching parts off](#switching-parts-of-the-automation-off) ·
[Global profiles](#global-profiles) · [Hotkeys](#hotkeys) ·
[E-mail and MQTT](#e-mail-and-mqtt) · [Logs](#logs) ·
[Exports](#automatic-exports)

## Input values and their user controls

Choose a range, startup value and precision. Add controls to overview
pages or mark them for the tray. Slider steps and numeric arrows move by
one regardless of precision. Typing outside the range fails. Valid numbers
round to the chosen precision.

Buttons and actions can set a value, add a step or reset to the startup
value. Absolute and relative changes stop at either end. **Relative (loop)**
wraps only past the end. On a 0–100 scale, adding 30 to 70 gives 100,
then 30. A step longer than the range wraps once and clamps (untested).
Use an action for a hotkey, output action or global profile.

## Blocks of virtual sensors and output actions

Move a block with the arrows. Press Space on an output dot, then on an
input dot to connect them. Blocks run in wiring order. A loop reads the
preceding second. Invalid arithmetic, including division by zero, gives 0.

In a block or profile rule, **Unavailable** means the saved source is
missing from the list. Its ID appears below. If it returns with the same
ID, its name reappears. A listed source can still lack a reading.

### Choosing a fallback value

**A data source starts at its fallback**, normally 100. After a reading
disappears it holds the last reading for the fallback time, normally 10 s.
A time of 0 always gives the fallback, even with live readings.

After waking, a data source of a virtual sensor holds its last reading for
about 3 more seconds. A shorter fallback time stays as it is. Then it gives
the fallback until a new reading arrives. Two kinds of source keep the full
fallback time: those of output actions, and those whose value reaches a
**Memory** or **Lasting memory**, also through another virtual sensor. A
device that returns before that time runs out leaves no fallback in a record.

Choose the fallback for the whole calculation. A high temperature can
demand more cooling, but subtracting it can have the opposite effect.
For a maximum, a low fallback can hide a missing source. Give at least one
source a fallback that demands enough cooling if all disappear.

### No value instead of a fallback

**No value** leaves a gap instead. Filters and memory skip missing inputs.
A switch needs its selector and the chosen branch (untested). A graph
reading a missing virtual sensor applies its own fallback policy.

| Missing result | Consequence |
|---|---|
| Virtual sensor feeding an OCTO | No new value. The device can hold its last reading for another 15 s before fallback power applies. |
| OCTO override source | Its offset returns to 0 or its scale to 1 while the service runs. |
| Output action | No run, even for an alert. |
| Profile comparison | The condition fails. |

### Highest and lowest values

To keep a highest value, wire the reading and a **Lasting memory** block to
**Maximum**. Wire **Maximum** to A of the block, set its S to 1 and wire the
block to the output. **Minimum** keeps a lowest value. The record survives a
restart. With **No value**, the sensor has no value while a source is
missing, then goes on with its record.

Until a source has its first reading after a start, its fallback counts for
the shown value but not for the record. Later a fallback counts as a reading.
The usual 100 stays as the highest value for good if a reading is missing
longer than the fallback time. Choose **No value** to avoid that.

To start a record again, for example after an old 100, wait until the source
shows a real reading and S is 1. Wire the source to both inputs of
**Maximum** or **Minimum**. After ten seconds wire the block back.

### Testing a data source

**Tests are live.** Every downstream action and controller sees the test
value, including actions that shut down the computer. Check the wiring first.
The block symbol or test button sends 100 for two graph seconds by default.
Starting again restarts the timer. Closing the window does not end the
test. Only the timer ends it.

### Examples of failure modes

These examples are untested on fans and pumps.

- **Water minus room.** For a rising curve, use a high water fallback
  and 0 for room. Send the difference through a software sensor in °C.
  A difference of 5 labelled °F becomes −15 °C. With a wired water
  sensor and a negative room offset instead, the last override can
  persist after the service stops. Only linked output offsets and scales
  that lower a fan are released, and only at a normal stop.
- **Cold start.** A curve on a wired sensor runs without the service.
  A 0 % point can stop the controller. Keep the pump minimum and
  **Never go below the minimum** in force. Check fallback separately.
- **OCTO alarm.** Test `state/octo/alarm` above 1 for an active alarm.
  Earlier alarms give 1 and none gives 0. A fallback of 100 would
  trigger the action on disconnect.
- **Low flow.** A fallback below the limit can trigger shutdown after
  a reading is lost. A higher fallback can hide a failure. Without the
  service only the device's own alarm and signal output can act.

### Timing and stored values

| Block | Behaviour |
|---|---|
| Open input | T defaults to 10 s, EN and CNT to on, logarithm base to e, exponent to 2, others to 0. |
| Table | Interpolate or take the last point at or below the input. Beyond either end use the nearest endpoint. |
| Peak, lowest, average, trend | Use the last T readings, at least two for peak, lowest and average. Trend gives slope per second. |
| Low pass | Average the middle third after sorting, at least one reading. Then close 100 % minus damping of the remaining gap each second. A step can take about T/3 to start showing. |
| Rate limit | Take the first value whole. Limit rise and fall separately per second. Zero means immediate in that direction. |
| Hysteresis | Starts off. Switch at the thresholds and hold between them. Equal thresholds give 1 at or above the limit. |
| On and off delay | The first second counts. A setting of 5 follows the change 4 s later. |
| Trigger | A rise from zero or below to positive gives 1 for one second. |
| Memory | Sample on the first second and while S is positive. Persistent storage samples only while S is positive and survives restarts. |

A virtual sensor that keeps its value shows it only until the first
calculation, even if that gives a fallback. Averages start afresh.
The service saves a changed value after 5 s and on stop.

### Virtual sensor files

Imports start switched off. Imported sensors start without keeping a
value. Check every source before enabling. An ID can mean something else
on another computer.

**Export** keeps Coldplate's format. For the Windows software use the
XML option and reselect the sources listed in the notice.

| XML transfer | Check |
|---|---|
| Import | One output is required. Unsupported blocks give no value. Missing wires leave preset inputs. Unreadable settings take defaults. A zero time, test time or fallback time becomes 1. |
| Units | °F and K can appear as °C, other flow units as l/h. The number stays unchanged. |
| Export | Rate limit, hysteresis, low pass at 2 s or less, trend at 2 s and sources with no value or fallback times below 3 s prevent export. The 200-block limit includes added constants. |

## Output actions

### When one runs

An action runs on a rise above 0. A positive constant runs once at start.
Without repeats, another run needs a fresh rise. A missing result or
a value at or below 0 resets the trigger.

| Setting | Effect |
|---|---|
| Delay | The output must stay positive for the full delay. |
| Repeat | Count from the last run while the output stays positive. |
| Limit | Discard a fresh rise inside the limit. A repeat due then waits for the limit to end. |

### Running one by hand

**Run It Now** tries the selected action once. The window explains
refusals such as an empty command, a missing account or a profile
switch blocked by rules. The time shown records the attempt, even if
it failed. It counts towards the limit above. Commands, power requests
and network deliveries can still fail later. Check the output action log
for errors.

A failing command, a sound no player could play or a notification no
desktop showed is logged once an hour while it keeps failing. A run by
hand logs a failure every time.

### After a service start or waking

The alert delay under **Service** defaults to 15 s (0–600).
It starts with the first automation cycle after the startup delay.
Sleep holds alerts immediately. Waking starts the delay again.

- Messages, notifications, sounds, log actions, e-mail, MQTT, shutdown
  and restart wait. A new rise still positive at the end can run then.
  A run before sleep does not repeat just because the computer woke.
- Profile and input changes, overrides, profile recovery, commands and
  systemd units can act immediately. **Commands and units bypass the
  shutdown count and alert delay.**

A message or notification replaces the last one from the same action.
Its display time starts again. Choose 0 to keep it until dismissed.
Errors use critical notification urgency. Test sound and desktop
settings before relying on alerts.

### Shutdown and restart

Every wired source must have had a reading since service start, even on
an unused switch branch. Only then does the shutdown action's delay start.
Check the action page or event log for the missing value. Subsequent
losses use the configured fallback.

Guarded shutdowns and restarts need a readable, writable count.
Automatic maintenance mode starts after three consecutive such actions
within ten minutes of their respective service starts. Check the last
three times under **Service**.

## Switching parts of the automation off

Service switches take effect immediately.

| Switch off | Until switched on again |
|---|---|
| Input values | Readers lose them and controls cannot change them. Existing fan overrides can still follow them. Inputs resume at startup or kept values. |
| Virtual sensors | Pages, logs and other automation retain the last values. Devices stop receiving them. After restart even kept sensors are blank. |
| Output actions | Blocks stop and actions cannot run. Like virtual sensors they start afresh when enabled. A positive result can run immediately. |
| Global profiles | The active profile stays. After restart none is active until switching resumes with the startup choice. |
| Hotkeys | No actions run from them. |

### Maintenance mode

Maintenance mode pauses all five parts and locks their switches.
Check fallback power before using it. End it under **Service**.
For the first 60 s afterwards output actions calculate without acting.
A rise during that minute is consumed. Without repeats,
a sustained high output needs another rise to trigger.

## Global profiles

Profiles and hotkeys run their actions in order. New profiles have no
actions. Loading the active one does nothing unless you choose **Load It
Again**. Removing a profile renumbers later profiles and removes actions
that loaded it. With automatic switching off, removing the active profile
leaves none active until you choose one or the service starts again.

### Default profile and the start

With automatic switching off, startup loads the default or, if requested,
the last manual choice. The tray, hotkeys, output actions and command line
also count as manual choices. A missing choice falls back to the default.

With automatic switching on, rules decide from the first second and
block manual choices. At startup they can wait up to 10 s for a missing
comparison value. The first rule with every condition met wins. Otherwise
the default loads, unless you chose to keep the active profile. With none
active the default still applies.

A default profile without a device action writes nothing. After a rule
that loaded a device profile, the OCTO keeps those settings, even if the
water gets warmer. The page says so under **When no rule holds**. Give
the default profile an action that loads the device profile with your
usual settings. It runs the next time the default profile is loaded. To
change the fans at once, choose a profile on the OCTO's **Profiles** page.

While the service chooses its first profile, Global Profiles and
`coldplatectl profile` say none is active yet.

A restart [into an update](01_user-guide.md#updates) is no such start. The
active profile, its rules with their delays, and the input values carry on.
Blocks that remember, such as a delay in a virtual sensor, start afresh.

### Rules

| Condition | Boundary |
|---|---|
| Compare | Ranges include both ends in either order. A break resets the entry delay. Release is immediate unless delayed. Hysteresis extends a match except for equality and inequality. Release delay and hysteresis are unmeasured. |
| Time | Include the start and exclude the end. Equal times cover the day. Only the current weekday counts. Monday 22:00–06:00 covers Monday morning and evening, excluding Tuesday morning. |
| Interval | Count from when the service loaded the list of profiles. Saving global profiles, even unchanged, restarts the rounds. A match ends at the round boundary. Zero length or a start outside the round never matches. |
| Programs | Match one, all or none by name, ignoring case. Checks run every 3 s. A stalled check leaves the last list in force. Check [Flatpak access](01_user-guide.md#the-flatpak). |

### Waiting for an OCTO

Only a global profile's device action waits. Select the OCTO by serial
and the device profile by number (1–4). An empty serial in an old
file follows the chosen OCTO. Choosing a replacement cancels an old
wait without a serial. Old direct hotkey actions skip absent
devices. The service checks restarts, pending questions and current rules
before writing. Maintenance mode and disabled profiles postpone the load.
An already active device profile needs no write.

A new global choice supersedes the pending one. Edits for the same OCTO
use the current number. Removing the action or profile cancels it.
Choosing a device profile, keeping found settings, restoring or importing
also cancels that OCTO's pending load. Service restart makes a fresh choice.
While profiles are on, Global Profiles shows when a device action
waits. `coldplatectl profile` also shows a paused load. After a manual
choice, `coldplatectl profile N` checks for a wait if the service responds
promptly. A cleared notice does not confirm the write. Check the event
log and cooling before **Load It Again**. An unconfirmed write never
retries on reconnect.

## Hotkeys

Choose **Ask the desktop for these keys** and confirm. After adding a
hotkey or changing its keys in Coldplate, ask again. Keys changed in
desktop settings stay with their hotkey. The desktop can keep the old
keys of a removed or changed hotkey. They do nothing. Remove them in
desktop settings. If the desktop cannot take the keys, bind the command
shown on Hotkeys. Bind by name, as changing the keys changes the id.
Desktop page actions need the window running.

A press tries every action in order. If an action fails, the event log
and the Test button say why. Both `coldplate --hotkey` and
`coldplatectl hotkey` give the reason and exit with status 1. Check
before trying again. A second press repeats the actions that worked.
Loading a global profile counts as success even while its device action
waits for an OCTO.

A hotkey from an old settings file can load a device profile itself.
Pressing it still does. The Hotkeys page shows such a hotkey read-only.
Remove the device action to edit the hotkey, or remove the whole hotkey.
You cannot add that action back. Use a global profile to load a device
profile instead. Other hotkeys stay editable.

`coldplate --hotkey` and `coldplatectl hotkey` look for a hotkey's id
first, then run the first hotkey of that name. Test and desktop keys use
the id. When adding, renaming or changing keys, choose a name that
differs from the names and ids of hotkeys that load device profiles
directly.

In an old file, two hotkeys may already share a name. Removing the
first would make that name run the second. If the second loads a
device profile directly, the service refuses the edit. Remove the
device action from the second hotkey or remove that hotkey first.

**Add a Hotkey** suggests an unused name and an unused Ctrl+Alt+number
combination. If all ten combinations are taken, choose your own keys.

## E-mail and MQTT

Configure **Accounts** before creating actions. A renamed account keeps
its password and the actions that use it. Changing the server or the
user name removes the saved password, and Accounts asks for it again.
Until then, messages through the account can fail. Tests send real mail
to the sender or publish to `coldplate/test` without retention. Passwords
remain in clear text in the owner's `accounts.json`. Protect backups and
synced copies too.

- Automatic mail uses TLS on port 465. Elsewhere it tries STARTTLS
  when offered. Without it, automatic login is limited to loopback.
  Choose TLS or required STARTTLS to enforce protection. **Not protected**
  can expose credentials.
- MQTT uses 3.1.1 at QoS 0. Enable TLS for protection (normally 8883,
  otherwise 1883). Retained messages can outlive the sender. To detect
  service loss, have the receiver check for missed periodic messages.
- In action text, `{name}` gives the action name and `{value}` its
  output in service units with up to two decimals. Missing sources
  appear as `- - -` in mail and the string `"NaN"` in MQTT JSON.

MQTT publishes text or a JSON object with `Id`, `Topic`, `Title`,
`Message` and `Data`. The ID and title both use the action title.
Each data source supplies `Name`, `Id`, `Unit` and `Value`. Coldplate
opens a connection per send and never subscribes.

## Logs

In Settings, check the window, service and output action logs separately.
Turning logging off leaves actions running. Failed deliveries appear
in the output action log on the next sample. Review excerpts before
sharing. They can contain messages, payloads and partial serial numbers.

Choose a CSV logging interval from one second to one hour. Keep all readings or
choose one hour to 1,000 days. Pruning runs every three minutes.
Empty fields mark missing readings. A dash marks a deleted value.
Gaps can mean the service stopped or storage fell behind. Reload an
analysis chart for new readings. Lines can cross missing readings.

In Analysis and on overview charts, match a USB reading’s short code
to its folder under **This computer**. A series keeps the name you
give it. CSV and XML exports keep the full names.

## Automatic exports

Export to shared memory or a file. Use an absolute path or `~/`.
The service creates missing folders only under its own `exports` folder.
Elsewhere it retries next interval. In Flatpak, use **Choose the Folder**
for another location. Settings shows the host path.

- Values keep their measured units regardless of window preferences.
  CSV rows stay in order. Changed headings move the old file aside
  with an end time. XML and JSON hold one snapshot. A newer snapshot
  can replace a queued one.
- Accepted writes can finish at the old destination after changes or
  disabling. A crash can lose queued work. Full queues skip writes.
  Check the export list for failures and the event log for recovery
  and missed writes. Avoid sharing a path with historical exports.
- Each active export needs its own file. If saved settings give two the
  same one, only the last in the list writes. A note on each says so.
