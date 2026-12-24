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

On the OCTO, confirm edits to a marked pump or a fan it follows.
An immediate risk at the signal output needs a separate answer.
If either question needs a newer version, update and restart both
the service and the window or command. Reload any open web page.

The **poweradjust 3** output percentage is unverified. You can use
it for fans. Coldplate refuses new links to marked OCTO pumps and the
fans they follow. This includes links through fan readings and virtual
or software sensors. Connect the OCTO before setting up these links.
Existing links keep working. **Fans** shows which pumps they affect
and how to remove them. Check the controller settings and fallback
power before removing a link.

## Access to the device

Choose **Allow Access** or install the [udev rule](../README.md#install)
on the host. The AppImage accepts `--install-udev-rule`.
If access still fails, replug the device and check `coldplatectl probe`.
Keep probe output, recordings, backups and logs private.

Keep `70-coldplate.rules` ahead of `73-seat-late.rules`. It grants the
active desktop user access to the vendor's hidraw and USB nodes.

A service that starts [before login](#before-login) or runs after logout
also needs group access.

| Controller | Which device is in use |
|---|---|
| OCTO | The service remembers the primary OCTO across restarts. On first use it picks a single verified controller. On upgrade it follows a single known serial. If it cannot save that first choice, it keeps controlling the same OCTO and retries. If the choice is unclear, open **Service** or run `coldplatectl octo`. Direct writes need a single OCTO. |
| aquaero 5 or 6 | Monitor several controllers at once. Each needs a unique serial and USB interface 2. Coded readings go blank when that unit stops reporting. Edits and the folder without a code follow the unit chosen on its **System** page. Until you choose one, the service follows the lowest serial. It remembers that unit once every connected aquaero has reported and none has come or gone for 30 s. The event log says so. After that, a unit connected later does not take over. Unplugging the chosen unit keeps the choice. A blank or ambiguous serial there blocks both. Update the window first. Older windows can misread differences in °F. |
| Other devices | Match the sidebar code under **This computer** for pages, logs and automation. Linux readings under **Mainboard** have separate IDs. Without a serial, a page can follow the USB port. |

## Running alongside other fan programs

**Give one program control of each device.** Driver readings can coexist
with Coldplate. Another writer can overwrite a whole settings report
and save on every change. Warnings about other programs do not block
writes. Flatpak can miss host programs.

| Symptom | Check |
|---|---|
| Settings change by themselves | Check the event log for other writers. The service checks OCTO settings every 5 s and compares unexpected saved changes with the profile. |
| OCTO or QUADRO flow meter | Under **Sensors**, check the meter, coolant and fittings. A matching pulse rate cannot identify the meter. On OCTO firmware 1020, choose the OCTO's own flow. The separate reading from the Linux driver shows ten times too much. QUADRO presets use unverified OCTO rates. For coolant temperature, connect the high flow 2 temperature lead to a separate temperature input. The high flow LT measures flow only. |
| aquaero aquabus pumps | Under **Sensors** → **Aquabus Pumps**, check speed, voltage and current by slot. Zero is a reading. Missing values can leave gaps in a log. The slot number identifies a connection on the aquaero. A pump connected by USB has separate readings. |
| aquaero raw outputs | **Outputs** → **Other Outputs** and `coldplatectl aquaero status --serial NUMBER` show three LED channels, the relay and two power outputs. The numbers follow the USB report. Physical order, units and relay polarity are unconfirmed. These readings cannot feed software sensors or OCTO overrides directly. |
| aquastream ULTIMATE fan readings | `coldplatectl aquastream-ultimate status` shows raw torque and output. Their units are unknown. Check fan speed to see if the fan is turning. The two raw numbers cannot directly feed software sensors or OCTO overrides. |
| USB settings have no effect | An aquaero on aquabus can control OCTO, QUADRO or D5 NEXT outputs. Check assignments before changing any bus address. USB cannot tell which address is free. [Matching fan readings](devices/quadro-protocol.md#aquabus) alone cannot confirm a connection. Check the cable. |
| Linux fan controls | On D5 NEXT, `pwm1` is the pump. On aquaero, `pwmN` changes preset N, potentially affecting several fans and moving output N onto it. A driver mode change can clear speed regulation. |
| Missing aquaero in `sensors` and Coldplate | Check the kernel and driver advice in `coldplatectl probe` on the host. Removing the driver removes readings and fan controls for all its devices. Never do this if cooling depends on them. |
| Repeated “Broken pipe” | Secure cooling first. Stop competing writers. The device may need a full power cycle. |

## The service

Opening the window starts `coldplated`. Closing it leaves the service,
feeds and automation running. **Quit Coldplate** in the tray stops both.
Without a tray, use **Service → Stop**. Enable login startup under
**Service**. An OCTO can start with old settings after power loss.
If the service ends before it can write its event log and systemd started
it, read its messages with `journalctl --user -u 'coldplated*'`.

| Event | What to expect |
|---|---|
| Service stops | Device curves continue. OCTO software readings expire 15 s after the last valid value. Fans then use fallback power. New readings are needed after power-up. A normal stop sends linked output offsets below 0 and linked scales below 1 back to neutral on fan outputs. Other overrides stay, and after a crash all stay until the service is back. Logs and actions stop. |
| Crash or hang | Check cooling. The service restarts within seconds after a crash and 90 s into a hang. After five failures in five minutes it stays off until you choose **Start**. The AppImage and native service need systemd for this. Without it, an open window starts a crashed service again. A crash within a minute of that start stays off. A service started in safe mode does not restart. Check the event log at restart. |
| Sleep or normal stop | The service requests pending saves. On wake it checks the OCTO again. [Alert delays](02_automation-behaviour.md#after-a-service-start-or-waking) apply on wake and startup. |
| Start in Safe Mode | Hardware monitoring, automation and audio analysis stay off across starts. Re-enable each separately, audio under **Audio and Video**, after checking fallback power. Ending safe mode alone leaves them off. |

### The systemd unit

The login switch and the window already start the AppImage and native
service as the systemd unit `coldplated-app`. Use the
[user unit](../packaging/systemd/coldplated.service) for your own settings,
[before login](#before-login) or in [Gaming Mode](#steams-gaming-mode).

Two services would compete. First switch off login start and choose
**Quit Coldplate** in the tray. Copy the unit into
`~/.config/systemd/user/`, adjust it for the package, then run
`systemctl --user enable --now coldplated`.

| Package | Unit settings |
|---|---|
| Native | Keep `coldplated` on the service's `PATH`. |
| AppImage | Set `ExecStart=/path/to/Coldplate-0.8.0-x86_64.AppImage coldplated run`. |
| Flatpak | Set `ExecStart=flatpak run --command=coldplated io.github.sknowledge1.Coldplate run` and `Type=simple`. Remove `WatchdogSec` and `Restart`: the Flatpak restarts its service itself. Stop it with **Quit Coldplate** in the tray or **Stop** in the window. `systemctl stop` does not reach it. |

This unit starts before the desktop, so hotkeys may not reach it. Bind the
keys by hand, as the **Hotkeys** page shows. With the Flatpak, open Coldplate
from the application menu. **Open Coldplate** in the tray does nothing there.

### Before login

Allow access to the device and set up the [unit](#the-systemd-unit).
At the login screen only a group can reach the device:

```sh
sudo groupadd --system coldplate
sudo usermod -aG coldplate "$USER"
sudo tee /etc/udev/rules.d/71-coldplate-group.rules >/dev/null <<'EOF'
KERNEL=="hidraw*", SUBSYSTEM=="hidraw", ATTRS{idVendor}=="0c70", GROUP="coldplate", MODE="0660"
SUBSYSTEM=="usb", ENV{DEVTYPE}=="usb_device", ATTR{idVendor}=="0c70", GROUP="coldplate", MODE="0660"
EOF
loginctl enable-linger
```

Restart the computer. The event log shows when the service reached the
device. The service also keeps running after logout.

Your home folder must be readable before you log in. A disk unlocked while
the computer starts is fine.

To undo it, run this line and restart. With the Flatpak, choose
**Quit Coldplate** first.

```sh
systemctl --user disable --now coldplated; loginctl disable-linger; sudo rm /etc/udev/rules.d/71-coldplate-group.rules
```

Then switch login start on again if you want it. Leave out
`loginctl disable-linger` if another program needs it, such as a container.

### Steam's Gaming Mode

Gaming Mode on Bazzite and SteamOS ignores the login switch. In Desktop
Mode, set up the [unit](#the-systemd-unit) instead. The service then runs in
both modes. Gaming Mode signs you in, so it needs no group. It has no tray.
After a SteamOS update, choose **Allow Access** again.

To undo it, run `systemctl --user disable --now coldplated`. With the
Flatpak, choose **Quit Coldplate** first. Then switch login start on again.

### Choosing an OCTO

| OCTO choice | Steps |
|---|---|
| Two or more | Choose the primary OCTO first. Under **Service**, find another serial and choose **Open Separately**. A new window controls that OCTO. It has its own settings, profiles, overrides, sensor feeds and backups. Other devices and login settings stay in the main window. |
| Return later | Closing a window leaves control running. Open the same serial again to return. The main service starts these OCTOs again when connected, except in safe mode or with `--octo`. Use a different port for each web server. |
| Stop one | Choose **Stop** on that OCTO’s **Service** page. This also stops it starting again. To use it as the primary OCTO, finish any alarm recovery there first. Stopping the main service stops them all. |
| Replacement | Check pump wiring on the replacement. On **Service**, choose **Use This OCTO**. If the old OCTO is still open, the service first sets its overrides back to neutral. The question names outputs whose reset reaches a pump; such a pump can run slower. It names outputs fed sensor values from here; 15 s later they take their fallback. At 0 % some pumps stop and others run at full speed. Below firmware 1017 the switch resets nothing. **Service** then says whether the old OCTO confirmed the reset. An unconfirmed reset still switches. A disconnected OCTO keeps its overrides until replaced or restarted. Choosing it again puts back the overrides set up in Coldplate. Overrides, sensor values and future profile actions without a serial follow the new OCTO. A disabled alarm stays with its original OCTO. Reconnect that unit to recover it. Repeat with the original to go back. |
| Terminal | Run `coldplatectl octo remember SERIAL` with the replacement connected and no OCTO open. With an OCTO open, use **Service**. Use the confirmation command from the preview, including any settings code. Two units with the same serial cannot be told apart if only one is present. |
| Service start | `--octo SERIAL` locks the choice for one run. A conflict with a saved or uniquely known serial pauses OCTO control. Remove the option and choose again. |

### Restart and recovery

Reconnecting clears unfinished OCTO edits. Reopen older windows.
Check settings before retrying. Wait for a reading before switching
OCTOs or using **Forget**. Saves resume only with matching settings
and names. An OCTO restart cancels pending saves.

Verified sensor feeds continue during alarm or state recovery.
Software readings and new overrides pause until Coldplate can check
settings and names. After about 15 seconds without readings, affected
outputs use fallback power. At 0 % some pumps stop and others run at
full speed.

| If you see | What to do |
|---|---|
| Settings differ from the active profile | Check pumps and alarms. **Keep** leaves the device as found. **Put Profile Back** replaces its settings. Choosing the active profile while asked does the same. Either way, an alarm in the profile can act on the signal output at once. Automatic profile changes wait even after a restart. If an answer expires, check settings and names and select the profile explicitly. Without the window, use `coldplatectl settings-recovery`. |
| Repeated changes | Under **Service**, choose whether to ask, restore or do nothing. After three automatic restores in ten minutes Coldplate asks. Automatic loads and restores can operate the signal output immediately. Coldplate judges a change by the current readings, and the event log names the alarms. |
| An alarm may still be off | **Forget** briefly disables an alarm. If it stays off for five seconds, check the warning or `coldplatectl alarm-recovery`. Review **Switch On** or **Leave Off** before confirming. Leaving it off can hide a cooling failure. Settings, names, profiles and saves wait. Finish recovery before switching an open OCTO. |
| Unreadable state | Restore access or a good `state/state.json` and choose **Read Again**. OCTO writes, automatic restoration and guarded shutdowns and restarts wait. |
| No good state copy | **Reset State** keeps up to three damaged copies. Saved inputs, profile choice, shutdown count and pending questions are lost. **Review Alarms** before allowing saves on each OCTO. Restore missing alarms first. See `coldplatectl state-recovery --help`. |

## The window

See [automation](02_automation-behaviour.md) for profiles, alerts, logs
and exports. **Testing a data source is live.** It can trigger shutdown.

Temperatures and flow follow the units under **Settings**. Offsets and
hysteresis stay in kelvin, and exports keep the measured unit.

**No reading** or a dash means a value is missing. Zero can be a real
reading, including a stopped fan. Check actual cooling if a powered
fan shows no speed.

Match the serial, firmware and profile before applying a change.
Check cooling and every affected output afterwards. If a save is
uncertain, check the device and choose **Read Again** before retrying.

**Help → Report a Bug** opens the project's bug form in the web browser with
your version and desktop filled in. Nothing is sent until you submit it.
After a crash, the event log of the next start shows the service's last
message, if it left one. It leaves out your home folder and long numbers. Check it before
sharing.

You can share a virtual copy of your devices for our tests in two ways.

- [Without a Windows VM](../CONTRIBUTING.md#without-a-windows-vm), choose **Help → Create Device Report**.
  The collector asks before it tests or sends anything. While it tests a device,
  Coldplate cannot see it. If you use Flatpak, run the optional tests
  with the standalone AppImage.
- [With a Windows VM](../CONTRIBUTING.md#with-a-windows-vm), use the Linux recorder.
  It also records what the controls in the Windows software change.

### OCTO

- On **Fans**, check the source, limits, fallback and actual speed.
  A follower takes its leader's output, ignoring its own limits and
  override. Choosing Follow in the window or browser copies limits
  even onto a pump. Switching a leader's start boost there also
  switches its followers', except pumps.
  With `coldplatectl set`, changing mode alone leaves the limits intact.
  Check the whole chain.
  After the OCTO starts, a curve counts as 0 % until its source reaches
  the startup temperature. An output can draw up to 25 W.
- Under **Controller override**, choose the gear to check offsets and
  scales. Choose **Apply the Override** after editing or resetting them.
  Close the dialog to discard the edits. The sliders link inputs. On a
  power preset the input offset also changes the output. Reset offsets
  to 0 and scales to 1 to remove their effect.
- On **Sensors**, assign a computer temperature to a software sensor.
  If the OCTO cannot save the name, the source stays unchanged.
  Check the name and any pending save before choosing the source again.
  Temperatures and percentages keep two decimals. Other values are sent
  as whole numbers.
  Select that sensor on Fans. To map another unit, use a
  [virtual sensor](02_automation-behaviour.md#choosing-a-fallback-value)
  with a Table and a °C output.
- **Profiles** holds four sets of device settings, including calibration,
  alarms and signal output. Names stay separate. Edits update the
  active profile while the device holds it. Check for lower power
  before copying fan settings between profiles. The speed alarm switch
  stays separate. Use the gear beside a profile to rename it.
  Clear the name to show its number again.
- On **RGBpx**, choose a controller bar, then the gear.
  Choose an effect and check the preview. **Apply** changes the
  controller. The back arrow discards the choice.
- On **RGBpx**, choose a colour with the wheel, the colour shares in
  percent, a hex value or a swatch. The swatch beside any other colour
  opens the same editor in a panel at the right. The LEDs follow your
  changes at once. The tick keeps the new colour. The back arrow,
  Escape or a click beside the panel brings the old one back.
  **Random colour** hides the colours it replaces. The row
  of LEDs above previews the effect. Rotating rainbow moves while the
  window has focus, unless the desktop turns animations off. The other
  effects show a still sample.
- On **RGBpx**, **Share Screen** starts all AMBIENTpx controllers.
  Wayland needs PipeWire and the screen sharing portal for one monitor.
  X11 shares the whole desktop. Closing the window keeps sharing.
  Use **Stop Sharing the Screen** or `coldplatectl screen stop`.
  Sleep and disconnect also stop it.

See the [OCTO reference](devices/octo-protocol.md) and
[overview pages](03_page-editing.md#the-devices-starting-page).

### Fan and pump speed scales

On **Fans** for OCTO or QUADRO, or in **Quick View** for other speeds,
choose whether the scale is automatic. Automatic adds 5 % to the peak sustained
for ten readings and rounds up. Use **Reset Peak** after replacement.
Otherwise the maximum you enter applies. These choices survive restarts and
profile changes and leave device settings alone.

### Other devices

| Device | Before applying a change |
|---|---|
| [QUADRO](devices/guide/quadro.md) | Pump limits, names, effects and software sensors |
| [aquaero 5 and 6](devices/guide/aquaero.md) | Output wiring, shared controllers, assignments and software sensors |
| [aquastream XT](devices/guide/aquastream-xt.md) | Manual fan power |
| [D5 NEXT](devices/guide/d5next.md) | Calibration, alarms, flow mode, pump and fan control |
| [high flow NEXT](devices/guide/highflow.md) | Signal cable, alarms, standby, USB current and counters |
| [farbwerk 360](devices/guide/farbwerk360.md) | Software readings, LED ranges and controller copies |
| [Shared RGBpx controls](devices/guide/rgbpx.md) | Moving, copying and replacing effects |

### Sending to LEAKSHIELD

Under **Sensors → Review Changes**, check the loop, serials and sources.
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

Dimmed pages below a device exist only in the Windows software so far.
Open one and choose **Ask for This Page**. The device report then names it.

| Device | Limits |
|---|---|
| OCTO | Only the OCTO imports backups from the Windows software. The Windows software cannot read Coldplate's exports. |
| QUADRO | No profile switching, effects beyond the six recorded, or non-temperature feeds. |
| aquaero 5 and 6 | No general restore, aquabus setup, alarm edits or PID tuning. Fans cannot move to a two-point controller. |
| D5 NEXT | No changes to temperature sources or the flow sensor on their pages. No software feeds. |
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
| OCTO | Use **System**. Check settings, names, pump power and alarm warnings. Another serial or firmware only warns. If Coldplate cannot explain a change, **Import Data** lists the byte offsets and values. Check the target serial before choosing **Import Anyway**. **Cancel** leaves settings and names alone. Import writes settings first and keeps the second flow name. A rename saves pending edits too. Settings alone wait 3.8 s. |
| Interrupted OCTO change | If the service stopped, restart it. Check settings, pump power and names. If asked, decide which profile to keep first. On **System**, **Retry Save** saves current values and cancels a waiting profile for this OCTO. It does not repeat the change. Review an incomplete import before repeating it. |
| QUADRO | Under **System**, save or preview Coldplate JSON for the same profile. Names stay. [Preview Backup](devices/guide/quadro.md) lists the address and lighting effects the QUADRO keeps. **Restore Previous** undoes the last settings or names the service wrote for any window or `coldplatectl`, even after restart. A direct write, another profile or other firmware hides it. **Preview Last Service Copy** shows the settings before the last service write. Undo an address there too. Use **RGBpx** to undo the last slot change, also after a restart. |
| QUADRO XML | Choose **Preview Backup** under **System**. Select a [Windows XML backup](devices/quadro-protocol.md#comparing-backups-from-the-windows-software) for this serial and firmware. Compare current values on the left with the backup on the right. A differing stored profile byte gets a warning. **Dismiss** closes the comparison. XML cannot be applied. |
| D5 NEXT, high flow NEXT, farbwerk 360 | Under **System**, read again, **Save Backup** or **Preview Backup**, then review and save one page at a time. JSON needs matching device and firmware. Demo files stay in demo. Unknown settings stay untouched. |
| D5 NEXT | Restore the coolant offset, pump, fan, alarms, display or lighting independently. [Preview Backup](devices/guide/d5next.md) says when unknown settings differ. A coolant limit from a backup counts as a new limit. Choose previous or original settings for this firmware, review and save. Targets and curves need the same source. A pump restore names its lowest output and needs confirmation. |
| high flow NEXT | Restore Sensors, Alarms, Standby, Display, RGBpx or Names. [Preview Backup](devices/guide/highflow.md) shows which settings the meter keeps. Counters stay unchanged. Undo remembers names separately from the last settings page. |
| farbwerk 360 | Restore offsets or lighting. Lighting needs the same active controllers. If the backup holds the next controller, RGBpx first puts that one back. Preview again for the next. Open the last saved page for **Restore Previous**. |
| aquaero preset | Under **Controllers → Show → Presets**, select a preset for one local fan. **Save Preset to File** keeps the displayed power. To restore it, select the same preset and choose **Preview Preset File**. Compare the fresh reading with the saved power. Check the wiring before **Apply**. **Back** changes nothing. |
| aquaero PID target | Under **Controllers → Show → PID controllers**, select a PID for one local fan. Choose **Save Target to File** before adjusting it. **Preview Target File** compares the saved target with a fresh reading. Check the sensor and fan before **Apply**. **Back** changes nothing. **Restore Previous** returns to the previous target. |
| aquaero | Review and confirm the reverse change. Undo remembers the last change of each kind across service restarts while settings match. Shared and individual moves share one undo. Check the move review for an Undo warning. Returning to a PID or curve needs a live reading. The service sends no save command. Changes may survive power loss. |

## The command line

Use `coldplatectl --help` and each command's `--help` for fields and
options. For AppImage use `./Coldplate-0.8.0-x86_64.AppImage coldplatectl`.
For Flatpak use
`flatpak run --command=coldplatectl io.github.sknowledge1.Coldplate`.

```sh
coldplatectl service           # 0 with OCTO, 1 without OCTO, 2 without service
coldplatectl collect           # the device collector in the terminal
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

Direct writes normally keep 20 copies per kind under `before-write` in
[Coldplate's folder](06_architecture.md#where-things-are-kept).
In the OCTO's `octo-…` folder, look for `-requested.bin` after manual
edits or `-automatic.bin` after automatic changes and global profile
switches. Each group keeps 20 settings and 20 names copies.
The service leaves direct and earlier files alone.

On **System**, choose **Review Saved Names**. Use **Older** and **Newer**
to compare the OCTO's current names with a copy or the first names
kept for this firmware. **Restore Names and Save** applies the shown
changes together. The second flow name and settings stay unchanged.
The service keeps the names it replaces. To undo, review that copy.
If the window cannot see the copies, check the data folder on Service.

Back up settings on **System**. Preview settings with `coldplatectl restore` and
the path to a `feature-03` file. Check the OCTO, pump power and alarms
before applying changes.

If a copy fails, check the folder and retry the refused write.
Automatic OCTO changes and global profiles go ahead and log the failure.
Where offered, `--no-keep` skips that protection. A change can take effect
immediately even with `--no-save`. A delayed save rereads the report
first. A change stops it. On the OCTO the service then holds the save.
Put the profile back when asked, or check settings and names and use
**Retry Save**. If another program changed the names, Coldplate puts the
profile back but does not save it. A confirmed OCTO restart ends the hold.
A service restart keeps it. Finish recovery before downgrading.
Older versions ignore the pending save file.

Missing or short status reports and firmware below 1000 normally block
writes. Manual LEAKSHIELD feeds refuse version 1 and only warn for other
versions below 1000.
An unknown firmware can still allow reads.

### OCTO commands

| Task | Protection |
|---|---|
| `status`, `get`, `diff`, `dump` | Follow the open OCTO by serial. If the service has none open, these commands can read a single connected OCTO directly. |
| `set`, `name`, `restore` | `set` and `name` need a running service from protocol 62. Pump and immediate alarm confirmations for `set` need protocol 63 at both ends. It keeps a copy, checks the OCTO and saves. Without it they write nothing, so names cannot be written then. `name` saves at once. `set` saves about 4 s later, or holds the save if the OCTO changed; `retry-save` then saves. `restore` takes a settings copy only. For `feature-08` names copies, use **Review Saved Names** in the window. `restore` uses the service when it runs, including previews, and then refuses `--no-save`. Otherwise it writes directly. Outside speed signal mode, immediate signal action needs `--alarm-now`. |
| Pump marks | Unless given `--force`, `set`, `restore --apply` and `override --clear-all` protect pumps and fans whose settings they use. The service marks unmarked outputs whose names contain “pump”. If it cannot save the marks, a warning lists the outputs. Their names still protect them. Check the event log, fix the settings file error and let the service retry on the next connection. A rename that drops that word marks the output first, or is refused. The service and CLI can use different settings folders. `set` checks the service's pump marks and the settings files the CLI finds. Before `name` removes “pump”, each of those files needs an explicit mark for that output. Mark the pump in each installation on **Fans** or with `pump-mark`. Verify marks if names were lost. `pump-mark` shows each fan's protection. It marks fans of the OCTO the service has open, never on the device: `pump`, `not-pump`, or `automatic`, which removes the mark. Only `not-pump` takes a fan named “pump” out. Taking protection away needs `--confirm`. |
| Profiles | `set profile=2` changes only the number. Use **Profiles** to load stored settings. `profile` selects a global profile. Like `input` and `hotkey`, it needs the service and bypasses pump marks. |
| `settings-recovery` | Shows the question about settings that differ from the active profile. Add `keep` or `put-back` to see the effect, then `--confirm`. The service refuses the answer if the question changed or was answered after the command read it. Needs an updated service. |
| `override --clear-all`, `info` | Require a single OCTO and the service stopped. Overrides need firmware 1017 or later. |

`override --clear-all` resets all fan offsets and fan and strip scales
together. A protected change blocks it. An OCTO unplugged before a switch
keeps its overrides. Run the command with only that OCTO connected and
the service stopped. The service reapplies its own overrides on startup.

### Choosing other devices

With several of one model put `--serial NUMBER` before the subcommand.
Find the serial under **System**.
For aquaero give it after the subcommand. A direct read leaves the
service selection unchanged. For example,
`coldplatectl aquaero status --serial NUMBER` reads one controller.
Use `highflow-usb` for high flow USB and mps flow,
`farbwerk` for farbwerk USB and `ampinel` for the power monitor.

| Device | Review before writing |
|---|---|
| Direct writes | Refused while the service monitors, feeds, reads or changes that device. The window makes settings changes and restores Coldplate backups while the service runs. A raw restore needs the device free: switch it off on the Service page, or stop the service. **Mainboard and other sensor chips** covers high flow NEXT and farbwerk 360. It also stops the mainboard sensors and the D5 NEXT, LEAKSHIELD, aquastream, poweradjust, ampinel and farbwerk readings. A switch stops its readings and any feed that uses them. A curve that reads one goes to its fallback when that reading's hold time runs out. At a fallback of 0 % some pumps stop and others run at full speed. |
| `quadro` | Unless forced, settings and restores refuse power below 20 % for limits, fallback, preset or curve points and refuse turning off hold minimum. Changing a curve or its startup checks all 16 powers, including unchanged ones. Calibration checks affected outputs and followers. Raw `--file-address` requires all other settings to match. Change addresses separately. |
| QUADRO XML | Compare with `quadro --serial NUMBER restore backup.xml`. Omit all write options. |
| QUADRO writes | `set`, `name` and `curve --apply` go through the service. It must run with **QUADRO over USB** on, or they write nothing. The service keeps a copy, writes, reads back and saves. Only `restore --apply` writes directly. It takes the device lock. |
| QUADRO RGBpx | Run `quadro get rgbpx` to see which fields the current effects have. For example, `rgbpx.led4.speed` sets the speed on controller 4. On Scanner and Blinking, `colour1` is the background and `colour2` is the first foreground. Update an older service before editing these effects. |
| QUADRO curves | Preview `quadro --serial NUMBER curve 2 --from 25 --to 40 --low 20 --high 100`. `--shape` runs from −30 to 30. Check the listed changes, mode and affected outputs before adding `--apply`. The mode stays. Point 16 can differ from `--to` by up to 0.8 K. `--apply` needs a service with protocol 9 or later. |
| QUADRO feeds | Scripts using `quadro feed` now need a build with the `bench` feature. Saved sources still work. Use **Sensors** to change them. If the controller is unplugged, remove a source under **Service → Unavailable Controllers**. |
| `highflow` (NEXT) | `set` needs `--force` for alarms, signal changes, standby triggers and monitoring, and exceeding 500 mA. Raw restore needs it for the same risks and accepts immediate alarm risk with it. `set` and JSON restore block missing required readings and immediate alarms. Raw restores check USB current and can change the address. `reset-volume` needs `--yes`. |
| high flow NEXT RGBpx | `highflow copy-effect 2 7` previews controller 2’s effect and data source on controller 7. Check the changes and add `--apply` to save. `rgbpx.led1.source` accepts `none`, `flow`, `internal-temperature`, `external-temperature`, `conductivity`, `water-quality` or `power`. |
| high flow NEXT writes | `set`, `name`, `copy-effect --apply` and `reset-volume --yes` go through the service. Without a compatible one they change nothing. `set`, `name` and `copy-effect` need protocol 42, aquabus changes 43 and USB current 44. `reset-volume --yes` needs 20. Its preview reads the meter directly. One `set` changes one page. To undo, choose **Read Again** in the window, then **Restore Previous**, even after a service restart. What the service refuses, these commands refuse too: an unknown setting value, unsupported LED controller settings, a page that already breaks a rule and a name Coldplate cannot rebuild exactly. Only a raw restore writes such settings, with its own checks. From protocol 42 the service also applies `restore FILE.json --page PAGE --apply`. Raw restores, `--no-save`, `--no-keep` and JSON restores without a compatible service go directly to the meter. With `--no-save`, the CLI writes the settings and reads them back but skips the save command. Do not rely on a power cycle to undo the change. The window cannot undo direct writes. The CLI never retries a service error directly. A kept raw settings file can be restored. For names, use **Restore Previous** after a service write or set the names again with `highflow name`. |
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

The page lists the fans of all connected devices together. **Sensors**,
**Fans**, **Profiles** and **Global Profiles** are at the bottom.
On a wide screen they are at the side.

| To | Do this |
|---|---|
| Change a fan's power | Drag its bar, or tap the bar and set **Power**. The change is saved when you let go. |
| Give a fan its curve, target or leader back | Tap **Back to Curve**, **Back to Target** or **Back to Follow** on its bar. The page offers it after you drag such a fan, until the fan leaves the preset. |
| Choose what controls a fan | Tap the fan, then **Preset**, **Target**, **Curve** or **Follow**. The D5 NEXT has no **Follow**. Its pump has **Flow** instead. On an aquaero, choose the **Controller**. **Preset** keeps the present power for good. |
| See why a fan runs as it does | Tap the fan. The page shows its curve, temperature, power and speed. |
| Change a curve | Tap a fan in curve mode and drag the large point. The points beside it come along. To move one point, tap it first. On an aquaero, points move one at a time, up and down only. |
| Move all fans of the OCTO at once | Drag the bar between **Quieter** and **Cooler**. It adds up to 50 % to the outputs, or takes it away. **Back to 0** ends it. |
| Switch the profile | Open **Profiles** and tap it. |
| Switch the global profile | Open **Global Profiles** and tap it. |
| Take a change back | Tap **Undo**. Tap it again for the change before. The page remembers its last 20 changes until you reload it or the service restarts. A change that has no way back, such as a new data source, also ends the list. |
| See a reading over time | Open **Sensors** and tap it. |

**Quieter** and **Cooler** work on top of each fan's own offset.
They leave out fans set to 0 %, fans you drag while the offset is on,
and pumps with what follows them. **Quieter** lowers no fan below its
minimum power or 10 %. If a temperature falls very fast, a fan can stop
for a second or two. The offset ends when you turn the web
page off or stop the service. It needs OCTO firmware with manual overrides.

The page shows every device Coldplate reads, also without an OCTO.
It changes these settings:

| Device | On the web page |
|---|---|
| OCTO | Fans, curves, sensors, names, overrides and profiles |
| QUADRO | Fans, curves, sensor offsets, flow and names |
| aquaero 5 and 6 | The controller, preset, target or curve of the four fan outputs, as far as the window can change them |
| D5 NEXT | The pump, the fan and the coolant offset |
| aquastream XT | The manual fan power |
| Others | Readings only |

The page asks before the first change to a device other than the OCTO,
because these writes have not been tested on real hardware. It asks every
time you change a pump so that it could slow down, on the OCTO too. As in
the window, it does not ask when a profile or an input value slows a
pump. Until you reload the page it remembers your answers about fans.
Charts of these devices begin when the page opens.
If several OCTOs are connected, the page controls the one that is open
and names the others under **Sensors**.
Use the window for lighting, alarms, backups and the remaining settings.

**HTTP is unencrypted.** Requests are signed, but others can read
values and someone altering traffic could take over the page.
Allow TCP port 3184 or your chosen port only from your LAN.
Never forward it or use a public proxy. **Open the Port** changes the
firewall permanently. Check host rules after disabling both services.

## Home Assistant

[Pair Home Assistant](04_home-assistant.md#switching-it-on) independently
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
startup persists. Choose [export folders](02_automation-behaviour.md#automatic-exports)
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

[Telemetry](05_telemetry.md#how-to-turn-it-off) starts enabled. You can
[opt out before upgrading](05_telemetry.md#before-upgrading-from-061-or-earlier)
or in **Settings → Privacy**. Update checks are separate.

The background service checks GitHub five minutes after it starts and
every four hours, including betas. An open main window checks as often,
starting when you open it. The AppImage and the GitHub Flatpak installed
with `--user` download and install updates automatically. Coldplate
verifies the release signature, version and checksum first. An interrupted
download starts again at a later check.

The window uses the new version the next time you open it. The service
restarts to use it within seconds once every Coldplate window is closed,
also after an update you installed by hand. Until then both keep working.
It also waits while it feeds a LEAKSHIELD or shares the screen, and while
the **Quieter** and **Cooler** bar is away from 0. A global profile that
waits for its OCTO holds it back too. Restarting the computer uses the new version too.

| During that restart | What to expect |
|---|---|
| Fans and pumps | Device curves continue. Sensor values from the computer pause for about a second. Linked overrides go back to neutral as at any [normal stop](#the-service). |
| Logs and automation | They miss that moment. Alerts wait as after any start. Output actions whose condition is still met run again. |
| Global profile and input values | They stay, also when rules chose the profile. Its actions do not run again. |
| Web page | It forgets its **Undo** steps and which curve a fan set by hand had before. |
| A Flatpak service that does not start | The old one returns after up to 15 seconds and keeps running until the computer restarts. |
| An AppImage service that does not start | The old file is gone. systemd tries the new one again. Without systemd, open Coldplate. |
| Safe mode | The service waits until you restart it. |

The event log names each installed version and each restart.

Versions up to 0.7.0 do not install updates by themselves. In the
AppImage choose **Download**, then **Restart and Install**. For the
Flatpak install the new bundle from the release page.

Turn off **Download and install updates automatically** under
**Settings → Updates** to check and install by hand.
`COLDPLATE_DISABLE_AUTO_UPDATE=1` disables all built-in checks. For the
Flatpak, set it with `flatpak override --env`.
If the Flatpak cannot update itself, install the bundle from the release
page. Repository Flatpaks update through the software centre.
AppImageUpdate skips Coldplate’s signature check and writes a new file.
After that, or after downloading an AppImage by hand, switch **Start the
service when I log in** off and on again in the new version. Otherwise
the old file still starts at login. Do the same for **Open the window
when I log in** if you use it.

Older versions keep only settings they understand. Check `newer-settings`
for the saved copy. The newer version offers restoration once and keeps
the other set under `kept`.

## Accessibility

**Screen readers are unsupported.** Orca can miss fan and pump values
with units and announce disabled buttons as usable. Charts and editors
can lack names or structure. Never rely on spoken readings for cooling.
The [device collector](../collect_devices/README.md#terminal) also runs in a terminal.

Tab reaches controls. Use Space or Return to activate, arrows to adjust
and Esc to dismiss. Zoom with Ctrl+mouse wheel and reset with Ctrl+0.
Change shortcuts in Settings.
