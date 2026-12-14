# Coldplate user guide

[Install Coldplate](../README.md#install) or try `coldplate --demo`
with a made-up device. Check [what has been tested](../TESTED.md)
before changing real hardware. Update the service and window together.

**A wrong setting can stop a pump.** Trace the wiring and mark pump
outputs on Fans. Unmarking one asks first. Renaming a pump away from
“pump” marks it, so it stays protected. Set safe minimum and
fallback power separately.
For OCTO curves and targets, use **Never go below the minimum**.
Presets and fallback ignore that minimum. At 0 % some pumps stop
and others run at full speed.

## Access to the device

Choose **Allow Access** or install the [udev rule](../README.md#install)
on the host. The AppImage accepts `--install-udev-rule`.
If access still fails, replug the device and check `coldplatectl probe`.
Keep probe output, recordings, backups and logs private.

Keep `70-coldplate.rules` ahead of `73-seat-late.rules`. It grants the
active desktop user access to the vendor's hidraw and USB nodes.

If the service runs after logout, grant group access from the source
tree. Run these commands as the service user. Then log in again.

```sh
sudo groupadd coldplate
sudo usermod -aG coldplate "$USER"
sudo packaging/udev/install-udev-rule.sh --group coldplate
```

| Controller | Which device is in use |
|---|---|
| OCTO | The service remembers the primary OCTO across restarts. On first use it picks a single verified controller. On upgrade it follows a single known serial. If it cannot save that first choice, it keeps controlling the same OCTO and retries. If the choice is unclear, open **Service** or run `coldplatectl octo`. Direct writes need a single OCTO. |
| aquaero 5 or 6 | Monitor several controllers at once. Each needs a unique serial and USB interface 2. Coded readings go blank when that unit stops reporting. Edits and the folder without a code follow the lowest serial with a node on interface 2. Unplugging a unit can change that choice. A blank or ambiguous serial there blocks both. Update the window first. Older windows can misread differences in °F. |
| Other devices | Match the sidebar code under **This computer** for pages, logs and automation. Linux readings under **Mainboard** have separate IDs. Without a serial, a page can follow the USB port. |

## Running alongside other fan programs

**Give one program control of each device.** Driver readings can coexist
with Coldplate. Another writer can overwrite a whole settings report
and save on every change. Warnings about other programs do not block
writes. Flatpak can miss host programs.

| Symptom | Check |
|---|---|
| Settings change by themselves | Check the event log for other writers. The service checks OCTO settings every 5 s and compares unexpected saved changes with the profile. |
| aquaero aquabus pumps | Under **Sensors** → **Aquabus Pumps**, check speed, voltage and current by slot. Zero is a reading. Missing values can leave gaps in a log. The slot number identifies a connection on the aquaero. A pump connected by USB has separate readings. |
| aquaero raw outputs | **Outputs** → **Raw Output Readings** and `coldplatectl aquaero status --serial NUMBER` show three LED channels, the relay and two power outputs. The numbers follow the USB report. Physical order, units and relay polarity are unconfirmed. These readings cannot feed software sensors or OCTO overrides directly. |
| aquastream ULTIMATE fan readings | **Sensors** → **USB Readings** and `coldplatectl aquastream-ultimate status` show raw torque and output. Their units are unknown. Check fan speed to see if the fan is turning. The two raw numbers cannot directly feed software sensors or OCTO overrides. |
| USB settings have no effect | An aquaero on aquabus can control OCTO, QUADRO or D5 NEXT outputs. Check assignments before changing any bus address. USB cannot tell which address is free. When live readings match, the QUADRO pages and the aquaero's fan rows name the [matching fans](devices/quadro-protocol.md#aquabus). |
| Linux fan controls | On D5 NEXT, `pwm1` is the pump. On aquaero, `pwmN` changes preset N, potentially affecting several fans and moving output N onto it. A driver mode change can clear speed regulation. |
| Missing aquaero in `sensors` and Coldplate | Check the kernel and driver advice in `coldplatectl probe` on the host. Removing the driver removes readings and fan controls for all its devices. Never do this if cooling depends on them. |
| Repeated “Broken pipe” | Secure cooling first. Stop competing writers. The device may need a full power cycle. |

## The service

Opening the window starts `coldplated`. Closing it leaves the service,
feeds and automation running. **Quit Coldplate** in the tray stops both.
Without a tray, use **Service → Stop**. Enable login startup under
**Service**. An OCTO can start with old settings after power loss.

| Event | What to expect |
|---|---|
| Service stops | Device curves continue. OCTO software readings expire 15 s after the last valid value. Fans then use fallback power. New readings are needed after power-up. Overrides can stay at their last values. Logs and actions stop. |
| Crash or hang | Check cooling and reopen the window. Only the systemd unit restarts failures automatically. It treats a 30 s hang as failure and gives up after five failures in five minutes. Check the event log at restart. |
| Sleep or normal stop | The service requests pending saves. On wake it checks the OCTO again. [Alert delays](automation-behaviour.md#after-a-service-start-or-waking) apply on wake and startup. |
| Start in Safe Mode | Hardware monitoring, automation and audio and video analysis stay off across starts. Re-enable each separately after checking fallback power. Ending safe mode alone leaves them off. |

### The systemd unit

Use the login switch or the [user unit](../packaging/systemd/coldplated.service).
Enabling both can start competing services. Copy the unit into
`~/.config/systemd/user/`, adjust it for the package, then run
`systemctl --user enable --now coldplated`.

| Package | Unit settings |
|---|---|
| Native | Keep `coldplated` on the service's `PATH`. |
| AppImage | Set `ExecStart=/path/to/Coldplate-x86_64.AppImage coldplated run`. |
| Flatpak | Set `ExecStart=flatpak run --command=coldplated io.github.sknowledge1.Coldplate run` and `Type=simple`. Remove `WatchdogSec`. The sandbox blocks notifications, so hangs cannot trigger restarts. |

### Choosing an OCTO

| OCTO choice | Steps |
|---|---|
| Two or more | Choose the primary OCTO first. Under **Service**, find another serial and choose **Open Separately**. A new window controls that OCTO. It has its own settings, profiles, overrides, sensor feeds and backups. Other devices and login settings stay in the main window. |
| Return later | Closing a window leaves control running. Open the same serial again to return. The main service starts these OCTOs again when connected, except in safe mode or with `--octo`. Use a different port for each web server. |
| Stop one | Choose **Stop** on that OCTO’s **Service** page. This also stops it starting again. To use it as the primary OCTO, finish any alarm recovery there first. Stopping the main service stops them all. |
| Replacement | Check pump wiring on the replacement. On **Service**, choose **Use This OCTO**. If the old OCTO is still open, the service first sets its overrides back to neutral. The question names outputs whose reset reaches a pump; such a pump can run slower. It names outputs fed sensor values from here; 15 s later they take their fallback, and 0 stops a pump. Below firmware 1017 the switch resets nothing. **Service** then says whether the old OCTO confirmed the reset. An unconfirmed reset still switches. A disconnected OCTO keeps its overrides until replaced or restarted. Choosing it again puts back the overrides set up in Coldplate. Overrides, sensor values and future profile actions without a serial follow the new OCTO. A disabled alarm stays with its original OCTO. Reconnect that unit to recover it. Repeat with the original to go back. |
| Terminal | Run `coldplatectl octo remember SERIAL` with the replacement connected and no OCTO open. With an OCTO open, use **Service**. Use the confirmation command from the preview, including any settings code. Two units with the same serial cannot be told apart if only one is present. |
| Service start | `--octo SERIAL` locks the choice for one run. A conflict with a saved or uniquely known serial pauses OCTO control. Remove the option and choose again. |

### Restart and recovery

The window clears unfinished OCTO edits on reconnect. Check the settings
before retrying. Reopen older windows to edit the reconnected OCTO.

After an OCTO restart the service rereads settings and names and resends
overrides and software readings. A pending save resumes only if both
reports still match.

| If you see | What to do |
|---|---|
| Settings differ from the active profile | Check pumps and alarms. **Keep** leaves the device as found. **Put profile back** replaces its settings. Choosing the active profile while asked also writes it back. The question survives a restart. Without the window, use `coldplatectl settings-recovery`. |
| Repeated changes | Under **Service**, choose whether to ask, restore or do nothing. After three automatic restores in ten minutes Coldplate asks. Automatic loads and restores can operate the signal output immediately. |
| An alarm may still be off | **Forget** briefly disables an alarm. Check the warning or `coldplatectl alarm-recovery`. Review **Switch On** or **Leave Off** before confirming. Leaving it off can hide a cooling failure. Settings, names, profiles and saves wait. Sensor feeds continue. |
| Unreadable state | Restore access or a good `state/state.json` and choose **Read Again**. OCTO writes, automatic restoration and guarded shutdowns and restarts wait. Sensor feeds continue. |
| No good state copy | **Reset State** keeps up to three damaged copies. Saved inputs, profile choice, shutdown count and pending questions are lost. **Review Alarms** before allowing saves on each OCTO. Restore missing alarms first. See `coldplatectl state-recovery --help`. |

## The window

See [automation](automation-behaviour.md) for profiles, alerts, logs
and exports. **Testing a data source is live.** It can trigger shutdown.

**No reading** or a dash means a value is missing. Zero can be a real
reading, including a stopped fan. Check actual cooling if a powered
fan shows no speed.

Match the serial, firmware and profile before applying a change.
Check cooling and every affected output afterwards. If a save is
uncertain, check the device and choose **Read Again** before retrying.

Choose **Help → Create Device Report** to [review all devices](../collect_devices/README.md).

### OCTO

- On **Fans**, check the source, limits, fallback and actual speed.
  A follower takes its leader's output, ignoring its own limits and
  override. Choosing Follow in the window or browser copies limits
  even onto a pump.
  With `coldplatectl set`, changing mode alone leaves the limits intact.
  Check the whole chain.
- Under **Controller override**, check all offsets and scales. On a
  power preset the input offset also changes the output. Reset offsets
  to 0 and scales to 1 to remove their effect.
- On **Sensors**, assign a computer temperature to a software sensor.
  Select that sensor on Fans. To map another unit, use a
  [virtual sensor](automation-behaviour.md#choosing-a-fallback-value)
  with a Table and a °C output.
- **Profiles** holds four sets of device settings, including calibration,
  alarms and signal output. Names stay separate. Edits update the
  active profile while the device holds it. Check for lower power
  before copying fan settings between profiles. The speed alarm switch
  stays separate.
- On **RGBpx**, **Share Screen** starts all AMBIENTpx controllers.
  Wayland needs PipeWire and the screen sharing portal for one monitor.
  X11 shares the whole desktop. Closing the window keeps sharing.
  Use **Stop Sharing the Screen** or `coldplatectl screen stop`.
  Sleep and disconnect also stop it.

See the [OCTO reference](devices/octo-protocol.md) and
[overview pages](page-editing.md#the-devices-starting-page).

### Fan and pump speed scales

On **Fans** for OCTO or QUADRO, or in **Quick View** for other speeds,
choose Automatic or Manual. Automatic adds 5 % to the peak sustained
for ten readings and rounds up. Use **Reset Peak** after replacement.
Manual uses the saved maximum. These choices survive restarts and
profile changes and leave device settings alone.

### Other devices

| Device | Before applying a change |
|---|---|
| [QUADRO](devices/quadro-protocol.md) | Any output can drive a pump. Check followers, fallback power and calibration. **Automatic Setup** replaces all 16 curve points and the startup temperature. Check the last point after rounding. A higher startup temperature may delay a restart. **Save and Send** replaces all 16 software readings. Stop other senders first. Only slots 1–8 are confirmed for curves. Compare **Received** with the preview. |
| RGBpx on QUADRO and high flow NEXT | Select a controller. Drag the bar to move the effect or either handle to resize it. Left and Right move one LED. Hold Shift to change the length. The strip has up to 90 LEDs. The meter also has 10 built-in LEDs. Check overlaps before saving. |
| QUADRO RGBpx | Edit single colours and colour switches. For a **Colour sequence**, **Scanner**, **Blinking** or **Rotating rainbow**, adjust the range and speed. Other controls depend on the effect. **Effect** swaps a recognised controller to one of these six on the same LEDs. Unrecognised layouts stay read-only. |
| QUADRO effects | Select an empty slot and choose an effect under **Add Effect**. Place it and check the brightness. Change its other settings after saving. **Remove Effect** or **Remove Single Colour** clears one slot. Add, change, duplicate or remove one slot per save. New animations start from [settings recorded on firmware 1028](devices/quadro-protocol.md#templates), untested on other firmware. Older services add only single colours and remove only duplicated effects. |
| QUADRO feeds | **Turn Off** can put outputs on fallback after about 5–10 s. Sources survive restarts separately from backups. A different firmware or reported profile pauses sending. Switch back or clear the sources. |
| [aquaero 5 and 6](devices/aquaero-protocol.md) | **Outputs** and **Controllers** share one settings read for the unit you open. Choose **Read Again** after switching profiles. Opening a read-only unit keeps edits on the same controller. If you see **Monitoring Only**, update the service to read settings. Under **Controllers → Show → Software sensors**, check each sensor's timeout, fallback and what reads it. Coldplate sends no values there. Fans can stop. |
| aquaero fan changes | Check wiring and limits for every listed fan. Only change outputs wired to fans. Leave pumps and relays alone. DC can stop a PWM fan. Fan mode is editable on output 4 of a 5 and outputs 1–4 of a 6. |
| Shared controllers | Check both preset groups and powers before joining or splitting. A preset, PID target or curve point can affect four fans. Higher temperatures can delay cooling. Below Start, the controller may keep point 1's output. Even positive power can stall fans. Controller edits need known assignments, local DC or PWM fans and no assigned aquabus slot. Curves and targets need a live local temperature. |
| [aquastream XT](devices/aquastream-xt-protocol.md) | **Fan → Manual Fan Power** changes one byte while the saved fan mode is manual. Coldplate does not switch the mode. Check what the fan output drives: it can run slower. **Review Undo** writes back the settings kept before the last change while the pump still holds that change, also after a restart. **Review Original** goes back to the power before Coldplate first wrote, while only the fan power differs. Standard editions may have no fan output. |
| [D5 NEXT](devices/d5next-protocol.md) | **Sensors → Calibrate** takes the total coolant correction in kelvin. It can slow the pump and fan or change alarms. **Alarms** accepts a new limit from 5 to 50 °C. Leave at least 2 °C above the current coolant temperature. **Use Previous** and **Use Original** restore a limit this pump stored, up to 100 °C. An unconfirmed limit may persist after a restart. Read again before saving anything else. Save fan settings only with a fan attached. A pump or flow sensor must never be on that connector during a change. **Pump** shows minimum power first. Its review names the lowest output the change allows. It counts a preset below the minimum, and a maximum below the preset. Target and curve modes may stop the pump. When their source reads missing, **Pump** and **Fan** name the expected fallback power. Leaving a page discards edits. |
| [high flow NEXT](devices/highflow-protocol.md) | Disconnect the signal cable before changing modes, using a power mode or stopping the signal on alarm, including during restores. It can cut power immediately. Check wiring and mode before reconnecting. |
| Copy an effect on high flow NEXT | Select a controller already in use and leave it unchanged. Choose **Copy effect from** on either strip and **Preview Copy**. This includes unsaved edits to the source. The destination keeps its name, strip and LED range. Two gradients need matching end values. **Discard** cancels all edits on the page. |
| Duplicate an effect on QUADRO or high flow NEXT | **Duplicate to Controller** shows the first free slot on the same strip. On QUADRO, save or discard any edits first. Then select a single colour, colour switch or recognised animation. On high flow NEXT, save any removals first. The copy keeps the destination’s name and starts on the same LEDs as the original. Move the copy or review the shared LEDs before saving. Change other settings of a copied QUADRO switch or animation after saving. With an older service, QUADRO **Remove Effect** needs another controller holding the same effect. |
| Alarms and standby | The window refuses changes that risk immediate alarms or lack required readings. It checks both flow readings. The flow alarm must be off before and after a change to the coolant type, connector or flow table, even with `--force`. If a raw backup also enables the alarm, restore the calibration separately first. Check the readings and wiring before restoring the alarm. Linux can suspend USB while running. Paused monitoring hides alarms. Active monitoring can trigger when the pump stops at shutdown. Check wiring before changing standby triggers or monitoring. |
| Current and counters | Above 500 mA the USB header can suffer damage. Check its rating first. Reset Counter irreversibly clears volume, impulses and elapsed time. If uncertain, read again. |
| [farbwerk 360](devices/farbwerk360-protocol.md) | Check software readings against their sources. They cannot directly feed OCTO or QUADRO. Brightness affects all outputs. |
| farbwerk 360 RGBpx | Select an existing controller. Drag its bar along a strip or across outputs. Left and Right move one LED. Up and Down change output. Check shared LEDs before saving. Coldplate assumes 15 LEDs per controller. Only the last controller can be removed. Without an identical copy, only **Restore Previous**, a kept copy or a backup brings it back. |
| Duplicate the Controller | The new controller starts on the same LEDs. Overlap can change the colours. Apply before moving the copy. Only a recognised effect without a sensor can be duplicated. **Restore Previous** undoes the last change. |
| Effects Coldplate cannot change | On QUADRO, farbwerk 360 and D5 NEXT, an effect code Coldplate never edits there shows its OCTO effect name and stays as it is. What its other settings do there is unverified. On high flow NEXT, the note also names the data source, such as a software sensor or Sound. `quadro get` and `d5next get` print the same names. |

### Sending to LEAKSHIELD

Under **Sensors → Review Feed**, check the loop, serials and sources.
Stop other senders. These values can affect pressure decisions.
[Sending](devices/leakshield-protocol.md) is untested on hardware.
The pump speed unit needs confirmation.

| Input | Sources |
|---|---|
| 1,000–32,766 rpm | OCTO marked pump, D5 NEXT or either aquastream |
| 0–3,276.6 l/h | OCTO, QUADRO, D5 NEXT, aquastream ULTIMATE, high flow USB or mps flow. High flow NEXT and generic MPS need labelled Linux flow. Choose a generic MPS only if it is a flow meter. |

**Start Sending** sends every 10 s even with the window closed.
The service never switches between USB and Linux sources.
**Stop Sending**, sleep, restart, missing readings or failed checks end
the feed. Values can remain for about five minutes. Restart by hand.

### Not there yet

| Device | Limits |
|---|---|
| OCTO | Only the OCTO imports backups from the Windows software. The Windows software cannot read Coldplate's exports. |
| QUADRO | No profile switching, effects beyond the six recorded, or non-temperature feeds. |
| aquaero 5 and 6 | No general restore, aquabus setup, alarm edits, PID tuning or software feeds. Assignment changes only between presets. |
| D5 NEXT | Alarm choices, sources, boost and hold minimum stay as set. No software feeds. |
| high flow NEXT and farbwerk 360 | No device profiles or software feeds. |
| AMPINEL | Readings only. The six channel numbers follow report order. Their physical positions are unknown. No alarm or protection settings. |
| farbwerk USB | Readings only. Trust temperatures only on inputs configured for temperature. |
| high flow USB and mps flow | Readings only. Direct USB needs a named meter and unique serial. For generic MPS use Linux readings. |
| aquastream ULTIMATE and XT, poweradjust 3 | Readings only, except the XT's manual fan power. The XT shows its other saved settings read-only, with the pump mode as a raw byte. ULTIMATE flow can be calculated. XT readings depend on edition. |
| LEAKSHIELD | No mode, alarm or other settings changes. |
| aquaero 4, aquaduct, tubemeter and multiswitch | USB details only. VISION is recognised only. |

Coldplate leaves out firmware updates and factory reset.

## Backups and undo

Keep backups private. Use a new folder for each dump.
For **Restore Previous**, check that current settings still match the last save.

| Device | Save and restore |
|---|---|
| OCTO | Use **System**. Check settings, names, pump power and alarm warnings. Another serial or firmware only warns. Import writes settings first and keeps the second flow name. A rename saves pending edits too. Settings alone wait 3.8 s. |
| Interrupted OCTO import | Leave the service running. Check settings and names. **Retry Save** or `coldplatectl retry-save` saves current values without repeating the import. Import again if names still need updating. |
| QUADRO | Under **System**, save or preview Coldplate JSON for the same profile. Names and address stay. **Restore Previous** undoes the last settings or names the service wrote for any window or `coldplatectl`, even after restart. A direct write, another profile or other firmware hides it. **Preview Last Service Copy** shows the settings before the last service write. Undo an address under **Aquabus**. JSON keeps the current lighting effects. Use **RGBpx** to undo the last slot change, also after a restart. |
| QUADRO XML | Choose **Preview Backup** under **System**. Select a [Windows XML backup](devices/quadro-protocol.md#comparing-backups-from-the-windows-software) for this serial and firmware. Compare current values on the left with the backup on the right. A differing stored profile byte gets a warning. **Dismiss** closes the comparison. XML cannot be applied. |
| D5 NEXT, high flow NEXT, farbwerk 360 | In **Device Details**, read again, **Save Backup** or **Preview Backup**, then review and save one page at a time. JSON needs matching device and firmware. Demo files stay in demo. Unknown settings stay untouched. |
| D5 NEXT | Restore coolant offset, pump, fan or lighting independently. The alarm limit stays as set. Choose previous or original settings for this firmware, review and save. Targets and curves need the same source. A pump restore names its lowest output and needs confirmation. |
| high flow NEXT | Restore Sensors, Alarms, Standby, Display, RGBpx or Names. JSON leaves USB current, address, protected names and counters alone. Undo remembers names separately from the last settings page. |
| farbwerk 360 | Restore offsets or lighting. Lighting needs the same active controllers. If the backup holds the next controller, RGBpx first puts that one back. Preview again for the next. Open the last saved page for **Restore Previous**. |
| aquaero | Review and confirm the reverse change. Undo remembers the last change of each kind across service restarts while settings match. Shared and individual moves share one undo. The service sends no save command. Changes may survive power loss. |

## The command line

Use `coldplatectl --help` and each command's `--help` for fields and
options. For AppImage use `./Coldplate-x86_64.AppImage coldplatectl`.
For Flatpak use
`flatpak run --command=coldplatectl io.github.sknowledge1.Coldplate`.

```sh
coldplatectl service           # 0 with OCTO, 1 without OCTO, 2 without service
coldplatectl collect           # one read-only report for all connected devices
coldplatectl values --json     # service readings
coldplatectl status            # OCTO readings
coldplatectl dump backup/      # OCTO reports
coldplatectl restore backup/feature-03.bin  # preview only
```

Preview before adding `--apply`. For OCTO, QUADRO, high flow NEXT and
farbwerk 360, unexplained raw changes need `--unknown-bytes` unless the
dump matches. Keep `input-01.bin` beside the settings file. Both status
reports must be readable, equally long and have the same nonblank serial.
On farbwerk 360, the unit’s own kept copy can also undo one duplication,
removal or put-back without the flag. Leave it in its original folder.

Direct settings and name changes, and the service's OCTO changes,
normally keep the old report under `before-write` (20 copies per kind).
A failed copy stops the write. Automatic OCTO changes and global
profiles go ahead and log it. Where offered, `--no-keep` skips that protection. A change can take effect
immediately even with `--no-save`. A delayed save rereads the report
first. A change stops it. On the OCTO the service then holds the save.
Put the profile back when asked, or check settings and names and use
**Retry Save**. A restart of the OCTO ends the hold.

Missing or short status reports and firmware below 1000 normally block
writes. Manual LEAKSHIELD feeds refuse version 1 and only warn for other
versions below 1000.
An unknown firmware can still allow reads.

### OCTO commands

| Task | Protection |
|---|---|
| `status`, `get`, `diff`, `dump` | Follow the open OCTO by serial. If the service has none open, these commands can read a single connected OCTO directly. |
| `set`, `name`, `restore` | `set` and `name` need a running service from protocol 61. It keeps a copy, checks the OCTO and saves. Without it they write nothing, so names cannot be written then. `name` saves at once. `set` saves about 4 s later, or holds the save if the OCTO changed; `retry-save` then saves. `restore` takes a settings copy only. Nothing writes a names copy (`-feature-08.bin`) back yet; it shows the old names. `restore` uses the service when it runs, including previews, and then refuses `--no-save`. Otherwise it writes directly. Outside speed signal mode, immediate signal action needs `--alarm-now`. |
| Pump marks | Unless given `--force`, `set`, `restore --apply` and `override --clear-all` protect pumps and fans whose settings they use. The service marks unmarked outputs whose names contain “pump”. A rename that drops that word marks the output first, or is refused. `name` also refuses it while another installation's settings file has no mark for that output. Mark it there first, with its window's switch or its `pump-mark`. Verify marks if names were lost. `pump-mark` shows each fan's protection. It marks fans of the OCTO the service has open, never on the device: `pump`, `not-pump`, or `automatic`, which removes the mark. Only `not-pump` takes a fan named “pump” out. Taking protection away needs `--confirm`. |
| Profiles | `set profile=2` changes only the number. Use **Profiles** to load stored settings. `profile` selects a global profile. Like `input` and `hotkey`, it needs the service and bypasses pump marks. |
| `settings-recovery` | Shows the question about settings that differ from the active profile. Add `keep` or `put-back` to see the effect, then `--confirm`. The service refuses the answer if the question changed or was answered after the command read it. Needs an updated service. |
| `override --clear-all`, `info` | Require a single OCTO and the service stopped. Overrides need firmware 1017 or later. |

`override --clear-all` resets all fan offsets and fan and strip scales
together. A protected change blocks it. An OCTO unplugged before a switch
keeps its overrides. Run the command with only that OCTO connected and
the service stopped. The service reapplies its own overrides on startup.

### Choosing other devices

With several of one model put `--serial NUMBER` before the subcommand.
Find the serial under **Device Details** or **System**.
For aquaero give it after the subcommand. A direct read leaves the
service selection unchanged. For example,
`coldplatectl aquaero status --serial NUMBER` reads one controller.
Use `highflow-usb` for high flow USB and mps flow,
`farbwerk` for farbwerk USB and `ampinel` for the power monitor.

| Device | Review before writing |
|---|---|
| Direct writes | Refused while the service monitors, feeds, reads or changes that device. The window makes settings changes and restores Coldplate backups while the service runs. A raw restore needs the device free: switch it off on the Service page, or stop the service. **Mainboard and other sensor chips** covers high flow NEXT and farbwerk 360. It also stops the mainboard sensors and the D5 NEXT, LEAKSHIELD, aquastream, poweradjust, ampinel and farbwerk readings. A switch stops its readings and any feed that uses them. A curve that reads one goes to its fallback when that reading's hold time runs out. A fallback of 0 stops a pump. |
| `quadro` | Unless forced, settings and restores refuse power below 20 % for limits, fallback, preset or curve points and refuse turning off hold minimum. Changing a curve or its startup checks all 16 powers, including unchanged ones. Calibration checks affected outputs and followers. Raw `--file-address` requires all other settings to match. Change addresses separately. |
| QUADRO XML | Compare with `quadro --serial NUMBER restore backup.xml`. Omit all write options. |
| QUADRO writes | `set`, `name` and `curve --apply` go through the service. It must run with **QUADRO over USB** on, or they write nothing. The service keeps a copy, writes, reads back and saves. Only `restore --apply` writes directly. It takes the device lock. |
| QUADRO RGBpx | Run `quadro get rgbpx` to see which fields the current effects have. For example, `rgbpx.led4.speed` sets the speed on controller 4. On Scanner and Blinking, `colour1` is the background and `colour2` is the first foreground. Update an older service before editing these effects. |
| QUADRO curves | Preview `quadro --serial NUMBER curve 2 --from 25 --to 40 --low 20 --high 100`. `--shape` runs from −30 to 30. Check the listed changes, mode and affected outputs before adding `--apply`. The mode stays. Point 16 can differ from `--to` by up to 0.8 K. `--apply` needs a service with protocol 9 or later. |
| QUADRO feeds | Preview `quadro --serial NUMBER feed soft1=ID` with a temperature ID from `values`. Use `off` to clear even while unplugged. Add `--apply` to confirm. |
| `highflow` (NEXT) | `set` needs `--force` for alarms, signal changes, standby triggers and monitoring, and exceeding 500 mA. Raw restore needs it for the same risks and accepts immediate alarm risk with it. `set` and JSON restore block missing required readings and immediate alarms. Raw restores check USB current and can change the address. `reset-volume` needs `--yes`. |
| high flow NEXT RGBpx | `highflow copy-effect 2 7` previews controller 2’s effect and data source on controller 7. Check the changes and add `--apply` to save. `rgbpx.led1.source` accepts `none`, `flow`, `internal-temperature`, `external-temperature`, `conductivity`, `water-quality` or `power`. |
| high flow NEXT writes | `set`, `name`, `copy-effect --apply` and `reset-volume --yes` go through the service. Without a compatible one they change nothing. `set`, `name` and `copy-effect` need protocol 42, aquabus changes 43 and USB current 44. `reset-volume --yes` needs 20. Its preview reads the meter directly. One `set` changes one page. To undo, choose **Read Again** in the window, then **Restore Previous**, even after a service restart. What the service refuses, these commands refuse too: an unknown setting value, unsupported LED controller settings, a page that already breaks a rule and a name Coldplate cannot rebuild exactly. Only a raw restore writes such settings, with its own checks. From protocol 42 the service also applies `restore FILE.json --page PAGE --apply`. Raw restores, `--no-save`, `--no-keep` and JSON restores without a compatible service go directly to the meter. The window cannot undo direct writes. The CLI never retries a service error directly. A kept raw settings file can be restored. For names, use **Restore Previous** after a service write or set the names again with `highflow name`. |
| `farbwerk360` | The `first-led` setting starts at 0 here, on QUADRO and on high flow NEXT. The window starts at 1. Outputs here also start at 0. `copy-effect` takes source then destination controller, 1–20. Preview before applying. |
| farbwerk 360 controllers | `farbwerk360 duplicate-controller 2` and `farbwerk360 remove-controller 7` preview a copy or removal. Add `--apply` to save. Preview `restore FILE` with that unit’s kept copy. `restore FILE --page rgbpx` puts back the next controller a JSON backup of this unit holds. |
| farbwerk 360 placement | `farbwerk360 --serial NUMBER move-controller 2 --strip 2 --first-led 9` previews controller 2 on RGBpx 3 at LEDs 10–24. Check overlaps. Add `--apply` to write and save. Keep the backup for recovery. |
| farbwerk 360 writes | `set`, `copy-effect`, `move-controller`, `duplicate-controller` and `remove-controller` need the service. It handles lighting from protocol 23, temperature offsets from 24 and controller duplication or removal from 53. Removal without a copy and putting back from a backup need 55. Change offsets and lighting with separate `set` commands. Choose **Read Again** in the window, then **Restore Previous**, even after a service restart. What the service refuses, these commands refuse too: a field the effect hides, flag bits outside its switches and an unknown current value or table. Only a raw `restore` writes such settings, with its own checks. A JSON page restore uses a compatible service when one runs. Other restores go directly. The CLI never retries a service error directly. |

## Web page

Under **Remote**, enable the web page only on a trusted network.
Scan the code privately. It contains the address and password.
The browser remembers the password. **New Password** revokes old access.
Turn off the same switch to stop serving the page.
Remote changes can affect pumps.

**HTTP is unencrypted.** Requests are signed, but others can read
values and someone altering traffic could take over the page.
Allow TCP port 3184 or your chosen port only from your LAN.
Never forward it or use a public proxy. **Open the Port** changes the
firewall permanently. Check host rules after disabling both services.

## Home Assistant

[Pair Home Assistant](home-assistant.md#switching-it-on) independently
of the web page. Both start off and share the port. Anyone with the key
has the same permissions. Rotate it before granting more access if
someone else has a copy. Turn off the main switch to stop access and
discovery. Check fallback power before using remote readings for cooling.

## The Flatpak

Install USB permissions on the host. LEAKSHIELD feeds need both USB
and hidraw access. Try the AppImage if the sandbox blocks USB.

Without `--talk-name=org.freedesktop.Flatpak`, **Allow Access** shows
host commands. Commands run inside the sandbox, user units cannot start
and process rules see only Coldplate programs. Restoring this permission
allows commands to run on the host. Audio analysis can record playback.
Network access covers actions, update checks, telemetry and any enabled
remote services. The sandbox also allows shutdown through login1.

Login startup uses the desktop portal. If refused, the switch turns
back off. Check old Coldplate entries under `~/.config/autostart` if
startup persists. Choose [export folders](automation-behaviour.md#automatic-exports)
through the file dialog.

## The AppImage and the Flatpak together

Choose one installation to run the service. The other allows reads only.
Choose **Use this … instead** to switch. The old service saves and stops.
A service waiting for the other installation to release the OCTO pauses
automation and exports.

Both packages share `Coldplate` under Documents. Without permission
Flatpak uses `~/.var/app/io.github.sknowledge1.Coldplate`. Settings shows
how to grant access. Protect synced copies. The accounts file contains
passwords and the Home Assistant key in clear text.

| Problem | Recovery |
|---|---|
| Missing folder or settings from another computer | Coldplate waits before using the device. Restore the folder or review the startup question. |
| Interrupted settings save | Restart the same version before downgrading. If recovery fails, preserve hidden folders, correct the file error and restart. |
| Moved settings | Check `settings`, `profiles`, `baselines` and `kept` for older or alternate copies. Redirect readers to moved files under `exports`. |

## Updates

[Telemetry](telemetry.md#how-to-turn-it-off) starts enabled. You can
[opt out before upgrading](telemetry.md#before-upgrading-from-061-or-earlier)
or in **Settings → Privacy**. Update checks are separate.

The AppImage checks GitHub after 15 s and every four hours, including
betas. Under **Settings → Updates**, choose **Download**, then
**Restart and Install**. Coldplate verifies the signed checksums,
replaces the AppImage and restarts the service. AppImageUpdate skips
that signature check and writes a new file.

Reinstall the release Flatpak when notified. Repository Flatpaks update
through the software centre. Disable automatic checks in Settings or
use `COLDPLATE_DISABLE_AUTO_UPDATE=1` to disable all checks.

Older versions keep only settings they understand. Check `newer-settings`
for the saved copy. The newer version offers restoration once and keeps
the other set under `kept`.

## Accessibility

**Screen readers are unsupported.** Orca can miss fan and pump values
with units and announce disabled buttons as usable. Charts and editors
can lack names or structure. Never rely on spoken readings for cooling.
[Terminal reports](../collect_devices/README.md#terminal) work on Linux and Windows.

Tab reaches controls. Use Space or Return to activate, arrows to adjust
and Esc to dismiss. Zoom with Ctrl+mouse wheel and reset with Ctrl+0.
Change shortcuts in Settings.
