# Changelog

## [0.3.1] - 2026-12-02

### Added

- Add `coldplatectl aquaero dump`: both reports as hex, serial number zeroed ([`076cc4b`](https://github.com/sknowledge1/Coldplate/commit/076cc4b), [#13](https://github.com/sknowledge1/Coldplate/issues/13))

### Fixed

- Say in the event log which hotkey was pressed, and word the power actions plainly ([`3dceea2`](https://github.com/sknowledge1/Coldplate/commit/3dceea2))
- Translate the sound names "Success" and "Warning" apart from the alert categories ([`3dceea2`](https://github.com/sknowledge1/Coldplate/commit/3dceea2))

## [0.3.0] - 2026-12-02

### Changed

- Redraw the window, overview, Automation and tray icons in one style ([`495c166`](https://github.com/sknowledge1/Coldplate/commit/495c166))
- Rename the design's "Automatic" to "Follow the system" ([`8edaae4`](https://github.com/sknowledge1/Coldplate/commit/8edaae4))
- Show the zoom level at the bottom left ([`375917a`](https://github.com/sknowledge1/Coldplate/commit/375917a), [`cf36d08`](https://github.com/sknowledge1/Coldplate/commit/cf36d08))
- Write the aquaero's whole 2707-byte settings report, then save it ([`e6fea61`](https://github.com/sknowledge1/Coldplate/commit/e6fea61), [#13](https://github.com/sknowledge1/Coldplate/issues/13))
- Wait 200 ms between control reports, and retry once after a refusal ([`e6fea61`](https://github.com/sknowledge1/Coldplate/commit/e6fea61))

### Added

- Check an update's signature before the AppImage installs it ([#14](https://github.com/sknowledge1/Coldplate/pull/14))
- Keep a copy of settings from a newer Coldplate before saving over them ([#14](https://github.com/sknowledge1/Coldplate/pull/14))
- Add `coldplatectl aquaero speed` to hold an output at a set power ([`e6fea61`](https://github.com/sknowledge1/Coldplate/commit/e6fea61))
- Read more of the QUADRO, D5 NEXT, high flow NEXT and LEAKSHIELD, untested ([`e6fea61`](https://github.com/sknowledge1/Coldplate/commit/e6fea61))
- Recognise the VISION and the aquaero 4 ([`e6fea61`](https://github.com/sknowledge1/Coldplate/commit/e6fea61))
- List other fan control programs in `coldplatectl probe` ([`e6fea61`](https://github.com/sknowledge1/Coldplate/commit/e6fea61))
- Add an opt-in udev rule that gives a group access to the devices ([`e6fea61`](https://github.com/sknowledge1/Coldplate/commit/e6fea61))
- Add a security policy for reporting vulnerabilities privately ([#14](https://github.com/sknowledge1/Coldplate/pull/14))

### Fixed

- Keep the window's size when zooming ([`e6b4df6`](https://github.com/sknowledge1/Coldplate/commit/e6b4df6))
- Let Ctrl with the keypad's 0, + and - zoom too ([`1ff189b`](https://github.com/sknowledge1/Coldplate/commit/1ff189b))
- Make the navigation headings stand out in dark Plasma colour schemes ([`47b0983`](https://github.com/sknowledge1/Coldplate/commit/47b0983))
- Show the copper tray icon in colour again, with the active profile's dot ([`f33628b`](https://github.com/sknowledge1/Coldplate/commit/f33628b))
- Draw chart lines and Automation wires exactly along their areas ([`f871c80`](https://github.com/sknowledge1/Coldplate/commit/f871c80))
- Accept QUADRO and D5 NEXT status reports longer than expected ([`e6fea61`](https://github.com/sknowledge1/Coldplate/commit/e6fea61))
- Find USB sensor chips again after wake and hot-plug ([`e6fea61`](https://github.com/sknowledge1/Coldplate/commit/e6fea61))

## [0.2.0] - 2026-12-02

### Changed

- **Breaking:** Move the tray icon into the service; closing the window only closes it ([#12](https://github.com/sknowledge1/Coldplate/pull/12))
- **Breaking:** Start the Flatpak at login through the Background portal ([#8](https://github.com/sknowledge1/Coldplate/pull/8))
- **Breaking:** Keep the Flatpak's screenshots and exports in its own folder unless one is chosen ([#9](https://github.com/sknowledge1/Coldplate/pull/9))
- Follow the KDE guidelines: title case, only Noto Sans, at the desktop's font size ([`291154b`](https://github.com/sknowledge1/Coldplate/commit/291154b), [`d07694d`](https://github.com/sknowledge1/Coldplate/commit/d07694d))
- Take the Plasma colour scheme, accent colour, high contrast and reduced motion ([`2a4a971`](https://github.com/sknowledge1/Coldplate/commit/2a4a971))
- Look for updates only in the Flatpak from GitHub releases ([#8](https://github.com/sknowledge1/Coldplate/pull/8))
- Shorten the software centre listing and the data source block's texts ([#7](https://github.com/sknowledge1/Coldplate/pull/7), [#8](https://github.com/sknowledge1/Coldplate/pull/8))

### Added

- Add untested `coldplatectl` commands for five more devices ([#7](https://github.com/sknowledge1/Coldplate/pull/7))
- Let an OCTO fan follow the flow sensor, and add more lighting effect settings ([#7](https://github.com/sknowledge1/Coldplate/pull/7))
- Save before sleep and hold alert actions for 15 seconds after wake ([#7](https://github.com/sknowledge1/Coldplate/pull/7))
- Ask for `--force` before `coldplatectl` changes a pump's output ([#7](https://github.com/sknowledge1/Coldplate/pull/7))
- Add an "Allow Access" button that installs the udev rule ([#7](https://github.com/sknowledge1/Coldplate/pull/7))
- Ask which to use when both the AppImage and the Flatpak are installed ([#9](https://github.com/sknowledge1/Coldplate/pull/9))
- Stop cleanly from the desktop's background-app stop button ([#12](https://github.com/sknowledge1/Coldplate/pull/12))
- Zoom with Ctrl and +, -, 0 or the mouse wheel; add KDE's shortcuts ([`77e0658`](https://github.com/sknowledge1/Coldplate/commit/77e0658))
- Make every control usable by keyboard and screen reader ([`37a7302`](https://github.com/sknowledge1/Coldplate/commit/37a7302))
- Remember the window's size, and raise it on a second start ([`def74cc`](https://github.com/sknowledge1/Coldplate/commit/def74cc))
- Ask for attention in the tray while a device alarm is active ([`4b4b29f`](https://github.com/sknowledge1/Coldplate/commit/4b4b29f))
- Translate the desktop entry and listing into German; add a one-colour icon ([`fceb5d3`](https://github.com/sknowledge1/Coldplate/commit/fceb5d3))
- Document what is tested on real hardware in `TESTED.md` ([#7](https://github.com/sknowledge1/Coldplate/pull/7))

### Removed

- **Breaking:** Remove "Start hidden in the tray" and keeping the window in the tray ([#12](https://github.com/sknowledge1/Coldplate/pull/12))

### Fixed

- Refuse an aquaero write when its settings report is not 1025 bytes ([#13](https://github.com/sknowledge1/Coldplate/issues/13))
- Show a window that started hidden on the first click ([#11](https://github.com/sknowledge1/Coldplate/pull/11))

## [0.1.2] - 2026-12-01

### Changed

- Start light when the desktop has no preference, unless its GTK theme is dark ([#6](https://github.com/sknowledge1/Coldplate/pull/6))

### Added

- Let the AppImage update itself from GitHub releases ([#6](https://github.com/sknowledge1/Coldplate/pull/6))
- Add update information and a `.zsync` file for AppImageUpdate ([#6](https://github.com/sknowledge1/Coldplate/pull/6))

## [0.1.1] - 2026-12-01

### Fixed

- Bring the libraries the AppImage's window needs where the system lacks them ([#5](https://github.com/sknowledge1/Coldplate/pull/5))
- Find Aqua Computer devices that Linux gave no hidraw node ([#3](https://github.com/sknowledge1/Coldplate/pull/3))

## [0.1.0] - 2026-11-28

_First release._

[0.3.1]: https://github.com/sknowledge1/Coldplate/releases/tag/v0.3.1
[0.3.0]: https://github.com/sknowledge1/Coldplate/releases/tag/v0.3.0
[0.2.0]: https://github.com/sknowledge1/Coldplate/releases/tag/v0.2.0
[0.1.2]: https://github.com/sknowledge1/Coldplate/releases/tag/v0.1.2
[0.1.1]: https://github.com/sknowledge1/Coldplate/releases/tag/v0.1.1
[0.1.0]: https://github.com/sknowledge1/Coldplate/releases/tag/v0.1.0
