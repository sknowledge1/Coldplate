# Security policy

Report security problems privately through
[GitHub](https://github.com/sknowledge1/Coldplate/security/advisories/new), not in a public
issue. Say what is affected, how to reproduce it and which version you used. For the
[device collector](https://github.com/sknowledge1/Coldplate_collector), report here too and
include the filename. Leave out serial numbers and other personal details.

Only the latest release gets fixes.

A problem that exposes a secret, or lets someone else change a device, is fixed in the
advisory's private fork. Fix and advisory become public with the release that carries it. Any
other fix is an ordinary pull request.

## In scope

- Writes to a device, and the rules that keep a pump running
- The service's socket, and who may send it commands
- `pkexec` and the host commands the Flatpak runs
- Stored passwords for mail, MQTT and the web page, and the Home Assistant key
- The web page and Home Assistant's API: who may reach them, what they may change, signatures
- The updater and the download of the collector, and the signature both check
- The collector: device writes nobody agreed to, settings it does not put back, private data in
  a copy or report (keep the files private), and how it signs in to GitHub

Problems in a dependency belong to that project. Tell us too if Coldplate uses it unsafely.
