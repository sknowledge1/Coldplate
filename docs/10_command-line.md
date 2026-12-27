# The command line

`coldplatectl` helps with diagnosis, recovery without a window and scripts.
[The window](01_user-guide.md) does everything else.

Use `coldplatectl --help` and each command's `--help` for fields and
options.

| Package | Start it with |
|---|---|
| Native | `coldplatectl` |
| AppImage | `./Coldplate-0.10.0-x86_64.AppImage coldplatectl` |
| Flatpak | `flatpak run --command=coldplatectl io.github.sknowledge1.Coldplate` |

```sh
coldplatectl service           # 0 with OCTO, 1 without OCTO, 2 without service
coldplatectl collect           # the downloaded device collector in the terminal
coldplatectl values --json     # service readings
coldplatectl status            # OCTO readings
coldplatectl dump backup/      # OCTO reports
coldplatectl restore backup/feature-03.bin  # preview only
```

## Choosing a device

With several of one model put `--serial NUMBER` before the subcommand.
Find the serial under **System**.
For aquaero give it after the subcommand. A direct read leaves the
service selection unchanged. For example,
`coldplatectl aquaero status --serial NUMBER` reads one controller.
Use `highflow-usb` for high flow USB and mps flow,
`farbwerk` for farbwerk USB and `ampinel` for the power monitor.

## Before any change

Preview before adding `--apply`. Check the device, pump power and alarms.
A change can take effect immediately even with `--no-save`.

These rules hold for the OCTO, QUADRO, high flow NEXT and farbwerk 360.
The tables below name what differs.

| Rule | What it means |
|---|---|
| Changes go through the service | `set`, `name` and the commands that change effects or curves need a running service that is new enough. Without one they write nothing and say why. The service keeps a copy, writes, reads back and saves. |
| A raw restore writes directly | So does a QUADRO JSON restore. On the OCTO a restore goes through the service when one runs. Elsewhere it needs the device free: switch it off on the Service page, or stop the service. The window cannot undo a direct write. A kept raw settings file can be restored. |
| The same refusals | On high flow NEXT and farbwerk 360, what the service refuses, a command refuses too: an unknown setting value or table, unsupported LED controller settings, a page that already breaks a rule or a name Coldplate cannot rebuild exactly. Only a raw restore writes such settings, with its own checks. A service error is never retried directly. |
| Undo | Choose **Read Again** in the window, then **Restore Previous**, even after a service restart. For the OCTO use its [backups](01_user-guide.md#backups-and-undo). |
| Unknown bytes | Unexplained raw changes need `--unknown-bytes` unless the dump matches. Keep `input-01.bin` beside the settings file. Both status reports must be readable, equally long and have the same nonblank serial. |
| Old or missing status | Missing or short status reports and firmware below 1000 normally block writes. An unknown firmware can still allow reads. |

While the service monitors, feeds, reads or changes a device, a direct
write is refused. The window makes settings changes and restores Coldplate
backups while the service runs.

**Mainboard and other sensor chips** on the Service page covers high flow
NEXT and farbwerk 360. It also stops the mainboard sensors and the D5 NEXT,
LEAKSHIELD, aquastream, poweradjust, AMPINEL and farbwerk readings. A switch
stops its readings and any feed that uses them. A curve that reads one goes
to its fallback when that reading's hold time runs out. At a fallback of
0 % some pumps stop and others run at full speed.

## Copies kept before a write

Direct writes normally keep 20 copies per kind under `before-write` in
[Coldplate's folder](06_architecture.md#where-things-are-kept).
In the OCTO's `octo-…` folder, look for `-requested.bin` after manual
edits or `-automatic.bin` after automatic changes and global profile
switches. Each group keeps 20 settings and 20 names copies.
The service leaves direct and earlier files alone.

If a copy fails, check the folder and retry the refused write.
Automatic OCTO changes and global profiles go ahead and log the failure.
Where offered, `--no-keep` skips that protection.

## OCTO

| Task | Protection |
|---|---|
| `status`, `get`, `diff`, `dump` | Follow the open OCTO by serial. If the service has none open, these commands can read a single connected OCTO directly. |
| `set`, `name` | Need a service from protocol 62. Pump and immediate alarm confirmations for `set` need protocol 63 at both ends. A sensor offset that reaches a pump needs 73. `name` saves at once. `set` saves about 4 s later. |
| `restore` | Takes a settings copy only. For `feature-08` names copies, use [Review Saved Names](01_user-guide.md#backups-and-undo) in the window. It uses the service when it runs, including previews, and then refuses `--no-save`. Otherwise it writes directly. Outside speed signal mode, immediate signal action needs `--alarm-now`. |
| `retry-save` | A delayed save rereads the reports first. If the OCTO changed, the service holds the save. Put the profile back when asked, or check settings and names and use `retry-save` or **Retry Save**. If another program changed the names, Coldplate puts the profile back but does not save it. A confirmed OCTO restart ends the hold. A service restart keeps it. Finish recovery before downgrading. Older versions ignore the pending save file. |
| Profiles | `set profile=2` changes only the number. Use **Profiles** to load stored settings. `profile` selects a global profile. Like `input` and `hotkey`, it needs the service and bypasses pump marks. |
| `settings-recovery` | Shows the question about settings that differ from the active profile. Add `keep` or `put-back` to see the effect, then `--confirm`. The service refuses the answer if the question changed or was answered after the command read it. Needs an updated service. |
| `override --clear-all`, `info` | Require a single OCTO and the service stopped. Overrides need firmware 1017 or later. |

`override --clear-all` resets all fan offsets and fan and strip scales
together. A protected change blocks it. An OCTO unplugged before a switch
keeps its overrides. Run the command with only that OCTO connected and
the service stopped. The service reapplies its own overrides on startup.

### Pump marks

Unless given `--force`, `set`, `restore --apply` and `override --clear-all`
protect pumps and fans whose settings they use.

| Case | What happens |
|---|---|
| A name contains “pump” | The service marks an unmarked output. If it cannot save the marks, a warning lists the outputs. Their names still protect them. Check the event log, fix the settings file error and let the service retry on the next connection. |
| A rename drops “pump” | The service marks the output first or refuses the rename. Before `name` removes the word, each settings file the CLI finds needs an explicit mark for that output. |
| Several installations | The service and CLI can use different settings folders. `set` and `restore --apply` check the service's marks and the files the CLI finds. Mark the pump in each installation on **Fans** or with `pump-mark`. |
| `pump-mark` | Shows each fan's protection. It marks fans of the OCTO the service has open, never on the device: `pump`, `not-pump`, or `automatic`, which removes the mark. Only `not-pump` takes a fan named “pump” out. Taking protection away needs `--confirm`. |
| Names were lost | Verify the marks. |

## QUADRO

`set`, `name` and `curve --apply` need the service with **QUADRO over USB** on.

| Task | What differs |
|---|---|
| Low power | Unless forced, settings and restores refuse power below 20 % for limits, fallback, preset or curve points and refuse turning off hold minimum. Changing a curve or its startup checks all 16 powers, including unchanged ones. Calibration checks affected outputs and followers. |
| `curve` | Preview `quadro --serial NUMBER curve 2 --from 25 --to 40 --low 20 --high 100`. `--shape` runs from −30 to 30. Check the listed changes, mode and affected outputs before adding `--apply`. The mode stays. Point 16 can differ from `--to` by up to 0.8 K. `--apply` needs a service with protocol 9 or later. |
| RGBpx | Run `quadro get rgbpx` to see which fields the current effects have. For example, `rgbpx.led4.speed` sets the speed on controller 4. On Scanner and Blinking, `colour1` is the background and `colour2` is the first foreground. Update an older service before editing these effects. |
| `restore --apply` | JSON and raw files both write directly. Switch **QUADRO over USB** off first. The window cannot undo it. Keep the copy made before the write. |
| Raw restore | `--file-address` requires all other settings to match. Change addresses separately. |
| XML | Compare with `quadro --serial NUMBER restore backup.xml`. Omit all write options. |

## high flow NEXT

One `set` changes one page.

| Task | What differs |
|---|---|
| `set` | Needs `--force` for alarms, signal changes, standby triggers and monitoring, and exceeding 500 mA. Blocks missing required readings and immediate alarms. |
| `copy-effect` | `highflow copy-effect 2 7` previews controller 2’s effect and data source on controller 7. Check the changes and add `--apply`. `rgbpx.led1.source` accepts `none`, `flow`, `internal-temperature`, `external-temperature`, `conductivity`, `water-quality` or `power`. |
| `reset-volume` | Needs `--yes` and a new enough service. **It cannot be undone.** Its preview reads the meter directly. |
| JSON restore | `restore FILE.json --page PAGE --apply` goes through a new enough service, otherwise directly. Blocks missing required readings and immediate alarms. |
| Raw restore | Needs `--force` for signal changes, standby triggers and monitoring, more than 500 mA, alarm changes in signal modes 3–5, a flow alarm switched on while standby does not cover it, alarms that would be raised at once and alarms whose reading is missing. Two flow readings that disagree about the alarm need it too. **It writes other alarm changes without `--force`.** It can change the address. |
| `--no-save`, `--no-keep` | Go directly to the meter. With `--no-save`, the CLI writes the settings and reads them back but skips the save command. Do not rely on a power cycle to undo the change. |
| Names | Undo a service write with **Restore Previous**. After a direct write set the names again with `highflow name`. |

## farbwerk 360

Change offsets and lighting with separate `set` commands. The service also
refuses a field the effect hides and flag bits outside its switches.

| Task | What differs |
|---|---|
| Numbering | The `first-led` setting starts at 0 here, on QUADRO and on high flow NEXT. The window starts at 1. Outputs here also start at 0. |
| `copy-effect` | Takes source then destination controller, 1–20. Preview before applying. |
| `duplicate-controller 2`, `remove-controller 7` | Preview a copy or removal. Add `--apply` to save. To undo, preview `restore FILE` with the copy kept before it. |
| `move-controller` | `farbwerk360 --serial NUMBER move-controller 2 --strip 2 --first-led 9` previews controller 2 on RGBpx 3 at LEDs 10–24. Check overlaps. Add `--apply` to write and save. Keep the backup for recovery. |
| JSON restore | One page uses a compatible service when one runs, otherwise it goes directly. `restore FILE --page rgbpx` puts back the next controller a JSON backup of this unit holds. |
| Raw restore | A file that undoes exactly one duplication, removal or put-back and changes nothing else needs no `--unknown-bytes`, wherever it lies. To undo a put-back, what the file holds for that controller must also equal what removing it leaves. To undo a duplication, what the file holds for the unused controller is written too. The preview lists it. |
