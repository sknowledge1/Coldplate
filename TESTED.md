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

| Device | Status | Notes |
|---|---|---|
| aquaero, QUADRO, D5 NEXT, high flow NEXT, farbwerk 360, LEAKSHIELD | 🧪 | Recognised, and the kernel's readings are shown. Never tried with the real device. |
| Settings pages for these devices | 🚧 | |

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

## Ideas from other projects

Found in [aqdctl](https://github.com/detrophy/aqdctl),
[open-aqua](https://github.com/lamba92/open-aqua) and
[aquacontrol](https://github.com/raffaele-90/aquacontrol). Each says the
idea works on its own hardware. Once one is built, its status becomes 🧪
until it has been tested here.

| Idea | Status | From |
|---|---|---|
| OCTO controller source 4 is the flow sensor | 🚧 | open-aqua |
| OCTO overrides are not stored in the settings | 🚧 | aqdctl |
| OCTO RGBpx effects `0x06` and `0x19` to `0x20` are stored but stay dark | 🚧 | aqdctl |
| OCTO colour gradient `0x21`: fixed ends and colour list | 🚧 | aqdctl |
| More RGBpx effect settings: start delay, interval, run time | 🚧 | aqdctl, aquacontrol (seen on a farbwerk 360) |
| "Use the settings of another fan" copies its minimum and maximum (Coldplate says it resets them) | 🚧 | aqdctl |
| high flow NEXT readings and settings | 🚧 | aqdctl |
| QUADRO settings pages | 🚧 | open-aqua |
| D5 NEXT settings pages | 🚧 | open-aqua |
| farbwerk 360 lighting | 🚧 | aquacontrol |
| aquaero 6 LT: switching an output between PWM and DC | 🚧 | aquacontrol |
| `coldplatectl` asks for `--force` before changing a pump output | 🚧 | aqdctl |
| Put RGBpx settings back after the computer wakes | 🚧 | aquacontrol |
| Hold alarms back for a moment after the computer wakes | 🚧 | aquacontrol |
| Install the udev rule with one click, also from the Flatpak | 🚧 | open-aqua |

## Updating this file

- **You tested something:** change its mark to ✅. If you used other
  hardware or firmware, say which in Notes.
- **It failed:** keep 🧪 and say what went wrong in Notes, or open an
  issue and link it.
- **You built something:** add a row marked 🧪, or change 🚧 to 🧪.
- **You took it from another project:** name the project, as in the last
  section, and add it to `CREDITS.md`.
