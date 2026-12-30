# Automation, overview pages, logs and exports

The service runs automation once a second, also with the window closed. Before
linking cooling to a computer value, read what happens
[without the service](01_user-guide.md#the-service).

## Virtual sensors and output actions

Blocks run in wiring order. A loop reads the preceding second. Invalid
arithmetic gives 0. **Unavailable**: not in the list. A listed source can still
lack a reading.

Only the tick saves these settings.

Output actions and hotkeys are data sources too. An output action reads what
its graph gave the second before, and is missing while it is off. A hotkey reads
1 for two seconds after it was pressed, else 0. Neither can feed a software
sensor or an override directly, only through a virtual sensor.

### Choosing a fallback value

**A data source starts at its fallback**, normally 100. When a reading
disappears it holds the last one for the fallback time, normally 10 s. A time of
0 always gives the fallback, even with live readings. After waking it holds
about 3 s, except in output actions and where the value reaches a
**Memory** or **Lasting memory**.

Choose the fallback for the whole calculation: a high temperature can demand
more cooling, but subtracted, less. For a maximum, a low
fallback can hide a missing source. Give at least one source a fallback that
demands enough cooling if all disappear.

### No value instead of a fallback

**No value** leaves a gap. Filters and memory skip it. A graph that reads a
missing virtual sensor applies its own fallback.

| Missing result | Consequence |
|---|---|
| Virtual sensor feeding an OCTO | The device can hold its last reading for another 15 s, then fallback power applies. |
| OCTO override source | Its offset returns to 0 or its scale to 1 while the service runs. |
| Output action | No run, even for an alert |
| Profile comparison | The condition fails. |

Deleting an input value, virtual sensor or global profile asks if an OCTO
pump or a warning, error, shutdown, restart or sleep action needs it. For a
profile, also rules, hotkeys and output actions.

**Highest or lowest value:** wire the reading and a **Lasting memory** block to
**Maximum** or **Minimum**, that to A of the block, and set its S to 1. Choose
**No value**, or a fallback of 100 can stay as the record.

### Testing a data source

**Tests are live.** Every action and controller downstream sees the test value,
including shutdown actions. Only its timer ends a test, not closing the window.

### Examples of failure modes

Untested on fans and pumps.

- **Water minus room:** use a high fallback for water and 0 for room. Send the
  difference in °C: 5 labelled °F becomes −15 °C. With a negative room offset on
  a wired water sensor instead, the last override can persist after the service
  stops.
- **Cold start:** a curve on a wired sensor runs without the service. A 0 %
  point can stop the controller. Keep the pump minimum and **Never go below the
  minimum**, and check fallback separately.
- **OCTO alarm:** test `state/octo/alarm` above 1 for an active alarm. Earlier
  alarms give 1, none gives 0. A fallback of 100 triggers on disconnect.
- **Low flow:** a fallback below the limit can trigger shutdown when a reading is
  lost. A higher one can hide a failure. Without the service only the device's
  own alarm and signal output can act.

### Timing and stored values

| Block | Behaviour |
|---|---|
| Table | Beyond either end use the nearest endpoint. |
| Peak, lowest, average, trend | Use the last T readings, at least two except for trend, which gives slope per second. |
| Low pass | Average the middle third after sorting, then close 100 % minus damping of the gap each second. A step can take about T/3 to show. |
| Rate limit | Takes the first value whole. Zero means at once. |
| Hysteresis | Starts off. Equal thresholds give 1 at or above the limit. |
| On and off delay | The first second counts: 5 follows the change 4 s later. |
| Input value | Blocks, rules, logs and exports use five decimals. |
| Memory | Samples while S is positive and, except for lasting memory, on the first second. |

A restart clears averages. Imported sensors start switched off: check
every source, as IDs differ between computers.
XML files of the Windows software lose what they cannot hold: °F and K can arrive
as °C and other flow units as l/h with the number unchanged, unsupported blocks
give no value, unreadable settings take defaults, and a time of zero becomes 1.

## Output actions

An action runs on a rise above 0. A positive constant runs once at start. A
missing result or a value at or below 0 resets the trigger. A delay needs the
output positive throughout. A fresh rise inside the limit is discarded.
Copies start switched off.
**Test Output** can fail later: check the output action log.
Sounds, input changes, profile switches, commands, units and computer actions
only note their message there, with **Note each run** on.

### After a service start or waking

The alert delay under **Service** (15 s, 0–600) starts with the first automation
cycle and again on waking. Messages, notifications, sounds, log actions, e-mail,
MQTT, shutdown and restart wait for it. Profile and input changes, overrides,
profile recovery, commands and systemd units can act at once. **Commands and
units bypass the shutdown count and alert delay.**

### Shutdown and restart

A shutdown action's delay starts only once every wired source has had a reading
since the service started, even on an unused switch branch. Later losses use the
fallback. Three shutdowns or restarts in a row, each within ten minutes of a
service start, switch on maintenance mode.

## Switching parts of the automation off

Existing fan overrides can still follow input values. Virtual sensors keep their
last value on pages, but devices stop receiving them. A positive output action
can run as soon as it is switched on again.

**Maintenance mode** pauses input values, virtual sensors, output actions, global
profiles and hotkeys. Check fallback power before using it.
For 60 s after it ends, output actions do not act, and a rise then is used up.

## Global profiles

With automatic switching on, the first rule whose conditions all hold wins and
manual choices are blocked. Otherwise the default loads, unless set to keep the
active one.

**A default profile without a device action writes nothing.** After a rule that
loaded a device profile, the OCTO keeps those settings, even if the water gets
warmer. Give the default profile an action that loads your usual device profile.

**New rules count at once** if switching is on. **Time of day** starts as
all day.

| Condition | Boundary |
|---|---|
| Compare | Ranges include both ends. A break resets the entry delay. Release delay and hysteresis: unmeasured. |
| Time of day | Includes the start, excludes the end. Only the current weekday counts: Monday 22:00–06:00 covers Monday morning and evening. |
| Interval | Counts from the last save or service start. |
| Program runs | By name, ignoring case, every 3 s. |

**Waiting for an OCTO.** Only the device action waits. A newer choice, keeping
found settings, a restore, an import or removing the action cancels it. A cleared
notice does not confirm the write: check the event log and cooling before **Load
It Again**. An unconfirmed write never retries on reconnect.

## Hotkeys

After adding a hotkey or changing its keys, choose **Ask the Desktop for These
Keys**. The desktop can keep old keys, which do nothing. For a command,
type your own name: one made from keys changes with them.
A press tries every action in order, a second repeats those that worked. A
hotkey from an old file can still load a device profile. Removing that action
unlocks it.

## E-mail and MQTT

Passwords are stored in clear text in `accounts.json`. Protect backups and synced
copies. Changing the server or user name removes the password: enter it again.

- **Tests really send.** MQTT tests go to `coldplate/test`.
- Automatic mail uses TLS on port 465 and STARTTLS elsewhere if offered. Without
  it, automatic login is limited to loopback. Choose TLS or required STARTTLS to
  enforce protection. **Not protected** can expose credentials.
- MQTT is 3.1.1 at QoS 0, one connection per send. Enable TLS (normally 8883,
  otherwise 1883). Retained messages can outlive the sender. To detect service
  loss, let the receiver check for missed periodic messages.
- MQTT JSON holds `Id`, `Topic`, `Title`, `Message` and `Data`, with `Name`, `Id`,
  `Unit` and `Value` per source. In action text `{name}` gives the action and
  `{value}` its output. Missing sources appear as `- - -` in mail and `"NaN"` in
  JSON.

## Overview pages

**There is no undo.** Export a page before deleting or replacing it.
**Import Page replaces** the page, **Import Items** adds. Virtual sensor and
input IDs can differ elsewhere: check each source.

- Shift+arrow resizes, Enter opens settings, Shift+F10 the menu, Ctrl+D
  duplicates, Delete removes without asking. Outside the selection, arrows and
  Delete first select the focused one.
- Actions follow renamed, uniquely named pages.
- A deleted starting page does not return. **System** on the device adds
  another, for the OCTO **Settings**.
- A `.page` file holds a `ColdplateElement` per item, which other software may
  ignore. One unit is one logical pixel. Drawings lose levels past 32.
- **Clicks on a desktop page, right-clicks too, can activate icons hidden below
  it.**

## Logs

In **Log Settings**, **Export Log as CSV** keeps all samples.
Choose Unix, ISO 8601 or local timestamps. Sensor IDs survive renaming.

Empty fields mean missing readings, dashes deleted ones. Chart lines can
cross gaps. Before sharing, check names, messages, payloads and
serial numbers.

## Automatic exports

Units stay as measured. New exports match the Windows software's, in UTC.
**File layout** offers Coldplate's, kept by earlier ones. Subfolders:
only under `exports`. Changed headings, not missing devices, move old CSVs
aside. Crashes and full queues lose rows. See the event log.
Exports sharing a file: only the last writes.
