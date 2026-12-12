# Home Assistant's API

The service answers Home Assistant on the web page's port. Version 1
only reads. No route changes a setting, a profile or a value. The
[integration](https://github.com/sknowledge1/Coldplate_HA) and the
service share this contract.

Keep the MQTT output action for events. Use the integration for readings.

## Switching it on

| Part | How |
|---|---|
| The switch | "Answer Home Assistant in this network" in the Home Assistant group on the Remote page, or `coldplatectl homeassistant on`. Off by default |
| Other private networks | "Answer Home Assistant in other private networks too"; see [Who is near](#who-is-near) |
| Name | "Name in Home Assistant": at most 60 characters, no control characters. It travels in `info`; empty travels as no name |
| The key | 16 random bytes, made when the switch first goes on. "New Key" or `coldplatectl homeassistant new-key` makes another; every API session ends with `bye` |
| Instance | 12 hex digits, made with the first key, never changed. Home Assistant tells one service from another by it |
| Device ID | `d-` and 8 hex digits, made per serial number while the switch is on and the device is connected |
| The pairing string | `coldplate:1:<address>:<port>:<32 hex key>`, lowercase. "Copy the Pairing String", "Show", or `coldplatectl homeassistant pairing`. The address is this computer's own-network address, the default route's first |
| Per computer | kept in `accounts.json` under `home-assistant`, by the computer's mark. Another computer that reads the same folder has its own entry, off until switched on there. Without a mark it cannot be switched on |
| Not kept | when Home Assistant was last heard, and from where. The window shows both; the event log, exports and `accounts.json` never hold them |
| The event log | one line each for on, off and a new key |
| The listener | The page and the API share a port while either is on. See [Who is near](#who-is-near) |
| Firewall | the page's line and "Open the Port" serve either switch. `coldplatectl homeassistant status` says the firewall was not checked |
| Safe mode | leaves the switch alone: version 1 has nothing that acts |
| The demo | `coldplate --demo` serves the API for its made-up OCTO on port 3194, with the mark `00000000` |
| An older service | its `hello` names a protocol below 3. The window hides the group, and `coldplatectl homeassistant` refuses |

## Routes

| Route | Signed | Answer |
|---|---|---|
| `GET /api` | no | `{"api":{"min":1,"max":1}}` |
| `POST /api/1/begin` | no | `{"session":"<name>"}`. It keeps nothing |
| `GET /api/1/info` | yes | [`info`](#info) |
| `GET /api/1/events` | yes | server-sent events: `catalogue`, `state`, `alive`, `bye` |
| `POST /api/1/alive` | yes | takes `{"number":"<1 to 64 hex digits>"}`, answers `{"ok":true}`, and sends an `alive` frame with that number on the session's stream at once |

| Rule | How |
|---|---|
| Answers | `application/json`, the stream `text/event-stream`. `Cache-Control: no-store`. No `Access-Control-*` header |
| Versions | the path holds the major number. Within it there are only additions. Both sides ignore unknown fields. An unknown kind or unit is a plain sensor |
| Unique IDs | `<instance>_<device id>_<value id>` for a device's values, `<instance>_<value id>` for the rest |
| Vectors | a test in the service signs a request, an answer and a frame with a fixed key. The integration's tests copy them |

## Refusals

A peer that is not loopback, private or link-local gets the page's
plain-text 403 before its request is read. Every other refusal is
`{"ok":false,"code":"<code>"}`. The checks run in this order.

| Order | Status | Code | When |
|---|---|---|---|
| 1 | 403 | `switched-off` | the Home Assistant switch is off, while the listener runs for the page |
| 2 | 403 | `browser` | the request carries an `Origin` header |
| 2 | 405 | `method` | `OPTIONS` |
| 2 | 400 | `query` | the target holds `?`; the signature does not cover a query |
| 3 | 403 | `not-near` | the peer is not near; see below |
| 4 | 503 | `busy` | the peer holds 6 other connections whose first head named `/api…`; the connection is closed. Also when `begin` cannot draw a name |
| 5 | 404 | `unknown` | any other path under `/api/` |
| 5 | 405 | `method` | a method the route does not take |
| 5 | 401 | `bad-key` | a malformed `Authorization` header, or a signature that does not verify. The second is answered after 300 ms |
| 5 | 401 | `no-session` | an ended or unknown session, or a live one with another number |
| 5 | 401 | `used-count` | a count already taken or older than the last 64. This one is signed |
| 5 | 409 | `stream-open` | a second `events` in a session |
| 5 | 409 | `stale` | `alive` without an open stream |
| 5 | 400 | `bad-body` | `alive` whose body is not `{"number":"<1 to 64 hex digits>"}`. Signed |

With both switches off nothing listens. A Coldplate without the API
answers 404 or nothing.

## Who is near

| Peer | Passes |
|---|---|
| Loopback | always |
| Private or link-local, in the network of an own interface of Ethernet type | yes: Ethernet, Wi-Fi, a bridge |
| Private or link-local, elsewhere | only with "Answer Home Assistant in other private networks too" on |
| Any other | never |

| Point | How |
|---|---|
| Listening | One socket per address, checked every 5 s. Always 127.0.0.1, plus private and link-local IPv4 on Ethernet-type interfaces. The page or the switch for other private networks includes those addresses on other interfaces too |
| Own interfaces | IPv4 addresses and netmasks from `getifaddrs`, read at each new API connection. `/sys/class/net/<if>/type` reads `1`, and the flags hold neither point-to-point nor no-ARP. WireGuard, tun and PPP do not count |
| Nothing readable | only loopback passes |
| The page | keeps its own rule: loopback, private and link-local |
| Pairing addresses | the private, non-link-local addresses of those interfaces |
| A public address | the group warns when an own interface holds an IPv4 address that is not private, link-local, loopback or in 100.64/10 |

## Sessions

| Point | Rule |
|---|---|
| Name | `<n>-<tag>`: `n` a rising decimal number, `tag` 16 hex digits of an HMAC-SHA256 under a secret made at each service start. Opaque to Home Assistant |
| Number | 32 lowercase hex digits, 128 random bits Home Assistant draws per session |
| An entry | made by the first rightly signed request, which fixes the number. At most 16; a signed newcomer ends the one used longest ago |
| Idle | an entry ends 90 s after its last rightly signed request. An open stream alone does not keep it; `alive` posts do |
| It also ends | at New Key, the switch going off, before sleep, at a wake, at a stop, when the listener stops, and at a gap of over 5 s or a step back in the sample's time |
| Ending | closes its stream, after `bye` where the frame list says so |
| The floor | the highest ended number. An unknown name at or below it is `no-session`. So recorded traffic cannot make an ended session again |
| A restart | a new secret: every older name is `no-session` |
| Heard | each verified request notes the time and the peer's address for the window |
| The page | its sessions, password and streams are apart. The key is refused on the page's routes, the page's password on `/api…` |

## Signing

One key signs both ways. Each message starts with its own label, and all
three hold the session's name and number. The HMAC is SHA-256 under the 16
raw key bytes; signatures are 64 lowercase hex digits.

```text
Authorization: Coldplate-API <name> <number> <count> <signature>
```

`count` is a decimal number from 1. A session takes each count once,
within the last 64.

```text
request:  "coldplate-api-1 request\n{name}\n{number}\n{count}\n{METHOD}\n{path}\n" + body
answer:   "coldplate-api-1 answer\n{name}\n{number}\n{request signature}\n{status, 3 digits}\n" + body
frame:    "coldplate-api-1 frame\n{name}\n{number}\n{count}\n{topic}\n" + data
```

| Message | How it travels |
|---|---|
| Answer | `X-Coldplate-Signature: <signature>` on every answer of a signed route, `used-count` included. For `events` the body is empty: the head alone is signed |
| Frame | `event: <topic>\nid: <count>.<signature>\ndata: <one line of JSON>\n\n`. The count starts at 1 per stream and rises by exactly 1 |
| Unsigned | every other refusal. A client cannot verify it, so it is never final |

## Frames

| Topic | When |
|---|---|
| `catalogue` | at join, and whenever its text changes |
| `state` | at join, in full. At once when anything but a measurement changes. Otherwise at most every 10 s, when a measurement moved by its step since the last `state` |
| `alive` | `{}` after 15 s without a frame; `{"number":"…"}` in answer to `POST /api/1/alive` |
| `bye` | `{}` before the session ends at New Key, the switch going off, before sleep and at a stop |

| Step | Size |
|---|---|
| Temperatures | 0.1 |
| Percent | 1 |
| rpm | 10 |
| Others | one unit of their last decimal |

### info

```json
{"api":{"min":1,"max":1},"name":"desk","instance":"9f2c41d7a0b3","version":"0.5.0",
 "scopes":["read"],"devices":[{"id":"d-51c07e9a","model":"OCTO","firmware":1021,"connected":true}]}
```

`devices` lists the OCTO seen since the service started, once it has an ID.
No serial number, path or host name travels.

### catalogue

```json
{"values":[
  {"id":"octo/sensor1","device":"d-51c07e9a","kind":"temperature","unit":"celsius","decimals":1,"name":"Water","shown":true},
  {"id":"octo/fan7/speed","device":"d-51c07e9a","kind":"speed","unit":"rpm","decimals":0,"fan":7,"name":"Pump","pump":true,"shown":true},
  {"id":"octo/fan2/voltage","device":"d-51c07e9a","kind":"voltage","unit":"volt","decimals":1,"fan":2,"extra":true},
  {"id":"host/coldplate/global-profile","kind":"global-profile","decimals":0,"shown":true}]}
```

| Field | Holds |
|---|---|
| `id` | the ID from `coldplatectl values`, or a flag below that only the API carries |
| `device` | the device ID; absent on the computer's values |
| `unit` | a unit name below. Absent on flags, alarms and profiles. Any other value without a unit, such as torque, does not travel |
| `name` | only what the owner typed: names of sensors, flow, fans, software and virtual sensors, inputs |
| `fan`, `pump` | the fan's number, and whether it is a pump |
| `shown` | enabled at first: `octo/alarm`, each enabled alarm, the profiles; a sensor once it has read; flow once it read above 0 or its alarm is on; a fan's speed and output once its speed read above 0, or on a pump |
| `extra` | every other value, registered disabled |
| Kept | the device's part stays while the device is away. Its state then reads `connected:false` with nulls |

| Kind | Values |
|---|---|
| `temperature` | `octo/sensorN` |
| `flow`, `speed`, `output`, `voltage`, `current`, `power` | the device's flow and fan values |
| `alarm` | `octo/alarm`: 0, 1 after an alarm, 2 during one |
| `alarm` flags | `octo/alarms/fanN`, `octo/alarms/sensorN`, `octo/alarms/flow` while enabled. True while raised |
| `stalled`, `boosting` | `octo/fanN/stalled` means no speed signal. It does not prove a stall. `octo/fanN/boosting` means start boost. Both are flags |
| `temperature-difference` | a virtual sensor that directly subtracts two temperatures in the same unit |
| `profile` | `octo/profile` |
| `global-profile` | `host/coldplate/global-profile`; -1 is none |
| `value` | everything else; the unit tells |

Unit names:

```text
number rational celsius fahrenheit kelvin litre-per-hour litre-per-minute
gallon-per-hour gallon-per-minute rpm percent frames-per-second milliampere
ampere millivolt volt milliwatt watt kilowatt hertz kilohertz megahertz
gigahertz megabyte gigabyte megabyte-per-second millisecond second minute
hour day millibar bar times
```

### state

```json
{"time":1796553600,"resting":false,
 "devices":{"d-51c07e9a":{"connected":true,"changed":false,"values":{"octo/sensor1":31.4,"octo/flow":null}}},
 "values":{"host/coldplate/global-profile":2}}
```

| Field | Holds |
|---|---|
| `time` | the last sample's time, in Unix seconds |
| `resting` | maintenance mode, safe mode, or the automation's profiles part not running |
| `changed` | the window's notice of changed settings is up |
| Values | Numbers rounded to their decimals, flags as booleans, `null` without a reading. Flags, alarms and profiles are not measurements |

## Not protected

| What | So |
|---|---|
| Plain HTTP | others in the network can read the values and names |
| Pairing | the key crosses from the browser to Home Assistant, in clear where Home Assistant's page is plain HTTP. Pair from the local network |
| Traffic changed on its way | can block it, and delay a reading or an alarm by up to 45 s |
| Connection slots | a device in the network can take them, with the same effect |
| Tunnels | a VPN that emulates Ethernet, such as tap, or rewrites the source address, passes as local. So does any tunnel with private addresses once "Answer Home Assistant in other private networks too" is on. 100.64/10, as Tailscale uses, never passes |
| A public address | Coldplate never listens on it. A proxy or router can still relay connections. Never forward the port or publish it through a proxy |
| Home Assistant | whoever can log in there sees the values, also through its remote access. What it passes on, by its cloud link, a voice assistant or a database export, is its own |
| The key in clear | Home Assistant and its backups hold it. So does `accounts.json`, and a synced documents folder carries it |
| Outside the network | installing and updating the integration talks to GitHub. The API's own traffic does not leave the network |
