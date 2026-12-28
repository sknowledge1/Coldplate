# Releasing

Only the private key holder can release. Set `COLDPLATE_SIGNING_KEY` or use
`internal_use/release/minisign.key` in the main checkout. The updater checks
signatures against [the public key](../packaging/release-key.pub).

1. Finish [the translation pass](07_translating.md#the-translation-pass).
2. Check the [telemetry notice](05_telemetry.md) against the fields,
   [receiver](../tools/telemetry/worker.js) and its logging settings. An empty host
   disables sending.
3. Refresh the [survey](09_survey.md) and [chart](survey.svg) from the D1 totals.
   Check counts, links and both themes. If it fails, keep the last ones and tell the
   owner.
4. Set `version` in `Cargo.toml`. Run `tools/dev cargo update --workspace --offline`
   and `tools/third-party-notices.sh`. Check `fuzz/Cargo.lock`.
5. Write `CHANGELOG.md` in [Common Changelog](https://common-changelog.org) form: one
   short imperative line per change with its pull request or commit. Check it with
   `python3 tools/lint-changelog.py`.
6. Check every page in both themes with [this script](../tools/page-pictures.sh).
7. Update `packaging/*.metainfo.xml`, and version and file names in `README.md`,
   [telemetry](05_telemetry.md) and the [user guide](01_user-guide.md).
8. Build in a clean linked worktree at the release commit on `main`, with an empty
   `dist/`: leftover packages could be signed by mistake.

```sh
tools/build-appimage.sh
tools/build-flatpak.sh
tools/sign-release.sh
```

After both are signed, tag that commit. Published tags cannot move or be deleted.

```sh
git tag -a vVERSION -m "Coldplate VERSION" && git push origin vVERSION
python3 tools/release-notes.py VERSION > dist/notes.md
```

Upload five files together with those notes, as pre-release during beta. Rename nothing:
`Coldplate-VERSION-x86_64.AppImage` and its `.zsync`, `Coldplate-VERSION.flatpak`,
`Coldplate-VERSION-SHA256SUMS` and its `.minisig`.

**Keep 0.6.1 published** until 20 newer releases exist. AppImages up to 0.6.0 find only
its file names, among the newest 20 releases. It comes from `maintenance/0.6`.

## How the packages are built

- [AppImage](../tools/build-appimage.sh): keep the glibc ceiling at 2.35 for Ubuntu
  22.04. Pin image, archive snapshot, downloads and toolchain.
- The Reproduce workflow rebuilds the published tag and compares the AppImage with the
  release's checksums.
- The licence folder holds the notices for all three programs and the copyright file of
  each bundled Ubuntu library.
- The [smoke test](../tools/smoke-test-package.sh) needs a desktop.

The [collector](https://github.com/sknowledge1/Coldplate_collector) is released from its
own repository with the same key.
