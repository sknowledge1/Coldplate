# What has been tested

What Coldplate has done on real hardware, and what still waits for a test.
Everything was tested on one OCTO (firmware 1021) and one desktop, unless a
row says otherwise.

| Mark | Meaning |
|---|---|
| ✅ | **Tested.** Coldplate did this on real hardware, and it worked. |
| 🧪 | **To test.** Built, but not yet checked on real hardware. It may come from another project that says it works. |
| 🚧 | **Not built yet.** Planned or wanted. |

Tested something? See [Updating this file](#updating-this-file) at the end.

## OCTO: readings

| Feature | Status | Notes |
|---|---|---|
| Temperatures, fan speed, power, voltage and current | ✅ | |
| Software sensors fed from the computer | ✅ | Sent once a second, read back in the status report |
| Temperature and fan speed alarms | ✅ | |
| Flow reading and flow alarm | 🧪 | No flow sensor attached |
| Temperatures below 0 °C | 🧪 | No sensor has ever been below 0 °C |

## OCTO: settings

| Feature | Status | Notes |
|---|---|---|
| Fan modes: power preset, target temperature, curve, use the settings of another fan | ✅ | Written to all eight fans |
| Minimum, maximum and fallback power, start boost, hold minimum | ✅ | |
| Controller speeds (P, I, D, reset time, hysteresis) | ✅ | |
| Names, kept after a power cut | ✅ | |
| Saving, so settings survive a power cut | ✅ | Twice the device still started with older settings; the service puts the profile back |
| Saving and restoring all settings (`dump`, `restore`) | ✅ | |
| Reading the Windows software's backup files | ✅ | |
| Device profiles 1 to 4 | ✅ | |
| Controller override (offsets and scale) | ✅ | |
| Temperature sensor offsets | ✅ | |
| Flow calibration | ✅ | |
| Alarm limits below 0 °C | 🧪 | Written correctly; whether the device reads them correctly is unknown |
| RGBpx lighting | 🧪 | No LEDs attached: the bytes match recordings, but how it looks is unchecked |
| Signal output | 🧪 | Nothing attached |
| RGBpx effects that follow sound or the screen | 🚧 | |
| Writing backup files for the Windows software | 🚧 | Its checksum is unknown |
| Firmware updates and factory reset | 🚧 | |

## Other devices

Built from other projects' work, for the command line only
(`coldplatectl quadro`, `highflow`, `farbwerk360`, `d5next`, `aquaero`).
The window shows these devices' kernel readings, but has no settings pages
for them yet.

| Feature | Status | Notes | From |
|---|---|---|---|
| QUADRO readings | 🧪 | One open-aqua user found they match the Windows software (firmware 1033) | open-aqua |
| QUADRO fan modes, powers, start boost, hold minimum, sensor offsets, flow pulses | 🧪 | open-aqua's fixes for saving on firmware 1034 were never confirmed | open-aqua |
| QUADRO controller speeds and flow correction | 🧪 | Places assumed from the OCTO | |
| QUADRO asks for `--force` before a pump could go below 20 % | 🧪 | | |
| high flow NEXT readings | 🧪 | | aqdctl |
| high flow NEXT settings, names and volume counter reset | 🧪 | aqdctl checked these writes only against recordings (firmware 1017) | aqdctl |
| high flow NEXT asks for `--force` for the signal output, high USB current, alarms raised at once | 🧪 | | aqdctl |
| farbwerk 360 readings | 🧪 | | open-aqua |
| farbwerk 360 lighting: brightness, effect, colours and place of LED controllers in use | 🧪 | Firmware 1025. Adding or removing LED controllers is not built | aquacontrol |
| D5 NEXT readings and settings | 🧪 | Only reads: it drives a pump | open-aqua |
| aquaero 6 LT: PWM or DC per output | 🧪 | Firmware 2104. Not saved to the device's memory | aquacontrol |
| aquaero, LEAKSHIELD and others: the kernel's readings in the window | 🧪 | Never tried with the real device | |
| Settings pages in the window for these devices | 🚧 | The service handles one OCTO for now | |

## The computer and the desktop

| Feature | Status | Notes |
|---|---|---|
| AMD processor and graphics card temperatures | ✅ | |
| NVIDIA graphics card temperatures | ✅ | |
| Intel processor and graphics temperatures | 🧪 | |
| Desktop pages kept behind other windows on KDE Plasma | ✅ | |
| The same on other desktops | 🚧 | They show as a frameless window |
| 240 frames a second at 3840×2160 | ✅ | Frame-time test |
| AppImage and Flatpak install | ✅ | |
| Exporting a log to a file from the Flatpak | 🧪 | |
| Flatpak: start at login through the desktop's portal (service, window, both, wait, refusal) | 🧪 | |
| Flatpak: black or white icon in the task bar (KDE Plasma) | 🧪 | KWin accepted it in a demo run; not checked on screen |
| Flatpak without permission to run programs outside it: "Allow Access" shows the commands, Copy works, actions and rules say why they don't run | 🧪 | Try with `flatpak override --user --no-talk-name=org.freedesktop.Flatpak io.github.sknowledge1.Coldplate` |
| Flatpak built without the GitHub mark: no update check, Updates points to the software centre | 🧪 | |
| Flatpak: screenshots in Coldplate's own folder, or a folder chosen in Settings | 🧪 | |
| Flatpak: automatic exports in Coldplate's own folder, or a folder chosen through the file dialog, still written after a reboot | 🧪 | |
| Flatpak: drive space of the home drive | 🧪 | |
| The tray icon from the service: menu, "Open Coldplate" with the click's activation token, "Quit Coldplate" | 🧪 | Its D-Bus calls answered as meant in a test without the device on KDE Plasma; not tried from the packages |
| Flatpak: the stop button of KDE Plasma's and GNOME's background apps stops the service cleanly; one tray icon on KDE Plasma; the status line | 🧪 | |
| GNOME without tray icons: the note in Settings and the notice | 🧪 | |
| Tray icon by name with the profile's dot as an overlay; asking for attention during a device alarm | 🧪 | |
| Colours of the Plasma colour scheme in Automatic, followed when the scheme changes | ✅ | Breeze Dark, in a demo run |
| High contrast and reduced motion from the desktop | 🧪 | |
| The desktop's font size, and the zoom as a scale on top of it | ✅ | Plasma with Noto Sans 11 pt; zoom by `--zoom` in a demo run |
| Keyboard shortcuts, zoom by keys and by Ctrl with the mouse wheel, changing shortcuts in Settings | 🧪 | |
| A second start brings the window to the front with its activation token | 🧪 | The second start handed over and quit; the raise not checked on screen |
| The window's size kept between starts | 🧪 | |
| Every control by keyboard; roles, names and values for a screen reader | 🧪 | Not yet heard with Orca |
| AppImage and Flatpak both installed: Coldplate asks which one to use | ✅ | |
| Switching between them while both run; only one service drives the device | ✅ | Settings unchanged byte for byte after each switch |
| The package not chosen starts no service, and its `coldplatectl` refuses writes | ✅ | Start at login not tried |
| A second service, with the choice file missing, never takes the device and runs no automation | ✅ | |

## Ideas from other projects

Found in [aqdctl](https://github.com/detrophy/aqdctl),
[open-aqua](https://github.com/lamba92/open-aqua) and
[aquacontrol](https://github.com/raffaele-90/aquacontrol). Each says the
idea works on its own hardware. Built ones are 🧪 until they have been
tested here.

| Idea | Status | From |
|---|---|---|
| OCTO controller source 4 is the flow sensor, offered on the fan page (read as 10 l/h per 1 °C, assumed) | 🧪 | open-aqua |
| OCTO overrides are not stored in the settings (docs only) | 🧪 | aqdctl |
| OCTO RGBpx effects `0x06` and `0x19` to `0x20` stay dark, so they are not offered | 🧪 | aqdctl |
| OCTO colour gradient `0x21`: fixed ends, and adding a limit as recorded | 🧪 | aqdctl |
| More RGBpx effect settings: start delay, interval, run time | 🧪 | aqdctl, aquacontrol |
| What the Windows software writes when a fan is set to follow another: aqdctl says it copies the other fan's limits, Coldplate's notes say it resets them | 🚧 | aqdctl |
| `coldplatectl` asks for `--force` before changing a fan marked as a pump, or a fan the pump follows | 🧪 | aqdctl |
| Before the computer sleeps, settings not yet saved are saved; after it wakes, the usual check puts them back if the device lost them | 🧪 | aquacontrol |
| Alert actions wait a moment after the computer wakes (15 s, set on the Service page) | 🧪 | aquacontrol |
| "Allow Access" button installs the udev rule with one password prompt, also from the Flatpak | 🧪 | open-aqua |

## Updating this file

- **You tested something:** change its mark to ✅. If you used other
  hardware or firmware, say which in Notes.
- **It failed:** keep 🧪 and say what went wrong in Notes, or open an
  issue and link it.
- **You built something:** add a row marked 🧪, or change 🚧 to 🧪.
- **You took it from another project:** name the project, as in the last
  section, and add it to `CREDITS.md`.
