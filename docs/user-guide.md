# Coldplate user guide

What Coldplate does, its background service and its command-line tool. For
installing and first steps, see the [README](../README.md).

## Everything it does

For the OCTO. What each setting does on the device is measured in
[octo-behaviour.md](devices/octo-behaviour.md).

### The device

| Part | What Coldplate does |
|---|---|
| Fans | Live readings and history. Modes: power preset, target temperature, curve, or "use settings of" another fan. Curves by dragged points, table or generator. Your own controller speeds or factors; minimum, maximum and fallback power; start boost; names. Each mode shows only its own settings, and warns when a fan has power but no speed. The page says when a fan gets its fallback power, when its curve waits for the startup temperature, and when the start boost holds a fan without a speed signal at full power. |
| Controller override | Input offset, output offset and output scale, fixed or following any value. |
| Sensors | Names, temperature offsets, flow calibration, and the computer value behind each software sensor. |
| Alarms | Temperature, flow and fan speed, current or earlier. Forget briefly switches the alarm off to clear an earlier mark. If Coldplate cannot confirm it is back on, review the warning before saving settings or names. Leaving it off can hide a cooling failure. Outside the speed signal mode, an alarm change that would act on the signal output at once is asked about first. |
| Profiles | The four device profiles, with names. Each holds every setting of the device, sensor offsets, flow calibration, alarms and the signal output too. Fan and sensor names are not part of it. The service stores changes in the active profile while the device holds that profile. The Profiles page warns when they differ. A fan output's settings, alarm switch aside, can be copied into the other stored profiles from Fan Setup on the Fans page; the question first names any output that could then run lower, pumps first. |
| Screen lighting | On RGBpx, choose AMBIENTpx on an OCTO controller. Set the edge, range, depth, brightness and direction. **Share Screen** starts all AMBIENTpx controllers. On Wayland, choose one monitor when the desktop asks. This needs a working screen sharing portal and PipeWire, including in the Flatpak. On X11 the service uses the whole desktop. Closing the window leaves sharing on. Use **Stop Sharing the Screen** or `coldplatectl screen stop` to end it. Sleep and disconnect also end it. |
| RGBpx | Twelve LED controllers dragged into place on their strips, each with effect, colours and data source; a brightness per strip. Turn on audio analysis. Each sound input follows one or both channels or a filter. Bars has one input, Flash and Slider four, Shift two. |
| All settings | Export and import, as device backup files. |

### The computer

| Part | What Coldplate does |
|---|---|
| Service (`coldplated`) | Measures temperatures, processor load and frequency, graphics cards, memory, drives, network, fans and power (AMD, Intel and NVIDIA), and the temperatures, flow and fans of one aquaero and each QUADRO. Feeds chosen values to the device's software sensors. Parts can be switched off. |
| Data logs | Any number, each with its own values, interval and time to keep, as CSV files. |
| Automatic exports | Any number of XML, JSON or CSV files, on disk or in shared memory. |
| Web page | Sensors, Fans, Profiles and Global Profiles in a browser, on a phone or another computer in the same network, to read and to change. Off until switched on; see [Web page](#web-page). |
| Home Assistant | Shares readings in the same network. You can allow changes to selected profiles and values. Off until switched on; see [Home Assistant](#home-assistant). |

### Automation

| Part | What Coldplate does |
|---|---|
| Input values | Numbers set by hand with sliders, dials, numeric inputs, buttons and actions, on overview pages and in the tray menu. Buttons and actions set, step, step round the range, or reset. |
| Virtual sensors and output actions | Built in a block editor from 49 kinds of block. Arrow keys move the focused block. Space on an output's dot and then on an input's dot draws a wire. Each one can be exported to a file and imported. Virtual sensor files of the Windows software are imported and exported too ([how](automation-behaviour.md#virtual-sensor-files)). An imported one comes in switched off, a sensor without keeping its value. It reads values by their IDs on the computer it came from; on another computer an ID may be missing or name another value. |
| Output actions | Sound, message, notification, event log, system log, load a global profile, set an input value, run a command, start a systemd unit, shut down or suspend, e-mail, MQTT. Each can be delayed, limited and repeated. After three shutdowns in a row, actions rest in a maintenance mode. |
| Global profiles | Four or more, each with a colour. Choose one by hand, hotkey or rule. A rule can test a running program, the time or a value. Each shows whether it is met. A profile can run an input action, show or hide a desktop page, open a page or load a device profile. Only the device action [waits for its OCTO](automation-behaviour.md#waiting-for-an-octo). |
| Hotkeys | A name, a key with Super, Alt, Shift and Ctrl, and actions: load a global profile, run an input value's action, show or hide a desktop page. |
| Recipes | Common wishes built step by step: [automation-recipes.md](automation-recipes.md). |

### The window

| Part | What Coldplate does |
|---|---|
| Overview pages | Values (headline, text, bar, chart, gauge), saved log charts, input controls, images, texts and shapes. Each element has settings and can be duplicated, restacked, exported and imported. See [which devices get a starting page](page-editing.md#the-devices-starting-page). Page files (`.page`) are imported, layout code included. |
| Desktop mode | The monitor symbol shows a page on the desktop behind other windows: kept there on KDE Plasma, a frameless window elsewhere. |
| Quick View | Search for a device or reading. Select a value to chart the last ten minutes. The chart extends below zero for negative readings such as a drop in pressure. |
| QUADRO and aquaero | Expand a QUADRO for Sensors, Fans, RGBpx, Names, Aquabus and System. A short code tells several QUADROs apart. Find the same codes under “This computer”. Each family has a switch under Service → Hardware Monitoring. The kernel driver’s readings appear separately under Mainboard. |
| aquaero overview | The first local reading from an aquaero 5 or 6 adds a page. Under **This computer**, choose the aquaero with the matching code to follow all its USB readings on pages and in logs. They go blank when that controller is offline. The folder without a code follows whichever aquaero Coldplate reads. Update the window first. An older window set to °F can misread temperature differences in the folder with the code. |
| aquaero → Sensors | Check local temperatures 1 to 8 and expansion temperatures 9 to 16. [Inputs 13 to 16](devices/aquaero-protocol.md#status-report-0x01) still need a hardware check. The page also shows software, virtual and aquabus sensors, fan amplifier temperatures and flows. Software and virtual sensors stay in °C even if you choose °F. The report does not distinguish temperatures from differences. A software sensor can show [its fallback](#running-alongside-other-fan-programs). Coldplate sends it no values. |
| aquaero → Outputs | Compare live fan readings with the settings of outputs 1 to 4. Fans on the same controller share a row. Each fan has its own limits. A controller asking for 20 % can give 36 % at a fan limited to 20–100 %. |
| aquaero → Controllers | Choose one of four curves to see its source, start temperature, graph and all 16 points. Use **Show** to check PID targets, two-point sources, presets and software sensor settings. Each controller lists its assigned local outputs and aquabus slots. |
| aquabus fan slots | In **Controllers**, choose **Show → aquabus fan slots**. Check the controller and temperature source for slots 5 to 12. Assignments stay visible even without a speed reading. They cannot tell you which device is attached. Compare with **Outputs → Live Readings**. An older service may list only local assignments. |
| Reading aquaero settings | Opening Outputs or Controllers reads the settings once. Switching between them keeps the same settings. Choose **Read Again** after a change or profile switch. Losing live readings clears the settings. Only temperature inputs and expansion sensors use °F for settings. An older service may show only Outputs or live readings. |
| Changing an aquaero fan mode | On **Outputs**, choose **Fan mode** and **Review Change**. Use output 4 on an aquaero 5 or outputs 1 to 4 on a 6. Speed regulation stays read-only. Check the serial number and wiring. DC can stop a PWM fan. Use only a compatible fan. Leave pump outputs alone. Avoid changes from other programs. |
| Assigning an aquaero preset | Under **Outputs → Assignment**, pick a fan and a new preset. Both powers must be above 0 %. No aquabus slot may use either preset. Choose **Review Assignment** for a fan moving between two unshared presets. Check the wiring, both powers and the fan limits. Lower power can stall a fan. Never do this for a pump or relay. **Apply Assignment** moves the fan without changing either preset value. |
| Moving a fan into or out of a group | **Join** moves the fan to a preset another fan uses. **Split** gives it a preset of its own. Choose **Review Shared Move**. Compare **Fans Before** and **Fans After** for both presets. Check every listed fan and confirm **Apply Shared Assignment**. A later change to a preset affects every fan in its group. |
| Changing an aquaero curve point | In **Controllers → Curves**, choose a curve and select **Output** or **Temperature**. Click a point on the graph or select it from the list. Enter a value with up to two decimal places. Choose **Review Change**. A square marks the proposal on the stored curve. Check the neighbouring points and the limits and wiring of every listed fan. **Apply Shared Output** or **Apply Shared Temperature** changes the point for all of them. |
| Which points can change? | You can change output or temperature at points 2 to 15 with a positive output. At point 16 only the temperature can change. Start and all temperatures must be within 0 to 100 °C. Each point must be warmer than the last. Outputs must stay level or rise. |
| Point output | Keep the new output above zero and between the neighbouring outputs, including either limit. A fan can stall even above 0 %. |
| Point temperature | Moving a point to the right can reduce cooling. Coldplate keeps the old and new values within 20 to 100 °C and at least 0.40 °C from each neighbour. Both must stay on the same side of Start. Neither can equal Start. The window shows the allowed range in your units. For °F, review the conversion to the nearest 0.01 °C. |
| Last point | Choose **Temperature** and select point 16. Its output must already be 100 %. Keep the old and new temperatures within 28 to 100 °C, above Start and at least 0.40 °C warmer than point 15. Raising the temperature can delay full curve output. The graph expands to show both the stored point and your proposal. |
| Changing an aquaero PID target | Choose **Controllers → Show → PID controllers**. Select the PID number and enter a target. Coldplate allows 1 to 80 °C or 33.8 to 176 °F. Choose **Review Change** to see the temperature at the last read and the new target rounded to 0.01 °C. When two to four local fans share the controller, check the live input, wiring and limits for every fan. **Apply Shared Target** can slow or stop all of them if you raise the target. |
| Changing an aquaero preset | Choose **Controllers → Show → Presets**. Select a preset and enter 0.01 to 100 % with up to two decimal places. Choose **Review Change**. A preset can drive one to four local DC or PWM fans. Check the wiring and limits of each listed fan. **Apply Shared Preset** changes all of them at once. Even a positive value can stall a fan. |
| Curve, preset or target unavailable | All 12 assignments must be known. No aquabus slot may use this controller. Check for pumps, relays and other loads yourself. Only local DC or PWM fans can use the controller. Curves and PID controllers need a reading on their local temperature input. If it disappears, check the sensor and read the settings again. The old value must be within range for undo. |
| Applying an aquaero change | These changes still need hardware tests. Coldplate backs up the settings in `before-write` and checks the full report after writing. It sends no save command. The change may survive a power cut. Check every affected fan. If the result is uncertain, check cooling and choose **Read Again**. |
| Undo an aquaero change | Review the reverse change and confirm it the same way. Undo Point restores the last output or temperature you changed. Undo Fan Assignment or Undo Fan Shared Move switches back to the previous preset. These two share one undo. Each undo covers the last change of that kind, including a shared one. Undo works after a service restart while all the settings still match the last change. |
| aquaero → Device Details | Check the hardware, firmware and structure versions. These details and live readings clear after 10 seconds without a report. Coldplate identifies an aquaero 5 or 6 from known hardware versions. It cannot tell LT, PRO and XT apart. With several controllers, it reads the one with the lowest serial number among those with USB interface 2 available. If that number is missing or shared, direct readings stop. |
| D5 NEXT → Sensors | Compare pump and fan speed, output, voltage, current and power. The bars show output from 0 to 100%. The page also shows coolant temperature, flow, both supplies and eight software sensors. A missing reading differs from zero. The alarm word needs a longer report. Its bit meanings still need confirmation. |
| D5 NEXT → Sensors → Calibrate | Compare the coolant with a reference thermometer. Enter the total correction in kelvin, from −15 to +15. One kelvin changes the reading by one degree Celsius. Check the estimate and serial under **Review Change**. **Save to Pump** can slow the pump or fan and change when alarms sound. Check cooling. |
| Undo a D5 NEXT calibration | **Use Previous** needs the settings from the last change. **Use Original** selects the first offset saved for this pump and firmware. **Reset to Zero** removes the correction. Each needs review and a save. After an unconfirmed save, check cooling and choose **Read Again**. |
| LEAKSHIELD → Sensors | The bar shows corrected pressure between the minimum and maximum. The line marks the target. If the limits do not fit the readings, only the numbers appear. Reservoir fill is the amount divided by capacity. The received pump speed and flow come from the computer. |
| LEAKSHIELD → Sensors → Pressure Diagnostics | Compare both raw pressures with the average and air pressure correction reported over USB. These four readings need a hardware check. Add them to a page or log under **This computer**. Update the service and window together to see all four. |
| D5 NEXT → Pump | Compare the saved mode with live speed and output. The page shows the preset, target, limits, fallback and all 16 curve points. The meaning of the source number needs confirmation. |
| D5 NEXT → Fan | Choose a power preset, target temperature or curve. Drag points or enter their temperature and output. Check minimum, maximum and fallback power. The source stays as set on the device. |
| Save fan settings | Choose **Review Changes**. Confirm that only a fan uses this connector. A flow sensor or pump must never be on it during a change. **Save Fan Settings** can slow or stop the fan. Check cooling. |
| Undo a fan change | **Previous Settings** loads the values before the last fan change. **Original Settings** loads the first copy for this pump and firmware. Review and save. Both leave the coolant offset and lighting alone. |
| D5 NEXT → RGBpx | Switch all LEDs on or off and set brightness from 0 to 255. Choose one of 14 effects on one controller. Picking a base colour also sets brightness. Some effects ignore the colour. An unknown effect or hue leaves only the switch and brightness available. |
| Save or restore lighting | Choose **Review Changes**, compare both sets of values and select **Save Lighting**. Check cooling. **Previous Settings** loads the last lighting backup. **Original Settings** loads the first for this pump and firmware. Both need review and a save. They leave the fan and coolant offset alone. |
| D5 NEXT → Alarms | The live alarm word shows what the pump reports now. The saved mask records alarm choices. The page lists six bits with possible meanings. They differ from those of the live word. The coolant offset is a temperature difference. The limit is a temperature. |
| Reading D5 NEXT settings | Opening Device Details, Pump, Fan, RGBpx or Alarms reads the settings once. Leaving the page discards unsaved edits. Choose **Read Again** after a change. Check the serial and firmware at the top. Settings remain available with **Mainboard and other sensor chips** off. An aquaero on aquabus can override the saved controls. |
| aquastream ULTIMATE → Sensors | Compare coolant and external temperatures, flow, pressure and the speed, voltage, current and power of the pump and fan. Zero flow or speed is a reading. A missing value shows as **No reading**. Flow can be measured or calculated. |
| aquastream XT → Sensors | Compare current pump speed with the maximum the pump reports. Check fan speed and output, both voltages, estimated pump current and three temperatures. A stopped fan reads 0 rpm even if the output is above 0 %. Fan and temperature readings depend on the edition. |
| poweradjust 3 → Sensors | Compare fan speed, voltage and current with flow and the external and controller temperatures. USB gives flow to two decimal places in l/h. Linux can round it to one. If flow still shows rpm, update both the window and the service. The new readings appear once the updated service runs. Coldplate cannot tell Standard from Ultra. It does not send poweradjust readings to LEAKSHIELD. |
| aquaero 4, aquaduct and tubemeter | Choose the device to see its family, USB ID, port and any serial number. An early aquaduct can report its controller as an aquaero 4. Check the label on the unit to tell mark II from III or IV from V. |
| multiswitch | Coldplate recognises the names multiswitch, multiswitch LT and multiswitch 1.41. It cannot change the outputs. |
| farbwerk USB → Sensors | Compare four inputs and check the firmware. Use the temperatures only for inputs set to temperature mode. Coldplate cannot detect resistance or voltage mode. |
| farbwerk USB → RGB Outputs | Each row shows the reported red, green and blue levels. The colour swatch is an approximation. Device Details can add another overview. Update the window and service together for these pages. |
| high flow USB and mps flow → Sensors | Compare flow and both temperatures. Direct USB needs a name that identifies a flow meter and a unique serial number. The overview shows firmware below the charts. Update both the window and service for the new pages. |
| high flow NEXT and farbwerk 360 overviews | The first live reading adds [a page](page-editing.md#the-devices-starting-page) for each device with a unique serial number. Add another from Device Details. Choose USB or Linux when both are available. Without a serial number, add the Linux page by hand. It follows the USB port. |
| A device named MPS | The name alone does not tell Coldplate what the device measures. If it is a flow meter and Linux reports flow and both temperature inputs, choose Device Details → Add Linux Overview Page. Without a serial number this page follows the USB port. |
| D5 NEXT, both aquastream models, poweradjust 3, high flow NEXT, high flow USB, mps flow, farbwerk USB, farbwerk 360 and LEAKSHIELD sources | Under This computer, choose the device with the same code for pages, logs and automation. The Linux readings stay under Mainboard. Sensors falls back to those readings when USB reports stop. Mainboard and other sensor chips switches both sources on or off. |
| Sending to LEAKSHIELD | In Sensors, choose a pump speed, a flow reading or both. Choose **Review Feed**. Use only readings from the same loop. They can affect how the device judges pressure. Stop other programs sending readings. **Start Sending** sends every 10 s, even after closing the window. Untested on hardware. The pump speed unit needs confirmation. |
| Pump speed | Choose an OCTO output marked as a pump, D5 NEXT, aquastream XT or aquastream ULTIMATE. Use 1000 to 32766 rpm. |
| Flow | Choose OCTO, QUADRO, D5 NEXT, aquastream ULTIMATE, high flow USB or mps flow. High flow NEXT and devices named only MPS need a labelled Linux flow reading. Use 0 to 3276.6 l/h. ULTIMATE flow may be measured or calculated. |
| Choosing a source | Each source needs a serial number. USB and Linux readings appear separately. Check the model, serial number and source before sending. The service never switches between them. Update the service for USB readings from aquastream pumps, high flow USB and mps flow. |
| Stopping a feed | Choose **Stop Sending**. Sleep, restart, a missing reading or a failed check also stops the feed. Each value can stay on the device for about five minutes. Check the readings and start again by hand. |
| Sensors on other devices | Expand the device and choose Sensors. For two of the same model, match the code in the sidebar with the one under Mainboard. Without a serial number it follows the USB port. The values come from the Linux driver. Find them under This computer → Mainboard for pages, logs and automation. To turn them on or off, use Service → Hardware Monitoring → Mainboard and other sensor chips. This affects every chip in that group. |
| high flow NEXT → Sensors | USB shows both flow readings, two temperatures, water quality, conductivity, power, both supplies and firmware. Coldplate cannot tell which flow reading includes corrections. Power needs the external probe. Update the service and window together. Older windows can omit the conductivity unit (µS/cm). |
| high flow NEXT → Sensors → Sensor Calibration | Set the two temperature offsets in °C, the conductivity at 100% and 0% water quality, coolant and connector bore. Enter ten rising rates in l/h. Corrections use the scale in `coldplatectl`. Their unit is uncertain. Calibration uses USB even when Mainboard is off. The window refuses changes to flow calibration while the flow alarm is on. |
| high flow NEXT → Sensors → Volume Counter | See litres, impulses and time since the last reset over USB. Reset Counter pauses the display for review. Check the serial number, then confirm or cancel. A reset clears all three counts and cannot be undone. If the reset is unconfirmed, choose Read Again. |
| high flow NEXT → Alarms | Choose a lower limit for flow or water quality and an upper limit for each temperature. Read Again refreshes the readings. An alarm flag may refer to an earlier alarm. The startup delay, buzzer, red light and signal settings apply to all four. The window refuses a change that could raise an alarm at once or needs a missing reading. |
| high flow NEXT → Alarms → Signal output | Check what the signal controls. A change can stop a fan signal, press the computer’s power button or cut power immediately. Disconnect the signal cable before changing modes, using a power mode or stopping the signal on alarm. Check the wiring and mode before reconnecting. The same precautions apply to Restore Previous. |
| high flow NEXT → Standby | Choose whether the meter may enter standby on USB disconnect, on USB suspend or without aquabus. Linux can suspend USB while the computer is running. Coldplate cannot detect standby or the aquabus connection. You can turn off the display and LEDs or pause volume counting without clearing the totals. |
| Pause alarm monitoring | If you pause monitoring, alarms cannot warn you in standby. If you keep monitoring, a stopped pump can trigger the flow alarm when the computer is off. Before changing this switch or any standby trigger, review the alarms and signal wiring as above. |
| high flow NEXT → Aquabus | Select the meter by its USB serial number. Choose an unused address from 58 to 61. Coldplate cannot check which addresses are free. Check any cooling controls that depend on the meter before applying or restoring. An aquaero can lose the reading. |
| high flow NEXT → USB Current | The LED limit starts at 500 mA. Choose a higher limit only after checking what the USB connection can supply. Drawing more can damage the mainboard’s USB header. Turning off **Allow more than 500 mA** also sets the limit to 500 mA. Review both values, including when restoring. |
| high flow NEXT → Display | Choose the meter’s units, brightness, orientation and colours. Turn pages on or off and set a source and time per point for each chart. Keep at least one page or chart on. Pages can change every 3 to 60 seconds. Turning this back on starts at 60 seconds. If you disable the keys or lock the menu, you can undo either here over USB. |
| high flow NEXT → RGBpx | Controllers 1 to 6 share the external strip of up to 90 LEDs. Controllers 7 and 8 share the ten LEDs on the meter. Select a controller, choose an effect and set the first LED and count. Ranges can overlap. Choose Unused to remove an effect. The switch and brightness affect both strips. |
| high flow NEXT → Names | Name seven readings, eight software sensors and eight lighting controllers. Use up to 23 printable ASCII characters. Clear a name to use the default label. Naming a software sensor does not send readings to the meter. The meter uses the names for display titles. |
| D5 NEXT, high flow NEXT and farbwerk 360 → Device Details | Read Again refreshes settings and, on a high flow NEXT, names. Save Backup stores the last read in a JSON file with the serial number. Keep it private. Preview Backup needs the same device and firmware. Demo files work only in the demo. |
| Preview Changes | Check the changes on one page. Saving writes just that page. Return to Device Details for the next. Close Backup drops the preview. Unknown fields stay as they are. |
| D5 NEXT backup | Choose Sensors for the coolant offset, Fan for the fan controller or RGBpx for lighting. Check the fan connector before saving. The pump keeps its own controller, alarms and fan source. A target or curve needs the same source in the file and on the pump. |
| high flow NEXT backup | Choose Sensors, Alarms, Standby, Display, RGBpx or Names. USB current settings, the aquabus address, protected names and volume counters stay as they are. |
| farbwerk 360 backup | Choose Sensors or RGBpx. Restoring lighting needs the same active LED controllers. Unused controllers stay as they are. You can restore the temperature offsets even if the lighting layout differs. |
| farbwerk 360 → Sensors | Update the service and window to see four temperature inputs, 16 software sensors and firmware over USB. Check software readings against their sources before using them in automation. These USB software slots cannot feed an OCTO or QUADRO directly. |
| farbwerk 360 → Sensors → Temperature Offsets | The device adds an offset to each of four temperature inputs. Enter the difference from a reference thermometer, from −15.00 to 15.00 °C. If the reading is 0.25 °C too high, subtract 0.25 from the current offset. Set it to zero to remove the correction. |
| farbwerk 360 → RGBpx | Select an existing controller on one of the four outputs. Choose the output, first LED and effect. Coldplate assumes each range spans 15 LEDs. The last possible start is LED 76. Ranges can overlap. Brightness affects all four outputs. |
| Copying an effect | Select the destination on the farbwerk 360. Under its settings, choose **Copy effect from…** and a source on the same device. **Preview Copy** keeps the output and first LED. Only sources that would change the visible settings and allow an exact undo appear. Save or discard other edits first. |
| farbwerk 360 effects | Choosing an effect sets its starting values and keeps the palette. For a list, set the number of colours first. Select a swatch or enter a colour such as `#00bbff`. Each colour has an intensity from 0 to 255. An unknown effect stays read-only. |
| QUADRO → Sensors | Adjust each temperature input by up to ±15 K. For flow, enter 10 to 1000 pulses per litre and a correction of up to ±10 %. The named presets use OCTO rates. Check the rate for your sensor, coolant and fittings. |
| Software Sensors on a QUADRO | Choose a sensor and a local temperature in °C. Set the multiplier and offset, then review the preview and fallback power. Save and Send replaces all 16 values. Stop other senders first. Check Received against the preview on the next sample. Only sensors 1 to 8 are confirmed for fan curves. |
| Turn Off | Select the software sensor and review the change. When sending stops, a fan can fall back after about 5 to 10 s. A pump could stop. The service keeps sources across restarts, separately from backups. Sending pauses on a different firmware or reported profile. Switch back or clear the saved sources. |
| QUADRO → Fans | Select a fan. Compare the power its controller requests with Fan Output after limits. Some firmware reports only the output. Choose a preset, a target temperature, a curve or another fan to follow. Drag a point or enter its temperature and power. Set limits, fallback and start boost. Changes stay on this page until you apply them. |
| Live input | A vertical line marks the input temperature on the curve when it is in range. A follower shows its leader’s input. For a software sensor, compare the saved source with the reading from the QUADRO. Open Software Sensor goes to that slot when there are no pending edits. Check each affected fan’s fallback power before saving. |
| QUADRO → RGBpx | Switch the strip on or off and adjust its brightness. Select an existing single colour or colour switch to edit its LED range and colours. For a switch, edit the thresholds in °C or l/h, fade, blink and brightness by source. A temperature switch can use any of the four inputs. Review and save to see the result on the strip. |
| QUADRO → Names | Name fans, temperature inputs, flow, software sensors, LED controllers and the RGBpx strip. Use up to 23 printable ASCII characters. Clear a field to use the default label. Review Changes lists edits from every group. After saving, check the labels on Fans, Sensors and RGBpx. Restore Previous appears while the window can put the old names back exactly. |
| QUADRO → Aquabus | Choose 28 or 29. Each QUADRO on the same bus needs a different address. USB cannot tell which address is free. Check the wiring and any cooling controls that depend on this controller. Changing the address can interrupt control by an aquaero. Check the live outputs afterwards. |
| QUADRO → System | Save Backup writes the last settings read to a Coldplate JSON file. Keep it private. It includes the serial number. Preview Backup lists changes for the same controller, firmware and profile. The device keeps its aquabus address, names and unknown settings. Demo files work only in the demo. |
| Review Changes | Check the device, firmware, profile if known, alarms and affected outputs. A pump can be on any of them. Apply and Save keeps a copy in `before-write` and sends the changes. QUADRO, high flow NEXT and farbwerk 360 writes still need a hardware test. Check the live readings and outputs afterwards. An aquaero on aquabus may control the outputs. |
| Restore Previous | Preview the previous settings and confirm them as above. The current report must still match the last change. After a failed or uncertain save, choose Read Again. On a farbwerk 360, open the page you last saved, Sensors or RGBpx. The last change survives a service restart. For each high flow NEXT, Coldplate remembers two changes across restarts. Open Names for the last rename. For settings, open whichever you last saved of Sensors, Alarms, Standby, Display and RGBpx. On a QUADRO, use Restore Previous in the same window. Under System, Preview Last Service Copy keeps the current address. To undo an address change, open Aquabus. It also works after a restart if the latest service copy differs only in the address and checksum. |
| Analysis chart | The data log with zoom, pan, lines and notes, saved by name. Exports CSV, XML or a picture. On the focused chart, arrow keys pan, + and - zoom, Home shows it all. |
| Tray icon | Copper, black or white. It comes with the service, so it stays while the window is closed; closing the window closes only the window. Its menu opens the window, switches global profiles, sets input values and quits Coldplate (service and window). It asks for attention while a device alarm is active. |
| Task bar icon | The black or white icon also goes to the task bar and the application menu. |
| Units and order | °C or °F; l/h, l/min or gal/h; navigation order; event logs. |
| Design | Light, dark, or "Follow the system". On KDE Plasma that takes the colour scheme's colours; elsewhere, the light or dark design with the desktop's accent colour. With no preference from the desktop, it is light unless the GTK theme is dark. High contrast and reduced motion from the desktop apply in every design. Reduced motion comes from Plasma, or from a portal that passes it on as an appearance setting; a portal with only the GTK backend does not. |
| Text | Noto Sans, Plasma's typeface, at the desktop's font size. Everything grows with it: Plasma's default of 10 pt draws the window 11 % larger than 12 px text would. |
| Zoom | Ctrl++, Ctrl+- and Ctrl with the mouse wheel, in steps of 10 %; Ctrl+0 goes back to 100 %. The window keeps its size, so the zoom stops where everything still fits. Settings → Zoom does the same, and the level is kept. |
| Keys | Ctrl+Q quits the window, Ctrl+W closes it, F1 opens Help, Ctrl+Shift+, opens Settings. Settings → Keyboard Shortcuts changes them. |
| Keyboard | Tab reaches every control; Space or Return presses it. Arrow, Page and Home/End keys step values and move through choices and lists. Esc closes pop-ups and dialogs. Screen readers are not supported; [screen-readers.md](screen-readers.md) says why. |
| Window | Keeps its size between starts, and its place on X11. It opens maximised when it is larger than the screen. A second start brings the open window to the front. The desktop's title bar is hidden at first: the page heading moves the window and has its own minimise, maximise and close buttons. Settings → Design brings the title bar back. |
| Language | English, German, or the system's language. Translations are made with an AI assistant; [corrections are welcome](translating.md#correcting-a-translation). [translating.md](translating.md) adds more. |
| Audio analysis | Off by default: what the computer plays in 24 bands, as values to show, log and use. No sound is kept. |
| Screenshots | A camera button saves a picture of the window. |
| Privacy | [Anonymous telemetry](telemetry.md) is on by default. The service sends a report at first start and weekly. Switch it off in Settings → Privacy or run `coldplatectl telemetry off` before first start. The update check has its own switch. |
| Project page | Help → Open Project Page opens Coldplate's page on GitHub. After the window has run on five days, a note asks once for a star there, while nothing needs attention. Coldplate never checks for a star. Every close of the note is final, and so is Open Project Page. `"star-asked": true` in `ui.json` switches the note off. |
| Drawing | Nothing while nothing changes. Frame times are in [architecture.md](architecture.md#the-window-shows-changes-before-they-are-confirmed). |

GNOME shows no tray icons without the extension "AppIndicator and
KStatusNotifierItem Support". There, and on other desktops without tray
icons, Settings says so; open Coldplate from the application menu. Its
Service page shows whether the service runs, and Stop there ends it.

### Not there yet

| Device | Not built yet |
|---|---|
| OCTO | Backup files the Windows software accepts: their hash is of unknown derivation. |
| QUADRO | Adding LED controllers, changing effects or the number of thresholds, device profile switching, non-temperature feeds and identifying the QUADRO’s slots on an aquaero. |
| aquaero 5 and 6 | Changing output limits, boost, fuses and speed regulation in the window. Changing assignments other than moving one local fan between presets used only by local fans. Editing Start, point 1, the output at point 16, PID tuning and two-point controllers. Editing curves and targets with nonlocal inputs or aquabus followers. Alarms, device profiles, lighting and the display. Aquabus setup, restoring settings and feeding software sensors. |
| D5 NEXT | Changing pump controls, fan source, start boost, hold minimum power, alarms, other LED controllers, effect parameters, the display and device profiles. Sending software sensor values. |
| high flow NEXT | The window leaves sound and screen effects and software sensor sources alone. Device profiles and feeding its software sensors are missing. |
| aquaero 4, aquaduct, tubemeter and multiswitch | Direct readings and settings. The window and `coldplatectl probe` show the USB details even if Linux has no hidraw file. |
| farbwerk USB | Input modes, output assignments, profiles and lighting changes. Direct USB readings cannot feed OCTO or QUADRO software sensors. |
| farbwerk 360 | Adding or removing controllers, range length, layer order, data sources, device profiles, the flow sensor and feeding software sensors. |
| high flow USB and mps flow | Calibration, range selection, alarms and other settings. Coldplate reads no pressure or level over USB. |
| poweradjust 3 | Fan controls, flow calibration and alarms. Coldplate reads no settings. |
| aquastream ULTIMATE and XT | Pump, fan and alarm controls. Coldplate does not read the settings yet. |
| LEAKSHIELD | The bytes for its mode, actions, alarms, display, lighting and backups are unknown. |
| Every other device in [TESTED.md](../TESTED.md) | Everything beyond what the Linux kernel reads, and what an aquaero reads of a poweradjust on its aquabus. [Share a read-only device report](../collect_devices/README.md) on Linux or Windows. |

Only the OCTO imports Windows backups. [Backup outlines](https://github.com/sknowledge1/Coldplate/issues/66)
help with other devices.

- Languages beyond English and German.
- Keeping desktop-mode pages behind other windows outside KDE Plasma.

Coldplate leaves out firmware updates and factory reset. It needs no
account. Settings stay on the device in its own format, so other software
still works with it.

## Fan and pump speed scales

| Speed scale | What it does |
|---|---|
| Automatic (default) | Starts with the saved chart maximum. Coldplate adds 5 % to the highest speed sustained for ten readings and rounds up. This shows the speeds seen so far. The fan may be capable of more. |
| Reset Peak | Learn again after replacing a fan or pump. A lower speed takes one to two weeks of readings to bring the scale down on its own. |
| Manual | Pause learning and use the saved maximum. The service keeps the mode and peak across restarts, restores and profile changes. Choosing a mode or resetting a peak leaves the device alone. |
| OCTO and QUADRO | Select an output on Fans. Each follower has its own scale. The Fan element on overview pages follows it. Custom chart ranges stay as set. |
| OCTO on the web page | Choose the output and its speed scale on Fans. |
| Other speed readings | In Quick View select a fan or pump, such as the pump on a D5 NEXT. Choose **Recent readings** to fit the chart to recent values again. |

## Updates

You can [turn telemetry off before upgrading](telemetry.md#before-upgrading-from-060-or-earlier).

The AppImage looks on GitHub for a new version 15 seconds after it starts,
then every four hours, betas included. A new version shows as a button in
the navigation and under Settings → Updates. Press Download, then Restart
and Install. The download must match the release's `SHA256SUMS`, which
must carry Coldplate's signature; a release without it is refused. The
download replaces the AppImage file in place. Coldplate then starts again
from it, service included. Nothing is downloaded or installed without a
click. AppImageUpdate works too, but without the signature check.

The Flatpak from the GitHub release only says a new version is out; install
the new `Coldplate.flatpak` like the first one. A Flatpak built any other
way, such as by a software centre's repository, never looks on GitHub. Its
updates come through the software centre, and Settings → Updates says so.

The automatic check can be switched off in Settings.
`COLDPLATE_DISABLE_AUTO_UPDATE=1` turns off looking for updates altogether.

An older version can read the settings of a newer one. It keeps only what
it knows, so it first copies the newer settings unchanged to
`newer-settings` beside them. The copy holds the newest of them. The window
and the event log say so. What the newer version then offers is under
[The service](#the-service), in the table of files.

## Access to the device

The device can only be opened once Coldplate's udev rule is installed.
The rule goes to `/etc/udev/rules.d` and applies to what is plugged in. If
the device is still not found after a few seconds, replug it. These
install the rule or say how:

| Where | What it does |
|---|---|
| The OCTO's page | Says the rule is missing and offers "Allow Access", which installs it. It asks once for an administrator password through `pkexec`. For the Flatpak, see [The Flatpak](#the-flatpak). |
| Coldplate AppImage | `--install-udev-rule` installs it from a terminal. It asks through `pkexec`, else `sudo`. It copies the rule out first: root cannot read inside the AppImage's mount, which belongs to the user who started it. |
| [Device collector](../collect_devices/README.md) | Open the standalone AppImage outside Flatpak. For missing permissions see [USB access](../README.md#install). A partial report still helps. |
| `coldplatectl` | When it cannot open a device, it says how: the AppImage's `--install-udev-rule`, or else the commands to run in a terminal; from the Flatpak, one outside it. |
| QUADRO and aquaero pages | Name the AppImage's option, or else point to the README. |

| In `70-coldplate.rules` | What it is for |
|---|---|
| The name | It must sort before `73-seat-late.rules`, where udev applies `uaccess`. |
| The first line | The `hidraw` nodes of USB vendor ID `0c70`. |
| The second line | The raw USB device node of the same vendor, for the vendor bulk interface. |

The rule serves only whoever sits at the computer (`uaccess`). A service
without a desktop session, one that keeps running after logout, or one of
another user cannot open the device again after it restarts. For these, let
a group in as well:

```sh
sudo groupadd coldplate
sudo usermod -aG coldplate "$USER"          # then log in again
sudo packaging/udev/install-udev-rule.sh --group coldplate
```

The script adds `GROUP="coldplate", MODE="0660"` to both lines of the
rule; without `--group` the rule stays as it is. Without the source tree,
add the same by hand to both lines of `/etc/udev/rules.d/70-coldplate.rules`.
Source: the note in liquidctl's `extra/linux/generate-uaccess-udev-rules.py`.

## Running alongside other fan programs

CoolerControl, fan2go, fancontrol and liquidctl set an OCTO fan's power
preset by writing its `pwmN` file. Each time, the kernel driver
`aquacomputer_d5next` sends the whole settings report, then the
[save](devices/octo-protocol.md#saving). With `--direct-access`, liquidctl
writes the report itself, without saving.

| What happens | What Coldplate does |
|---|---|
| Another program writes and saves | Two status reports in a row show other saved settings, within about two seconds. Coldplate compares them with the active profile, as after a restart. The event log names the fan programs it finds running. |
| Another program writes without saving | The settings are read again every 5 seconds, so the window shows them. The event log says so, at most once a minute. Its next write changes the status report too; Coldplate then compares as above, and says so once until it writes itself or you answer. |
| The profile is put back | At most three times in ten minutes; then Coldplate asks instead, so two programs do not take turns. Set it on the Service page. |
| Programs it names | `coolercontrold`, `fan2go`, `fancontrol` and `liquidctl` by process name, and programs of your own user holding the OCTO's `hidraw` node. |
| `coldplatectl` writes directly to a device other than the OCTO | It first names these programs, and those holding that device. That can be the service, which monitors aquaero and QUADRO nodes. From the Flatpak it says that programs outside cannot be seen. Before an aquaero's `set` or `speed`, when it names a fan program or runs from the Flatpak, it adds that a write to the driver's `pwm` files changes a controller preset, which may drive several outputs. It never refuses for them. |
| Another program sets a QUADRO, D5 NEXT or aquaero fan through the driver | The service writes to one OCTO and to the selected QUADRO, D5 NEXT or aquaero. On a QUADRO or D5 NEXT the driver's `pwmN` also sets output N's power preset, with the same save as on the OCTO. On the OCTO, QUADRO and D5 NEXT the preset acts only in power-preset mode, and the out-of-tree driver's `pwmN_enable` sets the mode. On a D5 NEXT `pwm1` is the pump and `pwm2` the fan. On an aquaero the driver's `pwmN` is preset N, not output N, and whether a write lasts through a power cut is open. From the driver's source, not seen on a device: a write changes every output on preset N and can move output N onto it ([the aquaero's protocol page](devices/aquaero-protocol.md#controllers-and-presets)). `probe` says so when it finds a fan program and an aquaero chip. Also from the source: on an aquaero the out-of-tree driver's `pwmN_mode` sets output N's DC or PWM. It reads DC with speed regulation as PWM, and any write to it clears speed regulation. |
| An aquaero controller follows a software sensor | Coldplate sends no values to an aquaero's software sensors. Check the sensor’s fallback and timeout under **Controllers**. After the timeout the controller follows that fallback. A matching reading alone cannot tell you whether the timeout has passed. In [issue #144](devices/aquaero-protocol.md#compared-with-the-manufacturers-software-issue-144) fans then ran at 100 %, held their minimum or stopped. |
| An aquaero is connected too | An OCTO or D5 NEXT linked to it by aquabus is controlled by the aquaero; what is written over USB then has no effect on its outputs (the maker's product page). The event log says so. `coldplatectl` warns before an OCTO's `set`, `restore --apply` and `override`. `probe` names an OCTO or D5 NEXT next to an aquaero. Nothing is refused. The QUADRO is in [its protocol page](devices/quadro-protocol.md#aquabus). |
| `sensors` does not show a device | `coldplatectl probe` says whether the driver is loaded, in-tree or out-of-tree. It lists each device's hwmon chips, their `pwm` files and what those set. For each device it names the Linux release that added it to the driver, and says when the running kernel is older ([table](#devices-by-linux-release)). |
| An aquaero has no node, and `sensors` does not show it | Since Linux 7.3.5, 6.18.64, 6.12.118 and 6.6.163 the driver turns down some aquaero units' sensor interface. The fix, commit 0fa2474dd3d0, is in Linux 7.4-rc5; a stable release has it once its changelog names that commit. `probe` names three ways out, each set up on the host, not in the Flatpak: an earlier kernel; the [out-of-tree driver](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon), which under Secure Boot loads only with an enrolled signing key, else fails with "Key was rejected by service" ([hwmon issue 111](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/issues/111)); or no driver at all. For the last, run `sudo modprobe -r aquacomputer_d5next`; the line `blacklist aquacomputer_d5next` in a file in `/etc/modprobe.d` keeps it out after a replug or a restart. Linux's generic HID driver then takes the aquaero, and Coldplate reads interface 2 as before. From the kernel's source, not tried on an aquaero. While the driver is out, no Aqua Computer device has `pwm` files, and their readings are gone from `sensors` and from this computer's sensors in Coldplate, and so from the pages, logs and automation that use them. Not where a fan program drives the `pwm` files. `sudo modprobe aquacomputer_d5next` and removing the line bring it back. |
| `sensors` shows temperatures named "Virtual sensor N" | These are the device's software sensors, which Coldplate feeds on an OCTO. The driver shows each value as 0.01 °C, whatever its unit: a software sensor fed 45 W shows 0.45 °C. Only a temperature shows in its own unit. Source: `aqc_raw_event` in the kernel's `aquacomputer_d5next.c`. |
| A monitor shows the driver's `pwmN`, `tempN_offset` or `fanN_pulses` | Each read of one of these files makes the driver fetch the whole settings report from the device. With the out-of-tree driver, more files do too, among them `pwmN_enable`, the curve files and an aquaero's `fanN_min` and `fanN_max`. The driver spaces these fetches only from its own last report, not from Coldplate's: 200 ms on an aquaero, D5 NEXT, OCTO or QUADRO, none on a farbwerk 360. A program that polls them adds control traffic beside Coldplate's. Coldplate reads only readings (`*_input`) and labels, which never fetch the settings report. Source: `aqc_read` in `aquacomputer_d5next.c`. |
| The device refuses every control report | Coldplate's reads and writes keep failing, for example with "Broken pipe" (EPIPE); the driver's files fail with "No data available". Stop every other program that writes to it. Then switch the device's power off and on again. Whether unplugging its USB cable is enough is not known. Reported for an OCTO set about 18 times a second through the driver ([hwmon issue 82](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/issues/82)). |
| The kernel log shows "UBSAN: array-index-out-of-bounds" in `aquacomputer_d5next.c`, "index 8 is out of range" | Nothing: it comes from the kernel driver with an OCTO, on a kernel built with UBSAN. The driver stores the OCTO's flow one place past its eight fan speeds; its author says what that overwrites is unused on the OCTO. The fault is in kernels from 6.10; 6.11.11, 6.12.2 and 6.13 have the fix ([issue 100](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/issues/100)). |

Let one program own each device. A program that sets a fan every second
through the driver also sends a save every second. Readings through the
driver, as `sensors` shows them, keep working beside Coldplate. Source:
`aqc_send_ctrl_data` in the kernel's `aquacomputer_d5next.c`, and
`aquacomputer.py` in liquidctl.

### Devices by Linux release

| Device | Added to the in-tree driver in | Later |
|---|---|---|
| D5 NEXT | Linux 5.15 | `pwm` files in 6.0 |
| farbwerk 360 | 5.18 | |
| farbwerk | 5.19 | |
| OCTO | 5.19 | flow sensor in 6.10 |
| QUADRO | 6.0 | On 6.0 itself a `pwm` write changes the fan's mode byte ([protocol page](devices/quadro-protocol.md#per-channel-controller)); fixed in 6.0.1 and 6.1 |
| high flow NEXT | 6.1 | |
| aquaero 5 and 6 | 6.3 | `pwm` files in 6.4 |
| aquastream ULTIMATE, poweradjust 3 | 6.3 | |
| aquastream XT | 6.4 | |
| LEAKSHIELD | 6.5 | |
| high flow USB, MPS | 6.7 | |
| aquaero 4, aquaduct, tubemeter, multiswitch and VISION | not in it | |
| Any | | A distribution may leave the driver out, or bring a device to an earlier release. Source: the history of `drivers/hwmon/aquacomputer_d5next.c` in Linux |

## The service

- The kernel's `aquacomputer_d5next` driver keeps working, so `sensors`
  still shows the readings.
- Fans follow their curves on the device. The service is needed only for
  software sensors, data logs and output actions. If it stops, the device
  drops software sensor values after 15 seconds. Fans that follow them go
  to fallback power. After power-on or waking the device has no software
  sensor values until the service sends them again. So set fallback power
  no lower than the loop can bear, on the fan page or with
  `coldplatectl set fan3.fallback-power=100`.
- The window starts the service if none runs, and the service brings the
  tray icon. To start it at login, use "Start the service when I log in" on
  the Service page, or [the systemd unit](#the-systemd-unit). "Open the
  window when I log in" in Settings starts both at login.
- If a part of the service fails, the whole service stops. Only the
  systemd unit starts it again, and only there does a 30-second hang
  count as a failure. After 5 failures in 5 minutes it gives up. Otherwise
  open the window to start it.
- When the computer goes to sleep, the service tells the device at once to
  keep settings it has just written. After waking it checks the device's
  settings as after any restart. Output actions that alert wait a while
  then and after each service start (15 s, the alert delay on the Service
  page); see [automation-behaviour.md](automation-behaviour.md).

| How the service ended | What Coldplate does |
|---|---|
| Stopped: Quit, `systemctl --user stop`, SIGTERM, SIGINT, or SIGHUP from a closed terminal | Tells the device to keep its settings and notes the stop in the event log |
| Otherwise, in the same boot: a crash, a hang, SIGKILL | At its next start, an event log line and a notification: fans that follow computer values may have run at their fallback power meanwhile |
| Otherwise, before the computer last went off | At its next start, an event log line |

| If Coldplate cannot read its state | What to do |
|---|---|
| Lost access or damaged file | Restore access or a good copy of `state/state.json` and choose **Read Again**. Sensor feeds continue. OCTO settings and names, automatic profile restoration and guarded shutdowns and restarts wait |
| No usable copy | **Reset State** keeps up to three damaged copies. A reset loses saved inputs, the selected profile, the shutdown count and pending questions |
| After a reset | Use **Review Alarms** to check which OCTO alarms are still on. Once you allow saves, turn any missing alarm back on before making other changes |

| A fan that follows a flow, a speed or a percentage | How |
|---|---|
| Turn the value into degrees | A virtual sensor with a Table block, given the unit °C |
| Send it to the device | Choose that virtual sensor for a software sensor on the Sensors page |
| Follow it | Choose that software sensor as the fan's source |
| While the service does not run | The fan gets its fallback power, as above |

| Files | Where |
|---|---|
| Settings, automation, accounts, pages and charts | `Coldplate/settings` in your documents folder |
| A save was interrupted | Start this version again before switching to an older one. It undoes unfinished changes. If recovery fails, leave the hidden folders in place, correct the file error and restart. |
| Profiles, and each device's settings as first found | `Coldplate/profiles` and `Coldplate/baselines` |
| Data logs and event logs | `Coldplate/logs` and `Coldplate/events` |
| The Flatpak | The same folder, so the AppImage and the Flatpak share everything. Without the permission to reach it, its own folders under `~/.var/app/io.github.sknowledge1.Coldplate`; Settings shows the command that allows it. |
| Files of a version that kept them in `~/.config/coldplate` and `~/.local/share/coldplate`, as a Flatpak under `~/.var/app/io.github.sknowledge1.Coldplate` | Moved into the folder at the first start, then removed there. If one cannot be removed, the folder's copy is used, the event log names it, and each start tries again. If a file there changes meanwhile, as when a version from before saves there, all that is left there goes to `Coldplate/kept` first. If the removal fails again then, the event log names only what cannot be removed. An automatic export that wrote to `exports` there writes to `Coldplate/exports` from then on. A notification says so and the event log names the file. Point a program that reads the file at the new one. A version from before then starts without settings. |
| The service of that version still running, as after an update | The window asks it to stop, moves the files once it has and starts the new service. If it stays, a notice names the commands that end it. The window then goes on by itself; the Flatpak's command ends the window too, so start it again. |
| The AppImage and the Flatpak both installed | The settings of the one you keep move into the folder. What the other had goes to `Coldplate/kept`, unchanged, once it is used; Settings has a button that opens it. |
| An older version used settings a newer one had saved | The newer version offers once to bring them back. Both sets stay either way, one of them in `Coldplate/kept`. |
| The folder is missing | Coldplate waits for it and leaves the device alone. The window says how to start without settings. |
| Last used on another computer | The window asks before they are used here. Until then the service leaves the device alone. |
| A program that syncs or backs up the documents folder | Carries the passwords and the Home Assistant key in `accounts.json` with it. |

E-mail and MQTT passwords are stored as typed in `accounts.json`. Only its
owner can read the file, so anyone who can read that user's files can too.

Hotkeys belong to the desktop. List them on the Hotkeys page, press "Ask
the desktop for these keys" and confirm once. Change them later in the
desktop's shortcut settings. Where a desktop cannot be asked, bind
`coldplate --hotkey "NAME"` or `coldplate --switch-profile N` by hand; the
page shows the commands. Hotkeys that show desktop pages need the window
open.

| Keys from a device | What is known |
|---|---|
| Interfaces | Each device's interfaces are listed in its protocol page: [OCTO](devices/octo-protocol.md#interfaces), [aquaero](devices/aquaero-protocol.md#interfaces), [LEAKSHIELD](devices/leakshield-protocol.md#interfaces). A system control interface can carry the power and sleep keys. Whether a device sends any key is not known. |
| Coldplate | It opens no keyboard or system control interface, so it neither sends nor stops such keys. The desktop's power settings decide what a power key does. |

### The systemd unit

| `packaging/systemd/coldplated.service` | How |
|---|---|
| Install it for one user | Copy it to `~/.config/systemd/user/`, then run `systemctl --user enable --now coldplated`. |
| The Service page's switch | Use it or the unit, not both. |
| `ExecStart` | It assumes `coldplated` is on the `PATH`. For the AppImage, change it to `ExecStart=/path/to/Coldplate-x86_64.AppImage coldplated run`. |
| The Flatpak | It cannot reach the notify socket. Delete `WatchdogSec`, set `Type=simple` and `ExecStart=flatpak run --command=coldplated io.github.sknowledge1.Coldplate run`. A hang then does not count as a failure. |

## Web page

| Part | How it works |
|---|---|
| Switching it on | "Serve the web page in this network" on the Remote page. Nothing is installed on the phone, and no account or cloud service is used. |
| Opening it | Scan the code on the Remote page with a phone. It holds the address and the password. Or type both into a browser; they stand beside the code. The browser keeps the password. |
| What it shows | The values, live, and the settings of the window's Sensors, Fans, Profiles and Global Profiles pages. Temperatures are in °C. |
| What it changes | What those pages change in the window, pump outputs included, with the window's warnings and questions. Of a global profile: its name, its colour and the device profile it loads. Rules, hotkeys and other actions stay in the window. |
| Who reaches it | Computers with an address of a private network: 10.x, 172.16 to 172.31, 192.168.x and 169.254.x. All others are refused. |
| Password | Coldplate makes it: 16 letters and digits. "New Password" makes another and ends the access of everything that has the old one. It is kept as typed in `accounts.json`. It is never sent over the network: the page signs each request with it. |
| Port | 3184 unless changed, never below 1024. |
| Firewall | Where firewalld keeps the port shut, the Remote page says so. "Open the Port" lets it in and keeps it open; the system may ask for the administrator's password first. With ufw switched on the button does the same. With another firewall, let TCP in on the port yourself. A Flatpak cannot see ufw, and without the permission for firewalld it only names the port. |
| No encryption | The page is plain HTTP. Others in the network can read the values it shows, but not the password. Someone who can change the traffic on its way could still take the page over. Use it only in a network you trust. |

## Home Assistant

`coldplatectl homeassistant status` shows access and recent readings.

| Part | How it works |
|---|---|
| Switching it on | "Answer Home Assistant in this network" in the Home Assistant group on the Remote page. Home Assistant can then read values, alarms and profiles. All other permissions start off. |
| The integration | Install [Coldplate for Home Assistant](https://github.com/sknowledge1/Coldplate_HA). The web page can stay off. |
| Pairing | "Copy the Pairing String" and paste it into the integration. "Show" shows it for a minute. The string holds the address, the port and the key. |
| Who reaches it | Home Assistant on this computer, or in the network of its Ethernet or Wi-Fi. "Answer Home Assistant in other private networks too" also lets in other private addresses, as for the web page. |
| Key | Coldplate makes it, one per computer. "New Key" makes another; pair again then. It is kept in clear in `accounts.json`. |
| Find the PC | "Announce Coldplate on this network" lets Home Assistant find it. Allow mDNS on UDP port 5353 on the LAN only. In a Flatpak too, change the firewall on the host. |
| Permissions | Anyone with the key gets the same access. Use "New Key" before adding permissions if someone else has the key. |
| Change a profile | Turn on "Allow changes to selected profiles and inputs". Mark each global profile. Leave automatic choice off. Changes last until the next switch. The start profile stays the same. |
| Change an input | Mark the input under the same switch. Unmarking leaves the value in place. Use the button below it to return to its startup value. |
| Room temperature | Turn on "Accept readings from Home Assistant". Add a reading in °C. In Home Assistant, add a binding to a room thermometer. Choose the water sensor in Coldplate and make "Water minus room". |
| A missing reading | Its value and the difference go blank when its age runs out. On a software sensor the OCTO can hold the last value for 15 more seconds. Check the fallback power before linking a fan. |
| A refused change | Look in Remote. A link to a pump, a fan that can stop or one with a speed alarm is refused. See [Checks on the PC](home-assistant.md#checks-on-the-pc). |
| Turn it off | Withdraw marks or turn off each permission. Turn off the main switch to close the API and discovery. Check the firewall if the web page is off too. |
| Last heard | The group shows when Home Assistant was last heard, and from where. Nothing else keeps it. |
| Port and firewall | Shared with the web page. Coldplate never listens on a public address. Keep the firewall open only to your LAN. Never forward the port or put it behind a public proxy. |
| No encryption | Plain HTTP: others in the network can read the values. Pair from the local network. What else is not protected: [Home Assistant's API](home-assistant.md#not-protected). |

## The Flatpak

The sandbox changes a few things:

| What | In the Flatpak |
|---|---|
| LEAKSHIELD | Sending needs access to the USB device as well as hidraw. Check the [udev rule](#access-to-the-device) on the host. If the sandbox still blocks USB, use the AppImage. |
| Drive space | Read only for the drive that holds the home folder. |
| Automatic exports | Written to `exports` in Coldplate's folder, or to a folder chosen in the file dialog. |
| Screenshots | Saved in `screenshots` in Coldplate's folder until another folder is chosen in Settings. |
| Black or white icon | Goes to the open window's own icon. A desktop shows that where it chooses to: KDE Plasma does in its window switcher (Alt+Tab). The task bar of KDE Plasma and the application menu keep the copper icon. A copy an older Flatpak put into `~/.local/share/icons/hicolor/scalable/apps` stays until removed by hand. |
| Start at login | Both switches ask the desktop's background portal, which may ask you once. The desktop keeps one login entry, and Coldplate starts from it what is switched on. If the desktop says no or cannot be asked, the switch goes back off, with a note why. |
| Old login entries | Older Flatpaks wrote entries into `~/.config/autostart`, which the Flatpak cannot see. Remove `io.github.sknowledge1.Coldplate.desktop` and `io.github.sknowledge1.Coldplate.Service.desktop` there by hand, then switch on again what should start. |
| Background app | GNOME lists it while its service runs without a window. Its stop button acts as "Quit Coldplate" does: it tells the device to keep its settings, notes it in the event log and closes the window. The entry shows what the service is doing, such as "Controlling the fans and pump · Profile: Normal". KDE Plasma shows the tray icon instead, and lists the app only when there is none. |
| Updates | See [Updates](#updates). |

| Permission in the manifest | What Coldplate uses it for |
|---|---|
| `--socket=wayland`, `--socket=fallback-x11`, `--share=ipc` | The window. |
| `--device=all` | The devices, through `/dev/hidraw*` and their USB device nodes. No narrower Flatpak permission covers hidraw. |
| `--share=network` | E-mail and MQTT actions, the update check and telemetry. The web page and Home Assistant's API, when switched on. |
| `--system-talk-name=org.fedoraproject.FirewallD1` | The window asks whether the web page's port is let in, and opens it when told to. |
| `--socket=pulseaudio` | Output actions that play a sound. Audio analysis records what is played. |
| `--talk-name=org.freedesktop.Notifications` | Notifications. |
| `--system-talk-name=org.freedesktop.login1` | Output actions that shut the computer down, restart or suspend it. The lock that delays sleep. |
| `--talk-name=org.kde.StatusNotifierWatcher` | The tray icon. |
| `--talk-name=org.kde.KWin` | Desktop mode on KDE Plasma hands the compositor a script that keeps the page behind windows. |
| `--filesystem=xdg-documents/Coldplate:create` | Coldplate's folder in the documents folder. |
| `--talk-name=org.freedesktop.Flatpak` | `flatpak-spawn --host`: what is named below, and `logger` for a [system log line](automation-behaviour.md#kinds). |

"Run a command", "Start a systemd unit", rules for a running program and
"Allow Access" reach outside the sandbox through
`--talk-name=org.freedesktop.Flatpak`. "Allow Access" runs `pkexec` there
through `flatpak-spawn --host`. A Flatpak without that permission still
runs, and says so where each is set up:

- "Allow Access" shows the commands to run in a terminal, with a Copy
  button.
- A command runs only inside the sandbox, and a unit does not start.
- Rules for a running program see only Coldplate's own programs.
- The event log notes each time one of them cannot do its job.

To give the permission back:

```sh
flatpak override --user --talk-name=org.freedesktop.Flatpak io.github.sknowledge1.Coldplate
```

## The AppImage and the Flatpak together

Only one Coldplate may run the service and control the device. With both
installed, the window asks once which one to keep using. The answer is kept
in `~/.var/app/io.github.sknowledge1.Coldplate/config/coldplate/package.toml`,
where both can reach it.

- The AppImage sees an installed Flatpak by itself. The Flatpak cannot look
  outside its sandbox: it knows of the AppImage once that has run, and
  shows when and from where.
- The one not chosen starts no service and leaves the device alone. Its
  window names the chosen one and offers "Use this … instead". Its start
  at login ends quietly; its `coldplatectl` reads but refuses changes.
- On a switch, the other one's service tells the device to keep what it
  wrote and stops within a few seconds. This one's service takes over.
- A service never opens the OCTO while another one holds it, chosen or
  not. It says "Coldplate is already running as the AppImage" (or the
  Flatpak) and waits. Meanwhile it runs no automation and writes no
  exports, so nothing happens twice. It takes over once it gets the device.
- To remove the Flatpak: `flatpak uninstall io.github.sknowledge1.Coldplate`.
  To remove the AppImage, delete its file; its window first offers to stop
  starting it at login.

With only one installed, or without that file, none of this applies.

## The command line

`coldplatectl` reads the device directly. Its changes go through the
service while that runs, and directly to the device otherwise. From the
Flatpak, run it as `flatpak run --command=coldplatectl
io.github.sknowledge1.Coldplate`.

| The AppImage, run as | Does |
|---|---|
| `Coldplate-x86_64.AppImage` | Starts the window. |
| `Coldplate-x86_64.AppImage coldplatectl …` | Runs the command-line tool. |
| `Coldplate-x86_64.AppImage coldplated …` | Runs the service. |
| `Coldplate-x86_64.AppImage --install-udev-rule` | Installs the [udev rule](#access-to-the-device). |

```sh
coldplatectl status                       # live readings
coldplatectl get fan1.                    # settings whose name contains "fan1."
coldplatectl set fan8.mode=power-preset fan8.power=40
coldplatectl name fan8="Rear fan"
coldplatectl dump backup/                 # raw reports, for restore
coldplatectl restore backup/feature-03.bin          # lists what would change
coldplatectl restore backup/feature-03.bin --apply  # writes it
coldplatectl probe                        # what every connected device says about itself
coldplatectl record reports.txt --seconds 300       # every report sent, only reads
coldplatectl record --node /dev/hidraw3 --changes   # which bytes change
coldplated sensors                        # what this computer can measure
coldplatectl profile 2                    # global profile 2, as the window does
coldplatectl state-recovery               # review the service state
coldplatectl state-recovery retry         # after repairing the file or restoring access
coldplatectl state-recovery reset         # review a reset. Add --confirm to accept
coldplatectl state-recovery accept-alarms # review the switches. Add --confirm to allow saves
coldplatectl retry-save                   # save the current OCTO settings and names after a failed transfer
coldplatectl alarm-recovery               # review an alarm that may still be off
coldplatectl alarm-recovery switch-on     # or leave-off. Add --confirm to act
coldplatectl input fan-boost=30           # set an input value; without =, print it
coldplatectl hotkey "Quiet"               # what that hotkey does
coldplatectl speed-scale                   # list speed IDs, ranges and peaks
coldplatectl speed-scale octo/fan1/speed   # show one output
coldplatectl speed-scale octo/fan1/speed reset
coldplatectl sound led1=left led1.2=filter10 # inputs 1 and 2 of controller 1
coldplatectl values --json --watch        # every value the service has, each second
coldplatectl service                      # exit 0: runs with the OCTO, 1: without, 2: not running
coldplatectl telemetry status             # also on or off, even with the service stopped
coldplatectl homeassistant on             # also off, new-key, other-networks on|off
coldplatectl homeassistant pairing        # the pairing string, with the key
coldplatectl homeassistant status         # switches, address, port, last heard; no key
```

| Command | What it does |
|---|---|
| `set profile=2` on an OCTO | Changes only the device profile number. Use the Profiles page to load its stored settings |
| `profile`, `input`, `hotkey` | Only through the service, as the window, the tray or a hotkey would. The pump marks do not apply to them |
| `speed-scale ID automatic`, `manual` or `reset` | Needs the service. Use the ID from `speed-scale`. The device's `chart-maximum-speed` setting still sets the manual value. |
| `sound` | Lists OCTO inputs through the service. Choose `none`, `both`, `left`, `right` or `filterN` with an ID from `coldplatectl values`. Shift reuses inputs 1 and 3 of Flash and Slider |
| `values`, `service` | Only read from the service, also while it has no device open |
| `homeassistant` | Only through the service, also while it has no device open. `status` exits with 2 without a service. It cannot see the firewall |
| For other programs | An automatic export in shared memory, or `coldplatectl values --json`. The socket's own messages may change between versions |
| OCTO import on the System page | Review the backup and any warnings. Coldplate checks settings and names together. It keeps the second flow name. If the settings fail, no names are sent |
| Changed OCTO names | Saved at once, including any pending settings. A settings change alone waits 3.8 seconds. With an older service, restart it after updating before importing, restoring or renaming |
| An interrupted import or a save warning | Check both the settings and the names while the service is still running. Retry Save on the System page keeps the current values. It does not repeat the import. If only the settings changed, import again to finish the names |
| `restore --apply` on OCTO, QUADRO, high flow NEXT and farbwerk 360 | Preview with `restore` first. In raw reports, unexplained changes need `--unknown-bytes` unless the file is the device's own dump. This also applies through the service |
| Matching a dump | Keep `input-01.bin` beside the settings file. The saved and live status reports must both be readable for that device, of equal length and with the same nonblank serial number |

Changes take effect at once. `set`, `name` and `restore` also keep them
across power loss unless `--no-save` is given. While the service runs, it
writes and saves the changes, so the window shows them and `--no-save` is
refused. Stop the service to try a change without saving it. `feed`,
`override` and `info` need the service stopped.

`override fan8.input=2` adds 2 K to fan 8's source. Other offsets and
scales stay as they are. Offsets take −100 to 100 K or percentage points.
Scales take 0 to 10.

| Option | What stays on the OCTO |
|---|---|
| No option | The starting values return after ten seconds or on Ctrl+C. Set the time with `--seconds`. Zero sends nothing |
| `--once` | The same, with the change sent once instead of once a second |
| `--keep` | The new values. To reset just fan 8's input offset, use `override fan8.input=0 --once --keep` |
| `override --clear-all` | Zero offsets and scale 1 on all eight fans, and scale 1 on both strips. A protected change stops the whole command |

Check active overrides with `coldplatectl status`, especially after a lost
connection. The service applies its own overrides at start.

| How `coldplatectl` writes | What it keeps first |
|---|---|
| Directly, with `set`, `name`, `copy-effect` or `restore`: to the OCTO with the service stopped, and to every other device | The settings or names report it read, in `before-write` in Coldplate's folder, a folder per device. The newest 20 of each stay. `restore` of the OCTO, QUADRO, high flow NEXT or farbwerk 360 takes a settings copy. A copy that cannot be written stops the change; `--no-keep` writes without one. |
| Through the service | For a QUADRO, high flow NEXT or farbwerk 360, the same raw reports as above. The service keeps a JSON copy of the last settings change for this device and firmware. On a QUADRO it keeps one per profile. On a high flow NEXT it also keeps the last change to names separately. For the OCTO, the service keeps the profiles. |

`set`, `restore --apply` and `override` leave alone the fans Coldplate
takes for pumps, as the fan page shows them. The same goes for fans whose
settings a pump uses. `--force` lifts this. The service marks an unmarked
fan whose name holds "pump" as a pump, so it stays one if the device loses
its names. While the service is stopped, `name` also keeps "pump" in the
name of a pump you did not mark, without `--force`. The marks are read
from `engine.toml` in Coldplate's folder, and from one not moved there yet. Outside the speed signal mode, a
change that acts on the signal output at once needs `--alarm-now`.

Before a change, `coldplatectl` listens for one status report. It sends
nothing to a device that sends none, reports a firmware version below
1000, or sends a shorter report than Coldplate reads. For another
version below 1000, the LEAKSHIELD's `feed` only warns. The reads `get`,
`controllers`, `info`, `dump`, `diff` and `restore` without `--apply` stop on
version 1 alone. `override` refuses an OCTO below firmware 1017.

Keep output from `probe`, `record` and `dump` private. For
[public reports](https://github.com/sknowledge1/Coldplate/issues/68), use the [collector](../collect_devices/README.md).

### Other devices

These commands come from other projects' work, and most of it is untested
on real hardware (see [TESTED.md](../TESTED.md)). Each prints a line saying
so before it writes anything.

```sh
coldplatectl quadro [--serial NUMBER] status|get|set|name|feed|dump|restore
coldplatectl highflow [--serial NUMBER] status|get|set|name|dump|restore|reset-volume
coldplatectl farbwerk [--serial NUMBER] status
coldplatectl farbwerk360 [--serial NUMBER] status|get|set|copy-effect|dump|restore
coldplatectl d5next [--serial NUMBER] status|get|dump  # only reads
coldplatectl d5next --serial NUMBER calibrate OFFSET|previous|original [--apply CODE]
coldplatectl d5next --serial NUMBER fan FIELD=VALUE...|previous|original [--apply CODE --confirm-fan]
coldplatectl d5next --serial NUMBER lighting FIELD=VALUE...|previous|original [--apply CODE]
coldplatectl d5next --serial NUMBER restore FILE --page sensors|fan|rgbpx [--apply CODE] [--confirm-fan]
coldplatectl aquaero status|get|dump [--serial NUMBER]  # readings, output settings or raw reports
coldplatectl aquaero controllers [--serial NUMBER]      # controllers, fan assignments, presets and software sensor settings
coldplatectl aquaero point-temperature --serial NUMBER CURVE POINT CELSIUS|previous [--apply CODE --confirm-fan]
coldplatectl aquaero point --serial NUMBER CURVE POINT PERCENT|previous [--apply CODE --confirm-fan]
coldplatectl aquaero shared-point-temperature --serial NUMBER CURVE POINT CELSIUS|previous [--apply CODE --confirm-fans]
coldplatectl aquaero shared-point --serial NUMBER CURVE POINT PERCENT|previous [--apply CODE --confirm-fans]
coldplatectl aquaero target --serial NUMBER PID CELSIUS|previous [--apply CODE --confirm-fan]
coldplatectl aquaero shared-target --serial NUMBER PID CELSIUS|previous [--apply CODE --confirm-fans]
coldplatectl aquaero assign-preset --serial NUMBER OUTPUT PRESET|previous [--apply CODE --confirm-fan]
coldplatectl aquaero assign-shared-preset --serial NUMBER OUTPUT PRESET|previous [--apply CODE --confirm-fans]
coldplatectl aquaero preset --serial NUMBER PRESET PERCENT|previous [--apply CODE --confirm-fan]
coldplatectl aquaero shared-preset --serial NUMBER PRESET PERCENT|previous [--apply CODE --confirm-fans]
coldplatectl aquaero set|speed               # choose PWM or DC, or request a speed
coldplatectl aquastream-ultimate [--serial NUMBER] status
coldplatectl aquastream-xt [--serial NUMBER] status
coldplatectl poweradjust3 [--serial NUMBER] status
coldplatectl highflow-usb [--serial NUMBER] status
coldplatectl leakshield [--serial NUMBER] status|feed|live
```

| Device | Safety |
|---|---|
| QUADRO, D5 NEXT, both aquastream models, poweradjust 3, high flow USB, mps flow, high flow NEXT, farbwerk, farbwerk 360 and LEAKSHIELD | With several of one model, give `--serial NUMBER` before the command. Find the number on the QUADRO System page or under Device Details for the others. The selection in the window is separate. |
| QUADRO feeds | `quadro feed` lists saved sources. Preview with `quadro --serial NUMBER feed soft1=ID`. Use a temperature ID from `coldplatectl values` or `off` to stop, even while unplugged. Add `--scale` and `--offset` to adjust the value. Apply with `--apply`. Requires service protocol 11. |
| QUADRO lighting | `quadro get rgbpx` lists effects and available settings. For example, `quadro set rgbpx.strips=on rgbpx.brightness=128` sets half brightness. The first LED is 0 in `rgbpx.led1.first-led` and 1 in the window. See [colour values and limits](devices/quadro-protocol.md#rgbpx). Without a save the strip may keep its old colours. |
| QUADRO address | Check the bus and dependent outputs first. Read the address with `quadro get aquabus.address`. Use `quadro set aquabus.address=29` to change 28 to 29. To reverse it, set 28. Change the address separately from other settings. |
| QUADRO backups | `quadro dump` saves names separately. It adds `quadro-settings.json` when it recognises the reports. Settings backups leave names alone. `quadro restore` accepts this file, a backup from System or a raw settings report. Only a raw report allows `--file-address` or `--unknown-bytes`. To change the address with `--file-address`, everything else must match. Restore other settings separately first. |
| QUADRO writes | With USB monitoring on, `set` uses the service from protocol 9 for fans and calibration, 12 for lighting and 45 for the aquabus address. Names use protocol 10. Both open the device directly with an older service, with monitoring off, without a service or with `--no-keep`. File restores and `set --no-save` always open it directly. All take the same device lock. |
| QUADRO | Any output may drive a pump. So `set` and `restore` refuse a minimum, maximum or fallback power, a power preset or a curve point below 20 %, and switching off "hold minimum power", unless `--force` is given. The limit refers to power. Calibration checks the active settings of outputs using the input, including followers. Restore keeps the device’s aquabus address by default. |
| high flow NEXT | With `set` or a raw restore, changing a standby trigger, alarm monitoring in standby or the signal output needs `--force`. So does exceeding 500 mA or accepting an immediate alarm risk. Read the warnings and check the wiring first. |
| high flow NEXT readings | `highflow status` reads the meter directly and shows a second flow value when it differs. `values` lists both under `host/highflow-next/` when the service reads the meter. An older client can omit the conductivity unit. |
| high flow NEXT volume counter | `highflow reset-volume` shows the three counts. Choose the meter with `--serial` if several are connected. Add `--yes` to reset it. Water can keep flowing, so the first report may already show impulses. |
| high flow NEXT USB current | `highflow set system.usb-over-limit=off system.usb-current=500` returns both settings to their defaults. If the meter holds unsupported values, this is the only pair that can replace them. The window leaves them alone. A raw restore also checks both values, even with `--force`. |
| high flow NEXT address | `highflow set system.aquabus-address=59` changes the address directly. Check that the address is free first. A raw restore can change it too. Both addresses must be in range. Preview the file first. |
| high flow NEXT backups | `highflow dump FOLDER` saves the raw reports and `highflow-settings.json`. Preview this file or a backup from Device Details with `highflow restore FILE`. Choose one page with `--page sensors`, `display`, `alarms`, `standby`, `rgbpx` or `names`. Add `--apply` to write it. Names always save. |
| high flow NEXT alarms and standby in a backup | Check the signal wiring and alarm actions before adding `--force`. A missing reading or an alarm that would fire at once still blocks the change. Both flow readings must meet the lower limit when the flow alarm needs checking. Only a raw settings report accepts `--unknown-bytes`. |
| high flow NEXT lighting | `highflow get rgbpx` lists the settings. The first LED is 0 on the command line and 1 in the window. `rgbpx.led1.source` accepts `none`, `flow`, `internal-temperature`, `external-temperature`, `conductivity`, `water-quality` or `power`. See the [meter’s LED settings](devices/highflow-protocol.md#rgbpx). |
| farbwerk USB | `farbwerk status` listens for the four temperatures, RGB levels and firmware. For the 360, use `farbwerk360`. |
| farbwerk 360 | `farbwerk360 status` checks the serial number and running firmware before showing readings. `farbwerk360 get rgbpx` lists the settings. In `get` and `set`, the first output and LED are 0. The window counts from 1. See the [effect parameters](devices/farbwerk360-protocol.md#effects). |
| farbwerk 360 effect copy | `farbwerk360 copy-effect 4 1` previews a copy from controller 4 to controller 1. Controller numbers run from 1 to 20. The preview labels outputs as in the window. Add `--apply` to read the current settings again and write directly. Use `--no-save` to skip the save. |
| farbwerk 360 backups | `farbwerk360 dump FOLDER` saves the raw reports and `farbwerk360-settings.json`. Preview this file or one from Device Details with `farbwerk360 restore FILE`. Choose `--page sensors` or `--page rgbpx`. Add `--apply` to write that page. A raw `feature-03.bin` restores the whole report. |
| farbwerk 360 offsets | `farbwerk360 get sensor` lists the four offsets in °C. Use `farbwerk360 set sensor1.offset=-0.25` to change just the first. To change an offset with `set` or `restore`, the old and new values must both be within ±15 °C. |
| D5 NEXT lighting | Use `d5next --serial NUMBER get lighting` to read. Preview with `d5next --serial NUMBER lighting enabled=on effect=single-colour colour=0099FF brightness=128`. An explicit brightness wins over the colour. For a restore, replace the fields with `previous` or `original`. Repeat with `--apply CODE` to save. |
| D5 NEXT fan | Preview with `d5next --serial NUMBER fan mode=power-preset power=65`. See `d5next fan --help` for the other fields. Use `previous` or `original` alone in place of the fields to review a restore. Only for a fan, repeat with `--apply CODE --confirm-fan`. The service backs up and checks the result. |
| D5 NEXT calibration | Use `d5next --serial NUMBER calibrate -0.25` to preview a correction of −0.25 °C. Use `previous` or `original` in place of the number to preview a restore. Repeat with `--apply CODE` from the preview to back up, save and read back. This needs service protocol 27. |
| high flow USB and mps flow | `highflow-usb` checks the meter name and serial before requesting status. For a generic MPS, use `values` to see what Linux supplies. The separate `highflow` command is for high flow NEXT. |
| aquastream XT and poweradjust 3 | `status` requests one USB reading. It checks the serial and firmware and discards the device key. It reads no settings. |
| aquastream ULTIMATE | `status` waits for a USB report. It checks the serial and firmware. It sends nothing to the pump. |
| D5 NEXT | `status` prints readings. `get` lists settings. `dump FOLDER` saves both reports. When Coldplate can verify the pump and the settings, it adds `d5next-settings.json`. A serial mismatch with USB stops the read. |
| D5 NEXT backups | Use a new folder for each dump. Preview the JSON file or a backup from Device Details with `d5next --serial NUMBER restore FILE --page sensors`. Use `fan` or `rgbpx` for the other pages. Repeat with `--apply CODE` to save. The fan also needs `--confirm-fan`. Restoring needs service protocol 29. |
| Choosing an aquaero | With several aquaeros, add the USB serial number from Device Details after the command. For example, use `coldplatectl aquaero status --serial NUMBER`. The choice lasts for one read. It leaves the window and service on their current controller. A missing or shared number cannot select a device. |
| aquaero curve points | Choose a curve from 1 to 4. Points 2 to 15 accept either field. Point 16 accepts only temperature and needs service protocol 39. For one fan give a percentage with `point` (service protocol 34) or a temperature in °C with `point-temperature` (35). For two to four fans use `shared-point` or `shared-point-temperature` (38). |
| aquaero fan assignments | Use `assign-preset` for one local DC or PWM fan that uses its preset alone. Choose output 1 to 4 and an unused preset from 1 to 32. For example, `aquaero assign-preset --serial NUMBER 4 2` previews moving fan 4 to preset 2. Use `4 previous` to review undo. Requires service protocol 40. |
| aquaero shared assignments | Use `assign-shared-preset` when another local fan uses either preset. For example, `aquaero assign-shared-preset --serial NUMBER 4 2` previews moving fan 4 to preset 2. Compare the two groups before and after the move. Use `4 previous` with the same command to review undo. Requires service protocol 41. |
| aquaero targets and presets | For a PID target give its number from 1 to 8 and a temperature in °C. For a preset give its number from 1 to 32 and a percentage. For one fan use `target` (protocol 33) or `preset` (32). For two to four fans use `shared-target` (37) or `shared-preset` (36). |
| Reviewing an aquaero controller change | Controller and fan numbers can differ. Use up to two decimal places or enter `previous` to review undo. Check the wiring, limits and proposed value for every listed fan. To apply, repeat with the printed code and `--confirm-fan` for one fan or `--confirm-fans` for several. A reconnect or changed settings require a new review. |
| Direct aquaero changes | `set` and `speed` require exactly one connected aquaero 5 or 6. Neither accepts `--serial`. `set` does not make a backup for Undo Fan. Use `--no-save` to skip the save command. Switching an output to DC needs `--force`, since a pump or fan that needs PWM can stop. `speed` needs `--unrecorded`, since Coldplate has no recording of the command. Below 100 % it also needs `--force`: an output may drive a pump. |
| LEAKSHIELD pressure | `leakshield status` includes the four USB diagnostics. The corrected reading is still called Pressure. |
| LEAKSHIELD live readings | `leakshield --serial NUMBER live` lists the sources and shows the last send. Preview with `live --pump ID --flow ID` or just one source. Add `--apply` to start. Use `live --stop --apply` to stop. This needs service protocol 25 and a reported firmware of 1000 or later. |
| LEAKSHIELD by hand | `feed` sends pump speed and flow. It needs a unique USB serial number that matches the status report. Coldplate cannot check the values against the pump. Give the pump's real speed. A speed below 1000 rpm needs `--force`. |

Settings these commands do not cover are set in the manufacturer's
software, on Windows or in a virtual machine the device is passed to. While
it is passed through, Linux and Coldplate do not see it.

The protocol notes are in `docs/devices/quadro-protocol.md`,
`docs/devices/highflow-protocol.md`, `docs/devices/farbwerk360-protocol.md`,
`docs/devices/farbwerk-usb-protocol.md`,
`docs/devices/d5next-protocol.md`, `docs/devices/aquastream-protocol.md`,
`docs/devices/aquastream-xt-protocol.md`, `docs/devices/poweradjust3-protocol.md`,
`docs/devices/highflow-usb-protocol.md`,
`docs/devices/aquaero-protocol.md` and
`docs/devices/leakshield-protocol.md`.
