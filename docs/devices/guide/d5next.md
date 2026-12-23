# D5 NEXT

[Back to the user guide](../../01_user-guide.md#other-devices)

| Device | Before applying a change |
|---|---|
| [D5 NEXT](../d5next-protocol.md) | **Sensors → Coolant → Offset** takes the total coolant correction in kelvin. It can slow the pump and fan or change alarms. **Alarms** accepts a new limit from 5 to 50 °C. Leave at least 2 °C above the current coolant temperature. **Restore Previous** and **Restore Original** return to a limit this pump stored, up to 100 °C. An unconfirmed limit may persist after a restart. Read again before saving anything else. Save fan settings only with a fan attached. A pump or flow sensor must never be on that connector during a change. **Automatic Setup** replaces all 16 curve points and the startup temperature. **Pump** shows its lowest output under **Pump Setup**. The review names the lowest output the change allows. It counts a preset below the minimum, and a maximum below the preset. Target and curve modes may stop the pump. Leaving a page discards edits. |

To restore a coolant alarm limit, open **System → Preview Backup**.
Choose **Preview Changes** on the **Alarms** row. The limit from the
file counts as a new limit, even if it matches a previous one.
Compare both temperatures and choose **Back** or **Save to Device**.

**Preview Backup** lists the values the D5 NEXT keeps that differ, with
its value and the backup's. These are the fan's hold minimum and start
boost, each chart maximum and the alarm switches. Coldplate cannot
change them. One line flags other unknown settings. With nothing kept
that differs, no list appears.

If a target or curve has no temperature reading, **Pump** and **Fan**
show the expected fallback power. During review this is the proposed
power, including when you open a backup. The warning clears when the
reading returns. Software sensor numbers are unconfirmed. Coldplate
does not send these readings to the D5 NEXT.

On **Fan** and **Pump**, **Restore Original** offers a target or curve
only when the temperature source matches the original. The same rule
applies to **Restore Previous** and backups. A backup row then names
both sources. Coldplate cannot change a source. Restoring a power preset
keeps the current source. If the service is too old to check the source,
only power presets appear in the recovery choices. Update the service
to restore targets and curves from history.

If Coldplate could not confirm a pump change, check **Pump** before
saving lighting. Saving the lighting may save that pump change too.
Choose **Back** to leave the review without saving.
