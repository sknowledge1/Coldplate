# Releasing

Only the private key holder can release Coldplate. Set `COLDPLATE_SIGNING_KEY`
or use `internal_use/release/minisign.key` in the main checkout.
The updater checks signatures against
[the public key](../packaging/release-key.pub) and verifies the signed version.

1. Finish [the translation pass](07_translating.md#the-translation-pass).
2. Check the [telemetry notice](05_telemetry.md) against the fields,
   [receiver](../tools/telemetry/worker.js) and its logging settings.
   An empty host disables sending in both packages.
3. Set `version` in `Cargo.toml`. Run `tools/dev cargo update --workspace --offline`
   and `tools/third-party-notices.sh`. Check `fuzz/Cargo.lock` too.
4. Update `CHANGELOG.md` in [Common Changelog](https://common-changelog.org)
   form: one short imperative line per change, with its pull request or commit.
   Check it with `python3 tools/lint-changelog.py`. Run the release
   [fuzz tier](../tools/verify/README.md#fuzz-parsers) and check
   [every page](../tools/verify/README.md#review-the-window) in light and
   dark mode. Update the release in
   `packaging/*.metainfo.xml` and the README download links and installation
   version. Update the file names in `README.md`,
   [05_telemetry.md](05_telemetry.md) and the [user guide](01_user-guide.md).
5. Build in a clean linked worktree at the release commit on `main`.
   Start with an empty `dist/`. Leftover packages could be signed by mistake.

```sh
tools/build-appimage.sh
tools/build-flatpak.sh
tools/sign-release.sh
```

After both packages are signed, tag that commit. Replace `VERSION` with
the version number. Published tags cannot move or be deleted.

```sh
git tag -a vVERSION -m "Coldplate VERSION" && git push origin vVERSION
python3 tools/release-notes.py VERSION > dist/notes.md
```

Use those notes and upload six files together. Choose pre-release during beta.
Every file carries the version in its name. The tools take it from
`Cargo.toml`. Rename nothing by hand. For 0.7.0:

- `Coldplate-0.7.0-x86_64.AppImage`, its `.zsync` and `.cdx.json`
- `Coldplate-0.7.0.flatpak`
- `Coldplate-0.7.0-SHA256SUMS` and its `.minisig`

Releases up to 0.6.1 have no version in their file names. AppImages up
to 0.6.0 find only those names, so they update to 0.6.1 first. Their
updater reads the newest 20 releases. Keep 0.6.1 published. The bridge
ends once 20 newer releases exist. AppImageUpdate in those AppImages reads
only the newest release, so it finds no update once a versioned release
is the newest. 0.6.1 comes from `maintenance/0.6`, a branch from `v0.6.0`.

## How the packages are built

| Check | Requirement |
|---|---|
| [AppImage](../tools/build-appimage.sh) | Keep the glibc ceiling at 2.35 for Ubuntu 22.04 compatibility. Pin the image, archive snapshot, downloads and toolchain. Use a separate target directory. Leave `all-renderers` for benchmarks. |
| Reproduction | Use the commit time or `SOURCE_DATE_EPOCH`. The Reproduce workflow rebuilds the published tag on GitHub and compares the AppImage with the release's checksums. |
| Contents | Fallback libraries load only if missing. The [CycloneDX inventory](../tools/appimage-sbom.py) covers all three binaries and bundled Ubuntu libraries. |
| [Flatpak](../tools/build-flatpak.sh) | Generate crate sources from `Cargo.lock` for the offline build. |
| [Smoke test](../tools/smoke-test-package.sh) | Both builds need a desktop. Check all three versions and render `--demo` with fresh and older settings. |

## Standalone collector

[Collector builds](../collect_devices/README.md#build-from-source) share
`dist/`. Keep them separate. When replacing the [downloads](../collect_devices/),
verify both links on [#68](https://github.com/sknowledge1/Coldplate/issues/68)
and that its text matches the new version.
Compare both `--demo --cli` reports with their output in a pipe. Walk through
the whole run in both windows with `--demo`, up to the made-up pull request.
The three pictures in [CONTRIBUTING](../CONTRIBUTING.md#help-with-a-device)
show those windows. Renew them when a page changes.
The first release whose menu makes copies ends the notes about “released
versions”. Search all pages for these words, then name the menu again there.

## A defect found on the day

Give time estimates before the owner chooses to fix, list or defer each defect.
Start approved fixes together on separate branches from `main`. Open each
pull request as soon as it is ready. Update write checks alongside the code.
They must reject unknown formats immediately.
