# aquaero

[Back to the user guide](../../01_user-guide.md#other-devices)

aquaero 5 and 6: [Controllers](#controllers) ·
[Timeout and fallback](#timeout-and-fallback-of-a-software-sensor) ·
[Start of a curve](#start-temperature-of-a-curve) ·
[Sending values](#sending-values-to-an-aquaero)

[aquaero 4](#aquaero-4): [Flow](#flow-sensor) · [Aquabus](#devices-on-aquabus) ·
[Profile](#active-profile) · [Fans](#what-controls-a-fan) ·
[Alarms](#aquaero-4-alarms) · [Timer](#aquaero-4-timer) ·
[No values](#if-no-values-appear) · [Rename a sensor](#rename-a-sensor)

| Device | Before applying a change |
|---|---|
| [aquaero 5 and 6](../aquaero-protocol.md) | **Outputs** and **Controllers** share one settings read for the unit you open. After switching profiles or changing something on the aquaero itself, choose **Read Again**. Opening a read-only unit keeps edits on the same controller. If a page says **Live readings only**, choose this unit under **System**. If that choice is missing, update the service. Under **Controllers → Show → Software sensors**, check each sensor's timeout, fallback and what reads it. Fans can stop. PID targets and curves on inputs 1–12 or software sensors can change. The review says when a software sensor reads the same as its stored fallback. |
| aquaero fan changes | Check wiring and limits for every listed fan. Only change outputs wired to fans. Leave pumps and relays alone. DC can stop a PWM fan. Fan mode is editable on output 4 of a 5 and outputs 1–4 of a 6. Under **Outputs → Fan Setup → Controller**, a fan can move between presets, PID controllers and curves. Coldplate cannot predict its output after a move. **Restore Previous** moves it back. |
| aquaero software sensors | See [Timeout and fallback](#timeout-and-fallback-of-a-software-sensor) and [Sending values to an aquaero](#sending-values-to-an-aquaero). |
| [Preset and PID target files](../../01_user-guide.md#backups-and-undo) | Use the same aquaero, firmware, controller, fan and mode. A PID target also needs the same temperature source and a live reading. Demo files stay in the demo. Only the preset power or target changes. Check the current limits. Undo works while the settings still match. |
| aquaero Flow 2 | Under **Sensors**, Flow 2 also reads zero while its input is switched off. Coldplate cannot tell the two apart. A note under a zero reading says so. Check the input setting on the aquaero and whether coolant flows. |
| Shared controllers | Check both preset groups and powers before joining or splitting. A preset, PID target, curve point or curve start can affect four local fans and aquabus fan slots 5 to 12. Higher temperatures can delay cooling. Below Start, the controller may keep point 1's output. Even positive power can stall fans. Controller edits need known assignments and local DC or PWM fans. With aquabus slots on the controller, a second switch names each slot. Coldplate cannot tell what a slot drives. Curves and targets need a live reading from their temperature source. |

## Controllers

**Controllers** opens with **All in use**. It lists each controller that drives
a fan, with its source and the speed, voltage and output of its fans. Choose
one to open it in its group. **Show → All in use** goes back.

- A curve shows its start temperature, a PID controller its target and a preset
  its power. Coldplate can read only the source of a two-point controller.
- Controllers without a fan are listed in their group under **No fan assigned**.
- The aquaero does not report a controller's own output.

## Timeout and fallback of a software sensor

When no new value arrives within the timeout, the aquaero uses the
fallback temperature. Fans and pumps that read the sensor follow it. On a real
aquaero, changing these settings was tried on one 6 PRO with firmware 2104: both
on a sensor that nothing read, and the timeout on two that radiator fans follow.

1. Open **Controllers → Show → Software sensors** and choose a sensor.
2. Set **Timeout in s**, **Fallback temperature** or both. The arrows
   step by 1 s and 0.1 °C.
3. Choose **Review Changes**. Check the unit, the sensor, what reads it and
   which outputs follow. Coldplate cannot see everything that may use a sensor.
4. Turn on **I have checked every affected output**, then choose **Apply**.

- Coldplate allows 30 to 3600 s and 0 to 100 °C. These are its own limits.
  The aquaero may accept others.
- The review shows °C even if you chose °F.
- A low fallback or a long timeout may delay cooling. A short timeout may
  switch to the fallback sooner. Outputs already on the fallback may change
  at once.
- Fans on a curve may stay stopped after an aquaero restart while the sensor
  has not passed the curve's **Start**, also at its fallback. On one unit they
  [stood still](../aquaero-protocol.md#curve-2-after-a-restart) until the
  sensor fell to the curve's first point. With Start at 0.01 °C and the first
  two points lowered, they turned from the next start of the computer.
  Coldplate warns about it and can [change Start](#start-temperature-of-a-curve).
- The data source is saved by the service, the timeout and fallback on the
  aquaero. Apply or discard one before changing the other.
- If the change is unconfirmed, check cooling and choose **Read Again**.
- **Restore Previous** brings back the last timeout and fallback while
  the settings still match, also after a service restart.
- Name and mode cannot be changed. A sensor with an unknown state, no
  fallback or values outside these limits stays read-only. The page says why.

## Start temperature of a curve

After an aquaero restart, a curve can hold its fans at 0% until its
temperature has passed **Start**. By the manual the same happens each time a
curve that begins at 0% has cooled down to 0%. A lower Start lets the fans turn
sooner. A higher one keeps them off for longer, also in daily use. Changing
Start has only been tried on simulated controllers.

1. Open **Controllers → Show → Curves** and choose the curve. A line marked
   **Start** shows it in the chart.
2. Set **Start**, then choose **Review Changes**.
3. Check every listed fan, turn on the switch below them and choose **Apply**.
4. Look at the fans now and after the next restart of the computer.

- Start stays between the temperatures of points 1 and 16. This is Coldplate's
  own limit. If Start already lies outside them, Start stays read-only. The 16
  points stay as they are.
- The curve needs a live reading and at least one fan. Fans with unknown
  settings, and curves outside Coldplate's limits, stay read-only.
- A warning on the curve names a software sensor whose fallback is not above
  Start. Set Start lower than the fallback, not equal to it.
- **Restore Previous** brings back the last Start while the settings still
  match, also after a service restart.

## Sending values to an aquaero

Start with a sensor that no pump depends on. On one 6 PRO with firmware
2104, [three fans](../aquaero-protocol.md#report-0x07-software-sensors)
followed a calculated value at idle and under CPU load. Both pumps ran
at a fixed 100%. After an aquaero restart, check that the fans turn.

1. Close other programs that send software sensor values to the aquaero.
2. Open **Controllers → Show → Software sensors** and choose a sensor.
3. Choose a **Data source**. Adjust the multiplier or offset if needed.
4. Choose **Review Changes**. Check what reads the sensor and which
   outputs follow it. Then choose **Save and Send**.
5. Compare **Current value** with **Value to send**. **Last sent** shows how
   long ago the service sent one.

- The aquaero takes every value as a temperature in °C. A fan speed or a
  plain number of 16.4 arrives as 16.4 °C. Values reach from −327.66 to
  327.66.
- For a difference or a formula, build a
  [virtual sensor](../../02_automation-behaviour.md) first. For example,
  subtract room from coolant temperature, or add two fan speeds, multiply
  by 120 and divide by 4400. Fan speeds of the aquaero itself can be used.
  Its software and virtual sensors cannot.
- In that virtual sensor, set every data source to
  [**No value**](../../02_automation-behaviour.md#no-value-instead-of-a-fallback)
  when it is lost. Otherwise the calculation goes on with a fallback
  number, normally 100. The aquaero keeps getting a value that may be too
  low and never uses its own fallback.
- The service sends about once per second, also while the window is closed.
  Each report replaces all eight sensors.
- When the service stops or no sensor has a reading, nothing is sent. The
  aquaero should keep the last values until the timeout and then use its
  fallback. If only some sensors lose their reading, they are sent as
  missing and the others go on. On one 6 PRO with firmware 2104 the missing one
  kept its last value until its own timeout and then read its fallback.
  A stopped fan still counts as a reading, 0 rpm.
- On one 6 PRO both radiator fans on PID controllers ran at 100% while their
  sensors read the 50 °C fallback. Check that yours keeps the outputs safe and
  is above the **Start** of a curve that reads the sensor.
- To end the sending, choose **Turn Off**, **Review Changes** and
  **Stop Sending**. If the aquaero is unplugged or its page cannot be
  read, turn off its readings under **Service** if needed. Then remove the
  source under **Unavailable Controllers**.

## aquaero 4

Coldplate reads an aquaero 4 and can change the names of its sensors. The
layout comes from other projects. No real aquaero 4 was tested, so compare
every value with the display first.

Open the aquaero 4 in the menu and choose **Sensors**. Names come from the
device. A sensor or fan without a stored name shows its number.

| Shown | Meaning |
|---|---|
| Temperatures | Unconnected sensors are left out. **No reading** marks a value that cannot be a temperature. |
| Flow | Zero is shown as zero. If the device is set to l/min, Coldplate shows no number because the unit is unconfirmed. |
| Heat | **Power measurement 1** and **Power measurement 2** show rough estimates in watts. The aquaero uses the cold and warm temperatures and the flow named below each value. |
| Fan 4 without a speed | The device uses this input as a flow sensor. |
| **Set power** | The setting stored for the fan. It is not a measured output and does not show that a fan or pump turns. |

A power measurement appears only when both temperature inputs are assigned.
**Unknown** means Coldplate cannot identify an input. A dash means a
temperature or the selected flow reading is unavailable. For flow 2,
check that fan input 4 is set up for flow. Choose either measurement
under **This computer** for an overview page or log. A watt reading
cannot confirm that coolant is flowing.

**Set power** is for display. It can appear on overview pages and in logs, and
may trigger notices, log lines, messages and commands. It controls no fan
output and no LED strip. Coldplate refuses it, also through a virtual sensor:

- as a source for the override of an OCTO fan output or LED strip
- as a software sensor of an OCTO, aquaero 5 or 6 or QUADRO
- in an output action that sets an input or loads a profile
- in a rule that chooses the global profile

### Flow sensor

On **Sensors**, scroll below **Live Readings** to **Flow Sensor**.
Compare **Impulses per liter** with the value for your meter.
The number alone cannot identify the meter. Coldplate shows
**Unknown (0)** if the pulse count is zero. Check the setting on the
aquaero. **Unknown setting** shows any part of the flow mode Coldplate
cannot interpret. The aquaero’s display unit is independent of the
units you choose in Coldplate.

When **Fan output 4** shows **Second flow sensor**, its name and
pulse count appear below the first sensor. Check the reading on the
aquaero. Coldplate does not know its scale. A warning appears if
output 4 is not set to a fixed 100 % as the manufacturer specifies.
Coldplate cannot change these settings. After switching profiles,
check whether output 4 still serves the same purpose.

To see the second sensor and warning in the demo, run
`COLDPLATE_DEMO_AQUAERO4=second-flow coldplate --demo --page sensors --other 13`.

### Devices on aquabus

Choose **Aquabus** to see the devices the aquaero 4 reports.
Check the pump on the aquaero's display. The electrical readings cannot
tell you whether it turns. Coldplate cannot read its frequency.

| Device | What you can see |
|---|---|
| aquastream 1 and 2 | Current, voltage and power. A pump on its own cable may be missing. An aquastream XT connected by USB too appears separately. |
| tubemeter | Fill level in mm. Coldplate cannot tell when the device reports an invalid level. |
| multiswitch 1 and 2 | Whether each is connected. Output states are unknown. |

After two reports of a transmission error, a warning appears above the
list. It applies to the whole bus. If a device leaves the list, its
readings go blank in saved uses. Choose the values under the aquaero 4
in **This computer** for an overview page or a log.

### Active profile

Choose **Profiles** to see which of the two profiles the aquaero 4 uses.
If you load the other profile on the aquaero, **Active** moves with the
next report.
An unknown number leaves both profiles unmarked. Check the display on
the aquaero. Coldplate cannot switch or copy these profiles.

Before using **Profile Settings** on the device, check that the other
profile keeps your system cool. Fans and pumps can slow down or stop.
The relay can turn off the computer. Unsaved changes may be lost.

### What controls a fan

**Controllers** shows how each fan is controlled and at which temperatures.
Coldplate cannot change these settings.

| Shown | Meaning |
|---|---|
| **Control** | A fixed power, a fixed speed, or automatic control: **Linear**, **Progressive** or **Target temperature** |
| **Follows** | The sensors of a fan in automatic control. With two, the aquaero uses the one that asks for the higher speed. |
| **Start** and **Full power** | Where a linear or progressive fan starts and where it reaches full power |
| **Target** | The temperature the aquaero tries to hold with **Target temperature** |
| **Hysteresis** | A temperature difference. In °F it is only multiplied by 1.8. |
| A dash | No fan on that sensor uses the value, or the device stores none. |
| **Unknown** | The device stores something Coldplate has no meaning for. The number helps in a device report. |

The temperatures belong to the sensor, so all fans that follow it share them.
Coldplate shows no expected power and does not say which of two sensors
leads. It does not know what a fan does without its sensor. Check such a fan
on the device.

### aquaero 4 alarms

Open **Alarms** to see what the aquaero reports. Check its display too.
No real aquaero 4 was tested. Coldplate cannot switch alarms on or off.

- **On** means the source is selected. The master switch can still be off.
  **Reported** marks an alarm the device reports, even with that switch off.
- All temperature sensors share one alarm. The aquaero does not say which
  sensor raised it. A disconnected sensor stays listed if it has a limit.
- Flow 2 has no reading because its scale is uncertain. For flow, fill level
  and wave, **Set on the device** means the limit is nonzero.
- **Emergency Shutdown** shows how long the aquaero waits and how long
  it switches the relay. Whether the computer shuts down depends on the wiring.
- **Last Alarms** uses the device clock. The order is unknown.

Choose **Alarm word** under the aquaero 4 for a log or rule. A value above
zero means at least one alarm is reported. A missing report leaves a gap.
Coldplate sends no notification unless you set one up.

To see a temperature alarm without hardware, run
`COLDPLATE_DEMO_AQUAERO4=alarm coldplate --demo --page alarms --other 13`.
The ordinary demo starts without a reported alarm.

### aquaero 4 timer

Open **Timer** to check the weekday and time against this computer.
Switching times and stored alarm times follow the aquaero’s clock.
Check it after a loss of power. Setting it on the aquaero under **Clock and
Timer** can make a switching time due.

**Relay** shows what the device reports. The reading is unverified.
Depending on the wiring, the relay may turn the computer on or off.
Alarms and the device menu can switch it too.

**Switching Times** lists two times to switch on, then two to switch off.
**Permanently** means the relay stays on or off until something switches it
again. **Not used** means the time is disabled. **Unknown** keeps the
numbers Coldplate could not interpret. The list cannot tell you whether the
relay switched.

Open **System** to see whether the keys on the aquaero are locked.
Coldplate cannot change the clock, switching times, relay or key lock.
Try **Timer** with `coldplate --demo --page timer --other 13`.

### If no values appear

The page says why:

- Coldplate waits for two matching reports after a start or a replug.
- Values disappear after 10 s without a readable report.
- Two units with the same serial number, or one with serial number 0, show
  no values because Coldplate cannot tell them apart.
- Another program or a virtual machine may hold the device. Close it and
  plug the device in again.
- **Mainboard and other sensor chips** must be on under **Service**.

### Rename a sensor

1. Open **Sensors** and type a name under **Sensor Names**. It can have 11
   characters: plain letters, digits, ä, ö, ü, ß and µ.
2. Choose **Review Changes** and check the serial number and the names.
3. Choose **Save to Device**. Keep the computer and the aquaero powered.
4. Read the result at the top of the page, under **Names on the aquaero**.

- Saving stores every setting now on the aquaero, also changes made on the
  device or by another program that were not saved yet.
- **Restore Previous** beside the result brings the old names back. It is
  still there after a restart of the service, but only while the aquaero
  holds the saved result.
- Whether a real aquaero 4 keeps the name without power is untested. If it
  has the old name again, the page says so.
- If the page says that a change is active but not saved, choose **Save to
  Device** beside that message once the named cause is gone.
- If the page says that the aquaero did not confirm the save, Coldplate does
  not know whether it worked. Check the name after the next power cut.

Coldplate sends nothing and says why if:

- a menu is open on the aquaero or a program uses its display. Press
  set/mode on the device.
- a switching time of the relay is close or cannot be read
- the aquaero reports an alarm, or one ended a short time ago
- an aquastream pump command, a fan test or a device command is reported
- the profile or the device changed, or a second aquaero 4 cannot be told
  apart

After an alarm, Coldplate waits for the relay time set on the device plus one
minute. It waits as long after a start of the service, a replug or sleep. An
alarm may have ended unseen, and sending an old state could hold the relay.
The page shows the seconds left.
