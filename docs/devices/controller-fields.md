# Device definitions

Run `python3 tools/regenerate.py` to rebuild this page.
The source is in [definitions](../../crates/coldplate-proto/definitions).
A dash means the definition has no entry. It grants no write access.
[Recording coverage](https://github.com/sknowledge1/virtual_devices/blob/main/docs/coverage.md)
lists the firmware of each recorded model.

| Device | USB product | Status | Settings | Names | Save |
|---|---|---|---|---|---|
| aquaero | `f001` | 1 · (min 871) | 11 · 2707 | — | — |
| aquaduct mark IV / V | `f002` | — | — | — | — |
| high flow USB / MPS | `f003` | 2 · 50/118 | — | — | — |
| farbwerk | `f00a` | 1 · 139/140 | — | — | — |
| aquastream ULTIMATE | `f00b` | 1 · 104 | — | — | — |
| VISION | `f00c` | — | — | — | — |
| QUADRO | `f00d` | 1 · (min 161) | 3 · 961 | 8 · 1013 | feature-02 |
| D5 NEXT | `f00e` | 1 · (min 118) | 3 · 809 | 8 · 773 | feature-02 |
| farbwerk 360 | `f010` | 1 · 182 (min 90) | 3 · 1666 | — | output-02 |
| OCTO | `f011` | 1 · 327 | 3 · 1631 | 8 · 1013 | output-02 |
| high flow NEXT | `f012` | 1 · 164 (min 117) | 3 · 682 | 8 · 773 | output-02 |
| LEAKSHIELD | `f014` | 1 · (min 315) | — | — | — |
| AMPINEL | `f015` | 1 · 544 | — | — | — |
| aquaero 4 | `f0b0` | — | — | — | — |
| tubemeter | `f0b1` | — | — | — | — |
| aquastream XT | `f0b6` | 4 · 66 | 6 · 51/52/66 | — | feature-02-05 |
| aquaduct mark II / III | `f0b8` | — | — | — | — |
| poweradjust 3 | `f0bd` | 3 · 49/50 | — | — | — |

Report cells give the decimal ID and byte count, including the ID.
Use `--check` to detect overlapping fields and stale generated files.

For OCTO and QUADRO, each field names its Rust variant and settings key.
The optional `editor` selects a fan control in the window.
An `input` generates a number editor. It can set a narrower range,
a step size or fewer decimal places. The report scale stays the same.
The optional `demo` gives its starting value in the simulation.
Source selection, follower rules, recovery and pump protection stay in Rust.

The limits below use raw values. Divide by ten for each decimal place.
Offsets start at the report ID. Steps are bytes per input or output.
Keys count from one. Each curve point takes another two bytes.
The [OCTO](octo-protocol.md) and [QUADRO](quadro-protocol.md) guides cover modes and sources.

## QUADRO

4 fans, 4 temperature inputs and 16 software sensors.
Settings use structure 3 and CRC-16/USB.

| Key | Byte | Step | Type | Limits | Places | Unit |
|---|---:|---:|---|---|---:|---|
| `flow.pulses-per-litre` | 6 | 0 | u16be | 10…1000 | 0 | pulses/l |
| `flow.correction` | 8 | 0 | i16be | -1000…1000 | 2 | % |
| `sensor{}.offset` | 10 | 2 | i16be | -1500…1500 | 2 | °C |
| `fan{}.hold-minimum-power` | 18 | 9 | bit 1 | 0…1 | 0 | — |
| `fan{}.start-boost` | 18 | 9 | bit 2 | 0…1 | 0 | — |
| `fan{}.minimum-power` | 19 | 9 | u16be | 0…10000 | 2 | % |
| `fan{}.maximum-power` | 21 | 9 | u16be | 0…10000 | 2 | % |
| `fan{}.fallback-power` | 23 | 9 | u16be | 0…10000 | 2 | % |
| `fan{}.chart-maximum-speed` | 25 | 9 | u16be | 0…65535 | 0 | rpm |
| `fan{}.mode` | 54 | 85 | u8 | Mode | — | — |
| `fan{}.power` | 55 | 85 | u16be | 0…10000 | 2 | % |
| `fan{}.source` | 57 | 85 | u16be | Source | — | — |
| `fan{}.target-temperature` | 59 | 85 | i16be | -5000…15000 | 2 | °C |
| `fan{}.factor-p` | 61 | 85 | u16be | 0…65535 | 0 | — |
| `fan{}.factor-i` | 63 | 85 | u16be | 0…65535 | 0 | — |
| `fan{}.factor-d` | 65 | 85 | u16be | 0…65535 | 0 | — |
| `fan{}.reset-time` | 67 | 85 | u16be | 0…65535 | 1 | s |
| `fan{}.hysteresis` | 69 | 85 | u16be | 0…65535 | 2 | K |
| `fan{}.startup-temperature` | 73 | 85 | i16be | -5000…15000 | 2 | °C |
| `fan{}.curve{}.temperature` | 75 | 85 | i16be | -5000…15000 | 2 | °C |
| `fan{}.curve{}.power` | 107 | 85 | u16be | 0…10000 | 2 | % |

These number editors override the defaults. Limits and increments use raw values.

| Key | Limits | Increment | Display places |
|---|---|---:|---:|
| `fan{}.factor-p` | 0…30000 | 1 | 0 |
| `fan{}.factor-i` | 0…30000 | 1 | 0 |
| `fan{}.factor-d` | 0…30000 | 1 | 0 |

## OCTO

8 fans, 4 temperature inputs and 16 software sensors.
Settings use structure 2 and CRC-16/USB.

| Key | Byte | Step | Type | Limits | Places | Unit |
|---|---:|---:|---|---|---:|---|
| `flow.pulses-per-litre` | 6 | 0 | u16be | 10…1000 | 0 | pulses/l |
| `flow.correction` | 8 | 0 | i16be | -32768…32767 | 2 | % |
| `sensor{}.offset` | 10 | 2 | i16be | -1500…1500 | 2 | °C |
| `fan{}.hold-minimum-power` | 18 | 9 | bit 1 | 0…1 | 0 | — |
| `fan{}.start-boost` | 18 | 9 | bit 2 | 0…1 | 0 | — |
| `fan{}.minimum-power` | 19 | 9 | u16be | 0…10000 | 2 | % |
| `fan{}.maximum-power` | 21 | 9 | u16be | 0…10000 | 2 | % |
| `fan{}.fallback-power` | 23 | 9 | u16be | 0…10000 | 2 | % |
| `fan{}.chart-maximum-speed` | 25 | 9 | u16be | 0…65535 | 0 | rpm |
| `fan{}.mode` | 90 | 85 | u8 | Mode | — | — |
| `fan{}.power` | 91 | 85 | u16be | 0…10000 | 2 | % |
| `fan{}.source` | 93 | 85 | u16be | Source | — | — |
| `fan{}.target-temperature` | 95 | 85 | i16be | -32768…32767 | 2 | °C |
| `fan{}.factor-p` | 97 | 85 | u16be | 0…65535 | 0 | — |
| `fan{}.factor-i` | 99 | 85 | u16be | 0…65535 | 0 | — |
| `fan{}.factor-d` | 101 | 85 | u16be | 0…65535 | 0 | — |
| `fan{}.reset-time` | 103 | 85 | u16be | 0…65535 | 1 | s |
| `fan{}.hysteresis` | 105 | 85 | u16be | 0…65535 | 2 | K |
| `fan{}.startup-temperature` | 109 | 85 | i16be | -32768…32767 | 2 | °C |
| `fan{}.curve{}.temperature` | 111 | 85 | i16be | -32768…32767 | 2 | °C |
| `fan{}.curve{}.power` | 143 | 85 | u16be | 0…10000 | 2 | % |

These number editors override the defaults. Limits and increments use raw values.

| Key | Limits | Increment | Display places |
|---|---|---:|---:|
| `fan{}.power` | 0…10000 | 10 | 1 |
| `fan{}.factor-p` | 0…30000 | 10 | 0 |
| `fan{}.factor-i` | 0…30000 | 10 | 0 |
| `fan{}.factor-d` | 0…30000 | 100 | 0 |
| `fan{}.reset-time` | 1…600 | 1 | 1 |
| `fan{}.hysteresis` | 0…1000 | 10 | 1 |
