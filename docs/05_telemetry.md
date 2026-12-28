# What Coldplate shares

Anonymous telemetry helps us choose devices and Linux setups to test. **It is on
by default.** The service reports silently on its first start, also after an
upgrade and before a window opens, then every seven days.

## How to turn it off

Switch off **Send anonymous telemetry** in **Settings → Privacy**. To opt out
before the first report, run this before starting the service or window:

| Package | Command |
|---|---|
| AppImage | `./Coldplate-0.10.0-x86_64.AppImage coldplatectl telemetry off` |
| Flatpak | `flatpak run --command=coldplatectl io.github.sknowledge1.Coldplate telemetry off` |
| Native | `coldplatectl telemetry off` |

Use `status` to check or `on` to resume. Demo and collector never report.
Update checks
are separate. AppImage and Flatpak share the choice. A custom `COLDPLATE_FOLDER` has its own.

### Before upgrading from 0.6.1 or earlier

These versions lack the command, and an update starts the service at once. Run
this as your usual user first:

```sh
folder="$HOME/.var/app/io.github.sknowledge1.Coldplate/config/coldplate/telemetry"
case "${COLDPLATE_FOLDER:-}" in /*) folder="$COLDPLATE_FOLDER/state/telemetry" ;; esac
mkdir -p "$folder" && touch "$folder/off"
```

## What goes into a report

- Each Aqua Computer model seen over USB, once. Devices on aquabus alone may be
  missing. AMPINEL, aquaduct and tubemeter
  count as `other`. An empty list gives `none`, a failed search may give `unknown`.
- Linux distribution, desktop, kernel without custom build names and Coldplate
  version, each with up to three version numbers.
- Package (AppImage, Flatpak or other) and session (Wayland or X11). Missing
  fields read `unknown`, unrecognised names `other`.

Never serial numbers, computer or user names, installation IDs, paths, readings,
settings, logs or anything from the collector.

## Where it goes

By HTTPS to `coldplate-telemetry.fancy-hill-3ee9.workers.dev/v1`. Cloudflare sees
your IP address. An unusual combination of fields could identify a computer in
transit. The [Worker](../tools/telemetry/worker.js) stores separate weekly totals
per category in Cloudflare D1, neither IP addresses nor single reports. Each report
clears totals outside the latest 52 weeks. Totals count reports, not people. We
publish them in [the survey](09_survey.md).

After a missed week the service sends once at its next start. It waits at least six
hours after a failed delivery and a week after a format rejection.
