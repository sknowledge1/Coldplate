# QUADRO

[Back to the user guide](../../user-guide.md#other-devices)

| Device | Before applying a change |
|---|---|
| [QUADRO](../quadro-protocol.md) | Any output can drive a pump. Check followers, fallback power and calibration. **Automatic Setup** replaces all 16 curve points and the startup temperature. Check the last point after rounding. A higher startup temperature may delay a restart. **Save and Send** replaces all 16 software readings. Stop other senders first. Only slots 1–8 are confirmed for curves. Compare **Received** with the preview. |
| QUADRO RGBpx | Edit single colours and colour switches. For a **Colour sequence**, **Scanner**, **Blinking** or **Rotating rainbow**, adjust the range and speed. Other controls depend on the effect. **Effect** swaps a recognised controller to one of these six on the same LEDs. Unrecognised layouts stay read-only. If two effects share LEDs, the review lists the shared range when you edit either effect. Which effect takes priority is unknown. |
| QUADRO effects | Select an empty slot and choose an effect under **Add Effect**. Place it and check the brightness. Change its other settings after saving. **Remove Effect** or **Remove Single Colour** clears one slot. Add, change, duplicate or remove one slot per save. New animations start from [settings recorded on firmware 1028](../quadro-protocol.md#templates), untested on other firmware. Older services add only single colours and remove only duplicated effects. |
| QUADRO feeds | **Turn Off** can put outputs on fallback after about 5–10 s. Sources survive restarts separately from backups. A different firmware or reported profile pauses sending. Switch back or clear the sources. With the QUADRO unplugged, go to **Service → Disconnected QUADROs**. Check the controller, sensor and fallback power before confirming **Remove Source**. Reconnect to assign a source again. |
