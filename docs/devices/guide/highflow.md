# high flow NEXT

[Back to the user guide](../../01_user-guide.md#other-devices)

| Device | Before applying a change |
|---|---|
| [high flow NEXT](../highflow-protocol.md) | Disconnect the signal cable before changing modes, using a power mode or stopping the signal on alarm, including during restores. It can cut power immediately. Check wiring and mode before reconnecting. |
| Copy an effect on high flow NEXT | Select a controller already in use and leave it unchanged. Choose **Copy effect from** on either strip and **Preview Copy**. This includes unsaved edits to the source. The destination keeps its name, strip and LED range. Two gradients need matching end values. **Discard** cancels all edits on the page. |
| Alarms and standby | The window refuses changes that risk immediate alarms or lack required readings. It checks both flow readings. The flow alarm must be off before and after a change to the coolant type, connector or flow table, even with `--force`. If a raw backup also enables the alarm, restore the calibration separately first. Check the readings and wiring before restoring the alarm. Linux can suspend USB while running. Coldplate cannot tell whether the meter is in standby. Paused monitoring hides alarms. Active monitoring can trigger when the pump stops at shutdown. Check wiring before changing standby triggers or monitoring. |
| Interrupted alarm change | Choose **Read Again**. If the meter still shows the change, open **Alarms** or **Standby** and choose **Restore Previous**. Review and save it before changing another page. You can also correct each affected setting on that page and save. |
| Preview Backup | Under **System**, compare the meter and backup values for the aquabus address, USB current limit and permission to exceed 500 mA. Only differences appear. The meter keeps these settings. Separate notices flag differences in protected names and unknown settings. **Close Backup** clears the preview. |
| Current and counters | Above 500 mA the USB header can suffer damage. Check its rating first. Reset Counter irreversibly clears volume, impulses and elapsed time. If uncertain, read again. |
