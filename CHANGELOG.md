# Changelog

## [0.6.1] - 2026-12-14

_Later releases carry their version in their file names, and an AppImage before 0.6.1 finds them only after this update._

### Changed

- Find releases whose AppImage and checksum files carry their version ([#352](https://github.com/sknowledge1/Coldplate/pull/352))

## [0.6.0] - 2026-12-12

### Changed

- **Breaking:** Require proof of origin or `--unknown-bytes` for unexplained restore changes ([#236](https://github.com/sknowledge1/Coldplate/pull/236))
- Match a program in an automation by its full name, ignoring case ([#199](https://github.com/sknowledge1/Coldplate/pull/199))
- Report what an aquaero speed command sent and how to check the result ([#188](https://github.com/sknowledge1/Coldplate/pull/188), [#191](https://github.com/sknowledge1/Coldplate/pull/191))
- Show which udev installation command works for each package ([#213](https://github.com/sknowledge1/Coldplate/pull/213))

### Added

- Monitor the PC and OCTO from Home Assistant on the local network ([#219](https://github.com/sknowledge1/Coldplate/pull/219), [#232](https://github.com/sknowledge1/Coldplate/pull/232))
- Let Home Assistant switch selected profiles, set inputs and supply sensor values ([#237](https://github.com/sknowledge1/Coldplate/pull/237))
- Offer local discovery and a Water minus room sensor on the Remote page ([#237](https://github.com/sknowledge1/Coldplate/pull/237))
- Show each QUADRO’s own fans, sensors, supply voltage and firmware ([#230](https://github.com/sknowledge1/Coldplate/pull/230))
- Offer recovery for damaged service state and a review of the OCTO alarms ([#227](https://github.com/sknowledge1/Coldplate/pull/227))
- Explain why an OCTO is unavailable on first start ([#215](https://github.com/sknowledge1/Coldplate/pull/215))

### Fixed

- Wait for the right OCTO before a global profile applies device settings ([#234](https://github.com/sknowledge1/Coldplate/pull/234))
- Check settings and names together before an OCTO import writes either ([#233](https://github.com/sknowledge1/Coldplate/pull/233))
- Keep temporary alarm changes out of saved OCTO settings ([#223](https://github.com/sknowledge1/Coldplate/pull/223))
- Preserve other fan and strip values when changing overrides from the command line ([#229](https://github.com/sknowledge1/Coldplate/pull/229))
- Keep pending saves with their OCTO across a disconnect ([#228](https://github.com/sknowledge1/Coldplate/pull/228))
- Keep refused settings out of the next start and identify unreadable service settings ([#231](https://github.com/sknowledge1/Coldplate/pull/231), [#200](https://github.com/sknowledge1/Coldplate/pull/200))
- Leave time for software sensors during a queue of edits ([#220](https://github.com/sknowledge1/Coldplate/pull/220))
- Reject non-finite settings and keep linked overrides within their limits ([#197](https://github.com/sknowledge1/Coldplate/pull/197), [#198](https://github.com/sknowledge1/Coldplate/pull/198))
- Report failed e-mail and MQTT deliveries once ([#221](https://github.com/sknowledge1/Coldplate/pull/221))
- Keep the service running when a thread or a client connection fails ([#203](https://github.com/sknowledge1/Coldplate/pull/203), [#202](https://github.com/sknowledge1/Coldplate/pull/202))
- Read logged values after the clock goes back ([#201](https://github.com/sknowledge1/Coldplate/pull/201))
- Restore desktop pages when a screen returns or changes scale ([#195](https://github.com/sknowledge1/Coldplate/pull/195), [#210](https://github.com/sknowledge1/Coldplate/pull/210))
- Read exported pages back and draw charts with very small ranges ([#196](https://github.com/sknowledge1/Coldplate/pull/196), [#206](https://github.com/sknowledge1/Coldplate/pull/206))
- Open a large window maximised when it would extend beyond the screen ([#214](https://github.com/sknowledge1/Coldplate/pull/214))
- Limit socket lines, mail replies and audio band ranges ([#205](https://github.com/sknowledge1/Coldplate/pull/205), [#204](https://github.com/sknowledge1/Coldplate/pull/204))

## [0.5.0] - 2026-12-06

### Changed

- **Breaking:** Need `--unknown-bytes` to restore OCTO bytes Coldplate does not know ([#179](https://github.com/sknowledge1/Coldplate/pull/179))
- **Breaking:** Refuse keys other than `output1` to `output4` in `coldplatectl aquaero set` ([#140](https://github.com/sknowledge1/Coldplate/pull/140))
- Label sizes in bytes GiB and MiB; the numbers stay the same ([#122](https://github.com/sknowledge1/Coldplate/pull/122))
- Know OCTO 1019, QUADRO 1032 and farbwerk 360 1022; name f003 "high flow USB / MPS" ([#147](https://github.com/sknowledge1/Coldplate/pull/147), [#145](https://github.com/sknowledge1/Coldplate/pull/145))
- Say in `probe`, `aquaero set` and `aquaero speed` that the pwm files set a preset ([#95](https://github.com/sknowledge1/Coldplate/pull/95), [#97](https://github.com/sknowledge1/Coldplate/pull/97), [#98](https://github.com/sknowledge1/Coldplate/pull/98))
- Shorten `probe` for an aquaero's unused interfaces and for the older devices ([#96](https://github.com/sknowledge1/Coldplate/pull/96), [#146](https://github.com/sknowledge1/Coldplate/pull/146), [#155](https://github.com/sknowledge1/Coldplate/pull/155))

### Added

- Read an aquaero's sensors and fans in the service, read-only, and show them on its page ([#138](https://github.com/sknowledge1/Coldplate/pull/138), [#150](https://github.com/sknowledge1/Coldplate/pull/150), [#141](https://github.com/sknowledge1/Coldplate/pull/141))
- Show sensors, controllers and power limits in `aquaero status` and `aquaero get` ([#106](https://github.com/sknowledge1/Coldplate/pull/106), [#153](https://github.com/sknowledge1/Coldplate/pull/153), [#101](https://github.com/sknowledge1/Coldplate/pull/101), [#139](https://github.com/sknowledge1/Coldplate/pull/139), [#151](https://github.com/sknowledge1/Coldplate/pull/151))
- Say what an aquaero does before `aquaero speed` sends 0 % to a PWM output ([#152](https://github.com/sknowledge1/Coldplate/pull/152))
- Show unknown setup bits in `get`; list unknown OCTO bits in `restore` and `diff` ([#165](https://github.com/sknowledge1/Coldplate/pull/165), [#176](https://github.com/sknowledge1/Coldplate/pull/176), [#178](https://github.com/sknowledge1/Coldplate/pull/178))
- Show the D5 NEXT's alarm word, farbwerk 360 offsets and high flow NEXT's second flow ([#163](https://github.com/sknowledge1/Coldplate/pull/163), [#171](https://github.com/sknowledge1/Coldplate/pull/171), [#160](https://github.com/sknowledge1/Coldplate/pull/160))
- Warn in `quadro set`, `restore --apply` and `quadro status` when an aquaero is on USB ([#173](https://github.com/sknowledge1/Coldplate/pull/173))
- Name in `probe` each driver's Linux release, what its pwm files set, and unloading it ([#156](https://github.com/sknowledge1/Coldplate/pull/156), [#157](https://github.com/sknowledge1/Coldplate/pull/157), [#102](https://github.com/sknowledge1/Coldplate/pull/102), [#158](https://github.com/sknowledge1/Coldplate/pull/158))

### Fixed

- Copy and paste in the Flatpak on KDE Plasma Wayland ([#123](https://github.com/sknowledge1/Coldplate/pull/123))
- Read kernel flows in l/h and kernel temperatures below 0 °C right ([#149](https://github.com/sknowledge1/Coldplate/pull/149), [#148](https://github.com/sknowledge1/Coldplate/pull/148))
- Load a `--config` file from the older settings folder after the move, not defaults ([#115](https://github.com/sknowledge1/Coldplate/pull/115))
- Note a refused shutdown, restart, suspend or hibernate as an Error in the event log ([#118](https://github.com/sknowledge1/Coldplate/pull/118))
- Name the command that gives an output back after `aquaero speed` with the flag it needs ([#175](https://github.com/sknowledge1/Coldplate/pull/175))
- Bound page numbers out of range; leave out and count drawings that cannot be drawn ([#128](https://github.com/sknowledge1/Coldplate/pull/128), [#110](https://github.com/sknowledge1/Coldplate/pull/110), [#111](https://github.com/sknowledge1/Coldplate/pull/111), [#127](https://github.com/sknowledge1/Coldplate/pull/127))
- Report a password prompt closed on KDE as closed, not as refused access ([#117](https://github.com/sknowledge1/Coldplate/pull/117))
- Name the chosen folder in Export Data messages in the Flatpak ([#121](https://github.com/sknowledge1/Coldplate/pull/121))
- Give each package its own GNOME tray note; name the window switcher in the icon note ([#119](https://github.com/sknowledge1/Coldplate/pull/119), [#120](https://github.com/sknowledge1/Coldplate/pull/120))
- Draw the window whole on an X11 display without a window manager ([#105](https://github.com/sknowledge1/Coldplate/pull/105))
- Blame udev in `probe` only for a permission error; refuse an empty udev `--group` ([#100](https://github.com/sknowledge1/Coldplate/pull/100), [#114](https://github.com/sknowledge1/Coldplate/pull/114), [#113](https://github.com/sknowledge1/Coldplate/pull/113))
- Offer the service's Time values in the demo ([#124](https://github.com/sknowledge1/Coldplate/pull/124))

## [0.4.0] - 2026-12-05

_Settings move to `Coldplate` in the documents folder at the first start, and a version before 0.4.0 then starts without them._

### Changed

- **Breaking:** Move settings, passwords, profiles and logs to `Coldplate` in the documents folder ([#76](https://github.com/sknowledge1/Coldplate/pull/76), [#77](https://github.com/sknowledge1/Coldplate/pull/77), [#78](https://github.com/sknowledge1/Coldplate/pull/78))
- **Breaking:** Mark a fan with "pump" in its name as a pump; `coldplatectl` then asks for `--force` ([`c9846e1`](https://github.com/sknowledge1/Coldplate/commit/c9846e1), [`f0ef497`](https://github.com/sknowledge1/Coldplate/commit/f0ef497))
- **Breaking:** Require `--alarm-now`, `--unrecorded`, `--unknown-bytes` or `--force` for risky CLI writes ([`243acb7`](https://github.com/sknowledge1/Coldplate/commit/243acb7), [`b4b29f6`](https://github.com/sknowledge1/Coldplate/commit/b4b29f6), [`0d984be`](https://github.com/sknowledge1/Coldplate/commit/0d984be))
- Hide the desktop's title bar by default; Settings → Design brings it back ([#26](https://github.com/sknowledge1/Coldplate/pull/26), [#71](https://github.com/sknowledge1/Coldplate/pull/71))
- Listen to the OCTO first; send nothing below firmware 1000 and no override below 1017 ([`b4b29f6`](https://github.com/sknowledge1/Coldplate/commit/b4b29f6), [`8e7d2e4`](https://github.com/sknowledge1/Coldplate/commit/8e7d2e4))
- Hold alert actions after every service start, and a shutdown until its values are read ([`8e7d2e4`](https://github.com/sknowledge1/Coldplate/commit/8e7d2e4))
- End the service on a panic and say so at its next start; let systemd restart a hung one ([`f30b720`](https://github.com/sknowledge1/Coldplate/commit/f30b720), [`016c7fa`](https://github.com/sknowledge1/Coldplate/commit/016c7fa), [`b50b8aa`](https://github.com/sknowledge1/Coldplate/commit/b50b8aa))
- Copy a followed fan's limits to its follower; offer a fan's settings to other profiles ([`8785c94`](https://github.com/sknowledge1/Coldplate/commit/8785c94), [`b50b8aa`](https://github.com/sknowledge1/Coldplate/commit/b50b8aa))
- State that screen readers are not supported; every control stays usable by keyboard ([`fdb0440`](https://github.com/sknowledge1/Coldplate/commit/fdb0440))

### Added

- Add a Remote page: an opt-in web page, plain HTTP with a password, for fans and profiles ([#17](https://github.com/sknowledge1/Coldplate/pull/17))
- Ask before a change acts on the signal output at once; add Forget for earlier alarms ([`243acb7`](https://github.com/sknowledge1/Coldplate/commit/243acb7), [`b50b8aa`](https://github.com/sknowledge1/Coldplate/commit/b50b8aa))
- Keep each OCTO's settings as first found, and what `coldplatectl` read before a write ([`b50b8aa`](https://github.com/sknowledge1/Coldplate/commit/b50b8aa), [`0d984be`](https://github.com/sknowledge1/Coldplate/commit/0d984be))
- Add Rate limit and Hysteresis blocks, and a hysteresis and release delay for rules ([`b50b8aa`](https://github.com/sknowledge1/Coldplate/commit/b50b8aa))
- Add `coldplatectl profile`, `input`, `hotkey`, `values`, `service` and `record` ([`b50b8aa`](https://github.com/sknowledge1/Coldplate/commit/b50b8aa), [`c996c2d`](https://github.com/sknowledge1/Coldplate/commit/c996c2d))
- Import and export output actions and virtual sensors, these also for the Windows software ([`9a6376d`](https://github.com/sknowledge1/Coldplate/commit/9a6376d), [`abbe555`](https://github.com/sknowledge1/Coldplate/commit/abbe555), [#37](https://github.com/sknowledge1/Coldplate/pull/37), [#75](https://github.com/sknowledge1/Coldplate/pull/75))
- Edit overview pages and blocks by keyboard; move and zoom the log chart with the keys ([`305c6f7`](https://github.com/sknowledge1/Coldplate/commit/305c6f7))
- Let texts be selected and copied; add "Open Project Page" to Help and ask once for a star ([#25](https://github.com/sknowledge1/Coldplate/pull/25), [#31](https://github.com/sknowledge1/Coldplate/pull/31), [#33](https://github.com/sknowledge1/Coldplate/pull/33))
- Read kernel flow in l/h and LEAKSHIELD pressure in mbar, filed under the device's name ([`b2053ea`](https://github.com/sknowledge1/Coldplate/commit/b2053ea), [`9d3d442`](https://github.com/sknowledge1/Coldplate/commit/9d3d442), [#34](https://github.com/sknowledge1/Coldplate/pull/34), [#35](https://github.com/sknowledge1/Coldplate/pull/35), [#49](https://github.com/sknowledge1/Coldplate/pull/49))
- Warn when a fan can get 0 % or waits to start; offer the flow as a source only while used ([`f0ef497`](https://github.com/sknowledge1/Coldplate/commit/f0ef497), [`b2053ea`](https://github.com/sknowledge1/Coldplate/commit/b2053ea))
- Ask before using another computer's settings; touch no device while the folder is missing ([#74](https://github.com/sknowledge1/Coldplate/pull/74), [#76](https://github.com/sknowledge1/Coldplate/pull/76))
- Ask whose settings stay with both packages installed; offer back those an older one used ([#78](https://github.com/sknowledge1/Coldplate/pull/78), [#79](https://github.com/sknowledge1/Coldplate/pull/79), [#80](https://github.com/sknowledge1/Coldplate/pull/80))

### Fixed

- Write a typed number or name where it was typed; take an `override` back however it ends ([`61de157`](https://github.com/sknowledge1/Coldplate/commit/61de157))
- Let the AppImage's service finish its stop, so the device is told to keep its settings ([#52](https://github.com/sknowledge1/Coldplate/pull/52))
- Keep the password that a mail server may quote at a refused login out of the event log ([#19](https://github.com/sknowledge1/Coldplate/pull/19))
- Count a computer sensor reading older than 10 s as missing; leave a slow NVIDIA card out ([`c169d62`](https://github.com/sknowledge1/Coldplate/commit/c169d62), [#36](https://github.com/sknowledge1/Coldplate/pull/36))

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

[0.6.1]: https://github.com/sknowledge1/Coldplate/releases/tag/v0.6.1
[0.6.0]: https://github.com/sknowledge1/Coldplate/releases/tag/v0.6.0
[0.5.0]: https://github.com/sknowledge1/Coldplate/releases/tag/v0.5.0
[0.4.0]: https://github.com/sknowledge1/Coldplate/releases/tag/v0.4.0
[0.3.1]: https://github.com/sknowledge1/Coldplate/releases/tag/v0.3.1
[0.3.0]: https://github.com/sknowledge1/Coldplate/releases/tag/v0.3.0
[0.2.0]: https://github.com/sknowledge1/Coldplate/releases/tag/v0.2.0
[0.1.2]: https://github.com/sknowledge1/Coldplate/releases/tag/v0.1.2
[0.1.1]: https://github.com/sknowledge1/Coldplate/releases/tag/v0.1.1
[0.1.0]: https://github.com/sknowledge1/Coldplate/releases/tag/v0.1.0
