# D5 NEXT

[Back to the user guide](../../01_user-guide.md#other-devices)

The bytes are in the [protocol page](../d5next-protocol.md).

[Before a change](#before-applying-a-change) ·
[Coolant alarm](#coolant-alarm) · [Sensors and flow](#sensors-and-flow) ·
[Names](#names) · [Flow mode](#flow-mode-and-controller-speed) ·
[Profiles](#profiles) · [Backups](#backups) ·
[Limits](#limits-and-setup) · [Undo](#restoring-and-undo) ·
[Lighting](#lighting)

## Before applying a change

- An unconfirmed change may persist after a restart. Read again before
  saving anything else.
- Save fan settings only with a fan attached. A pump or flow sensor must
  never be on that connector during a change.
- Leaving a page discards edits.

### Coolant alarm

**Alarms** accepts a coolant limit from 5 to 100 °C. The pump is rated for
coolant up to 50 °C, and the review warns about a limit above that.

- If the coolant alarm is on, a higher limit makes the pump warn later, and
  the coolant can get hotter before that. If it is off, the pump gives no
  coolant warning at any limit.
- Leave at least 2 °C above the current coolant temperature. To raise the
  limit above 50 °C, the coolant must be at or below 48 °C.
- This is untested on a real pump.
- An older service takes new limits only up to 50 °C.

A flow or fan alarm turns on only if its reading would not raise it at once.

**Sensors → Coolant → Offset** takes the total coolant correction in kelvin,
typed or by slider. It can slow the pump and fan or change alarms.

### Pump and fan

- **Pump** shows its lowest output under **Pump Setup**. The review names the
  lowest output the change allows. It counts a preset below the minimum, and
  a maximum below the preset.
- Target, curve and flow modes may stop the pump.
- **Automatic Setup** replaces all 16 curve points and the startup
  temperature. Its maximum temperature must be at least 1 K above its
  minimum. The Windows software also takes equal temperatures.
- **Display** changes the pump’s own screen, not Coldplate’s units.

## Sensors and flow

**Sensors** shows the coolant, the flow and the eight software sensors as
tiles. Choose **Flow** to set the sensor type and a correction from −25
to 25 %. The virtual flow sensor needs no meter. The three high flow
models also ask for the coolant and the fittings. If Coldplate does not
know the pulse rate of a combination, it says so and keeps your previous
choice. A sensor with an unknown pulse rate stays until you choose
another one. A flow sensor uses the fan connector in place of a fan.
The page and the review warn if the flow alarm or the pump depends on
the flow. If the pump follows the flow, another sensor or correction can
take it down to its minimum power. The review then names the lowest
output and asks you to confirm it. A restore does the same. An offset
alone does not ask. Coldplate cannot start the flow calibration. An older service
changes only the offset. This is untested on a real pump.

## Names

**Name** on **Pump**, on **Fan** and for each tile on **Sensors** gives it
your own name. On **RGBpx**, click the title of the strip or LED
controller 1 below it. A name holds up to 23 plain characters without accents.
Clear it to go back to the default label. The pages of this pump show the
names. Other lists and the web page keep the default labels. Names and
settings are saved separately, so save or discard one before you change
the other. If the Coldplate service stops, an unsaved name is lost and the
window says so. Saving names can also save an earlier unconfirmed pump change.
Check the pump settings first. **Restore Previous Names** and **Restore
Original Names** leave the settings alone, and switching profiles leaves
the names alone. If a stored name has characters Coldplate could not put
back exactly, it stays and the page says so. An older service cannot
change names. This is untested on a real pump.

## Flow mode and controller speed

**Flow** under **Pump → Mode** holds a flow from 50 to 300 l/h. It needs
a flow reading. Without a sensor the pump shows no flow below 80 l/h.
One pump without a reading stayed at its minimum power in this mode, so
set a minimum that is safe for your loop.

**Controller speed** under **Target temperature** on **Pump** and **Fan**
sets how fast the output follows the temperature. Choose one of five
speeds, or **User defined** to set P, I, D, the reset time and the
hysteresis yourself. A high P can drop the output to 0 % when the
temperature is far from the target. This was measured on the OCTO only.
The setting is untested on a real pump.

## Profiles

**Profiles** holds four sets of the pump's settings. Coldplate keeps them
on this computer, for this pump and its firmware. All four start as a copy
of the settings Coldplate first reads. Choosing a profile writes all of
its settings. The review lists what changes and the lowest pump output.
A saved change also updates the active profile while the pump holds it.
If something else changed the pump, the page says so. Choose the active
profile to put it back, or **Save Device Settings Into This Profile** to
keep what the pump holds. **Restore Previous** belongs to the profile it
was made in and shows only while that one is active. To undo a switch,
choose the earlier profile.

## Backups

To restore the alarms, open **System → Preview Backup** and choose
**Preview Changes** on the **Alarms** row. A coolant limit from the file
counts as a new limit, even if it matches a previous one.

The **Sensors** row restores the offset, the flow sensor and its
correction. If the file holds a flow sensor Coldplate does not know, the
sensor type on the pump stays and the page says so.

The **Names** row restores the names. A backup from before Coldplate read
names has none, and the names on the pump stay. If Coldplate cannot read
the names, **System** says that a new backup leaves them out. An older
Coldplate refuses a backup with names. Keep a backup from before the
update in case you go back. It holds only the settings and opens in
both versions.

## Limits and setup

**Pump Setup** and **Fan Setup** hold the top of the speed scale. The
pump allows up to 10,000 rpm and the fan 20,000 rpm. The speed bar and
the chart follow it. A fan can also start at full power until it turns.
In target and curve mode it can stay at or above its minimum power. An
older service cannot change these settings, and Coldplate asks for an
update.

The preset, the limits and the fallback have sliders in steps of 0.1 %.
Type hundredths in the field beside one. With a power preset, choose
**Limits** to see the minimum, maximum and fallback. They open by
themselves, with the reason, if one conflicts with the preset or has an
unsaved change.

Select the icon at the right of **Status**, **Mode** or the setup to
fold that section. Your unsaved changes stay, and warnings that apply
stay on the page. After a review, the mode and the setup are open again.

## Restoring and undo

A restored **Pump** or **Fan** page brings these settings back too.
**Preview Backup** adds one line if other, unknown settings differ. They
stay as they are.

If a target or curve has no temperature reading, **Pump** and **Fan**
show the expected fallback power. During review this is the proposed
power, including when you open a backup. The warning clears when the
reading returns. Software sensor numbers are unconfirmed. Coldplate
does not send these readings to the D5 NEXT.

**Restore Previous** takes back the last change saved on that page.
**Restore Original** goes back to what the pump held before Coldplate
first changed it. Both open the review with what they change. The pump
keeps its settings until you choose **Save to Device**.

On **Fan** and **Pump**, **Restore Original** offers a target or curve
only when the temperature source matches the original. The same rule
applies to **Restore Previous** and backups. A backup row then names
both sources. Coldplate cannot change a source. Restoring a power preset
keeps the current source. If the service is too old to check the source,
only power presets appear in the recovery choices. Update the service
to restore targets and curves from history.

## Lighting

On **RGBpx**, another effect starts with its default settings. Choosing
the stored effect again before saving brings its own settings back.
Choosing the effect that is already chosen keeps your unsaved changes. On
Rotating rainbow you can also set the speed, the colour range and the
direction. The base colour has its own brightness. **Brightness** under
**All LEDs** dims everything. An older service changes only the switch,
brightness and base colour, and a base colour then also sets the
brightness for all LEDs. This is untested on a real pump.

If Coldplate could not confirm a pump change, check **Pump** before
saving lighting. Saving the lighting may save that pump change too.
Choose **Back** to leave the review without saving.
