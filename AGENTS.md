# Rules for coding agents

Coldplate is independent Linux fan and pump control for compatible Aqua
Computer hardware. Read [CONTRIBUTING.md](CONTRIBUTING.md) first; these
rules add to it.

The rules under Devices and under Git and publishing always hold. If
another rule fights the task, say so and ask before breaking it.

## Devices

- Write to a real device only when asked. Before any write, save a
  baseline in `internal_use/`; afterwards restore it byte for byte.
- Never run a firmware update or a factory reset.
- Alarms only on an output nothing depends on. Stop if an alarm changes an
  output.
- Stop only a process you started, never one found by its name. A service
  may already be running, and the fans may depend on it.
- Try the window with `--demo`. It uses a made-up device.

## Read first

If `internal_use/memory/README.md` exists, read it before anything else.
From a worktree it is in the main checkout, the first path
`git worktree list` prints.

| Before work on | Read |
|---|---|
| Any crate | [docs/architecture.md](docs/architecture.md) |
| A device's reports | `docs/devices/<device>-protocol.md` |
| What the OCTO does with a setting | [Measured behaviour](docs/devices/octo-protocol.md#measured-behaviour) |
| A device without support yet | [docs/devices/adding-a-device.md](docs/devices/adding-a-device.md) |
| Automation, logs and exports | [docs/automation-behaviour.md](docs/automation-behaviour.md) |
| Overview pages and page files | [docs/page-editing.md](docs/page-editing.md) |
| Home Assistant's API | [docs/home-assistant.md](docs/home-assistant.md) |
| A release | [docs/releasing.md](docs/releasing.md) |

## The whole change

A change often works where it was tried and is missing elsewhere. Before
calling one done, say which of these it touched.

| Where | Ask |
|---|---|
| Each device | Does it hold there, or is it refused? |
| The window | Does it do this? |
| `coldplatectl` | Does what it has still hold? Add none. |
| A restore, an import and a profile switch | Do they follow it too? |
| The demo device | Does `--demo` answer it as the device would? |
| The way back | Can what is switched on be seen and switched off? |
| The Flatpak | Does it work in the sandbox, or say what to do instead? |
| Texts | Are they marked, and is `lang/coldplate-ui.pot` in step? |
| `TESTED.md` and the docs | Are they still true? |

## The window first

- The window is how Coldplate is used. Build every feature there.
- `coldplatectl` is frozen. Fix what it has. A new command, option or
  device write needs the owner's word.
- No feature reaches `coldplatectl` before the window, or it alone.
- It serves diagnosis, recovery where no window runs, and a few actions
  for scripts.

## Code

- No comments, except `// i18n:` notes for translators and `// SAFETY:`
  notes. Command help is written as clap attributes.
  `tools/lint-comments.py` refuses the rest.
- Tests only for what is written to the device, recorded protocol bytes,
  and the pump and restart safety rules. Fuzz targets in `fuzz/` may check
  that a parser, and what runs unasked on what it read, never panics. They
  run by hand with nightly, not in CI.
- Mark every new text the window shows for translation
  ([docs/translating.md](docs/translating.md)). Add no translation with a
  feature: leave `lang/<code>/` alone until the pass before a release.
- After a change to the window, take a `--snapshot` of the changed page,
  light and dark, and look at both.
- Cargo runs in the dev container: `tools/dev cargo …`.
- While working, run `tools/check-changed.py`. Before a push or a package
  build, run the full suite from CONTRIBUTING.md.

## Words

- Never name the manufacturer's Windows software. Say "the Windows
  software" or "the manufacturer's software". Only the XML names needed to
  read page, backup and virtual sensor files stay in the code.
- Describe Coldplate as "independent Linux fan and pump control for
  compatible Aqua Computer hardware".
- Where the KDE and GNOME guidelines disagree, follow KDE. The window need
  not fit a 1024×600 screen.
- Docs in short sentences, each thing once; `tools/lint-docs.py` checks
  them. When something changes, rewrite its text; add no second account.
  Leave `CHANGELOG.md` alone.

## Git and publishing

- Commit or push only when asked. Push only the branch you were asked to
  push, never with `--all` or `--mirror`.
- A commit title names the area, then what holds now: `Service: waits at a
  start`. So does a pull request's, in at most 72 characters.
- Follow `.github/pull_request_template.md`. Describe the merged result.
  Update the description during review and check it against the final diff.
- Plans, notes, snapshots and anything else that stays off GitHub live
  in `internal_use/`, which git ignores, sorted into subfolders.
- The main checkout stays on `main` and matches GitHub. Work in a
  worktree. In the main checkout, write only to `internal_use/`.
- Tags, releases and making the repository public need the owner's word.
- No real serial numbers or personal details in tracked files.
- Name each contributing AI model once in the pull request.
- Open nothing public for a fix that [SECURITY.md](SECURITY.md) keeps
  private. Tell the owner.
- Never write, draft or edit the Flathub manifest, its pull request or
  replies there: Flathub accepts no AI help with them. A person writes
  them.
