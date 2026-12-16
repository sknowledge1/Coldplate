# aquastream XT

[Back to the user guide](../../user-guide.md#other-devices)

| Device | Before applying a change |
|---|---|
| [aquastream XT](../aquastream-xt-protocol.md) | **Fan → Manual Fan Power** changes one byte while the saved fan mode is manual. Coldplate does not switch the mode. Check what the fan output drives: it can run slower. **Review Undo** writes back the settings kept before the last change while the pump still holds that change, also after a restart. **Review Original** goes back to the power before Coldplate first wrote, while only the fan power differs. If the saved power changes after review, read the settings again and review the new value. Standard editions may have no fan output. |
