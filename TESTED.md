# What has been tested

What Coldplate does with each Aqua Computer device, and whether it has
been tried on real hardware. Tests ran on one OCTO with firmware 1021,
unless a row names other hardware.

| Mark | Meaning |
|---|---|
| ✅ | **Tested.** It worked on real hardware. |
| 🧪 | **Not yet tested.** Built, but not tried on real hardware. Some of it comes from other projects that say it works. |
| ❌ | **Does not work.** Tried on real hardware, with no effect. |

What is not built yet, and what is left out on purpose:
[the user guide](docs/user-guide.md#not-there-yet).

## OCTO

| Feature | Status |
|---|---|
| Temperatures, fan speed, power, voltage and current | ✅ |
| Software sensors fed from the computer | ✅ |
| Temperature and fan speed alarms, also below 0 °C | ✅ |
| Flow reading and flow alarm | 🧪 |
| Forget clears an alarm raised earlier | 🧪 |
| Fan modes: power preset, target temperature, curve, use the settings of another fan | ✅ |
| Minimum, maximum and fallback power, "Never go below the minimum", start boost, controller speeds | ✅ |
| Names, kept after a power cut | ✅ |
| Device profiles 1 to 4 | ✅ |
| Controller override | ✅ |
| Temperature sensor offsets and flow calibration | ✅ |
| Settings saved on the device; when it starts with older ones after a power cut, the service puts the profile back | ✅ |
| Saving and restoring all settings | ✅ |
| Reading the Windows software's backup files | ✅ |
| A notice when another program changed the settings | ✅ |
| A fan whose name holds "pump" stays marked as a pump | ✅ |
| `coldplatectl` asks for `--force` before changing a pump | ✅ |
| `coldplatectl restore --apply` asks for `--unknown-bytes` before writing bytes Coldplate does not know from a file that is not the device's own dump | 🧪 |
| A fan output's settings copied into the other device profiles | 🧪 |
| The flow sensor as a fan's controller source | 🧪 |
| RGBpx lighting | 🧪 |
| Signal output | 🧪 |
| Unsaved settings saved before the computer sleeps | 🧪 |

## Other devices

Settings from the command line (`coldplatectl quadro`, `highflow`,
`farbwerk360`, `d5next`, `aquaero`, `leakshield`), built from
[other projects' work](CREDITS.md). No settings pages in the window yet.

| Device | Feature | Status |
|---|---|---|
| QUADRO | Firmware, and each fan's speed, power, voltage and current | ✅ firmware 1034; matched an aquaero's readings of the same fans |
| QUADRO | Temperatures and flow | 🧪 |
| QUADRO | Fan modes, minimum, maximum and fallback power, start boost, controller speeds, temperature sensor offsets, flow calibration, names | 🧪 |
| QUADRO | `--force` asked before a pump could go below 20 % | 🧪 |
| high flow NEXT | Readings | 🧪 |
| high flow NEXT | Settings, names, volume counter reset | 🧪 |
| farbwerk 360 | Readings | 🧪 |
| farbwerk 360 | Lighting: brightness, effect, colours | 🧪 |
| farbwerk 360 | Temperature sensor offsets shown (only read) | 🧪 |
| QUADRO, high flow NEXT, farbwerk 360 | Saving and restoring all settings | 🧪 |
| D5 NEXT | Readings, and its settings shown (only read: it drives a pump); the alarm word, the alarm enable field and the coolant limit | 🧪 |
| aquaero | Model, firmware, and whether each output runs PWM or DC | ✅ aquaero 6 PRO, firmware 2009 and 2104 |
| aquaero | Temperatures, flows and fans; each output's limits and controller; settings bytes `0x03` to `0x06` | 🧪 |
| aquaero | Software, virtual and aquabus sensors in `status` | 🧪 |
| aquaero | Its own temperatures, flows and fans in the window, read by the service | ✅ aquaero 6 PRO, firmware 2104, Coldplate 0.5.0 in the Flatpak |
| aquaero | Its page says why readings are missing | 🧪 |
| aquaero | Switching an output between PWM and DC | 🧪 |
| aquaero | Holding an output at a power with `coldplatectl aquaero speed` | ❌ aquaero 6 PRO, firmware 2104, Coldplate 0.5.0 in the Flatpak: outputs 3 and 4 did not change |
| aquaero | Read with the kernel driver unloaded, through Linux's generic HID driver | 🧪 |
| LEAKSHIELD | Readings: pressure, temperatures, reservoir | 🧪 |
| LEAKSHIELD | Pump speed and flow fed to it | 🧪 |
| VISION, aquaero 4 | Recognised | 🧪 |
| All of these, and others the kernel reads | Readings in the window, logs and exports | 🧪 |
| Devices the kernel driver reads, but its chips `aquastreamxt`, `poweradjust3` and `highflow` | Temperatures below 0 °C from the mainline driver, in the window, logs and exports | 🧪 |
| All devices | A copy of the settings kept before each change from `coldplatectl` | 🧪 |
| All devices | `coldplatectl probe`, for a bug report | ✅ |
| high flow USB, aquastream XT, poweradjust 3 | `coldplatectl probe` leaves out the device key with the serial number | 🧪 |
| All devices | `coldplatectl record`, for a bug report | 🧪 |

## Updating this file

- **You tested something:** change its mark to ✅. Name other hardware or
  firmware after the mark.
- **It failed:** keep 🧪 and put the issue link after the mark.
- **Only part of a row works:** split the row.
- **You built something:** add a row marked 🧪. Name the project it came
  from in `CREDITS.md`.

Keep each row to what a user can do. How it was tested goes in the pull
request.
