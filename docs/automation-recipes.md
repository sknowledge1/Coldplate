# Automation recipes

Common wishes, built from the blocks in
[automation-behaviour.md](automation-behaviour.md). The numbers are
examples. None of these recipes was tried, on a fan or on a pump.

## A fan on water minus room temperature

Route A keeps working while the service is stopped, on the last offset
sent. Route B needs the service.

| Route | Where | Setting |
|---|---|---|
| A | Virtual sensor "Minus room" | A Constant of 0 into A of a Subtraction, the room temperature's data source into B. Unit °C |
| A | That data source | Fallback value 0, or no value: a lost room temperature then takes nothing off |
| A | Fan page, Controller override | Input offset follows "Minus room" |
| A | Fan page | A curve on the wired water sensor, over the difference, such as 2 to 10 °C |
| B | Virtual sensor "Water minus room" | Water into A of a Subtraction, room into B. Unit °C. Water's fallback 100, room's 0 |
| B | Sensors page | A software sensor fed by "Water minus room" |
| B | Fan page | A curve on that software sensor |

Give route B's sensor the unit °C, also when the window shows °F. In °F
or K a difference of 5 would be sent as −15 °C or −268.15 °C. With °F
chosen, the window shows a difference as a temperature: a curve over 2 to
10 °C as 35.6 to 50 °F.

## The warmest of several temperatures

| Step | Setting |
|---|---|
| Data sources | One per temperature, with fallbacks as in [Choosing a fallback value](automation-behaviour.md#choosing-a-fallback-value) |
| Maximum | Takes two; chain them for more: the first one's output into A of the next |
| Minimum, Average | The same, for the coolest or the middle |
| Output | Unit °C; feed a software sensor and put the fan's curve on it |

## A sensor corrected over several points

| Step | Setting |
|---|---|
| Data source | The sensor |
| Table | A straight line between points: each point's input is a reading, its output the true value |
| Output | The sensor's unit |

## A fan that follows another

| Step | Setting |
|---|---|
| Fan page | Under "Follow", the other fan |
| Both fans | On the same OCTO |
| Fans on other devices | The same curve and source on each instead |

## A message, mail or shutdown from the device's alarm

| Step | Setting |
|---|---|
| Data source | Alarm state (`state/octo/alarm`): 0 none, 1 raised earlier, 2 raised now. Fallback value 0 |
| Greater | The alarm state into A, a Constant of 1 into B: only an alarm raised now counts |
| Output action | A notification, an e-mail, or "Shut down or suspend" set to shut down |
| Delay | Such as 30 s: a shorter alarm runs nothing |

## Shut down when the flow stays low

| Step | Setting |
|---|---|
| Data source | Flow. Fallback value below the limit to shut down also when the flow cannot be read, above it not to |
| Less | The flow into A, a Constant of 60 (l/h) into B |
| Output action | "Shut down or suspend" set to shut down, delay 60 s |
| Without the service | Only the device's own flow alarm and signal output act |

## Values over MQTT every minute

| Step | Setting |
|---|---|
| Constant | 1, into the output |
| Output action | "Publish over MQTT", repeat every 60 s, the values to send as its data sources |
| Another computer | Alarms when no message came for a few minutes: the service or this computer has stopped |

## A pump or fan that runs faster while the water is cold

The device does this alone, also with the service stopped.

| Step | Setting |
|---|---|
| Mode | Curve controller |
| Source | A wired water sensor. Not a software sensor: without the service the pump would get its fallback power |
| Curve | Points by hand: the high power up to a few degrees above room temperature, the usual power from there on |
| No point at 0 % | The controller stops there |
| Minimum and "hold minimum power" | Never lowered for this |
