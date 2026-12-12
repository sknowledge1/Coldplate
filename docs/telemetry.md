# What Coldplate shares

We use anonymous telemetry to choose which Aqua Computer devices and
Linux setups to test. It helps us spot gaps in our compatibility checks.
It is **on by default** in Settings. Builds without a telemetry server
remember your choice and collect or send no telemetry.

The first report goes out when the service first starts with this feature,
including after an upgrade. This can happen at login, before the window
opens. The service sends the next report seven days later. It shows no
prompt or notification.

## How to turn it off

Open **Settings → Privacy** and switch off **Send anonymous telemetry**.
This stops future reports. It cannot recall a report already sent.
Fan control and update checks keep working.

To opt out before the first report, run the command for your package
before opening Coldplate or starting its service.

| Package | Command |
|---|---|
| AppImage | `./Coldplate-x86_64.AppImage coldplatectl telemetry off` |
| Flatpak | `flatpak run --command=coldplatectl io.github.sknowledge1.Coldplate telemetry off` |
| Native | `coldplatectl telemetry off` |

Replace `off` with `status` to check or `on` to switch it back on.
The demo and the standalone device collector never send telemetry.

### Before upgrading from 0.6.0 or earlier

Those versions have no telemetry command. The AppImage updater restarts
the service immediately. To opt out before **Restart and Install** or a
Flatpak upgrade, run these commands as your usual user.

```sh
folder="$HOME/.var/app/io.github.sknowledge1.Coldplate/config/coldplate/telemetry"
case "${COLDPLATE_FOLDER:-}" in /*) folder="$COLDPLATE_FOLDER/state/telemetry" ;; esac
mkdir -p "$folder" && touch "$folder/off"
```

Both packages check this file before collecting anything.

## What goes into a report

| Item | Example | How Coldplate finds it |
|---|---|---|
| Aqua Computer models | OCTO, D5 NEXT | Each model seen over USB counts once. A device connected only through aquabus may be missing |
| Linux distribution and version | Fedora 45 | The host's operating system information, even inside the Flatpak |
| Desktop and version | KDE Plasma 6.8.4 | The desktop session and, where available, a version from Plasma, GNOME, Cinnamon or MATE |
| Kernel and version | Linux 6.19.5 | The running kernel, without custom build names |
| Coldplate version | 0.6.0 | The version of the running service |
| Installation | AppImage | AppImage, Flatpak or other |
| Session | Wayland | Wayland or X11, from the desktop session |

Coldplate sends up to three numbers for a version. A rolling distribution
may have none. The Flatpak may see only the desktop's main version.
Missing details appear as `unknown`, unrecognised names as `other`.
An empty model list counts as `none`. A failed search can show `unknown`.

Reports contain no serial numbers, computer or user names, installation IDs,
file paths, readings, settings or logs. The separate device support report
stays out of telemetry.

## Where it goes

Coldplate sends the report over HTTPS to a Cloudflare Worker at
`coldplate-telemetry.fancy-hill-3ee9.workers.dev/v1`.
Cloudflare sees your IP address to handle the connection.
An unusual combination of details could distinguish a computer in transit.

The Worker adds to separate weekly totals for each category in Cloudflare D1.
It saves neither IP addresses nor individual reports.
Each new report clears totals older than the latest 52 weeks.
We count reports, so we cannot tell how many different people sent them.

## When another report is due

AppImage and Flatpak share your choice and schedule on this computer.
Moving your settings or changing profiles keeps both. Coldplate uses a local
computer mark to tell schedules apart. Reports never include that mark.
A custom `COLDPLATE_FOLDER` has its own choice and schedule.

After a missed week the service sends one report when it next runs.
If delivery fails, it waits at least six hours between attempts.
If the server rejects the format, it waits a week.
