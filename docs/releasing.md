# Releasing

A release needs the private release key, so only its holder can make one.

| Step | What |
|---|---|
| Translations | The pass in [translating.md](translating.md#the-translation-pass), until `tools/extract-texts.py --check --sync --lint --complete all` passes |
| Version | `version` in `Cargo.toml`. `tools/dev cargo update --workspace --offline` brings `Cargo.lock` in step, and `tools/third-party-notices.sh` the notices. `fuzz/Cargo.lock` names the crates' version too |
| Texts | An entry in `CHANGELOG.md`, a `<release>` in `packaging/*.metainfo.xml`, and the version in the download links and under Install in `README.md` |
| Tag | `v` and the version, such as `v0.4.0`, on the commit on `main` that holds all of the above. A tag cannot be moved or deleted afterwards |
| Build | From a clean checkout of the tag, so the AppImage has the bytes the Reproduce workflow builds again |

```sh
tools/build-appimage.sh
tools/build-flatpak.sh
tools/sign-release.sh               # asks for the key's password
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
