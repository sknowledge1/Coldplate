# Security policy

## Reporting a problem

Please report security problems privately, not in a public issue. Use
GitHub's private vulnerability reporting:
<https://github.com/sknowledge1/Coldplate/security/advisories/new>.

Say what is affected, how to reproduce it, and which version you used.
For the device collector, include the filename and when you downloaded it.
Leave out serial numbers and other personal details.

## Supported versions

Only the latest release gets fixes.

## How a fix lands

A problem that exposes a secret, or lets someone else change a device, is
fixed in the advisory's private fork. The fix and the advisory become
public with the release that carries it.

Any other fix is an ordinary pull request.

## In scope

- Writes to a device, and the rules that keep a pump running.
- The service's socket, and who may send it commands.
- `pkexec` and the host commands the Flatpak runs.
- Stored passwords for mail, MQTT and the web page, and the Home
  Assistant key.
- The web page: who may open it, and what it may change.
- Home Assistant's API: who may reach it, and its signatures.
- The updater, and the signature it checks on each release.
- The [device collector](collect_devices/README.md):
  - device writes nobody agreed to, or settings it does not put back
  - private data in a copy or report. Keep the affected files private
  - how it signs in to GitHub, and what it does with that access

Problems in a dependency belong to that project. Tell us too if Coldplate
uses it in an unsafe way.
