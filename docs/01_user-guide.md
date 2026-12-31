# Coldplate user guide

What the window does not tell you. This page follows the newest code on
`main`. For your version, open it at its tag, such as
[0.11.1](https://github.com/sknowledge1/Coldplate/blob/v0.11.1/docs/01_user-guide.md).
Check [what has been tested](../TESTED.md) before changing real hardware.

[Access](#access-to-the-device) ·
[Other fan programs](#running-alongside-other-fan-programs) ·
[Service](#the-service) · [Window](#the-window) ·
[Not there yet](#not-there-yet) · [Backups](#backups-and-undo) ·
[Command line](#the-command-line) · [Web page](#web-page) ·
[Flatpak](#the-flatpak) · [Updates](#updates)

**A wrong setting can stop a pump.** Trace the wiring and mark pump outputs on
**Fans**. Set a safe minimum and fallback power separately. For OCTO curves and
targets, use **Never go below the minimum**: presets and fallback ignore that
minimum. **At 0 % some pumps stop and others run at full speed.**

The window applies an edit to an OCTO pump at once, even if it slows or stops
the pump. So does the web page for every pump it can change. Both ask about an
immediate risk at the signal output, and before you load a profile that makes a
marked pump run slower.

The **poweradjust 3** output percentage is unverified. Coldplate refuses new
links from it to marked OCTO pumps and the fans they follow. Existing links keep
working. **Fans** shows them. Check controller settings and fallback power
before removing one.

## Access to the device

Choose **Allow Access**, or install the [udev rule](../README.md#install) on the
host. If access still fails, replug the device and run `coldplatectl probe`. Keep
its output, recordings, backups and logs private. `70-coldplate.rules` must come
before `73-seat-late.rules`.

Edits go to one controller of a kind:

- **OCTO:** the one chosen on **Service**, remembered across restarts.
- **aquaero 5 or 6:** the one chosen on its **System** page, at first the lowest
  serial. A blank or ambiguous serial blocks edits.
- **Others:** the short code under **This computer** tells units apart. Linux
  readings under **Mainboard** have separate IDs.

## Running alongside other fan programs

**Give one program control of each device.** Another writer can overwrite the
whole settings and save on every change. Warnings do not block writes, and
Flatpak can miss host programs.

- **Settings change by themselves:** the event log names other writers.
- **USB settings have no effect:** an aquaero on aquabus can control OCTO,
  QUADRO or D5 NEXT outputs. Check assignments before changing a bus address.
  USB cannot tell which address is free.
- **Linux fan controls:** on OCTO, QUADRO and D5 NEXT, `pwmN` acts only on a
  power preset. On D5 NEXT, `pwm1` is the pump. On aquaero, `pwmN` changes
  preset N, which can affect several fans, and moves output N onto it. A driver
  mode change can clear speed regulation.
- **aquaero missing:** follow `coldplatectl probe` on the host. Removing the
  driver removes readings and fan controls of all its devices. Never do this if
  cooling depends on them.
- **Repeated “Broken pipe”:** secure cooling first, then stop competing writers.
  The device may need a full power cycle.

## The service

Closing the window leaves the service `coldplated`, feeds and automation
running. **Quit Coldplate** in the tray or **Stop** on **Service** ends them.
An upgrade from 0.10.0 or earlier resets a custom start delay to zero. If the event
log lacks a crash, try `journalctl --user -u 'coldplated*'`.

| Event | What to expect |
|---|---|
| Service stops | Device curves continue. OCTO software sensors expire after 15 s, then fans take their fallback power. A normal stop returns linked output offsets below 0 and scales below 1 to neutral. Other overrides stay, after a crash all of them. |
| Crash or hang | Check cooling. The service restarts within seconds, after a hang in 90 s. After five failures in five minutes it stays off until you choose **Start**. Without systemd only an open window restarts it, unless it crashed within a minute of that start. It does not restart in safe mode. |
| Power loss | An OCTO can start with old settings. |
| Safe mode | Monitoring, automation and audio analysis stay off across starts. Check fallback power, then switch each on again. Ending safe mode alone leaves them off. |

### What a hardware monitor switch stops

- **A value sent directly** as a software sensor stops. After the device's
  timeout a curve on it takes the fallback stored there.
- **A virtual sensor** can go on with a
  [substitute value](02_automation-behaviour.md#choosing-a-fallback-value). The
  device then never uses its own fallback. Check that the substitute asks for
  enough cooling.
- **QUADRO** or **aquaero over USB** also stops sending to that controller.
- **Mainboard and other sensor chips** also stops everything under
  **Mainboard**, D5 NEXT, both aquastream models, high flow NEXT, high flow USB,
  mps flow, farbwerk 360, farbwerk USB, LEAKSHIELD, poweradjust 3, AMPINEL and
  aquaero 4. It ends [sending to LEAKSHIELD](#sending-to-leakshield), which you
  restart by hand.

### The systemd unit

The login switch needs no unit. Use the
[user unit](../packaging/systemd/coldplated.service) for your own settings,
[by hand before login](#before-login) or in
[Gaming Mode](#steams-gaming-mode). Two services would compete: first switch off
login start and choose **Quit Coldplate**. Copy the unit to
`~/.config/systemd/user/`, adjust it, then run
`systemctl --user enable --now coldplated`.

- **AppImage:** `ExecStart=/path/to/Coldplate-0.11.1-x86_64.AppImage coldplated run`
- **Flatpak:** `ExecStart=flatpak run --command=coldplated io.github.sknowledge1.Coldplate run`
  and `Type=simple`. Remove `WatchdogSec` and `Restart`. Stop it with **Quit
  Coldplate** or **Stop**: `systemctl stop` does not reach it.

A service that starts before the desktop may miss hotkeys: bind them as
**Hotkeys** shows. In the Flatpak, **Open Coldplate** in the tray then does
nothing. Use the application menu.

### Before login

Check fallback power first. Virtual sensors need their inputs, and some come
only after login. On **Service**, turn off **Start the service when I log in**,
turn on **Start the service before login** and choose **Allow Startup**. Restart
and check the event log for a connection before login.

Your home folder must be readable by then: a disk unlocked while the computer
starts is fine. Use one account. The service, and others in your account, keep
running after logout. Opening programs and sharing an X11 screen may fail.

Turn it off with **Remove Startup** before you change packages or move the
AppImage, then restart. Turn login start back on if you want it. After
interrupted setup, turn it off and try again.

**By hand**, set up the [unit](#the-systemd-unit) and group access:

```sh
sudo groupadd --system coldplate
sudo usermod -aG coldplate "$USER"
sudo tee /etc/udev/rules.d/71-coldplate-group.rules >/dev/null <<'EOF'
KERNEL=="hidraw*", SUBSYSTEM=="hidraw", ATTRS{idVendor}=="0c70", GROUP="coldplate", MODE="0660"
SUBSYSTEM=="usb", ENV{DEVTYPE}=="usb_device", ATTR{idVendor}=="0c70", GROUP="coldplate", MODE="0660"
EOF
loginctl enable-linger
```

To undo it, choose **Quit Coldplate** first with the Flatpak. Leave out
`disable-linger` if another program needs it. Then restart.

```sh
systemctl --user disable --now coldplated
rm "${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user/coldplated.service"
systemctl --user daemon-reload
loginctl disable-linger
sudo rm /etc/udev/rules.d/71-coldplate-group.rules
```

### Steam's Gaming Mode

Gaming Mode on Bazzite and SteamOS ignores the login switch. Set up the
[unit](#the-systemd-unit) in Desktop Mode. It needs no group. After a SteamOS
update choose **Allow Access** again.

### Choosing an OCTO

**Open Separately** on **Service** controls a second OCTO with its own settings,
profiles and backups. Closing its window leaves control running. **Stop** on its
own **Service** page ends it, stopping the main service stops them all. Give each
web page its own port. Finish alarm recovery before switching OCTOs. A second
service waiting for the OCTO pauses its automation and exports.

To replace an OCTO:

1. Check the pump wiring on the new one.
2. Choose **Use This OCTO** on **Service** and read the question. It names
   outputs whose reset can slow a pump, and outputs that take their fallback
   15 s later because sensor values stop.
3. **Service** says whether the old OCTO confirmed the reset. An unconfirmed
   reset still switches. Below firmware 1017 nothing is reset.

A disconnected OCTO keeps its overrides until it is replaced or restarted.
Overrides, sensor values and profile actions without a serial follow the new
one. An alarm switched off stays with its OCTO: reconnect that unit to recover it.

### Restart and recovery

Settings, names, profiles and saves wait during recovery. Software sensors and
new overrides pause until settings and names are checked. After about 15 s
without values, outputs take their fallback power. A reconnect clears unfinished
edits, an OCTO restart pending saves.

| If you see | What to do |
|---|---|
| The OCTO has other settings than before | Check pumps and alarms. **Keep** leaves them. **Put Settings Back** writes the last ones. An alarm in them can act on the signal output at once. Without the window, use `coldplatectl settings-recovery`. |
| Repeated changes | **Service** sets whether to ask, restore or do nothing. Automatic restores can operate the signal output at once. |
| An alarm may still be off | **Forget** switches an alarm off for a moment. If it stays off, choose **Switch It Back On** or **Leave It Off**, or use `coldplatectl alarm-recovery`. Leaving it off can hide a cooling failure. |
| Unreadable state | Restore access or a good `state/state.json`, then **Read Again**. |
| No good state copy | **Reset State** loses inputs, profile choice, shutdown count and pending questions. Restore missing alarms, then **Review Alarms** on each OCTO. Without the window, use `coldplatectl state-recovery`. |

## The window

**Testing a data source is live** and can trigger a shutdown. See
[automation](02_automation-behaviour.md) for profiles, alerts, logs and exports.
A dash means no value. Zero can be real. Check the cooling if a
powered fan shows no speed. After every change, check cooling and the affected
outputs. If a save is uncertain, check the device and choose
**Read Again** before retrying. **Help → Report a Bug** sends nothing until you
submit it. Check it first.

### OCTO

- A follower takes its leader's output and ignores its own limits and override.
  Choosing **Follow** in the window or browser copies limits, even onto a pump.
- Another software sensor source drops multiplier and offset. Fans and pumps
  following it can react at once, without a question.
- After the OCTO starts, a curve counts as 0 % until its source reaches the
  startup temperature. An output can draw up to 25 W.
- On a power preset an override's input offset also changes the output.
- A profile holds calibration, alarms and signal output too.
- Only **Save Device Settings Into This Profile** and copying fans to profiles
  change stored ones. Loading replaces unsaved changes, **Undo** restores them.
- Loading a profile through the tray, a rule or a hotkey does not ask about
  pumps. The event log names them. Check for lower power before copying fans
  to profiles. The speed alarm switch stays separate.
- On firmware 1020 the OCTO's own flow and the Linux reading differ by a factor
  of ten. Which is right is unconfirmed. Compare with a known flow before
  setting an alarm.
- **Share Screen** needs PipeWire and the portal on Wayland, for one monitor. X11
  shares the desktop. Closing the window keeps sharing.

### Other devices

Read your [device's notes](devices/guide.md) before changing it.

- **aquaero raw outputs** and **aquastream ULTIMATE** torque and output have
  unconfirmed units. The aquaero outputs' physical order and relay polarity are
  unconfirmed too.
- A slot number under **Aquabus Pumps** names a connection, not a pump.
- A pulse rate cannot identify a flow meter. The high flow LT has no temperature
  sensor. The high flow 2 needs its temperature lead on a separate input.

### Sending to LEAKSHIELD

**Never tried on hardware. These values can affect pressure decisions.** Stop
other senders. The pump speed unit is unconfirmed. Coldplate accepts
1,000–32,766 rpm and 0–3,276.6 l/h and sends every 10 s, also with the window
closed. Sleep, a restart, a missing reading or a failed check ends it: restart
by hand. Values can remain on the device for about five minutes.
[Details](devices/leakshield-protocol.md).

### The device collector

It makes a virtual copy of your devices for our tests and asks before it tests
or sends anything. While it tests a device, Coldplate cannot see it. If a test
did not finish, open the collector to put your settings back. Flatpak users need
its AppImage for tests. [Sharing a copy](../CONTRIBUTING.md#help-with-a-device).

### Not there yet

Dimmed pages exist only in the Windows software. **Ask for This Page**
puts them in a device report.

| Device | Missing |
|---|---|
| OCTO | The Windows software cannot read Coldplate's backups. |
| QUADRO | Profile switching, effects beyond the six recorded, non-temperature feeds, applying XML backups |
| aquaero 5 and 6 | General restore, aquabus setup, alarm edits, PID tuning, PID sources, moves to a two-point controller |
| aquaero 4 | Everything but readings and sensor names |
| D5 NEXT | Temperature sources, flow calibration, software feeds, lighting beyond the pump's own LEDs |
| high flow NEXT, farbwerk 360 | Device profiles, software feeds |
| aquastream XT | Everything but readings and manual fan power |
| LEAKSHIELD | Mode, alarm and other settings |
| AMPINEL, farbwerk USB, high flow USB, mps flow, aquastream ULTIMATE, poweradjust 3 | Everything but readings |
| VISION, aquaduct, tubemeter, multiswitch | Everything but the name or USB details |

AMPINEL channel positions are unknown. farbwerk USB temperatures count only on
inputs set to temperature. Firmware updates and factory reset are left out on
purpose.

## Backups and undo

Keep backups private. **Restore Previous** works only while the current settings
still match the last save.

| Device | What to know |
|---|---|
| OCTO | Another serial or firmware only warns: check the target before **Import Anyway**. Import writes settings first and leaves out the second flow name. A rename also saves pending edits. **Review Saved Names** restores names. |
| Interrupted OCTO change | Check settings, pump power and names, and answer an open profile question first. **Retry Save** saves the current values and cancels a waiting profile. It does not repeat the change. |
| QUADRO | A backup leaves names alone. **Restore Previous** undoes the last change the service wrote, not a direct write, another profile or other firmware. |
| D5 NEXT, high flow NEXT, farbwerk 360 | One page at a time. JSON needs matching device and firmware. Unknown settings and counters stay. Names have their own undo. farbwerk 360 lighting comes back one controller at a time. |
| aquaero | In the window **Restore Previous** takes back everything since the last save, or what is not sent yet. `coldplatectl` holds the last change of each kind. The aquaero saves changes after 4 s. Power loss is untested. |

## The command line

`coldplatectl` helps with diagnosis, recovery without a window and scripts.
Start it with `./Coldplate-0.11.1-x86_64.AppImage coldplatectl` or
`flatpak run --command=coldplatectl io.github.sknowledge1.Coldplate`. Each
command explains itself with `--help`. `coldplatectl service` exits with 0 with an
OCTO, 1 without one, 2 without the service. With several of one model, put
`--serial NUMBER` before the subcommand, for aquaero after it.

### Before any change

Preview without `--apply`. A change can act at once, even with `--no-save`, and
do not rely on a power cycle to undo it.

- OCTO `set` and `name` need the running service. Its `restore` uses the service
  when one runs. Raw restores and QUADRO JSON write directly and need the device
  free: first read [what the switch stops](#what-a-hardware-monitor-switch-stops).
- **The window cannot undo a direct write.** Restore the copy kept in
  `before-write` in Coldplate's folder. `--no-keep` skips it. The service's copies
  are in the `octo-…` folder: `-requested.bin` after your edits, `-automatic.bin`
  after automatic changes, 20 per kind. Automatic changes go ahead without one.
- Unexplained raw changes need `--unknown-bytes`. Keep `input-01.bin` beside the
  settings file.
- `profile`, `input` and `hotkey` bypass pump marks. `set profile=2` changes only
  the number. Changing a fan's mode with `set` leaves its limits alone.
- A raw high flow NEXT restore needs `--force` for risky signal, standby, USB
  current and alarm changes. **It writes other alarm changes without it** and can
  change the address.
- `first-led` and farbwerk 360 outputs start at 0 here, at 1 in the window. On
  QUADRO Scanner and Blinking `colour1` is the background.
- `override --clear-all` frees an OCTO unplugged before a switch. Connect only
  that one and stop the service, which puts its own overrides back when it starts.
  It needs firmware 1017 or later.
- Finish recovery before downgrading. Older versions ignore a pending save.

### Pump marks

Without `--force`, `set`, `restore --apply` and `override --clear-all` protect
marked pumps, fans named “pump” and the fans they follow. Only
`pump-mark … not-pump --confirm` ends that. A rename that drops “pump” sets a
mark first. Several installations can use different settings folders: mark the
pump in each. If names were lost, check the marks.

## Web page

Under **Remote**, enable it only on a trusted network. The code to scan holds
the address and password. **New Password** revokes old access.

**HTTP is unencrypted.** Others can read values, and someone altering traffic
could take over the page. Allow port 3184 only from your LAN. Never forward it or
use a public proxy. **Open the Port** changes the firewall permanently: check
host rules after switching both services off.

- The page asks before the first change to a device other than the OCTO, because
  these writes were never tried on real hardware. Except on an aquaero, it also
  asks if a change to their fan output could slow a pump connected there by
  mistake. It remembers answers about fans until you reload it.
- **Undo** holds the last 20 changes until a reload or a restart of the service,
  on an aquaero also until it reconnects or its settings change elsewhere. A
  change without a way back ends the list.
- **Quieter** and **Cooler** leave out fans at 0 %, pumps and what follows them.
  **Quieter** lowers no fan below its minimum or 10 %. If a temperature falls very
  fast, a fan can stop for a second or two. The offset ends with the page or the
  service. It needs OCTO firmware with overrides.

[Home Assistant](04_home-assistant.md) has its own switch and key on the same port.

## The Flatpak

Install USB permissions on the host. LEAKSHIELD feeds need USB and hidraw. Try
the AppImage if the sandbox blocks USB.

Without `--talk-name=org.freedesktop.Flatpak`, commands run inside the sandbox,
user units cannot start and process rules see only Coldplate programs. Granting
it lets commands run on the host. Audio analysis can record playback, and the
sandbox allows shutdown. If the service still starts at login after you switched
that off, check `~/.config/autostart`.

### The AppImage and the Flatpak together

Only one installation runs the service. Turn off
[startup before login](#before-login), then choose **Use This AppImage Instead**
or **Use This Flatpak Instead**.

Both share `Coldplate` under Documents. Without permission the Flatpak uses
`~/.var/app/io.github.sknowledge1.Coldplate`. The accounts file holds passwords
and the Home Assistant key in clear text: protect synced copies.

- **Missing folder, or settings of another computer:** Coldplate waits. Restore
  the folder or answer the question.
- **Interrupted settings save:** restart the same version before downgrading. If
  that fails, keep the hidden folders, correct the file error and restart.
- **Moved settings:** look in `settings`, `profiles`, `baselines` and `kept`.

## Updates

[Telemetry starts enabled](05_telemetry.md#how-to-turn-it-off).

The AppImage and the GitHub Flatpak installed with `--user` update by
themselves after checking signature, version and checksum. The service switches
once every Coldplate window is closed and nothing only it remembers is active.
Turn this off under **Settings → Updates**. `COLDPLATE_DISABLE_AUTO_UPDATE=1`
disables all checks (Flatpak: `flatpak override --env`).

- Device curves continue meanwhile. Sensor values pause for about a second, and
  linked overrides return to neutral. Output actions whose condition still holds
  run again. The web page forgets **Undo**.
- If the new version fails, the old one returns. An AppImage version that failed
  is not installed by itself again.
- Versions up to 0.7.0 need **Download**, then **Restart and Install**, or the
  new Flatpak bundle.
- AppImageUpdate skips the signature check. After it, or a download by hand,
  switch each start option in use off and on again. Otherwise the old file still
  starts.
- Older versions keep only settings they know. The newer one offers its copy from
  `newer-settings` once and keeps the other set under `kept`. For overview pages,
  close Coldplate and copy `pages.json` back.

## Accessibility

**Screen readers are unsupported.** Orca can miss fan and pump values and
announce disabled buttons as usable. Never rely on spoken readings for cooling.
All controls work with the keyboard. A typed value counts on Return, Tab or a
click elsewhere. Esc puts the old one back.
