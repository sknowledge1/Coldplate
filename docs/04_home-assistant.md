# Home Assistant's API

## Switching it on

On **Remote**, enable **Answer Home Assistant in this network**.
Choose **Copy the Pairing String** and paste it into the
[integration](https://github.com/sknowledge1/Coldplate_HA) on your LAN.
Web and API credentials and sessions are separate. The web page can
stay off. Check `coldplatectl homeassistant status`.
Turn off the main switch to stop the API and discovery.

| Setting | Effect |
|---|---|
| Pairing | `coldplate:1:<address>:<port>:<32 hex key>` in lowercase. Choose a private, non-link-local address. Show or copy it on **Remote** privately. **New Key** ends sessions and requires pairing again. |
| Access | Off by default. Local protocol 3 enables reading, 7 adds optional controls. Safe mode blocks commands without granting permissions on exit. |
| Changes | Enable **Allow changes to selected profiles and inputs** and mark each allowed item. A profile with changed actions has to be marked again. A new name, colour or icon keeps the mark. Removing access leaves input values in place. Reset them on Remote. |
| Readings | Enable **Accept readings from Home Assistant**. Add a reading, then bind its source in Home Assistant. Check fallback power first. |
| Identity | `accounts.json` stores a separate entry per computer mark. Without one the API stays off. Each entry keeps a stable 12-hex instance and assigns `d-` plus eight hex digits per device serial. |
| Privacy | The window shows the last verified contact time and address. The event log records switch and key changes. Name is optional, at most 60 characters without control characters. |
| Demo | `coldplate --demo` uses port 3194 and a simulated OCTO. |

## Who is near

| Scope | Rule |
|---|---|
| Listener | Shares the web port. Refresh IPv4 bindings every five seconds. Include loopback and private or link-local Ethernet addresses. Either the web page or wider network permission adds other private and link-local interfaces. |
| API clients | Allow loopback and private or link-local peers on a local Ethernet-type subnet, including Wi-Fi and bridges. Check addresses and masks on connection. Require interface type 1, up, with ARP and without point-to-point. Without interface data only loopback qualifies by default. |
| Other networks | **Answer Home Assistant in other private networks too** admits other private or link-local peers. Regular WireGuard, tun and PPP interfaces fail the Ethernet test. TAP or address rewriting can appear local. `100.64.0.0/10` never qualifies. |
| Firewall | Open the port on the host for the LAN only, including for Flatpak. CLI status does not check the firewall. Close the port when both switches are off. |

### Discovery

**Announce Coldplate on this network** defaults off. Allow UDP 5353 on
the LAN for discovery. The service advertises `_coldplate._tcp.local.`
on the default route's private IPv4 network. TXT contains `id` (instance)
and `api=1`. A public address suppresses discovery. The integration checks
the signed instance before pairing.

## Routes

| Request | Response |
|---|---|
| `GET /api` | Unsigned `{"api":{"min":1,"max":1}}` |
| `POST /api/1/begin` | Unsigned `{"session":"<name>"}`. Allocates no session entry. |
| `GET /api/1/info` | Signed [service identity](#info) |
| `GET /api/1/events` | Signed [server-sent events](#frames) |
| `POST /api/1/alive` | Signed `{"number":"<1 to 64 hex digits>"}` request. Returns `{"ok":true}` and echoes the number immediately on the stream. |
| `POST /api/1/command` | Signed [command](#commands) and result |

Use `application/json` except `text/event-stream` for events.
Responses carry `Cache-Control: no-store` and no CORS headers.
Within a major version ignore added fields. Treat unknown kinds or units
as plain sensors.

## Sessions

| Field | Rule |
|---|---|
| Name | Opaque `<n>-<tag>`. Rising decimal `n` and 16 hex HMAC-SHA256 digits under a fresh secret per service start. Unknown names at or below the highest ended `n` cannot reopen. |
| Number | Client generates 128 random bits as 32 lowercase hex digits. First authenticated request binds it. At 16 sessions, evict the least recently used first. |
| Idle | 90 seconds since the last accepted signed request. Post `alive` even with an open stream. |
| End | Stream closure, permission or control change, key replacement, disabling access, sleep, wake, listener or service stop, sample clock reversal or gap over five seconds. |

## Signing

Use HMAC-SHA256 with the 16 raw key bytes both ways.
Encode signatures as 64 lowercase hex digits.
Use each decimal request count once, starting at 1, within the last 64.
Sign the exact body bytes or frame data.

```text
Authorization: Coldplate-API <name> <number> <count> <signature>
```

```text
request:  "coldplate-api-1 request\n{name}\n{number}\n{count}\n{METHOD}\n{path}\n" + body
answer:   "coldplate-api-1 answer\n{name}\n{number}\n{request signature}\n{status, 3 digits}\n" + body
frame:    "coldplate-api-1 frame\n{name}\n{number}\n{count}\n{topic}\n" + data
```

| Message | Verification |
|---|---|
| Answer | `X-Coldplate-Signature: <signature>`. Use an empty body for the stream header. |
| Frame | `event: <topic>\nid: <count>.<signature>\ndata: <one line of JSON>\n\n`. Start at 1 on each stream and increment by exactly 1. |
| Refusal | Never treat an unsigned refusal as final. See [the server and test vectors](../crates/coldplate-engine/src/web/api.rs). |

## Refusals

Outside loopback, private and link-local addresses, the listener returns
plain-text 403. API errors use `{"ok":false,"code":"<code>"}`.
Checks run in order.

| Stage | HTTP status and code |
|---|---|
| Switch | 403 `switched-off` if only the page listens. Neither enabled means no listener. |
| Request | 403 `browser` for Origin, 405 `method` for OPTIONS, 400 `query` for `?` |
| Peer | 403 `not-near`, then 503 `busy` at six other API connections from this peer |
| Route | 404 `unknown`, 405 `method`, 503 `busy` if session name creation fails |
| Authentication | 401 `bad-key` for malformed credentials or incorrect signature (300 ms delay for the latter). 401 `no-session` for an expired, unknown or mismatched session. |
| Signed refusals | 401 `used-count` for repeated or old counts. Joining events can return 401 `no-session` or 409 `stream-open`. Invalid commands or heartbeats return 400 `bad-body`. Missing stream or stale command reference gives 409 `stale`. Command queue failure or timeout gives 503 `busy`. |

## Frames

| Topic | Timing |
|---|---|
| `catalogue` | On joining and whenever the catalogue changes |
| `state` | Full on joining. Immediate for non-measurements. Otherwise at most once per 10 s after a step from the last state. Steps are 0.1 for temperature, 1 for percent, 10 for rpm and one last decimal unit otherwise. |
| `alive` | `{}` after 15 s of silence, or `{"number":"…"}` for a heartbeat |
| `bye` | `{}` before key replacement, disabling access, sleep or stop |

### info

```json
{"api":{"min":1,"max":1},"name":"desk","instance":"9f2c41d7a0b3","version":"0.5.0",
 "scopes":["read"],"devices":[{"id":"d-51c07e9a","model":"OCTO","firmware":1021,"connected":true}]}
```

`devices` includes the OCTO seen since startup once assigned an ID.
`scopes` includes `read` and optionally `control` and `values`.
Serial numbers, paths and host names stay local.

### catalogue

```json
{"values":[
  {"id":"octo/sensor1","device":"d-51c07e9a","kind":"temperature","unit":"celsius","decimals":1,"name":"Water","shown":true},
  {"id":"octo/fan7/speed","device":"d-51c07e9a","kind":"speed","unit":"rpm","decimals":0,"fan":7,"name":"Pump","pump":true,"shown":true},
  {"id":"octo/fan2/voltage","device":"d-51c07e9a","kind":"voltage","unit":"volt","decimals":1,"fan":2,"extra":true},
  {"id":"host/coldplate/global-profile","kind":"global-profile","decimals":0,"shown":true}],
 "controls":[{"type":"select","id":"host/coldplate/global-profile","options":[{"key":2,"name":"Quiet"}]}]}
```

| Field | Meaning |
|---|---|
| `id`, `device` | Value ID from `coldplatectl values` or API flag. Unique ID is `<instance>_<device id>_<value id>`. Omit the device component for host values. |
| `unit` | Absent for flags, profiles and alarms. Other unitless readings are omitted. |
| `name`, `fan`, `pump` | Owner's label, fan number and pump flag where applicable |
| `shown` | Enabled initially for profiles, overall and enabled alarms, sensors once read, flow once positive or monitored, fan speed and output once turning or marked as pump |
| `controls` | What the owner allows Home Assistant to change, each with an `id`. See [Commands](#commands) for the fields. |
| `extra` | Registered disabled. A disconnected device retains its catalogue with `connected:false` and null readings. |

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

```text
number rational celsius fahrenheit kelvin litre-per-hour litre-per-minute
gallon-per-hour gallon-per-minute rpm percent frames-per-second milliampere
ampere millivolt volt milliwatt watt kilowatt hertz kilohertz megahertz
gigahertz megabyte gigabyte megabyte-per-second millisecond second minute
hour day millibar bar times
```

### state

```json
{"time":1796553600,"resting":false,"blocked":false,
 "devices":{"d-51c07e9a":{"connected":true,"changed":false,"values":{"octo/sensor1":31.4,"octo/flow":null}}},
 "values":{"host/coldplate/global-profile":2}}
```

| Field | Holds |
|---|---|
| `time` | the last sample's time, in Unix seconds |
| `blocked` | `true` while the setup has a problem or an unsafe link |
| `resting` | maintenance mode, safe mode, or the automation's profiles part not running |
| `changed` | the window's notice of changed settings is up |
| Values | Numbers rounded to their decimals, flags as booleans, `null` without a reading. Flags, alarms and profiles are not measurements |

## Commands

| Catalogue control | Fields |
|---|---|
| `select` | Allowed profile `options` with numeric `key` and `name` |
| `number` | Input `name`, `min`, `max`, `step` and `unit` |
| `feed` | Same with `age` in seconds replacing `step` |

Send one object. Use a signed frame count from this session's open
stream received within 30 seconds as `seen`.

```json
{"do":"load-profile","profile":2,"seen":17}
```

```json
{"do":"set-input","id":"host/input/boost","value":55.5,"seen":18}
```

```json
{"do":"feed-value","values":{"host/remote/room":{"value":20.5,"unit":"celsius"}},"seen":19}
```

| Command | Rules |
|---|---|
| `load-profile` | Requires `control` and manual selection. At most four requests per minute and 30 per hour. Startup profile unchanged. |
| `set-input` | Requires `control`. Value persists after disconnect. |
| `feed-value` | Requires `values`. Reject the entire batch on a bad unit or range. Expire at `age`, restart, wake, sampling gap, key change or switch-off. The OCTO may retain the last value another 15 seconds. |
| Rate | One change per input or reading per second |
| Result | Recheck permissions and stream before acting. If the OCTO connection changed while the command waited, return `stale`. HTTP 200 carries `ok` and, on refusal, `code` and `message`. After a lost reply wait for fresh state before acting again. |

### Checks on the PC

Check fallback power before connecting a source.

| Check | Rule |
|---|---|
| Value path | Trace through virtual and software sensors, fan controllers, followers and overrides on the OCTO and saved profiles. Block paths to pumps, stoppable fans, fans with speed alarms, profile rules and actions that make changes. Apply to local edits, imports and restores too. |
| Global profile | Allow pages and at most one OCTO profile. Require a ready OCTO without alarms or pending changes. Compare against live and stored active settings. Reject changes to a pump, its leader, an alarm or a fan with a speed alarm. Write only reviewed bytes. |
| Every second | On unsafe links, Remote identifies what to disconnect. Neutralise affected overrides. Stop affected rules and actions using the value. Restart recovery stays available. |
| Existing protected output | Choose a local source. Until then the service feeds a holding temperature for maximum available power and checks actual output, even after unbinding or in safe or maintenance mode. Without a common holding temperature or continued feeds, OCTO fallback applies after 15 seconds. |

## Not protected

- Plain HTTP exposes values and names. Pairing over HTTP exposes the key.
  Interference or exhausted connection slots can delay alarms by 45 seconds.
  Never forward the port or expose it through a public proxy.
- Every key holder shares all permissions. Replace a copied key before
  increasing access. Home Assistant, its backups, `accounts.json` and synced
  folders can hold the key in clear.
- API traffic stays local. Home Assistant users, remote access and exports
  can expose readings elsewhere. Integration installation and updates contact GitHub.
