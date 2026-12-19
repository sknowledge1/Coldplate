# aquaero 5 and 6

[Back to the user guide](../../user-guide.md#other-devices)

| Device | Before applying a change |
|---|---|
| [aquaero 5 and 6](../aquaero-protocol.md) | **Outputs** and **Controllers** share one settings read for the unit you open. Choose **Read Again** after switching profiles. Opening a read-only unit keeps edits on the same controller. If you see **Monitoring Only**, update the service to read settings. Under **Controllers → Show → Software sensors**, check each sensor's timeout, fallback and what reads it. Coldplate sends no values there. Fans can stop. PID targets and curves on inputs 1–12 or software sensors can change. The review says when a software sensor reads the same as its stored fallback. |
| aquaero fan changes | Check wiring and limits for every listed fan. Only change outputs wired to fans. Leave pumps and relays alone. DC can stop a PWM fan. Fan mode is editable on output 4 of a 5 and outputs 1–4 of a 6. Under **Outputs → Assignment**, a fan can move between presets, PID controllers and curves. Coldplate cannot predict its output after a move. **Undo Fan N Move…** moves it back. |
| [Preset files](../../user-guide.md#backups-and-undo) | A file needs the same aquaero, firmware, preset, fan output and mode. Demo files stay in the demo. Restore changes only the power. Check the current limits. **Undo Preset N…** goes back while the settings still match. |
| Shared controllers | Check both preset groups and powers before joining or splitting. A preset, PID target or curve point can affect four local fans and aquabus fan slots 5 to 12. Higher temperatures can delay cooling. Below Start, the controller may keep point 1's output. Even positive power can stall fans. Controller edits need known assignments and local DC or PWM fans. With aquabus slots on the controller, a second switch names each slot. Coldplate cannot tell what a slot drives. Curves and targets need a live reading from their temperature source. |
