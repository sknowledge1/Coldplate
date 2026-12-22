# Coldplate

Coldplate is independent Linux fan and pump control for compatible Aqua
Computer hardware. Our goal is to give Linux users the same graphical
interface and at least the same functionality as the manufacturer's
Windows software. A user should consider the two identical. They need
not match pixel for pixel.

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

1. Find the main checkout in the first entry of `git worktree list`.
   Read its `internal_use/memory/README.md` first if present.
2. Read [CONTRIBUTING.md](CONTRIBUTING.md). These rules add to it.
3. Read the guides for the task.

| Before work on | Read |
|---|---|
| User instructions | [User guide](docs/01_user-guide.md) |
| Automation, logs and exports | [Automation](docs/02_automation-behaviour.md) |
| Overview pages and page files | [Page editing](docs/03_page-editing.md) |
| Home Assistant's API | [Home Assistant](docs/04_home-assistant.md) |
| Data collection | [Telemetry](docs/05_telemetry.md) |
| Any crate | [Architecture](docs/06_architecture.md) |
| A window page | [Window guidelines](CONTRIBUTING.md#looks-words-and-keys) and [interface review](docs/interface-review.md) |
| Window text | [Translation](docs/07_translating.md) |
| A release | [Release steps](docs/08_releasing.md) |
| A device's reports | `docs/devices/<device>-protocol.md` |
| What the OCTO does with a setting | [Measured behaviour](docs/devices/octo-protocol.md#measured-behaviour) |
| A device without support yet | [Adding a device](docs/devices/adding-a-device.md) |

## The whole change

Check the affected paths and report which ones changed.

| Where | Ask |
|---|---|
| Each device | Does it hold there, or is it refused? |
| The same page in the Windows software | Does Coldplate's look and work the same? What still differs? |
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

Build every feature in the window first. Look at the same page in the
Windows software before you build or change one. If you cannot see it, say
so. Do not guess its layout.

Fix existing `coldplatectl` behaviour. A new command, option or device
write needs the owner's word.

## Code

- Follow the [contribution rules](CONTRIBUTING.md#before-you-open-a-pull-request)
  for comments, command help and checks.
- Test only what a person would do with Coldplate. Follow
  [what blocks a merge](CONTRIBUTING.md#what-blocks-a-merge). If a recheck
  finds new issues, ask the latest ChatGPT Astra model which ones users
  are likely to encounter. Set reasoning effort to high. Fix only those issues.
  Fuzz targets in `fuzz/` may also check that parsers and automatic
  processing never panic. [Local checks](tools/verify/README.md#fuzz-parsers)
  can run them with nightly Rust. GitHub Actions skips them.
- Mark every new window text for translation. Leave `lang/<code>/` alone
  until the translation pass before a release.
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
- Integrate base changes before final checks. Give one contributor
  the shared files in a batch.

## Words

- Never name the manufacturer's Windows software. Say "the Windows
  software" or "the manufacturer's software". Only the XML names needed to
  read page, backup and virtual sensor files stay in the code.
- Describe Coldplate as the opening does. The window need not fit a
  1024×600 screen.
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
- Plans, notes, snapshots and other private material live
  in subfolders of `internal_use/`. Coldplate ignores that directory.
  Check private backup rules before storing sensitive material.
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
