# aquastream XT

[Back to the user guide](../../01_user-guide.md#other-devices)

| Device | Before applying a change |
|---|---|
| [aquastream XT](../aquastream-xt-protocol.md) | **Fan → Mode → Manual power** changes one byte while the saved fan mode is manual. Coldplate does not switch the mode. Check what the fan output drives: it can run slower. **Restore Previous** writes back the settings kept before the last change while the pump still holds that change, also after a restart. **Restore Original** goes back to the power before Coldplate first wrote, while only the fan power differs. If the saved power changes after review, read the settings again and review the new value. Standard editions have no fan output, and Coldplate cannot tell the edition. |

On **Fan**, compare the saved manual power with the reported output,
speed and voltage. These are the same readings as on **Sensors**.
A fan can report **0 rpm** even with power at the output.
**No reading** means the speed is unknown.

## Keep a manual fan power

On **Fan**, choose **Save Fan Power to File** before trying other speeds.
It keeps the power last read from the pump. To keep a new value, first
choose **Review Changes** and **Save to Device**. Coldplate refuses a power
it cannot restore exactly in whole percent steps. Keep the JSON file
private. It includes the pump’s serial number.

Choose **Preview Fan Power From File** on the same pump. Coldplate reads
the settings again. The firmware, report length, fan mode and hold
minimum bit must match. Demo files work only in the demo.

Check the pump and both power values. Choose **Back** to leave the
pump alone or **Save to Device** to change just the power. If the change
is unconfirmed, choose **Read Again** and check the fan.
