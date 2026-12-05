# Releasing

A release needs the private release key, so only its holder can make one.

```sh
# after the translation pass, docs/translating.md:
python3 tools/extract-texts.py --check --sync --lint --complete all
# commit and tag; the AppImage is built from that commit:
tools/build-appimage.sh
tools/build-flatpak.sh
tools/sign-release.sh               # asks for the key's password
python3 tools/release-notes.py VERSION > notes.md
```

Upload the packages, the AppImage's SBOM (`.cdx.json`), `dist/SHA256SUMS`
and `dist/SHA256SUMS.minisig`. From the version after 0.2.0, the updater
refuses a release without a valid signature. The signature names the
version, so it fits only that release. The private key stays off GitHub, in
`internal_use/release/`; `packaging/release-key.pub` is its public half.
