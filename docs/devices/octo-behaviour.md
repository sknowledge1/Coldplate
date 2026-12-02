# What the OCTO's settings do

`docs/devices/octo-protocol.md` says where a setting is stored; this file says what
the device does with it, measured on an OCTO with firmware 1021 one setting
at a time, with a software sensor as a temperature set at will. "Controller
output" is the status report's term; "output" is the power the fan gets.
`crates/coldplate-ui/src/firmware.rs` is these rules as code, and the
made-up device of `coldplate --demo` runs on it.

## The four modes

**Power preset.** The fan gets the preset exactly; minimum, maximum and
"hold minimum power" play no part (limits 20 % and 60 %: a preset of 1 %
gives 1 %, 100 % gives 100 %). open-aqua says otherwise; see "Where other
projects disagree" in `docs/devices/octo-protocol.md`.

**Curve controller.** The controller output is read off the curve by
straight lines between the points, held at the first point's power below it
and the last point's above it. The output is
minimum + controller output x (maximum - minimum). Hysteresis has no effect.

The controller runs or is stopped. It stops when the curve gives 0 % and
starts again when the source reaches the startup temperature; while running
it follows the curve also below that. A curve that never gives 0 % never
stops. Stopped, it gives 0 %, or the minimum with "hold minimum power" on.

Whether it runs is what the controller output was the second before, in any
mode: above 0 % is running. The minimum from "hold minimum power" does not
count, so such a fan stays at its minimum until the startup temperature.
Stopped at 15 °C with a startup temperature of 25 °C, then a fallback of
45 % while the source had no value, then the value back at 22 °C: the fan
ran on its curve at once (6.67 % from the controller, 22.66 % with limits of
20 % and 60 %); after a fallback of 0 % it stayed stopped. A power preset of
30 % switched to the curve at 22 °C runs; one of 0 % does not. From the
target temperature to the curve was not measured; the model assumes the
same rule. Writing settings, the same or others, does not change whether it
runs.

**Target temperature.** The output rises while the source is above the
target and falls while it is below, and is fitted between minimum and
maximum as for the curve. A loop every 25 ms works it out in whole numbers:
the error is source minus target in hundredths of a kelvin, the controller
output is in hundredths of a percent.

    output = floor((16 x P x error + D x memory) / 4096) + I part,
             kept between 0 and 100 %

- P: P x error / 256; P 1000 gives 3.9 % per kelvin.
- I: each loop adds I x error / 131072 to the I part, kept between 0 and
  100 %: I x error / 3276.8 % a second, taken away the same way below the
  target. I 1000 gives 0.3 % a second per kelvin. The reset time plays no
  part.
- P and D are added, then rounded down once; rounding each on its own, or
  to the nearest, does not match the device.
- D: D x memory / 4096, see below. Coldplate passes D and the reset time to
  the device as they are.
- Hysteresis is a dead band: while the error is smaller than it, the output
  stays what the last loop outside the band worked out, which need not be a
  value any report showed. An error as large as the hysteresis is outside.
  The D memory goes on stepping with the real error inside the band.
- The loop runs only in target mode, with a source that has a value. In a
  power preset, with no source, or while a software sensor has no value,
  the D memory, the I part and the loop count that times the steps stand
  still and carry on from there later.

*Overflow.* The device adds in signed 32 bits without guarding against
overflow. 16 x P x error goes wrong when P x error passes 134217727, that is
above 1342177 / P kelvin: 44.7 K at P 30000, 89.5 K at 15000, 335 K at 4000.
The output is then wrong, often 0 %. At P 30000 and a target of 0 °C:
44.70 K gave 100 %, 44.75 K 0 %, 90 K 61.11 % (that is
(16 x 30000 x 9000 - 2^32) / 4096), 120, 200 and 300 K happened to give
100 % again, -44.75 K 100 % and -90 K 0. The I part is a sum in 1/131072 of
0.01 % that stops at 100 %, and adding I x error wraps once it would pass
2^31 - 1: with I 30000, 270 K held 100 %; 279, 280 and 290 K cycled loop by
loop through 0, I x error / 131072 (63.85, 64.08 and 66.37 %), 100 % and 0.
D with errors this large was not measured (see the end).
The fan page warns above a factor P of 3650, where a source at 327.67 °C and
a target of -40 °C could reach the limit; Coldplate writes what is asked all
the same.

*D memory.* A hidden number in hundredths of a kelvin. Every N-th loop, N
being the reset time in tenths of a second (0 counts as 1), it becomes the
error minus what it was: a step every quarter of the reset time, every
second at 4 s, every 25 ms at 0 and 0.1 s.

- Two memories in a row add up to the error, so over two steps the D part
  averages D x error / 8192: an extra P of D / 32, not a response to how
  fast the temperature changes. On a ramp of r per step the memory is
  error / 2 + r / 4, so the slope adds only D x r / 16384.
- Over the average sits a swing that changes sign every step, a cycle
  taking half the reset time: at 4 s the output is high one second and low
  the next; at 1 s it steps four times a second, and a once-a-second
  reading shows a steady offset. It never fades. Each change of the error
  between two steps changes its size by half that change, the sign set by
  which step it falls on, so with a noisy sensor it wanders and can grow
  large.
- It follows the error, so a new target acts on it like a change of
  temperature. P does not scale it. With D 0 it keeps stepping and only the
  output leaves it out. Writing settings, the same or others, does not reset
  it.
- P 0, D 1000, reset time 4 s, source 1 K above target: 0.64 % and 0 in
  turn, second by second, the memory about 2.65 K and -1.65 K in turn. On
  five measured runs (random values at random moments, target changes,
  hysteresis, a power preset, no source, a sensor timing out) the model
  gives every report but about one in a hundred falling within a few
  milliseconds of a memory step.

**Use settings of another fan.** The fan gets the other fan's controller
output and output. Its own minimum, maximum, "hold minimum power" and
controller override are ignored; only its own start boost still acts.
Chains work; a fan following itself keeps the output it had. Coldplate
offers only fans with settings of their own, shows a follower's name and
nothing else, and on choosing the mode sets the follower's flags, minimum
(3 %), maximum (100 %) and chart speed (2000 rpm) back, since the device
ignores a follower's limits and its start boost would act unseen. What the
Windows software writes there is disputed; see "Where other projects
disagree" in `docs/devices/octo-protocol.md`.

## What applies in every mode

**Start boost.** While it is switched on, a fan given more than 0 % with no
speed signal gets 100 %, whatever it had before: from standstill, after a
stall, and when the switch is turned on with the fan standing. It lasts
until the speed signal shows, 2 to 3 seconds on a real fan, then the fan
gets what was asked; the controller output shows what was asked all along.
A new power asked meanwhile does not end it. On a header without a speed
signal the output stays at 100 %. While it acts the status report sets bit
`0x04` of the fan's flags, and the fan page says so.

A power too low to keep the fan turning brings the boost back: fan 1, asked
for 3 %, ran at full power, stopped at 3 %, its speed reading held about
3 seconds, and the boost came again, a cycle of about 6 seconds for as long
as 3 % was asked (also as a fallback). The same fan started from standstill
only at 10 % and stopped at 5 %; without the boost 8 % left it standing.
Stalled like that it draws 7 mA, during a boost 72 to 90 mA.

**Fallback power.** When a controller's source has no value (a software
sensor not supplied for 15 seconds, a sensor not connected, no source), the
fan gets the fallback power exactly, not fitted between the limits: 45 %
with limits of 20 % and 60 % gives 45 %, in curve and target mode alike. A
sensor not connected and no source fall back at once; when the value comes
back the controller takes over at the next report. "Hold minimum power"
does not apply: a fallback of 0 % switches the fan off. A power preset has
no source and never falls back. The 15 seconds count from each software
sensor's own last real value; "no value" (`0x7FFF`) does not shorten
them. A fan whose source is the flow sensor, with no flow meter fitted,
runs at its fallback power too (reported by open-aqua; the made-up device
of `--demo` has no flow meter and does the same).

**Controller override.** The host can lay an input offset, an output offset
and an output scale over each fan's controller:

    (controller(source + input offset) + output offset) x output scale

fitted between the limits as usual. On a power preset the input offset is
added to the output too, (preset + input offset + output offset) x scale:
preset 30 %, output offset 10 %, scale 2 gives 80 %; preset 0 %, offsets of
20.8 and scale 2 gave 83.2 %, the input offset alone 41.6 %. The device
keeps an override until told otherwise and reports what it holds. That an
override is gone after a power loss is assumed: every restart looked at had
neutral overrides. Coldplate's service compares what the device holds with
what is wanted once a second and sends the override again when they differ.

## Starting again

The device runs on the computer's standby power only as far as the computer
gives it: on the computer measured, switching off, restarting and
suspending to memory each cut its 12 V, and the device started again with
the computer. It then usually holds the settings it was last told to keep
(but see below), and nothing written without the save command after them.
What the host laid over the controllers and fed to the software sensors is
gone until sent again.

Twice the device came up with settings it had held weeks before instead of
the ones it had kept last: the pump on a curve from 5 %, minimum power 3 %.
The first time was on 2026-11-26, after a restart of the computer (earlier
that day a shutdown had hung and the device had been without power for
about half an hour); the second on 2026-11-28, after the computer had been
off for about a day. Why is not known. The status report counts the starts
and gives the checksum of a saved copy of the settings
(`docs/devices/octo-protocol.md`), which is how Coldplate notices such a start; see
`docs/architecture.md`.

## Alarms

Alarms are raised for a temperature sensor above its upper limit, a flow
below its lower limit, and a fan with output but no speed (none at 0 %): a
temperature alarm about 2 seconds after the limit is crossed, a speed alarm
about 5 seconds after the speed is gone. The status report has two words of
alarm bits, raised now and raised since the device started; an alarm stays
in the second until its switch is turned off. No alarm changed any fan's or
the pump's output; an alarm drives the signal output.

Apart from alarms, the device marks a fan with output but no speed signal;
Coldplate shows a warning on its page and colours its tile, whether or not
its speed alarm is on, keeping no timer of its own. On an empty header given
10 %, 20.8 % and 20 %, the mark rose 5 s after the output each time and went
at once with the output back at 0 %.

## What the fan and alarm pages take

The fields take the ranges below; the device holds wider ones. A typed
number is rounded to the decimals shown, a half away from zero, then
written (whole percent: 1.234 is 1 %, 2.5 is 3 %). The fan, alarm and
sensor pages and the controller override refuse a number outside the range,
judged as typed (0.05 s is refused as a reset time though it would round to
0.1 s), and keep the field's value; the window's other fields bring such a
number into range. The arrows step from the value as it is (10.05 °C to
11.05 °C). `crates/coldplate-ui/src/typed.rs` does this for every number
field of the window.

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
| Top of the speed scale | 100 to 20000 rpm | 1 rpm | 100 rpm |
| Upper limit of a temperature alarm | -20 to 100 °C | 0.1 °C | 1 °C |
| Lower limit of the flow alarm | 0 to 300 l/h | 0.1 l/h | 1 l/h |
| Override: input offset, output offset | -100 to 100 K, % | 0.1 | |
| Override: output scale | 0 to 10 | 0.001 | |

**Temperatures below zero.** The firmware reads target, startup and curve
temperatures signed, as written (alarm limits: see the end). With a
software sensor fed from -40 °C to 3 °C:

- Points -5 °C 40 % and 5 °C 80 %: -8, -2, 0 and 3 °C gave 40, 52, 60 and
  72 %; -4.99 °C 40.04 %, 4.99 °C 79.96 %; -30 and -40 °C 40 %.
- Points -5 °C 0 % and 5 °C 80 %, startup -2 °C: stopped at -8 °C, still at
  -4, -3 and -2.01 °C, running from -2.00 °C at 24 %. With startup 2 °C it
  started at 2.00 °C, not 1.99 °C; with -20 °C as soon as the curve gave
  anything (0.08 % at -4.99 °C).
- Target -5 °C, P 2560: -8, -5.5 and -5 °C gave 0; -4.99 °C 0.10 %; -4, -2,
  0 and 3 °C 10, 30, 50 and 80 %. Target 5 °C with the source at -2 °C gave
  0. I 4000 rose 2.44 % a second at 2 K above the target and fell as fast
  at 2 K below, down to 0.

**In other units.** In °F, the target (-40 to 248 °F), curve points and
startup temperature (-4 to 230 °F), the curve's automatic setup and the
upper alarm limits (-4 to 212 °F) are shown and typed to a tenth, and the
curve's axis and the sensor readings are in °F. What is typed becomes
hundredths of a degree Celsius, rounded to the nearest: 100 °F is 37.78 °C,
121 °F 49.44 °C. A sensor's offset and the hysteresis are differences and
stay in K. In litres a minute, US gallons an hour or US gallons a minute,
the lower flow limit has three, two and four decimals, enough to reach every
tenth of a litre an hour the device keeps, rounded to the nearest of those
and never above 300 l/h: 1 l/min is 60.0 l/h, 10 gal/h 37.9 l/h,
79.25 gal/h 300.0 l/h, and 79.26 gal/h is refused. The device always gets
hundredths of a degree Celsius and tenths of a litre an hour; a field not
typed in writes nothing.

**Controller source.** Offered: the four temperature sensors and software
sensors fed a temperature (°C, °F or K, sent converted to °C), including one
whose source was removed or is not found if it was last fed a temperature
(the service keeps that in its state); not "none". A controller following
nothing (`0xFFFF`) is marked. A controller reads a software sensor as
hundredths of a degree whatever feeds it, so a software sensor that is a
controller's source is sent no value while fed anything but a temperature
or a percentage (the two always sent in hundredths): the fan runs at its
fallback power, not on a power or speed read as about 0 °C, and the
controller is framed in red with a line saying so. One set earlier to a
sensor fed a percentage goes on following that number (12.34 % as
12.34 °C) rather than its fallback power, which may be lower than its curve
gives.

**The curve's automatic setup.** Made from the lowest and highest
temperature (to 0.1 °C), the power at each (whole percent; the first may be
the higher, for a falling curve) and a shape from -30 to 30. Every change
writes the whole curve and the startup temperature; opening it writes
nothing, and its fields start from the curve's first and last point and a
shape of 0.

    step    = (highest - lowest) / 15, rounded to 0.1 K
    T(i)    = lowest + i x step                     i = 0 .. 15
    x       = i / 15,  k = 1 + 0.07 |shape|
    f       = x^k             for a shape of 0 and above
            = 1 - (1 - x)^k   below 0
    P(i)    = low power + (high power - low power) x f,
              cut down to 0.01 %; below 1 % it is 0
    startup = lowest + 1.5 x step

The last point may lie past the highest temperature: 27 to 40 °C gives a
step of 0.9 K and a last point at 40.5 °C. Every point written for the
shapes 0, ±10, 24 and ±30 follows this; the tests in
`crates/coldplate-ui/src/controller/curve.rs` hold some of them. Coldplate
writes the temperatures exact to the hundredth, never a hundredth low
(33.29 for 33.3) as a float on the way would.

**Points set by hand.** One point of the sixteen is shown at a time, with
arrows to step; one taken hold of in the plot becomes the one shown and is
ringed. A point typed or dragged past its neighbour takes its place, its
power with it, and stays shown; two may share a temperature. A drag, of a
point or the startup line, is written once when it ends, to 0.01 °C and
0.01 %; above the plot a point is at 100 %.

**Controller override.** Typed numbers are sent together when applied. A
part can follow a value instead: the output offset and scale are offered
percentages and values without a unit (input values, virtual sensors, a
fan's power, the alarm state, the profile), the input offset temperatures
as well. A value is taken as it is, in hundredths on the wire (20.8 % as an
offset is 2080), except that a percentage giving the scale is a share
(20.8 % is 0.208) while a value without a unit is the factor itself
(profile 2 is a scale of 2). A temperature giving the input offset is a
step: in K or °C the offset in kelvin as it is, in °F five ninths of it
(9 °F is 5 K), nothing taken off for a scale's zero. A value that goes
missing gives its part the neutral number at once (no offset, scale 1).
Making input values for an override replaces the link of each part asked
for and keeps the others; those values start at their startup value, not
their last one, each time the service starts. When the service stops it
sends nothing, and the device keeps its override until it loses power.

## What the RGBpx page takes

What is written for each setting was measured; how an effect looks was
not (no LEDs). The page writes only what the user changes.

**Strips and brightness.** One switch turns both strips on and off;
brightness is 0 to 100 %, stored as the percentage times 2.55.

**Brightness override.** A scale from 0 to 10 with three decimals (1.2345
becomes 1.235) multiplies each strip's brightness, typed and applied or
taken from a value offered and read as for a fan's output scale. The
service lays it over the strip as it does a fan's override; a strip has no
offsets. "Make an Input Value and Link It" makes `OCTO.Strip n.Output scale`,
0 to 2, starting at 1, two decimals, and links the scale to it. The row
shows the scale and the brightness the device reports.

**LED controllers.** Up to six per strip, each on a run of its 90 LEDs;
runs may overlap. A bar per controller shows its run: dragging it moves the
first LED, dragging its end changes the count, dragging its start moves the
first LED with the end kept; neither end passes the other or leaves the
strip (Coldplate's own choice). A name goes into names slots 8 to 19, up to
the 23 characters a slot holds. A controller added takes the first free
record of its strip with a rotating rainbow on LEDs 1 to 15; one removed
leaves its record as the device leaves an empty one; a duplicate copies the
record and the name. Choosing an effect writes the record it starts with,
keeping only the place on the strip. Every effect setting has its measured
range; colours are typed as `#rrggbb` and kept as hue, saturation and value.
A list of colours holds six at most, a background counted; one added is
red. Bar graph, colour switch and colour gradient have limits: one added
goes halfway between the lowest value shown and the first limit, with a red
part above it; "Take a Limit Away" removes the first one and its part.

**Data source.** Choosing one sets where both curves start and end by what
it measures: a temperature 20 to 70, the flow up to 300, a percentage up to
100, a speed up to 2500, a software sensor nothing feeds up to 1000. Taking
it away lets go of what followed it and puts the curves back to 0 to 1000.
Source values are whole numbers from -10000 to 10000; the speed at either
end 0 to 100 %, the brightness 0 to 100 % stored as the percentage times
2.55, dropping the remainder.

**Sound and screen.** The four sound effects and AMBIENTpx need the computer
to send what it plays or shows many times a second. Coldplate does not, so
it does not set them up; a controller that has one keeps it, and the page
says so.

## Not measured

- The signal output (nothing connected), and the flow alarm with a flow
  sensor (without one the flow is 0, below any limit).
- How the RGBpx effects look (no LEDs). Which switch of a single colour and
  a flame makes the brightness follow the data source; Coldplate offers the
  one the other effects use. How the device takes a limit away, how long a
  controller's name may be, and how a bar's ends behave when dragged.
- Whether a fan switched from the target temperature to the curve runs at
  once when the target controller gave more than 0 %, as after a preset or
  a fallback; the model assumes so, and waits for the startup temperature
  after 0 %.
- Whether the firmware reads negative alarm limits signed. They are written
  signed; read unsigned, -1 °C would be 654.36 °C.
- Factor D with errors large enough to overflow: it is multiplied by values
  that stay far below the limit in practice.
