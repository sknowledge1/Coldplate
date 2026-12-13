# Releasing

A release needs the private release key, so only its holder can make one.

| Step | What |
|---|---|
| Translations | The pass in [translating.md](translating.md#the-translation-pass), until `tools/extract-texts.py --check --sync --lint --complete all` passes |
| Telemetry | Check the [notice](telemetry.md) against the fields, the [receiver](telemetry-server.md) and its logging settings. An empty host disables sending in both packages |
| Version | `version` in `Cargo.toml`. `tools/dev cargo update --workspace --offline` brings `Cargo.lock` in step, and `tools/third-party-notices.sh` the notices. `fuzz/Cargo.lock` names the crates' version too |
| Texts | An entry in `CHANGELOG.md`, a `<release>` in `packaging/*.metainfo.xml`, and the version in the download links and under Install in `README.md` |
| Build | From a clean checkout of the commit on `main` that holds all of the above. The AppImage's bytes follow from the commit, not from the tag |
| Tag | `v` and the version, such as `v0.4.0`, on that commit, once both packages are built and signed. A tag cannot be moved or deleted afterwards |

```sh
tools/build-appimage.sh
tools/build-flatpak.sh
tools/sign-release.sh               # asks for the key's password
git tag -a vVERSION -m "Coldplate VERSION" && git push origin vVERSION
python3 tools/release-notes.py VERSION > dist/notes.md
gh release edit vVERSION --notes-file dist/notes.md   # once the release exists
```

Upload all six files in one step, as a pre-release while Coldplate is a
beta:

| File | From |
|---|---|
| `Coldplate-x86_64.AppImage`, its `.zsync` and its SBOM (`.cdx.json`) | `tools/build-appimage.sh` |
| `Coldplate.flatpak` | `tools/build-flatpak.sh` |
| `SHA256SUMS` and `SHA256SUMS.minisig` | `tools/sign-release.sh` |

`tools/sign-release.sh` signs the package files in `dist/`, whichever
build left them, so empty that folder before the build. From the version
after 0.2.0, the updater refuses a release without a valid signature. The
signature names the version, so it fits only that release.

The private key stays off GitHub. The script takes the file that
`COLDPLATE_SIGNING_KEY` names. Otherwise it takes
`internal_use/release/minisign.key` in the main checkout, from a worktree
too. `packaging/release-key.pub` is its public half.

## How the packages are built

| Part | How |
|---|---|
| The AppImage's container | `packaging/appimage/Containerfile` starts from Ubuntu 22.04, old on purpose. A binary linked against its glibc, 2.35, runs on every distribution released since. The build fails if a binary needs a newer one. Raising `glibc_ceiling` in `tools/build-appimage.sh`, with the container, drops the distributions in between |
| The same packages later | apt reads a dated snapshot of the archive, `UBUNTU_SNAPSHOT`. The image has no CA certificates yet, so apt's first run trusts the signed `InRelease` alone |
| Pinned downloads | The base image by digest. rustup, appimagetool and the AppImage runtime by version and SHA-256. The container's Rust must be the one in `rust-toolchain.toml`; the build and CI's Packaging job compare them |
| appimagetool | Is itself an AppImage. The container unpacks it, so it runs without FUSE. It prepends the pinned runtime to the AppImage and downloads none |
| Times in the AppImage | From the commit, or from `SOURCE_DATE_EPOCH`. Without it, a tree with uncommitted or untracked files does not build |
| The Reproduce workflow | Builds a release's AppImage again from its tag. It fails unless the result has the hash in that release's `SHA256SUMS`. It runs when a release is published, or from the Actions tab with a tag |
| The container's target folder | `packaging/appimage/build/target`, its own: objects built against another glibc must not mix in |
| Libraries in the AppImage | A few, under `usr/lib/fallback`. `AppRun` adds only those the system lacks: the system's own are newer and match its keyboard settings. Libraries on the AppImage excludelist, such as glibc, libGL and fontconfig, stay out |
| The SBOM | CycloneDX. `tools/appimage-sbom.py` merges those of the three programs and adds the Ubuntu packages whose libraries the AppImage carries |
| The Flatpak's crates | `tools/build-flatpak.sh` writes `packaging/flatpak/generated/cargo-sources.json` from `Cargo.lock`. The manifest builds from it without the network |
| The smoke test | Each build ends with `tools/smoke-test-package.sh`; the AppImage's skips it with `--no-smoke-test`. It needs a desktop session. The three programs must answer `--version`. The window must draw a page with `--demo`, so no device is opened: once as it comes, once from `tools/smoke/old-settings` |
| `tools/smoke/old-settings` | Made up, in the form Coldplate wrote before automation moved into `automation.json`. The window must bring them up to date |
| The smoke test on Wayland | The script hands `WAYLAND_DISPLAY` into the Flatpak's build sandbox, which drops it. For X11 the sandbox sets `DISPLAY` and `XAUTHORITY` itself |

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
