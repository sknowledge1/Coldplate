# Before you change a device

Warnings and limits the window cannot settle for you. Except on the OCTO and, for software sensors
and curve points, one aquaero 6 PRO, **no change was tried on real hardware**.
See [the tests](../../TESTED.md).

- After a change on the device itself, or an unconfirmed one, choose **Read Again** and check cooling
  first. An unconfirmed change may persist after a restart.
- **A save covers the whole device**, also unsaved or unconfirmed changes made elsewhere.
- **Restore Previous** takes back only the last change, and only while the device still holds it, also
  after a restart of the service. Names have their own undo.

[aquaero 5 and 6](#aquaero-5-and-6) · [aquaero 4](#aquaero-4) · [aquastream XT](#aquastream-xt) ·
[D5 NEXT](#d5-next) · [farbwerk 360](#farbwerk-360) · [high flow NEXT](#high-flow-next) ·
[QUADRO](#quadro) · [RGBpx](#rgbpx)

## aquaero 5 and 6

[Protocol](aquaero-protocol.md). Tried on firmware 2104: software sensors, by one report curve points.

- **Any output can drive a pump, and the window writes changes by itself after a short pause, without a
  question**, also one that stops it. Check wiring and limits. DC can stop a PWM fan or pump, and low power can
  stall a fan. **Restore Previous** takes back all changes since the last save.
- The window changes nothing that another program changed meanwhile. It says so and shows what the aquaero has.
- A preset, PID target or curve can drive four local fans and aquabus slots 5 to 12. Coldplate cannot tell
  what a slot drives, or see aquabus pumps and other uses of a sensor.
- Higher temperatures or a cooler source can delay cooling.
- **One fan to another curve:** set it up under **Controllers**, then choose it under **Fans**. An aquabus
  fan returns to a preset or PID only by undo.
- Coldplate's virtual sensors reach a curve through a software sensor. On the aquaero's own, **Start**
  changes only without a fan. What fans do without a value is unknown.
- **Names** stay in Coldplate, not the aquaero.
- Flow 2 reads zero with its input off.
- Preset and PID target files need the same aquaero, firmware, controller, fan and mode, targets also the
  same source, live if any.

**Start of a curve.** After an aquaero restart a curve can hold its fans at 0 % until its temperature has
passed **Start**, also at a software sensor's fallback. By the manual, so does a curve that begins
at 0 %, each time it has cooled to 0 %. On one unit the fans
[stood still](aquaero-protocol.md#curve-2-after-a-restart) until the sensor fell to the first point. A
higher **Start** keeps them off longer. Set it below the fallback. Check the fans after
the change and the next restart.

**Timeout and fallback.** Without a new value within the timeout, fans and pumps that read the sensor follow
its fallback. A low fallback or long timeout may delay cooling. Check that the fallback keeps every output
safe: outputs already on it may change at once.

**Sending to a software sensor.** Start with one no pump depends on.

1. Close other programs that send values. Each report replaces all eight.
2. The aquaero takes every value as °C, −327.66 to 327.66, a plain number or fan speed too.
3. **In a virtual sensor you send, set every source to No value when it is lost.** Otherwise it goes on with a
   fallback number, normally 100, and the aquaero never uses its own fallback.
4. Compare **Current value** with **Value to send**. After an aquaero restart, check that the fans turn.

A stopped fan still counts as a reading, 0 rpm. When the service stops or every reading is missing, nothing
is sent: the aquaero should keep the last values until the timeout, then use the fallback. If only some are
lost, the others go on. If the aquaero is
unplugged, remove the source under **Unavailable Controllers**.

## aquaero 4

[Its layout](aquaero4-protocol.md) comes from other projects: compare every value with its display. Only
sensor names can be changed.

- **Set power** is a stored setting. It does not show that a fan or pump turns.
- Neither heat in watts nor aquabus current, voltage and power confirm that coolant flows or a pump turns.
- Flow shows no number in l/min, because the unit is unconfirmed. The scale of a second flow sensor is
  unknown. After switching profiles, check whether output 4 still serves its purpose.
- A pump on its own cable may be missing under **Aquabus**. The bus warning applies to the whole bus.
- Coldplate does not know what a fan does without its sensor. Check it on the device.
- **Before using Profile Settings on the device, check that the other profile keeps your system cool.** Fans
  and pumps can slow down or stop, the relay can turn off the computer, and unsaved changes may be lost.
- **Alarms: On** means the source is selected, the master switch can still be off. **Reported** marks an alarm
  the device reports even then. Whether an emergency shutdown turns off the computer depends on the wiring.
  Coldplate notifies you only if you set that up, for example on **Alarm word** above zero.
- **Timer:** check the clock after a loss of power. Setting it on the device can make a switching time due, and
  the relay may turn the computer on or off. Its reading is unverified.
- Values disappear after 10 s without a report. Units that share a serial number, or have 0, show none.

**Renaming a sensor.** Up to 11 plain letters, digits, ä, ö, ü, ß and µ. Keep computer and aquaero powered
while saving. Whether a name survives without power is untested: check it after the next power cut. If a
change is active but not saved, choose **Save to Device** again once the named cause is gone. After an alarm,
a service start, a replug or sleep Coldplate waits the device's relay time plus one minute, because sending an
old state could hold the relay.

## aquastream XT

[Protocol](aquastream-xt-protocol.md). Coldplate changes only the manual fan power, only in manual mode.

- Check what the fan output drives: it can run slower. Standard editions have no fan output, and Coldplate
  cannot tell the edition.
- A fan can report **0 rpm** even with power at the output.
- **Restore Original** needs everything but the fan power unchanged. A fan power file opens only on the same
  pump, firmware and fan mode. It holds the serial number.

## D5 NEXT

[Protocol](d5next-protocol.md).

- Save fan settings only with a fan attached. A pump or flow sensor must never be on that connector during a
  change.
- Target, curve and flow modes may stop the pump. The review names the lowest output the change allows
  and counts a preset below the minimum as it is. **Automatic Setup** replaces all 16 curve points.
- **Flow** mode needs a flow reading. Without a sensor the pump shows no flow below 80 l/h. One pump without a
  reading stayed at its minimum power, so set a minimum safe for your loop. Another flow sensor or
  correction can take the pump to that minimum and change the flow alarm.
- A coolant **Offset** can slow the pump and fan or change alarms.
- A high P under **Controller speed** can drop the output to 0 % far from the target (measured on the OCTO).
- A target or curve without a temperature runs at fallback power.
- **Coolant alarm:** the pump is rated for coolant up to 50 °C, **Alarms** accepts 5 to 100 °C. With a higher
  limit the pump warns later and the coolant can get hotter, with the alarm off never. Leave at least 2 °C
  above the current temperature. To go above 50 °C, the coolant must be at or below 48 °C.
- **Flow sensor:** it uses the fan connector. One with an unknown pulse rate comes back only through **Restore
  Previous**, **Restore Original** or a profile.
- **Profiles** are kept on this computer, per pump and firmware, and start as copies of the first settings
  read. Choosing one writes all settings but the names. If something else changed the pump, choose the
  active profile to put it back.
- **Undo and backups** restore a target or curve only with the source used now. **Restore Previous** also needs
  the profile it was made in. A coolant limit from a file counts as a new limit. An older Coldplate refuses a
  backup with names: keep one from before the update.

## farbwerk 360

[Protocol](farbwerk360-protocol.md).

- Its software readings cannot directly feed OCTO or QUADRO. Brightness affects all outputs.
- Coldplate assumes 15 LEDs per controller. Overlap can change the colours. A duplicate starts on the same LEDs:
  save it before moving it.
- Only the last controller can be removed. Without an identical copy, only **Restore Previous**, a kept copy or a
  backup brings it back, one controller at a time.

## high flow NEXT

[Protocol](highflow-protocol.md).

- **Disconnect the signal cable before changing modes, using a power mode or stopping the signal on alarm, also in
  a restore. It can cut power immediately.** Check wiring and mode before reconnecting.
- **Alarms:** turn the flow alarm off before and after changing the coolant type, connector or flow table, even
  with `--force`. If a raw backup also enables the alarm, restore the calibration first. Check readings and wiring
  before turning the alarm on again.
- **Standby:** Linux can suspend USB while running, and Coldplate cannot tell whether the meter is in standby.
  Paused monitoring hides alarms. Active monitoring can trigger when the pump stops at shutdown.
- **Interrupted alarm change:** after **Read Again**, choose **Restore Previous** on **Alarms** or **Standby**, or
  correct each setting there, and save before changing another page.
- **USB current:** above 500 mA the USB header can suffer damage. Check its rating first.
- **Reset Counter** irreversibly clears volume, impulses and elapsed time.
- Backups do not restore the aquabus address, the USB current limit and its permission, or counters.

## QUADRO

[Protocol](quadro-protocol.md).

- **Any output can drive a pump.** Check followers, fallback power, limits and calibration. After changing the
  source of a curve or target, read which outputs could stop or run below 20 %.
- **Automatic Setup** replaces all 16 curve points and the startup temperature. A higher one may delay a restart.
  Check the last point after rounding.
- Presets are spread between minimum and maximum: with 20–100 %, 50 % gives 60 %. 0 % gives 0 %, or 20 % with
  **Never go below the minimum** on.
- An aquaero on the aquabus can control the outputs instead. Check **Output** and **Rotation speed**.
- **Software sensors:** **Save and Send** replaces all 16 readings, so stop other senders first. Only slots 1–8 are
  confirmed for curves. **Off** can put outputs on fallback after about 5–10 s. Different firmware or another
  reported profile pauses sending. Check fallback power before **Remove Source**.
- Backups leave out software sensor sources, the aquabus address and LED controllers whose effect differs.
- New animations start from [settings recorded on firmware 1028](quadro-protocol.md#templates), untested on others.

## RGBpx

- Which effect wins on shared LEDs is unknown. A copy starts on the same LEDs as the original.
- On QUADRO, save one slot at a time. On high flow NEXT, save removals before duplicating.
- Left and Right move an effect one LED, with Shift they change its length.
- On QUADRO, farbwerk 360 and D5 NEXT an effect Coldplate cannot edit shows the OCTO's name for its code. What its
  other settings do there is unverified.
