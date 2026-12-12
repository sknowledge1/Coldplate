# What the automation settings do

How input values, virtual sensors, output actions, hotkeys, global profiles,
logs and exports behave in Coldplate. The numbers were measured; what was
not measured is marked. How the code is laid out is in
[architecture.md](architecture.md#automation-is-graphs-of-blocks). Recipes:
[automation-recipes.md](automation-recipes.md).

## Input values and their user controls

| Part | What it has |
| --- | --- |
| Input value | A minimum, a maximum, a startup value, a precision, a unit, an icon and a list of user controls; a new one comes with one slider |
| User control | A name, an icon and a switch that lists it in the tray menu |

Icons are Coldplate's own, none to begin with. The input value's icon is
shown where it is listed. A control's shows on its overview page element
and its tray entry, falling back to the input value's.

| Control | What it is |
| --- | --- |
| Slider | Sets the value anywhere in its range |
| Control dial | The same, as a knob |
| Numeric input | The same, typed |
| Button | Pressed; has an input type and a value |
| Action | A button without a face, run by hotkeys, output actions and global profiles |

| On an overview page | What happens |
| --- | --- |
| A press beside a slider's handle | The value moves 1 toward the press, whatever the precision (32.4 to 31.4 or 33.4) |
| Dragging a slider's handle | The value moves in whole ones and keeps the fraction (32.4 to 73.4, not 73.0) |
| A number typed in a numeric input | Refused outside the range (it goes back, nothing is set); inside, rounded to the precision (33.37 to 33.4) |
| A numeric input's arrows | Step by 1 |

An element can be any control but an action, which has nothing to show. An
action named in a page file still works, drawn as a button. The element sets
what it shows besides the handle: icon and its size, name, value, and the
writing's size and colour. New: all three, icon 30 high, writing 14 high in
white.

### Input types of buttons and actions

For a range of 0 to 100 and a startup value of 10:

| Input type | What a press does | Example |
| --- | --- | --- |
| Absolute | The value becomes the control's value, kept inside the range | 33 gives 33; 250 gives 100; -5 gives 0 |
| Relative | Adds the control's value, stopping at the ends | +45 from 50: 95, 100, 100. -70 from 100: 30, 0 |
| Reset | The value becomes the startup value | with value 77: 10 |
| Relative (loop) | Adds the control's value; past one end it comes back in at the other | +30 from 0: 30, 60, 90, 20, 50, 80, 10, 40 |

In the loop (`InputValue::pressed` in `crates/coldplate-ipc/src/play.rs`):

- a result exactly at an end stays there: from 70, +30 gives 100, then 30;
  from 30, -30 gives 0, then 70;
- the way round is the length of the range: 20 to 100, +30 from 40 gives 70,
  100, 50, 80, 30;
- a step longer than the range goes round once and is then kept inside it
  (not measured).

## Blocks of virtual sensors and output actions

A graph is worked out once a second, each block after those wired to it
(`Runner` in `crates/coldplate-ipc/src/graph.rs`). Every block gives a
number; what cannot be worked out is 0. That covers 5 / 0, 0 / 0, the
logarithm of 0 or a negative number, and the square root of a negative
number. It also covers 0 to a negative power and a negative number to a
fractional power.

| Open input | Takes |
| --- | --- |
| B of the logarithm | e |
| B of the power | 2 |
| EN of the generators and the counter, CNT of the counter | On |
| T | 10 s |
| Any other | 0 |

| Block | What it does |
| --- | --- |
| Data source | The value. While it cannot be read, the fallback value (100) stands in: from the start until the first reading, and once it has been missing for the fallback time (10 s), the last reading holding until then. A fallback time of 0 gives the fallback value always. Set to no value, it gives none in those times; a block after it, a filter, rate limit or memory too, takes nothing from them (a switch only through its selector or the side it takes; not measured). See [No value instead of a fallback](#no-value-instead-of-a-fallback). |
| Process | 1 while a program of that name runs, case ignored. The kernel keeps 15 characters of a program's name. When those fill all 15, a file name in the program's first two arguments that starts with them counts too, so `Cyberpunk2077.exe` matches under Wine or Proton. The running programs are looked up every 3 s; while a lookup hangs, the last list stands. A Flatpak that may not reach outside its sandbox sees only Coldplate's own programs, and the event log says so once. |
| Random number | Three decimals. With the limits the wrong way round, between the first limit and the first limit plus their distance. |
| Ramp, triangle, square, sawtooth, sine | One round every T seconds; the sine swings between 0 and 1, starting at 0.5 and rising. While EN ≤ 0 or RES > 0 the output is 0, and the generator starts from the beginning when it runs again. With T = 0 a ramp is 1 at once, the square flips between 1 and 0 every second starting with 1, and triangle, sawtooth and sine go as with T = 10. |
| Counter | +1 for every T seconds during which CNT > 0 and EN on, however far above 0. RES > 0 sets it to 0. T = 0 counts every second. |
| Round | To the nearest, halfway to the even neighbour (2.5 gives 2, 3.5 gives 4), on the number as written (2.675 to two places gives 2.68). Down and up round towards minus and plus infinity. |
| Table | A straight line between points, or steps (the output of the last point at or below the input). Beyond either end, the nearest point's output. |
| Peak, lowest, average | Over the last T readings, at least two. |
| Low pass | Averages the middle third of the last T readings: ⌊T/3⌋ readings, at least one, after leaving out the ⌈(T − that)/2⌉ lowest. A single outlier never gets through; a step takes about a third of T to start and another third to finish. Then a lag: each second the output closes (100 − damping) % of the gap, starting at the first value. Damping 0 to 100, default 25. |
| Trend | Slope per second of a straight line through the last T readings. |
| Limit | A lower limit above the upper one: the upper wins. Default −100 and 100. |
| Rate limit | Moves toward A by at most the rise per second upward and the fall per second downward; 0 follows at once that way. The first value is taken whole. Default 1 and 1 (not measured). |
| Hysteresis | 1 once A reaches the on threshold, 0 once it reaches the off threshold, its last output in between. With on below off, the other way round; with both the same, 1 at or above it. Starts at 0. Default on 60, off 50 (not measured). |
| On delay, off delay | The second of the change counts as the first: a delay of 5 follows the input 4 s after it changed, 1 or 0 at once. |
| Trigger | 1 for one second when A goes from ≤ 0 to > 0. 1 to 2 is no trigger. |
| Memory | Takes A in on its first second and then while S > 0. |
| Persistent storage | Takes A in while S > 0 and keeps it across restarts. |

Defaults in brackets are those of a new block.

### Choosing a fallback value

The fallback is a number like any other, so choose it on purpose.

| You build | Give the source | Why |
| --- | --- | --- |
| A temperature that drives a fan or pump | A high number, such as 100 | They run fast while it is gone |
| The larger of several sources, not for a fan or pump | 0 or less | A missing one never wins |
| The larger of several temperatures for a fan or pump | 0 or less, but 100 for one of them | A low one never wins while missing. The high one runs the fan or pump fast when it or all of them are gone |
| The smaller of several sources | A number above any reading | A missing one never wins |
| A Greater or Less block that must act when the value is gone | A number on the acting side of the limit | 100 holds "greater than 60" and fails "less than 30" |
| A Greater or Less block that must stay quiet then | A number on the other side | |
| A source for the device's alarm state | 0, unless the action must run when the device is gone | Without a device it would read 100, which is above 0 |

### No value instead of a fallback

Another graph that reads a virtual sensor without a value sees it missing and
needs its own setting: its fallback value, or no value.

| Ends without a value | Then |
| --- | --- |
| A virtual sensor | The software sensor it feeds gets no value, as in [Switching parts of the automation off](#switching-parts-of-the-automation-off) |
| An output action | It does not run, so an alert on that value stays silent while it is gone |
| A rule comparing the sensor | It does not hold |

### Testing a data source

A data source block has a test value (100) and a test time (2 s), kept with
the block. A click on the block's symbol or the button in its settings
starts a test. The block then gives the test value for the test time in
graph seconds. Everything downstream sees it, output actions included.
Starting one during a test starts the time over. The service runs it, so it
goes on with the window closed and only its time ends it. Measured: 100 for
2 s, 5 for 20 s, and 27 s for one started again after 7 s. Code:
`Runner::test`.

### Sensors that keep their value

The kept value holds from service start until the graph has run once. Then
the graph's result counts, a fallback value too: kept 42, source gone after
the restart, gives 42, then 100, the fallback. A sensor on a short average
starts it afresh. The value is saved 3.8 s after it changes and when the
service stops.

### Virtual sensor files

| Import step | What Coldplate does |
| --- | --- |
| File | Root `VirtualSoftwareSensorItem` with an `Item` that holds one `Output` block; anything else is refused, as is a graph the editor would refuse |
| Blocks | One per `VirtualSoftwareSensorNodeSettings`, at its `X` and `Y`, kinds as below. Any other kind, a `CurveMatch` mode other than 0 and 1, a `ProcessInput` mode other than 0, a `RoundNumber` mode other than 0 to 2, or a `CurveMatch` table Coldplate cannot read is left out and counted. A data source set to no value takes its place, so inputs wired to it get no value. A low pass at a `time` of 2 or less, or a trend at 2, is kept and counted, though its result differs as below |
| Settings | A `time`, `fallbacktime` or `test_data_time` of 0 becomes 1, so a data source passes its readings rather than the fallback always; other settings are kept within the editor's limits. A `Value` that cannot be read takes the preset and is counted |
| Wires | Each `VirtualConnection` by its pins' names: `Enable` is EN, `Reset` RES, `Time` T, `Count` CNT, `In` the output block's input. A wire from the output block's `Out` comes from what feeds its `In`. Any other wire is left out and counted, unless what feeds `In` is already counted; its input keeps its preset |
| Data sources | In this order: an OCTO value read as in page files (tried with a real OCTO's sensor 1 and fan 1 speed); an input value by its ID in `path`, then by `name`; a virtual sensor by `name`; a clock value by `path`; any value titled `name`. Otherwise none, counted unless `device`, `path` and `name` are all blank |
| The sensor | Named after the output block, its unit from `unit`. `IsEnabled` and `storage` are not read |
| Notice | Counts the blocks left out, the sources to choose, the blocks kept with a differing result, the wires left out and the settings that cannot be read, and names a unit shown differently |

| Export step | What Coldplate does |
| --- | --- |
| File | "Export for the Windows Software…" writes this format, with a name ending in `.xml` offered; "Export…" writes Coldplate's own file |
| Blocks | One `VirtualSoftwareSensorNodeSettings` per block, kinds as below, at its place in whole pixels. A number set at an input, other than the preset, comes from a `Constant` block, one per number |
| Refused | A graph the editor refuses; a rate limit, a hysteresis, a low pass over 2 s or less, a trend over exactly 2 s, a data source set to no value or with a fallback time under 3 s (Coldplate's own margin), each named; more than 200 blocks with the constants |
| Data sources | A clock value with a `path` below by that `path`; an input value or a virtual sensor by its ID after `data\sensor\inputs/` or `data\sensor\virtualsensors/`; any other value, the day of the week from 1 and the minutes since midnight among them, as in page files (not tried). `name` is the value's title. A data source with nothing chosen has `device`, `serial`, `path` and `name` empty |
| The sensor | `Output` holds its name, `unit`, `storage` 1 when it keeps its value; `IsEnabled` when it is switched on |
| Notice | Counts the data sources that read a value other than a clock value with a `path` below; they are chosen again in the Windows software |

| `ElementType` | Parameters | Pins | Block | Same result in the Windows software |
| --- | --- | --- | --- | --- |
| `Output` | `unit`; `storage`: 1 keeps its value | `In`; `Out` | Output | yes; `unit` only changes how the value is shown |
| `Source` | `device`, `serial`, `path`, `name`, `fallbacktime`, `fallback`, `test_data_value`, `test_data_time` | `X` | Data source | yes; the hold before the fallback not tried |
| `Constant` | `value` | `X` | Constant | yes |
| `ProcessInput` | `process`, `mode` | `X` | Process | yes, `mode` 0 |
| `Random` | `min`, `max` | `X` | Random number | yes; decimals not tried |
| `GeneratorLinear`, `GeneratorTriangle`, `GeneratorRectangle`, `GeneratorSawtooth`, `GeneratorSine` | none | `X`; `Enable`, `Reset`, `Time` | Ramp, triangle, square, sawtooth, sine | yes |
| `GeneratorCount` | none | `X`; `Count`, `Enable`, `Reset`, `Time` | Counter | yes |
| `Comment` | `comment`, `width`, `height` | none | Comment | yes |
| `Sum`, `Subtract`, `Multiply`, `Divide`, `Min`, `Max`, `Average`, `Log`, `Pow` | none | `X`; `A`, `B` | Addition, subtraction, multiplication, division, minimum, maximum, average, logarithm, power | yes |
| `Sin`, `Cos`, `Tan`, `Sqrt` | none | `X`; `A` | Sine, cosine, tangent, square root | yes |
| `RoundNumber` | `digits`, `mode`: 0 nearest, 1 down, 2 up | `X`; `A` | Round | yes |
| `CurveMatch` | `settings`: JSON, `Mode` 0 line or 1 steps, `Items` of `InputValue` and `OutputValue` | `X`; `A` | Table | yes |
| `FilterPeakHold`, `FilterMinHold`, `FilterLowPassMovingAverage` | `time` | `X`; `A` | Peak, lowest, average | yes |
| `FilterLowPassDynamic` | `time`, `damping` | `X`; `A` | Low pass | from a `time` of 3; at 2 or less the plain mean of the last two readings, damping ignored |
| `Trend` | `time` | `X`; `A` | Trend | yes, but 0 at a `time` of 2 |
| `Limiter` | `min`, `max` | `X`; `A` | Limit | yes |
| `CompareLess`, `CompareLessOrEqual`, `CompareEqual`, `CompareBiggerOrEqual`, `CompareBigger`, `CompareNotEqual`, `LogicAnd`, `LogicOr` | none | `X`; `A`, `B` | Less to not equal, and, or | yes |
| `LogicNot`, `Trigger` | none | `X`; `A` | Not, trigger | yes |
| `Switch` | none | `X`; `A`, `B`, `S` | Switch | yes |
| `SampleHold`, `Memory` | none | `X`; `A`, `S` | Memory, persistent storage | yes; across a restart not tried |
| `DelayOn`, `DelayOff` | `delay` | `X`; `A` | On delay, off delay | yes |
| none | | | Rate limit, hysteresis | no such block |

| `unit` | Unit |
| --- | --- |
| 0, 1 | Integer, rational number |
| 24 to 30 | rpm, %, fps, mA, A, mV, V |
| 31, 32, 66 | °C; °F and K are shown as °C, so the number goes on unchanged |
| 33 to 36 | l/h; l/min, gal/h and gal/min are shown as l/h, so the number goes on unchanged |
| 37 to 40 | Hz, kHz, MHz, GHz |
| 41 to 43 | mW, W, kW |
| 44 to 48 | ms, s, min, h, d |
| 53, 54 | mbar, bar |
| 55, 56, 57, 64 | x, MiB, GiB, MB/s |
| Any other | Rational number |

| `path` of a clock value | Value |
| --- | --- |
| `data\sensor\systemtime/` and `sec`, `min`, `hour`, `day`, `dayofweek`, `dayofyear`, `month`, `year` | The local ones |
| The same with `utc/` before the last part | The UTC ones |
| `data\sensor\systemtime/timestamp`, `/sysuptime` | Unix time, system uptime |

## Output actions

### When one runs

| Setting | Effect |
| --- | --- |
| None | Runs once when its output goes above 0; again only after it has been at 0 or below. 1 to 2 does not run it again; a constant above 0 runs it once at the start, an alerting action after the alert delay |
| Delay | The output has to stay above 0 for the whole delay; the run comes when it has passed |
| Repeat | Runs again every so many seconds while the output stays above 0, counted from the run before |
| Limit | A rise less than the limit after the last run is let go, even if the output is still up when the limit ends. A repeat due inside the limit waits and runs when it ends |

### Category

| Category | Picture of a message that stays | Notification urgency | System log priority |
| --- | --- | --- | --- |
| Information (the default) | Blue i | Normal | info |
| Success | Green tick | Normal | notice |
| Warning | Amber exclamation mark | Normal | warning |
| Error | Red cross | Critical | err |

Urgency is never low, which some desktops keep out of sight. The category is
also the level of the action's event log lines, written in brackets before
them (`[Warning] Water is warm`).

### Kinds

| Kind | What it does |
| --- | --- |
| Message that stays | Stays for its display time, then is taken away; 0 keeps it until dismissed. New: 15 s; saved before display times existed: 0. Can have a sound. |
| Notification | A desktop notification, display time likewise. New: 15 s; saved before display times existed: 15 s. Can have a sound. |
| System log | A journal line under `coldplate`, the action's title in the field `COLDPLATE_ACTION`, priority by category. Written to the journal's socket, which a Flatpak reaches too; failing that, through `logger -t coldplate -p <level>` with the title before the line (in a Flatpak that may not reach outside its sandbox, the sandbox's own `logger`). |
| Start a systemd unit | `systemctl --user start` for a user unit such as `backup.service` or `backup.timer`; from the Flatpak through `flatpak-spawn --host`, as running a command does. A Flatpak that may not reach outside its sandbox starts no unit and says so in the event log; a command then runs inside the sandbox, and the event log notes when it ends with an error. |
| Shut down or restart | Shuts the computer down or restarts it. One set by an older version to suspend or hibernate still does so. It waits until every value it reads has been read once since the service started, and its delay counts from then; the event log and the action's page say which one it waits for. The check follows the wires, so an unread value on the unused side of a switch holds it back too. A value lost after that gives its fallback, as for any action: see [Choosing a fallback value](#choosing-a-fallback-value). |

A message or notification shown again while the action's last one is still
up takes its place, its display time counting from then. A service thread
takes each away when its time is up, and everything still shown when the
service stops.

### Text placeholders

These work in an action's texts: title, message, log line, command line,
e-mail subject and text, MQTT payload.

| Written | Gives |
| --- | --- |
| `{value}` | The number that reached the action's output block, in the service's units (°C, l/h), with at most two decimals |
| `{name}` | The action's name |
| `{{value}}` | The number in braces |
| `{0}`, `%value%`, `{unit}` and anything else | Stays as written |

### Sounds

The play-a-sound action, a message that stays and a notification offer
thirteen sounds, numbered 0 to 12 as in a carried-over setup. Choosing one
plays it; the button beside it plays it again.

| No. | Sound | Played as | Length | Pitch | Older setting |
| --- | --- | --- | --- | --- | --- |
| 0 | No sound | | | | |
| 1 | Default | Notification 1 | | | |
| 2 | Beep | Theme's `bell` | | | |
| 3 | Exclamation | Theme's `dialog-warning` | | | |
| 4 | Question | Theme's `dialog-question` | | | |
| 5 | Asterisk | Theme's `dialog-information` | | | |
| 6 | Information | Theme's `dialog-information` | | | info |
| 7 | Success | Coldplate's tone | 1.04 s | about 3820 Hz | success |
| 8 | Warning | Coldplate's tone | 0.93 s | 1780 Hz | warning |
| 9 | Alarm | Coldplate's tone | 2.62 s | 1740 Hz | alarm |
| 10 | Notification 1 | Coldplate's tone | 0.42 s | 2870 Hz | notification |
| 11 | Notification 2 | Coldplate's tone | 1.15 s | 3120 Hz | |
| 12 | Notification 3 | Coldplate's tone | 0.34 s | 1530 Hz | |

Theme sounds come from the desktop sound theme, played with
`canberra-gtk-play`. Without that program (as in the Flatpak) or the sound,
a short tone of Coldplate's own stands in. Coldplate's tones
(`crates/coldplate-engine/src/sounds.rs`) are as long as the carried-over
sounds and at their starting pitch.

### Event log

An action set to note its runs writes a line per run to the output actions'
event log. The line has the category, the name, the number that set it off
and the message. The message is the text of a message, notification, log
line, system log line or e-mail, or the MQTT payload. The log has its own
switch on the settings page; off, nothing is written but the runs still
happen. Failures are noted there as an Error at the next second. They are
a unit that does not start, a line `logger` refuses, and a mail, MQTT
message, shutdown or restart that fails.

## E-mail and MQTT

Coldplate -> Accounts holds the accounts e-mail and MQTT actions use. The
service sends, so mails and messages go out with the window closed, each
over its own connection. Passwords stay in the service's
`accounts.json`, readable only by the user. The window sends a new one once;
it never comes back.

An e-mail account has a name, server, port, connection, user name,
password, sender name and sender address. A port is a whole number up to
65535. A fraction is rounded; a number outside is refused and the port kept.

| | E-mail | MQTT |
| --- | --- | --- |
| New account | port 465, Automatic | port 1883 |
| Port 0 means | 465 TLS, 587 STARTTLS, 25 unprotected | 1883, or 8883 with TLS |

| Connection | What happens |
| --- | --- |
| Automatic | Port 465: TLS from the first byte. Other ports: STARTTLS if the `EHLO` answer lists it, else unprotected, and then a user name and password go only to `localhost`, `127.0.0.1` or `::1`; for any other server the mail is not sent, the reason saying to choose Not protected. |
| Protected (TLS) | TLS from the first byte. |
| Protected once agreed (STARTTLS) | STARTTLS, which the server has to take. |
| Not protected | Never protected. |

| Step | What is sent |
| --- | --- |
| Certificate | A protected connection checks it against the system's trusted authorities and refuses one nobody vouches for |
| Greeting | The host name, or `localhost` where a server would not take it |
| Login, with a user name | `AUTH PLAIN`, or `AUTH LOGIN` where that is all the server knows |
| Envelope | `MAIL FROM:<sender address>`, one `RCPT TO` per address |
| Then | The message and `QUIT` |

```
From: Sink Sender <sender@sink.test>
Date: Fri, 27 Nov 2026 00:11:40 +0000
Subject: Coldplate notification, MAIL data
Message-Id: <G8PDDX2OXUU4.PWX4KD88HI5W1@workstation>
To: Rcpt <rcpt@sink.test>
Sender: Sink Sender <sender@sink.test>
MIME-Version: 1.0
Content-Type: text/plain; charset=utf-8

Body with data
Sensors:
CPU: 65.5 °C
Pump: 1500 rpm
```

| Part of the mail | How it is written |
| --- | --- |
| From, Sender | The sender name and address |
| To | The recipient's; `"address" <address>` where there is no name |
| Names and subject | Non-ASCII words are header-encoded (`=?utf-8?b?…?=`), runs of them together; addresses stay as they are |
| Message-Id | Twelve and thirteen random letters and digits and the host name in small letters |
| Subject | A new action's is `Coldplate notification, {name}`. The category is not in the mail |
| Text | ASCII goes as it is. Other text goes as 8-bit (`BODY=8BITMIME`, `Content-Transfer-Encoding: 8bit`) where the server lists 8BITMIME, else in base64. Lines end in CR LF; an empty message is an empty body |
| After `Sensors:` | One line per data source of the action: its name and value with its usual decimals and unit, in the service's units, or `- - -` while it cannot be read |
| Older settings with `Name <address>` in the address field | Kept; changing the address moves the name into the sender name |

MQTT is published in 3.1.1, at QoS 0:

| Packet | What it carries |
| --- | --- |
| CONNECT | A fresh client ID (`coldplate_client_` and two random five-digit numbers), so messages close together or from two computers never make the server drop another connection. Keep-alive 15 s |
| PUBLISH | QoS 0; the retain flag if the switch "The server keeps the message" is on |
| DISCONNECT | |

TLS is a switch too (8883 by default). The action publishes, as chosen:

- JSON with the values (new actions), on one line, keys in this order,
  non-ASCII as `\uXXXX`:
  `{"Id":"Water is warm","Topic":"pc/water","Title":"Water is warm","Message":"warm","Data":[{"Name":"CPU","Id":"host/hwmon/k10temp/temp1","Unit":"°C","Value":65.5}]}`.
  Id and Title are the action's title, which tells actions apart. Message is
  its text, Data its data sources as the service has them. `"NaN"` stands
  for one that cannot be read.
- The text only (actions saved before there was a choice).

Coldplate publishes nothing on its own and subscribes to nothing.

| Account test | What is sent |
| --- | --- |
| E-mail | To the account's own sender, subject `Coldplate e-mail test, <account name>`, text `E-mail test.` |
| MQTT | `Account Test, <account name>` under `coldplate/test`, QoS 0, not retained |

Each account has a test button. The page shows "Sending…", then "Sent." or
the error. Only 32 tests run at once; more fail.

## Hotkeys

A hotkey has a name, a key combination and actions carried out in order.
The combination is Super, Alt, Shift, Ctrl and a key from a list. The
actions load a global profile, run an Action control, or put an overview
page on the desktop or take it away. The keys are asked of the desktop
through the GlobalShortcuts portal.

## Global profiles

Four to begin with; added ones can be deleted, the first four not. Each has
a name, a colour, an optional icon and actions carried out on loading. The
icon is shown on the profile's tile and, in its colour, with its tray entry.
Without one the entry has a disc of the colour. The actions:

- load device profile 1 to 4 of the connected OCTO, by serial number (saved
  before serial numbers were kept: any OCTO);
- run an Action control;
- put an overview page on the desktop, or take it away;
- bring an overview page up in the window.

Loading a device profile is listed as "Load device profile N", number first
to stay in view in a narrow field. A second line gives the device profile's
name, if any, and `OCTO <serial number>` or "any OCTO".

| Case | What happens |
| --- | --- |
| A new profile, the first four included | Has no actions, so loading it puts nothing on a device unasked |
| Loading the active profile | Does nothing, actions included. Its button on the Global Profiles page reads "Load It Again" and does run them |
| A load carried out, "Load It Again" included | A line in the service's event log names the profile and what chose it: the start, the rules or a hand. After "Load It Again" it says the profile was loaded again |
| A device profile the device is in already | Not written. Otherwise it is written with its number, and the device told to keep it 3.8 s later |
| Taking a profile away | The later ones are renumbered; rules, hotkeys and output actions follow them. Those that loaded the removed one lose that action |

### Default profile and the start

Measured over ten service starts and two reboots:

| Case | Profile loaded |
| --- | --- |
| Service start | The default profile (the first, to begin with), which always exists |
| "Start with the profile last chosen by hand" on (off by default) | That one instead; the default if it is gone. By hand means the window, the tray, a hotkey, an output action or `coldplate --switch-profile`, not a rule or the start |
| The rules switch profiles | They decide from the first second, whatever that switch says; the default when no rule holds. While a value a rule compares cannot be read yet, they wait for it up to 10 s, so no other profile is loaded first (not measured) |
| "When no rule holds" set to keep the active profile | The active one stays while no rule holds; at a start, with none active yet, the default (not measured) |

While the rules switch profiles, no profile can be chosen by hand. The
page's button and the tray's profiles are greyed. A hotkey or output action
that would load one notes in the event log that it did not.

### Waiting for an OCTO

| Case | What happens |
|---|---|
| A global profile loads at start, by hand or by rule | Only the device action waits for its OCTO. The event log shows pending loads, successes and failures |
| A direct device action in an old hotkey | Skipped if the OCTO is away |
| The OCTO connects | Coldplate checks for a restart and any unanswered question first. It evaluates the rules before the write |
| Maintenance mode or global profiles switched off | The load waits until global profiles run again |
| Another global profile is chosen | Only the new choice applies |
| The action is edited | The current number for the same OCTO applies. Removing the action or the global profile cancels the load |
| You choose a device profile, keep the settings as found, restore or import settings | Your choice cancels the waiting load for that OCTO |
| A write cannot be confirmed | Coldplate does not repeat it on reconnect. Check the device and use "Load It Again" if needed |
| Service restart | The usual startup choice replaces any waiting load |

In older files the first profile becomes the default. Each of their
profiles loaded the device profile of its number unless told otherwise. One
still as it came does nothing: "Profile n" in English or a language
Coldplate has, no colour, no icon, only that action. So a start does not put
device profile 1 back on an OCTO changed on its device page. A profile
changed in any way keeps its actions.

### Rules

Rules load profiles by themselves. The first rule whose conditions all hold
decides; when none does, see
[Default profile and the start](#default-profile-and-the-start). A holding rule is
marked green, a failing one red, those below the deciding rule not at all.

| Condition | Holds when |
| --- | --- |
| Compare | A value compares as chosen with a number |
| Time of day | The time lies between a start and an end on a chosen day |
| Interval | The time lies in a chosen part of a repeating round |
| Programs | One, all or none of a comma-separated list run, as chosen, each name matched as in a virtual sensor's Process block. A Flatpak that may not reach outside its sandbox sees only Coldplate's own |

**Compare:** less than, less than or equal to, equal, greater than or equal
to, greater than, unequal, or in the range of two numbers. They are offered
in that order. A range includes both ends in either order: for value 10,
10 to 20, 20 to 5 and 5 to 10 all hold. The delay, in whole seconds, holds
back the way in. The comparison must hold throughout, and a break restarts
the count. It lets go at once when it stops holding, unless a release delay
keeps it counting that many seconds more. A hysteresis keeps a counting
comparison holding while the value stays that far past its limit; equal and
unequal have none (both not measured). On a 40 s square wave high for 20 s,
delays of 5 and 15 s switched that long after each rise. They switched back
at once at each fall; 25 s never switched. A rule's comparison never holds
on a value that cannot be read.

**Time of day:** a start and an end in hours, minutes and seconds, and days
of the week (`RuleCondition::time_holds` in
`crates/coldplate-ipc/src/play.rs`). Measured to the second:

| Start and end | Holds |
| --- | --- |
| End after start | From the start, included, to the end, not included |
| End before start | Over midnight: 23:50:00 to 23:25:00 holds except 23:25:00 to 23:50:00 |
| End where it starts | All day. A new condition is 00:00:00 to 00:00:00 on every day, so always holds |

Only the current day counts, after midnight too: 22:00 to 06:00 on Monday
holds Monday until 06:00 and from 22:00, not Tuesday morning. Older files
with times in minutes are converted once. A condition there that ended where
it started never held. It is left with no day, so it still never holds and
the page shows why.

**Interval** (`RuleCondition::interval_holds`): three times, kept in
seconds. They are the round's length, when in the round it starts to hold,
and for how long. They are typed in days, hours, minutes and seconds (`2d`,
`1h 30m`, `1.5h`, `90min`), as in the data log's fields. Each offers 5 s,
30 s, 1 m, 15 m and 1 h; the start also 0 s.

| Interval | Holds |
| --- | --- |
| Any | From the start for the time given, not past the round's end: a 30 s round starting at 20 s for 20 s holds 10 s of every 30 |
| A round or time to hold of 0, or a start at or after the round's end | Never |
| A start of 0 and a time to hold at least the round | Always |

Rounds count from when the service loaded the global profiles. They restart
whenever the profiles are saved, the rules switch included, even unchanged.
They are not tied to the clock.

## Automatic exports

The service queues readings while it samples. Files can lag behind the
window. See also
[architecture.md](architecture.md#data-logs-and-exports).

| Topic | Behaviour |
| --- | --- |
| Units | As measured, with their own unit (25 °C gives 25 and `°C`, 77 °F gives 77 and `°F`, 2 l/min gives 2 and `l/m`), whatever the window shows. The window's units never relabel a value; a program that wants °F converts what it reads |
| Path | Full, or starting with `~/`. A relative path is refused with an explanation and the previous one kept, since its place would depend on the folder the service started in |
| CSV | Accepted rows go to the file in order. When the headings change, the old file gets an end time in its name |
| XML and JSON | Each file holds one snapshot. When the writer falls behind, a newer snapshot can replace one still waiting |
| Changing or switching off an export | Writes already accepted can still finish with their original names, units and path |
| Missing folder | The service creates it only under its own exports folder. Elsewhere it tries again at the next interval |
| Failures | The export list shows the reason. The service notes the first failure and the recovery in the event log. A full queue skips new writes. The event log counts skipped writes, including replaced snapshots, when writing resumes or the export ends |
| A new export | Writes to `exports` in Coldplate's folder, its file name following the type |
| In the Flatpak | "Choose the Folder…" asks for another folder through the desktop's file dialog. The service then writes there through the document portal, at a path under `/run/user/<uid>/doc/`; the settings say where other programs find the file. Other folders cannot be written. The AppImage writes an export set up this way to the same place. Shared memory works as everywhere |

## Switching parts of the automation off

The Service page has a switch per part, kept in `engine.toml`
(`[service.modules]`), all on by default, taking effect at once. A part that
is off:

| Part | While the service runs | After a start with it off |
|---|---|---|
| Input values | have no value for readers; nothing sets them (page, control, hotkey, output action) | the same |
| Virtual sensors | are not worked out and keep their last value; the device is not fed it | have no value, kept ones included |
| Output actions | are not worked out and do nothing; their blocks keep their last output | have no value |
| Global profiles | do not switch, by rule or hand; the active one stays | none is active until switched on; then the start profile is loaded, or the rules choose |
| Hotkeys | do nothing | the same |

Switched on again, input values start from their startup or kept value.
Virtual sensors and output actions start afresh, so an action whose blocks
give more than 0 runs at once. What input values
lay over a fan's controller keeps following them while they are off, so no
fan is driven below what was set.

A virtual sensor not worked out does not reach the device: the software
sensor it feeds gets no value. A controller following it takes its fallback
power, and an override part its neutral number, rather than tracking a
frozen temperature. Its kept value still serves the rest of the automation,
the pages and the logs. The page of a part that is off shows only a note
saying so.

## Maintenance mode

Rests all five parts at once, whatever their switches say. Those switches
and that of automatic maintenance mode are locked until it ends. The title
bar says so, with a way to the Service page.

When it ends, everything runs again at once, but for 60 s output actions are
worked out without acting. A rise in that minute is used up: an action still
holding afterwards waits for its next rise. Measured: the first ran 61 s
after the end, only for a later rise.

Automatic maintenance mode starts after three consecutive shutdowns or
restarts by output actions within ten minutes of service startup. The
Service page lists the last three times from `state.json`. Guarded shutdowns
and restarts require a readable, writable count. Other automation continues.
Commands and units bypass the count and the startup and wake delays.

## After a service start or waking

Waking from sleep, a pump can take a few seconds to speed up again. A device
that lost power is gone until it has started again and been opened anew;
meanwhile its values stand in with their fallback. After a service start,
values may be unread too. So output actions that alert wait after each
service start, after waking, and from the moment sleep begins.

| Waits | Runs at once |
| --- | --- |
| A message, notification, sound, log line, system log line, e-mail, MQTT message, and shutting down or restarting | Loading a profile, setting an input value, running a command, starting a unit, overrides and putting a device profile back: they may be what keeps a pump going |

- After a start, the wait counts from the first second the automation is
  worked out, after the start delay. The event log says so. The wait only
  puts alerts off: one on a value still unread by then runs on the
  fallback, except as [Kinds](#kinds) says.
- The wait is the alert delay on the Service page, kept in `engine.toml` as
  `wake-hold`: 15 s by default, 0 to 600. 15 s outlasts a data source's
  usual fallback time (10 s) and the service's 3 s between tries to open
  the device.
- It works like an action's own delay. An output that went above 0 during
  the wait and is still above 0 at its end runs then. One that fell back to
  0 meanwhile does not run. One that ran before the computer slept does not
  run again.
- The service learns of sleep and waking from logind (`PrepareForSleep`).
  Should the message about waking be missed, the first gap of more than 5 s
  between readings after going to sleep counts as the wake.

## The tray icon and desktop pages

- The tray icon belongs to the service: it is there while the service runs,
  with the window open or not. Its menu starts with "Open Coldplate" and ends
  with "Quit Coldplate", which stops the service and closes the window.
- Desktop pages belong to Coldplate's window: they exist while the window is
  open. A hotkey or profile asking for a desktop page does nothing without
  it.
- A menu cannot hold a slider or knob, so each control marked for the tray
  is its own entry. It is named by the control, with its icon or its input
  value's. Order: every input value's first control, then every second one,
  and so on.

| Control | Tray entry |
| --- | --- |
| Button, action | An entry to press, the input value's current value beside it |
| Slider | A submenu showing the value: +1 and −1 (by one whatever the precision), then the eleven marks of its scale |
| Control dial | The same, with seven marks (0, 17, 33, 50, 67, 83, 100 of a range of 100) |
| Numeric input | The same, with five marks |

With "List the profiles in the tray menu" on, the menu also has the rules
switch and an entry per profile. The active one is chosen, and all are
greyed while the rules switch profiles. The icon carries a dot of the active
profile's colour.
