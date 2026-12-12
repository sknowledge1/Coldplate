# What the OCTO's settings do

`docs/devices/octo-protocol.md` says where a setting is stored; this file
says what the device does with it. Measured on an OCTO with firmware 1021,
one setting at a time, with a software sensor as a temperature set at will.
"Controller output" is the status report's term. "Output" is the power the
fan gets. `crates/coldplate-ui/src/firmware.rs` is these rules as code, and
the made-up device of `coldplate --demo` runs on it.

## The four modes

**Power preset.** The fan gets the preset exactly; minimum, maximum and
"hold minimum power" play no part. With limits of 20 % and 60 %, a preset of
1 % gives 1 % and 100 % gives 100 %. The open-aqua project says otherwise;
see "Where other projects disagree" in `docs/devices/octo-protocol.md`.

**Curve controller.** The controller output is read off the curve by
straight lines between the points. Below the first point it holds that
point's power, above the last the last point's. The output is
minimum + controller output x (maximum - minimum). Hysteresis has no effect.

The controller runs or is stopped. It stops when the curve gives 0 % and
starts again when the source reaches the startup temperature. While running
it follows the curve also below that. A curve that never gives 0 % never
stops. Stopped, it gives 0 %, or the minimum with "hold minimum power" on.

It runs if the controller output was above 0 % the second before, in any
mode. The minimum from "hold minimum power" does not count, so such a fan
stays at its minimum until the startup temperature. Writing settings, the
same or others, does not change whether it runs. Measured, with the startup
temperature at 25 °C:

| Before | Then, at 22 °C on the curve | Result |
|---|---|---|
| stopped at 15 °C, then a fallback of 45 % while the source had no value | value back | runs on its curve at once: 6.67 % from the controller, 22.66 % with limits of 20 % and 60 % |
| the same with a fallback of 0 % | value back | stays stopped |
| power preset of 30 % | switched to the curve | runs |
| power preset of 0 % | switched to the curve | stays stopped |

From the target temperature to the curve was not measured; the model
assumes the same rule.

**Target temperature.** The output rises while the source is above the
target and falls while it is below. It is fitted between minimum and
maximum as for the curve. A loop every 25 ms works it out in whole numbers.
The error is source minus target in hundredths of a kelvin; the controller
output is in hundredths of a percent.

```
output = floor((16 x P x error + D x memory) / 4096) + I part,
         kept between 0 and 100 %
```

| Part | What it adds | Measured |
|---|---|---|
| P | P x error / 256 | P 1000 gives 3.9 % per kelvin |
| I | each loop adds I x error / 131072 to the I part, kept between 0 and 100 %: I x error / 3276.8 % a second, taken away the same way below the target; the reset time plays no part | I 1000 gives 0.3 % a second per kelvin |
| D | D x memory / 4096, see "D memory"; Coldplate passes D and the reset time to the device as they are | |
| Rounding | P and D are added, then rounded down once | rounding each on its own, or to the nearest, does not match the device |
| Hysteresis | a dead band: while the error is smaller than it, the output stays what the last loop outside the band worked out, which need not be a value any report showed; an error as large as the hysteresis is outside | the D memory goes on stepping with the real error inside the band |

The loop runs only in target mode, with a source that has a value.
Otherwise the D memory, the I part and the loop count that times the steps
stand still, and carry on from there later. That is in a power preset,
with no source, or while a software sensor has no value.

*Overflow.* The device adds in signed 32 bits without guarding against
overflow. 16 x P x error goes wrong when P x error passes 134217727, that
is above 1342177 / P kelvin. The output is then wrong, often 0 %.

| P | Overflows above |
|---|---|
| 30000 | 44.7 K |
| 15000 | 89.5 K |
| 4000 | 335 K |

The I part is a sum in 1/131072 of 0.01 % that stops at 100 %. Adding
I x error wraps once it would pass 2^31 - 1. Measured with a target of
0 °C:

| Setting | Error | Output |
|---|---|---|
| P 30000 | 44.70 K | 100 % |
| P 30000 | 44.75 K | 0 % |
| P 30000 | 90 K | 61.11 %, that is (16 x 30000 x 9000 - 2^32) / 4096 |
| P 30000 | 120, 200 and 300 K | 100 % again, by chance |
| P 30000 | -44.75 K | 100 % |
| P 30000 | -90 K | 0 |
| I 30000 | 270 K | held 100 % |
| I 30000 | 279, 280 and 290 K | cycled loop by loop through 0, I x error / 131072 (63.85, 64.08 and 66.37 %), 100 % and 0 |

D with errors this large was not measured (see the end). The fan page warns
above a factor P of 3650. There a source at 327.67 °C and a target of
-40 °C could reach the limit. Coldplate writes what is asked all the same.

*D memory.* A hidden number in hundredths of a kelvin. Every N-th loop it
becomes the error minus what it was; N is the reset time in tenths of a
second (0 counts as 1). That is a step every quarter of the reset time:
every second at 4 s, every 25 ms at 0 and 0.1 s.

- Two memories in a row add up to the error. Over two steps the D part
  thus averages D x error / 8192: an extra P of D / 32. It is not a
  response to how fast the temperature changes. On a ramp of r per step
  the memory is error / 2 + r / 4. The slope adds only D x r / 16384.
- Over the average sits a swing that changes sign every step; a cycle takes
  half the reset time. At 4 s the output is high one second and low the
  next. At 1 s it steps four times a second, and a once-a-second reading
  shows a steady offset. It never fades. Each change of the error between
  two steps changes its size by half that change. The sign is set by which
  step it falls on, so with a noisy sensor it wanders and can grow large.
- It follows the error, so a new target acts on it like a change of
  temperature. P does not scale it. With D 0 it keeps stepping and only the
  output leaves it out. Writing settings, the same or others, does not
  reset it.
- P 0, D 1000, reset time 4 s, source 1 K above target: 0.64 % and 0 in
  turn, second by second. The memory was about 2.65 K and -1.65 K in turn.
- Five measured runs had random values at random moments, target changes,
  hysteresis, a power preset, no source and a sensor timing out. The model
  gives every report but about one in a hundred. Those fall within a few
  milliseconds of a memory step.

**Use settings of another fan.** The fan gets the other fan's controller
output and output. Its own minimum, maximum, "hold minimum power" and
controller override are ignored; only its own start boost still acts.
Chains work; a fan following itself keeps the output it had. Coldplate
offers only fans with settings of their own. Each follower keeps its
own automatic speed scale. Choosing the mode in the window or on the
web page copies the followed fan's flags, minimum, maximum and manual
chart speed. The Windows
software does the same (see `docs/devices/octo-protocol.md`). Other followers of that fan get them
too, except pumps, and none before the window knows names and pump marks.
A pump set to follow gets them and keeps that maximum afterwards.
`coldplatectl set` writes only the mode. The fallback stays the
follower's own.

## What applies in every mode

**Start boost.** While it is switched on, a fan given more than 0 % with no
speed signal gets 100 %, whatever it had before. That covers standstill, a
stall, and turning the switch on with the fan standing. Boost can last
past the first speed reading. The fan then gets the requested power.
The controller shows the request throughout. Changing the request does
not end the boost. While it acts, the status report sets flag `0x04`
and the fan page shows it. Too little power to keep the fan turning
brings the boost back.

| Case | Measured |
|---|---|
| One fan | the boost lasted 2 to 3 seconds |
| Spare fan on output 8, asked for 25 % and 40 % from rest | Both starts gave four reports at 100 % with flag `0x04`. Speed was nonzero in the third and fourth. The fifth showed the requested power. |
| Same spare without boost | It stayed stopped at 5 % and 8 % and started at 10 %. After a drop from 10 % to 5 %, the speed reading held for three reports and then fell to zero. |
| Current on output 8 | At 5 % it read 0 mA. At full power it settled near 81 mA. During boost it reached 118 mA. |
| A header without a speed signal | the output stays at 100 %. [quadroctl](https://github.com/TimSC/quadroctl) (commit `895107e`) reports the same on a QUADRO, for a fan without a speed signal |
| Fan 1 asked for 3 % (also as a fallback) | full power, then stopped at 3 %; its speed reading held about 3 seconds and the boost came again: a cycle of about 6 seconds for as long as 3 % was asked |
| Fan 1 from standstill | started only at 10 % and stopped at 5 %; without the boost 8 % left it standing |
| Fan 1's current | stalled 7 mA, during a boost 72 to 90 mA |

**Fallback power.** When a controller's source has no value, the fan gets
the fallback power exactly, not fitted between the limits. 45 % with limits
of 20 % and 60 % gives 45 %, in curve and target mode alike. "Hold minimum
power" does not apply: a fallback of 0 % switches the fan off. A power
preset has no source and never falls back. When the value comes back the
controller takes over at the next report.

| Source | Falls back |
|---|---|
| A software sensor not supplied | after 15 seconds, counted from its own last real value; "no value" (`0x7FFF`) does not shorten them |
| A sensor not connected, or no source | at once |
| The flow sensor, with no flow meter fitted | yes (reported by open-aqua; the made-up device of `--demo` has no flow meter and does the same) |

**Controller override.** The host can lay an input offset, an output offset
and an output scale over each fan's controller. The result is fitted
between the limits as usual:

```
(controller(source + input offset) + output offset) x output scale
```

On a power preset the input offset is added to the output too:
(preset + input offset + output offset) x scale.

| Preset | Override | Output |
|---|---|---|
| 30 % | output offset 10 %, scale 2 | 80 % |
| 0 % | offsets of 20.8, scale 2 | 83.2 % |
| 0 % | the input offset alone | 41.6 % |
| 0 % | output offset 20 %, scale 1 | 20 % |
| 0 % | output offset 20 %, scale 0 | 0 % |

The device keeps an override until told otherwise and reports what it
holds. That an override is gone after a power loss is assumed: every
restart looked at had neutral overrides. Coldplate's service compares what
the device holds with what is wanted once a second. It sends the override
again when they differ.

## Starting again

The device runs on the computer's standby power only as far as the
computer gives it. On the computer measured, switching off, restarting and
suspending to memory each cut its 12 V. The device started again with the
computer. It then usually holds the settings it was last told to keep (but
see below), and nothing written without the save command after them. What
the host laid over the controllers and fed to the software sensors is gone
until sent again.

Twice the device came up with settings held weeks before, not the ones it
had kept last. They put the pump on a curve from 5 %, minimum power 3 %.
Why is not known.

| Date | Before it |
|---|---|
| 2026-11-26 | a restart of the computer; earlier that day a shutdown had hung and the device had been without power for about half an hour |
| 2026-11-28 | the computer had been off for about a day |

The status report counts the starts and gives the checksum of a saved copy
of the settings (`docs/devices/octo-protocol.md`). That is how Coldplate
notices such a start; see `docs/architecture.md`.

## Alarms

| Alarm | Raised for | After |
|---|---|---|
| Temperature | a sensor above its upper limit | about 2 seconds |
| Temperature | a sensor not connected | within 3.5 seconds of its switch going on |
| Flow | a flow below its lower limit | |
| Speed | a fan with output but no speed (none at 0 %) | about 5 seconds without speed |

The status report has two words of alarm bits: raised now, and raised since
the device started. An alarm stays in the second until its switch is
turned off. The Forget button on the Alarms page uses this; see
`docs/architecture.md`. No alarm changed any fan's or the pump's output;
an alarm drives the signal output.

Apart from alarms, the device marks a fan with output but no speed signal.
Coldplate shows a warning on its page and colours its tile, whether or not
its speed alarm is on, keeping no timer of its own. On an empty header
given 10 %, 20.8 % and 20 %, the mark rose 5 s after the output each time.
It went at once with the output back at 0 %.

## What the fan and alarm pages take

The fields take the ranges below; the device holds wider ones. A typed
number is rounded to the decimals shown, a half away from zero. Whole
percent: 1.234 is 1 %, 2.5 is 3 %. The fan, alarm and
sensor pages and the controller override refuse a number outside the range
and keep the field's value. They judge it as typed: 0.05 s is refused as a
reset time though it would round to 0.1 s. The window's other fields bring
such a number into range. The arrows step from the value as it is
(10.05 °C to 11.05 °C). `crates/coldplate-engine/src/typed.rs` does this for
every number field of the window.

| Field | Range | Shown to | Arrows |
|---|---|---|---|
| Power preset, minimum, maximum and fallback power | 0 to 100 %; the minimum not above the maximum | 1 % | 1 % |
| Target temperature | -40 to 120 °C | 0.1 °C | 1 °C |
| Factors P and I | 0 to 30000 | 1 | 10 |
| Factor D | 0 to 30000 | 1 | 100 |
| Reset time (D) | 0.1 to 60 s | 0.1 s | 0.1 s |
| Hysteresis | 0 to 10 K | 0.1 K | 0.1 K |
| Curve point temperature, startup temperature | -20 to 110 °C | 0.1 °C | 1 °C |
| Curve point controller output | 0 to 100 % | 0.1 % | 1 % |
| Top of the speed scale (manual) | 100 to 20000 rpm | 1 rpm | 100 rpm |
| Upper limit of a temperature alarm | -20 to 100 °C | 0.1 °C | 1 °C |
| Lower limit of the flow alarm | 0 to 300 l/h | 0.1 l/h | 1 l/h |
| Override: input offset, output offset | -100 to 100 K, % | 0.1 | |
| Override: output scale | 0 to 10 | 0.001 | |

**Temperatures below zero.** The firmware reads target, startup and curve
temperatures signed, as written (alarm limits: see the end). Measured with
a software sensor fed from -40 °C to 3 °C:

| Setting | Source | Result |
|---|---|---|
| Points -5 °C 40 % and 5 °C 80 % | -8, -2, 0 and 3 °C | 40, 52, 60 and 72 % |
| | -4.99 °C; 4.99 °C | 40.04 %; 79.96 % |
| | -30 and -40 °C | 40 % |
| Points -5 °C 0 % and 5 °C 80 %, startup -2 °C | -8 °C | stopped |
| | -4, -3 and -2.01 °C | still stopped |
| | -2.00 °C | running, at 24 % |
| The same, startup 2 °C | 2.00 °C, not 1.99 °C | started |
| The same, startup -20 °C | as soon as the curve gave anything | started (0.08 % at -4.99 °C) |
| Target -5 °C, P 2560 | -8, -5.5 and -5 °C | 0 |
| | -4.99 °C | 0.10 % |
| | -4, -2, 0 and 3 °C | 10, 30, 50 and 80 % |
| Target 5 °C | -2 °C | 0 |
| I 4000 | 2 K above the target | rose 2.44 % a second |
| | 2 K below | fell as fast, down to 0 |

**In other units.** In °F these are shown and typed to a tenth, and the
curve's axis and the sensor readings are in °F:

| Field | Range in °F |
|---|---|
| Target temperature | -40 to 248 °F |
| Curve points, startup temperature | -4 to 230 °F |
| Upper alarm limits | -4 to 212 °F |
| The curve's automatic setup | as for curve points |

What is typed becomes hundredths of a degree Celsius, rounded to the
nearest. A sensor's offset and the hysteresis are differences and stay in
K. The lower flow limit has three decimals in litres a minute, two in US
gallons an hour and four in US gallons a minute. That reaches every tenth
of a litre an hour the device keeps. It is rounded to the nearest of those
and never above 300 l/h. The device always gets
hundredths of a degree Celsius and tenths of a litre an hour; a field not
typed in writes nothing.

| Typed | Written |
|---|---|
| 100 °F | 37.78 °C |
| 121 °F | 49.44 °C |
| 1 l/min | 60.0 l/h |
| 10 gal/h | 37.9 l/h |
| 79.25 gal/h | 300.0 l/h |
| 79.26 gal/h | refused |

**Controller source.** Offered: the four temperature sensors, and software
sensors fed a temperature (°C, °F or K, sent converted to °C). That
includes one whose source was removed or is not found, if it was last fed
a temperature; the service keeps that in its state. "None" is not offered.
A controller following nothing (`0xFFFF`) is marked.

A controller reads a software sensor as hundredths of a degree whatever
feeds it. Temperatures and percentages are always sent in hundredths. A
software sensor that is a controller's source and fed anything else is
sent no value. The fan then runs at its fallback power, not on a power or
speed read as about 0 °C. The controller is framed in red with a line
saying so. One set earlier to a sensor fed a percentage goes on following
that number (12.34 % as 12.34 °C). It does so rather than take its
fallback power, which may be lower than its curve gives.

**The curve's automatic setup.** It takes the lowest and highest
temperature (to 0.1 °C), the power at each (whole percent) and a shape. The
shape runs from -30 to 30. The first power may be the higher, for a falling
curve. Every change writes the whole curve and the startup temperature.
Opening it writes nothing; its fields start from the curve's first and last point
and a shape of 0.

```
step    = (highest - lowest) / 15, rounded to 0.1 K
T(i)    = lowest + i x step                     i = 0 .. 15
x       = i / 15,  k = 1 + 0.07 |shape|
f       = x^k             for a shape of 0 and above
        = 1 - (1 - x)^k   below 0
P(i)    = low power + (high power - low power) x f,
          cut down to 0.01 %; below 1 % it is 0
startup = lowest + 1.5 x step
```

The last point may lie past the highest temperature. 27 to 40 °C gives a
step of 0.9 K and a last point at 40.5 °C. Every point written for the
shapes 0, ±10, 24 and ±30 follows this. The tests in
`crates/coldplate-engine/src/curve.rs` hold some of them. Coldplate
writes the temperatures exact to the hundredth, never a hundredth low
(33.29 for 33.3) as a float on the way would.

**Points set by hand.** One point of the sixteen is shown at a time, with
arrows to step. One taken hold of in the plot becomes the one shown and is
ringed. A point typed or dragged past its neighbour takes its place, its
power with it, and stays shown; two may share a temperature. A drag, of a
point or the startup line, is written once when it ends. It is written to
0.01 °C and 0.01 %; above the plot a point is at 100 %.

**Controller override.** Typed numbers are sent together when applied. A
part can follow a value instead. Offered: input values, virtual sensors, a
fan's power, the alarm state and the profile.

| Part | Follows | Taken as |
|---|---|---|
| Output offset | percentages and values without a unit | as it is, in hundredths on the wire (20.8 % is 2080) |
| Output scale | percentages and values without a unit | a percentage is a share (20.8 % is 0.208); a value without a unit is the factor itself (profile 2 is a scale of 2) |
| Input offset | those, and temperatures | as it is; a temperature is a step: in K or °C the offset in kelvin as it is, in °F five ninths of it (9 °F is 5 K), nothing taken off for a scale's zero |

A missing value gives its part the neutral number at once (no offset,
scale 1). One past the typed range gives the nearest end of it. Making
input values for an override replaces the link of each part asked for and
keeps the others. Those values start at their startup value, not their
last one, each time the service starts. When the service stops it sends
nothing; the device keeps its override until it loses power.

## What the RGBpx page takes

What is written for each setting was measured; how an effect looks was
not (no LEDs). The page writes only what the user changes.

**Strips and brightness.** One switch turns both strips on and off;
brightness is 0 to 100 %, stored as the percentage times 2.55.

**Brightness override.** A scale from 0 to 10 with three decimals (1.2345
becomes 1.235) multiplies each strip's brightness. It is typed and applied,
or follows a value as a fan's output scale does. The service lays it over
the strip as it does a fan's override; a strip has no offsets. "Make an
Input Value and Link It" makes `OCTO.Strip n.Output scale`, 0 to 2,
starting at 1, two decimals, and links the scale to it. The row shows the
scale and the brightness the device reports.

**LED controllers.** Up to six per strip, each on a run of its 90 LEDs;
runs may overlap. A name goes into names slots 8 to 19, up to the 23
characters a slot holds. Every effect setting has its measured range;
colours are typed as `#rrggbb` and kept as hue, saturation and value.

| Action | Result |
|---|---|
| Drag a controller's bar | moves the first LED |
| Drag its end | changes the count |
| Drag its start | moves the first LED, the end kept; neither end passes the other or leaves the strip (Coldplate's own choice) |
| Add a controller | takes the first free record of its strip, with a rotating rainbow on LEDs 1 to 15 |
| Remove one | leaves its record as the device leaves an empty one |
| Duplicate one | copies the record and the name |
| Choose an effect | writes the record it starts with, keeping only the place on the strip |
| Add a colour | red; a list holds six at most, a background counted |
| Add a limit (bar graph, colour switch, colour gradient) | halfway between the lowest value shown and the first limit, with a red part above it |
| "Take a Limit Away" | removes the first limit and its part |

**Data source.** Choosing one sets where both curves start and end by what
it measures. Taking it away lets go of what followed it and puts the
curves back to 0 to 1000. Source values are whole numbers from -10000 to
10000. The speed at either end is 0 to 100 %. The brightness is 0 to 100 %,
stored as the percentage times 2.55, dropping the remainder.

| Measures | Curves |
|---|---|
| A temperature | 20 to 70 |
| The flow | up to 300 |
| A percentage | up to 100 |
| A speed | up to 2500 |
| A software sensor nothing feeds | up to 1000 |

**Sound and screen.** AMBIENTpx needs the computer to send what it shows
many times a second. Coldplate does not, so it does not set it up. A
controller that has it keeps it, and the page says so. Sound effects follow
Coldplate's [sound levels](octo-protocol.md#sound-selector-0x0a); the LEDs'
answer is open.

## Not measured

| What | Note |
|---|---|
| The signal output | nothing connected |
| Whether an empty header can show a small speed | [streamdeck-aquacomputer](https://github.com/Avarios/streamdeck-aquacomputer) (commit `fd8cbae`) reports about 148 rpm on an unconnected QUADRO output. The empty headers here were marked without speed |
| What voltage an empty header given a speed reports | The kernel driver's repository says it may swing between 0 and about 12 V while the OCTO tries to set up the PWM signal ([aquacomputer_d5next-hwmon](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon) README and issue 7, closed as not reproducible). Five single status reports here, the empty output 8 at 11 to 100 %, read 12.15 to 12.16 V and 0 rpm. Single reports cannot show a swing |
| The flow alarm with a flow sensor | without one the flow is 0, below any limit |
| How the RGBpx effects look | no LEDs |
| Which switch of a single colour and a flame makes the brightness follow the data source | Coldplate offers the one the other effects use |
| How the device takes a limit away, how long a controller's name may be, and how a bar's ends behave when dragged | |
| Whether a fan switched from the target temperature to the curve runs at once when the target controller gave more than 0 %, as after a preset or a fallback | the model assumes so, and waits for the startup temperature after 0 % |
| Whether a curve controller runs after the device starts, when there was no second before | Coldplate's restart notice, import check and fan page warning count it as stopped: 0 %, or the minimum with "hold minimum power" on. The model starts it running |
| Whether the firmware reads negative alarm limits signed | they are written signed; read unsigned, -1 °C would be 654.36 °C |
| Factor D with errors large enough to overflow | it is multiplied by values that stay far below the limit in practice |
| Whether the OCTO needs 200 ms between control reports | a read-back 150 ms after a write worked on firmware 1021; Coldplate waits 200 ms, the kernel driver's spacing; see `docs/architecture.md` |
