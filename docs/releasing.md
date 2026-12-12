# Releasing

A release needs the private release key, so only its holder can make one.

| Step | What |
|---|---|
| Translations | The pass in [translating.md](translating.md#the-translation-pass), until `tools/extract-texts.py --check --sync --lint --complete all` passes |
| Telemetry | Check the [notice](telemetry.md) against the fields, the [receiver](telemetry-server.md) and its logging settings. An empty host disables sending in both packages |
| Version | `version` in `Cargo.toml`. `tools/dev cargo update --workspace --offline` brings `Cargo.lock` in step, and `tools/third-party-notices.sh` the notices. `fuzz/Cargo.lock` names the crates' version too |
| Texts | An entry in `CHANGELOG.md`, a `<release>` in `packaging/*.metainfo.xml`, and the version in the download links and under Install in `README.md` |
| Build | From a clean checkout of the commit on `main` that holds all of the above. The AppImage's bytes follow from the commit, not from the tag, so the Reproduce workflow builds them again |
| Tag | `v` and the version, such as `v0.4.0`, on that commit, once both packages are built and signed. A tag cannot be moved or deleted afterwards |

```sh
tools/build-appimage.sh
tools/build-flatpak.sh
tools/sign-release.sh               # asks for the key's password
git tag -a vVERSION -m "Coldplate VERSION" && git push origin vVERSION
python3 tools/release-notes.py VERSION > dist/notes.md
```

Upload all six files in one step, as a pre-release while Coldplate is a
beta:

| File | From |
|---|---|
| `Coldplate-x86_64.AppImage`, its `.zsync` and its SBOM (`.cdx.json`) | `tools/build-appimage.sh` |
| `Coldplate.flatpak` | `tools/build-flatpak.sh` |
| `SHA256SUMS` and `SHA256SUMS.minisig` | `tools/sign-release.sh` |

`tools/sign-release.sh` signs whatever lies in `dist/`, so empty that folder
before the build. From the version after 0.2.0, the updater refuses a
release without a valid signature. The signature names the version, so it
fits only that release. The private key stays off GitHub, in
`internal_use/release/`; `packaging/release-key.pub` is its public half.

## Standalone collector

The [collector builds](../collect_devices/README.md#build-from-source) also write to `dist/`.
Keep them out of the signed Coldplate release files.
The [Windows and Linux downloads](../collect_devices/) on `main` have their own source and notices.
When replacing them, check both downloads and the links on
[#68](https://github.com/sknowledge1/Coldplate/issues/68).
Compare the two `--demo --cli` reports and try both windows with `--demo`.

## A defect found on the day

A review before a release can find a defect that blocks it.

| When | What |
|---|---|
| Before any fix starts | The owner chooses: fix it first, ship with it listed, or hold the change back. Each choice comes with the time it is expected to take |
| When the fixes start | Every defect starts at once, each on its own branch from `main`. None is stacked on another |
| When a fix is ready | Its pull request opens at once. It waits for no other fix |
| A trial of what the code writes | It changes in the same step as that code. It fails at once on a form it does not know |
