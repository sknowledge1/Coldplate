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

## Devices

- Never run a firmware update. A factory reset needs a specific request
  from the device owner for that test.
- Follow [real device testing](CONTRIBUTING.md#testing-on-a-real-device).
  Standing permission in the main checkout's `internal_use/memory/rules.md`
  covers only the devices and actions it names.
- Stop only a process you started, never one found by its name. The fans
  may depend on it.
- Use `--demo` for automated window input. Keep it away from real devices.

## Read first

1. The first entry of `git worktree list` is the main checkout. Read its
   `internal_use/memory/README.md`. If missing, carry on.
2. Read [Before you open a pull request](CONTRIBUTING.md#before-you-open-a-pull-request),
   [What gets fixed](CONTRIBUTING.md#what-gets-fixed) and
   [What blocks a merge](CONTRIBUTING.md#what-blocks-a-merge).
3. Read only the guides your task needs.

| Before work on | Read |
|---|---|
| The window, web page or collector | [Interface design](docs/11_interface-design.md) |
| A window page | [Window guidelines](CONTRIBUTING.md#looks-words-and-keys) and [interface review](docs/12_interface-review.md) |
| The web page | [Its tools](tools/web/README.md) |
| Window text | [Translation](docs/07_translating.md) |
| Any crate | The part of the [architecture](docs/06_architecture.md) you change |
| A device's reports | `docs/devices/<device>-protocol.md` |
| What the OCTO does with a setting | [Measured behaviour](docs/devices/octo-protocol.md#measured-behaviour) |
| A device without support yet | [Adding a device](docs/devices/adding-a-device.md) |
| A change to try without hardware | `tools/dev cargo run -p coldplate-ui -- --demo` builds and opens the window on made-up devices. Check it with the [isolated demo](tools/verify/README.md#drive-one-window). No demo proves a device write |
| A real device | [Testing on a real device](CONTRIBUTING.md#testing-on-a-real-device) |
| Automation, logs and exports | [Automation](docs/02_automation-behaviour.md) |
| Overview pages and page files | [Page editing](docs/03_page-editing.md) |
| Home Assistant's API | [Home Assistant](docs/04_home-assistant.md) |
| Data collection | [Telemetry](docs/05_telemetry.md) |
| User instructions | [User guide](docs/01_user-guide.md) |
| `coldplatectl` | [The command line](docs/10_command-line.md) |
| A dependency or borrowed work | [Licences](CONTRIBUTING.md#using-other-projects-work) |
| A release | [Release steps](docs/08_releasing.md) |

## The whole change

Check the affected paths and report what changed. For writes, recovery,
permissions or shared state, check the whole table. Explain any gap once.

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
| Texts | Are they marked? |
| `TESTED.md` and the docs | Are they still true? |

## Code

- A new `coldplatectl` command, option or device write needs the owner's
  word.
- If a recheck finds new issues, ask an independent reviewer how many of
  ten users would meet each one in a month. Fix from one up, under the
  [merge rules](CONTRIBUTING.md#what-blocks-a-merge).
- Try the change as a user would. For a setting, check that window, service
  and device agree. Undo it, then check after a restart.
- Reproduce a bug, fix it, then repeat the steps.
- Report simulated devices, packaged apps and real hardware separately.
  Say what you couldn't check.
- Run Cargo with `tools/dev cargo …`.

## Words

- Never name the manufacturer's Windows software. Say "the Windows
  software" or "the manufacturer's software". Only XML names needed to
  read its files stay in code.
- Describe Coldplate as the opening does.
- Write to the owner in everyday words. Answer a question in under 100
  words and report in under 150. Start with what they must decide or do.
  Then say what changed for someone using Coldplate and what is still
  open. Leave out commit hashes, task and worker IDs and the tools' own
  terms, such as campaign, slot or lease.
- At any length, tell the owner what failed, was skipped or could not be
  checked, and any risk to their cooling or settings. Mention a decision
  that waits for them, also in other work you read about.

## Git and publishing

- Publish within the task's or private rules' authority. Push only
  the assigned branch, never with `--all` or `--mirror`. Merge after
  checks and independent review.
- Commit no [recordings, real serial numbers or personal details](CONTRIBUTING.md#never-in-the-repository).
  Follow the [reference rules](CONTRIBUTING.md#nothing-from-aqua-computer).
- Tags, releases and visibility changes need the owner's word.
  Releases follow no schedule.
- The main checkout stays on `main` and matches GitHub. Write only to
  its `internal_use/`. Work in a worktree.
- Private plans, notes and snapshots live in subfolders of
  `internal_use/`. Check its backup rules before storing sensitive
  material.
- Open nothing public for a fix that [SECURITY.md](SECURITY.md) keeps
  private. Tell the owner.
- Never write, draft or edit the Flathub manifest, its pull request or
  replies there. Flathub accepts no AI help.
