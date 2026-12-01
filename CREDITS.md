# Credits

Code, pictures and texts that Coldplate took from other projects. Each
keeps its own licence and copyright notice; `CONTRIBUTING.md` says which
licences can be taken.

Crates that Coldplate is built with are not listed here: they are in
`THIRD-PARTY-NOTICES.md`, which is written by a tool.

## Thank you

Coldplate's support for devices other than the OCTO, and several things it
knows about the OCTO, come from three other projects that work out the same
hardware on Linux. Thank you to their authors for sharing their work under
free licences:

- [aqdctl](https://github.com/detrophy/aqdctl) by detrophy: careful notes
  and recordings of the OCTO and the high flow NEXT.
- [open-aqua](https://github.com/lamba92/open-aqua) by Lamberto Basti and
  its testers: layouts for the QUADRO, the D5 NEXT and the farbwerk 360's
  readings.
- [aquacontrol](https://github.com/raffaele-90/aquacontrol) by Raffaele
  Schiavone: the farbwerk 360's lighting and the aquaero's PWM and DC
  switch.

Ideas taken from them without their code: aqdctl's protected channels
(`coldplatectl` asks for `--force` before changing a pump), aquacontrol's
handling of sleep and its alarm delay after waking, and open-aqua's one-click
udev rule install.

What came from them is marked 🧪 in [TESTED.md](TESTED.md) until it has
been tested with Coldplate on real hardware.

## What was taken

| What | Where in Coldplate | Taken from | Licence |
|---|---|---|---|
| high flow NEXT report layouts, limits and command frames | `crates/coldplate-proto/src/highflow/` | [aqdctl](https://github.com/detrophy/aqdctl), `7283d18` | GPL-3.0-or-later |
| high flow NEXT safety checks: signal output, USB current, alarms that would be raised at once | `crates/coldplatectl/src/highflow.rs` | [aqdctl](https://github.com/detrophy/aqdctl), `7283d18` | GPL-3.0-or-later |
| QUADRO report layouts: status, settings, fan setup and controller places, follow modes, limits | `crates/coldplate-proto/src/quadro/` | [open-aqua](https://github.com/lamba92/open-aqua), `ac7ca99` | Apache-2.0 |
| D5 NEXT report layouts | `crates/coldplate-proto/src/d5next.rs` | [open-aqua](https://github.com/lamba92/open-aqua), `ac7ca99` | Apache-2.0 |
| farbwerk 360 status report layout | `crates/coldplate-proto/src/farbwerk360/status.rs` | [open-aqua](https://github.com/lamba92/open-aqua), `ac7ca99` | Apache-2.0 |
| farbwerk 360 settings layout, effect list, LED placement table, a recorded LED record | `crates/coldplate-proto/src/farbwerk360/settings.rs` | [aquacontrol](https://github.com/raffaele-90/aquacontrol), `2299824` | GPL-3.0 |
| aquaero PWM and DC places and values | `crates/coldplate-proto/src/aquaero.rs` | [aquacontrol](https://github.com/raffaele-90/aquacontrol), `2299824` | GPL-3.0 |
