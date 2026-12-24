# What Coldplate shares

Anonymous telemetry helps us choose devices and Linux setups to test.
**It is on by default.** The service reports silently on its first start
with telemetry, including after an upgrade. This can happen at login,
before the window opens. Reports follow every seven days.

## How to turn it off

In **Settings → Privacy**, switch off **Send anonymous telemetry**.
This stops future reports. Fan control and update checks keep working.

To opt out before the first report, run your package's command before
starting the service or opening Coldplate.

| Package | Command |
|---|---|
| AppImage | `./Coldplate-0.8.0-x86_64.AppImage coldplatectl telemetry off` |
| Flatpak | `flatpak run --command=coldplatectl io.github.sknowledge1.Coldplate telemetry off` |
| Native | `coldplatectl telemetry off` |

Use `status` to check or `on` to resume. The demo and standalone collector
never report. Builds without a server remember your choice and collect nothing.

### Before upgrading from 0.6.1 or earlier

These versions lack the command. The AppImage updater restarts the service
immediately. Run this as your usual user before **Restart and Install**
or a Flatpak upgrade.

```sh
folder="$HOME/.var/app/io.github.sknowledge1.Coldplate/config/coldplate/telemetry"
case "${COLDPLATE_FOLDER:-}" in /*) folder="$COLDPLATE_FOLDER/state/telemetry" ;; esac
mkdir -p "$folder" && touch "$folder/off"
```

Both packages check this file before collection.

## What goes into a report

- Each Aqua Computer model seen over USB, once. Devices on aquabus alone
  may be missing. AMPINEL, aquaduct and tubemeter count as `other`. An empty list gives `none`, a failed search may give `unknown`.
- Host Linux distribution, desktop, kernel without custom build names
  and Coldplate service version. Versions include up to three numbers.
  Flatpak may see only the desktop's major version.
- Package (AppImage, Flatpak or other) and session (Wayland or X11).
  Missing fields read `unknown` and unrecognised names read `other`.

Reports exclude serial numbers, computer and user names, installation IDs,
paths, readings, settings, logs and anything from the device collector.

## Where it goes

Coldplate sends HTTPS requests to `coldplate-telemetry.fancy-hill-3ee9.workers.dev/v1`.
Cloudflare sees your IP address. An unusual combination of fields could
identify a computer in transit.

The [Worker](../tools/telemetry/worker.js) stores separate weekly totals
per category in Cloudflare D1. It saves neither IP addresses nor individual
reports. Each report clears totals outside the latest 52 weeks.
Totals count reports, so we cannot tell how many people sent them.
We publish these totals in [the survey](09%20survey.md).

## When another report is due

AppImage and Flatpak share your choice even without access to Documents.
The next report time for this computer is in `state/telemetry/` under
[Coldplate’s folder](06_architecture.md#where-things-are-kept).
A Flatpak without access to Documents keeps it in its own data folder.
A custom `COLDPLATE_FOLDER` has its own choice and schedule.

After a missed week, the service sends once at next start. It waits at
least six hours after a failed delivery and a week after a format rejection.
