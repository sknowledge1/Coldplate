# Coldplate

Coldplate is independent Linux fan and pump control for compatible Aqua
Computer hardware. Our goal is to give Linux users the same graphical
interface and at least the same functionality as the manufacturer's
Windows software.

## What makes Coldplate special

- **Full Linux compatibility.** Setup and everyday use should work
  entirely on Linux.
- **Open source.** Anyone can study, change and share the code.
- **Feature parity.** Everything you can do in the manufacturer's Windows
  software should work in Coldplate, with the same steps and results.
- **The most useful fan control program on Linux.** Make it easy to see
  why a fan is speeding up and change how it responds.
- **Light on resources.** Watching a fan curve shouldn't make the fans
  speed up. Keep CPU and GPU use low, especially in the background.
- **Remote control.** Include monitoring and control through both
  Home Assistant and a web interface.

## A note from the maintainer

I like ambitious ideas, simple systems, and software that feels obvious.
Do not preserve complexity just because it already exists. Do not
introduce machinery because it looks architecturally impressive.
Understand the real constraint, then fight for the smallest model that
makes the correct behavior unsurprising.

Channel both "measure twice, cut once" and "yagni". Fight scope creep.
Try to honor the dev's intent in both a minimal and realistic fashion.

The rest of this document is meant to help you navigate the codebase
and make changes effectively. Think of these instructions less as "hard
rules", more as "good defaults". The developer's preferences should be
able to override anything here.

## Devices

- Never run a firmware update.
- Check the owner's standing permission in the main checkout's private
  `internal_use/memory/rules.md`. It overrides default test limits here
  and in the guides only for the devices and actions it covers.
- Stop only a process you started, never one found by its name. A service
  may already be running, and the fans may depend on it.
- Try the window with `--demo`. It uses a made-up device.

### Default test limits

- Write only when asked. Do not run a factory reset.
- Save a baseline in `internal_use/` and restore it byte for byte.
- Use only unused outputs. Stop if an alarm changes an output.

## Read first

If `internal_use/memory/README.md` exists, read it before anything else.
From a worktree it is in the main checkout, the first path
`git worktree list` prints. Then read [CONTRIBUTING.md](CONTRIBUTING.md).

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

Check the affected paths and report which ones changed.

| Where | Ask |
|---|---|
| Each device | Does it hold there, or is it refused? |
| The window, tray and keyboard shortcuts | Does the same action give the same result wherever it appears? |
| The web interface and Home Assistant | Do they show the latest readings and respect the controls the user enabled? |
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
- Test only what a person would do with Coldplate. Follow
  [what blocks a merge](CONTRIBUTING.md#what-blocks-a-merge). If a recheck
  finds new issues, ask the latest ChatGPT Astra model which ones users
  are likely to encounter. Set reasoning effort to high. Fix only those issues.
- Follow the test rules in CONTRIBUTING.md. Fuzz targets in `fuzz/` may check
  that a parser, and what runs unasked on what it read, never panics. They
  run by hand with nightly, not in CI.
- Mark every new text the window shows for translation
  ([docs/translating.md](docs/translating.md)). Add no translation with a
  feature: leave `lang/<code>/` alone until the pass before a release.
- Try the change in this worktree as a user would. For a setting,
  check that the window, service and device agree. Try undoing it
  and check what happens after a restart.
- Keep automated clicks and keystrokes away from real hardware.
  Compare [demo screenshots](tools/verify/README.md) in light and dark
  mode. Look at what changed. Check the whole page if it's new or has
  no earlier screenshot. Before a release, check every page.
- Try to make the bug happen before fixing it. Repeat the same steps
  afterwards. Keep a private note of unrelated bugs users might hit.
- Report results separately for simulated devices, packaged apps and
  real hardware. Say what you couldn't check.
- Run Cargo in the development container with `tools/dev cargo …`.
- Use the checks in CONTRIBUTING.md. Integrate any needed base changes
  before final checks. Give one contributor the shared files in a batch.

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

## Approved roadmap

- For autonomous batches use the [campaign controls](tools/roadmap/README.md).
  Follow the owner's scope, priorities, resource limits and stop state.
  Check the cycle before assigning, writing to devices or publishing.
- Keep unfinished branches and record the next step. Independent review
  and verification cover the same revision. Record a merge only after
  checking the result on main.

## Git and publishing

- Publish within explicit task or standing roadmap authority. Check
  the owner's private rules for scope. Push only the assigned branch,
  never with `--all` or `--mirror`. Merge after checks and review.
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

## Thanks

Thank you to the [T3 Code contributors](https://github.com/pingdotgg/t3code)
for sharing [their guide](https://github.com/pingdotgg/t3code/blob/main/AGENTS.md).
The maintainer's note comes directly from it.
