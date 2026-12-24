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
- Standing permission in the main checkout's
  `internal_use/memory/rules.md` overrides the default test limits
  only for the devices and actions it covers.
- Stop only a process you started, never one found by its name. The fans
  may depend on it.
- Try the window with `--demo`. Keep automated input away from
  real hardware.

### Default test limits

- Write only when asked. Do not run a factory reset.
- Save a baseline in `internal_use/` and restore it byte for byte.
- Use only unused outputs. Stop if an alarm changes an output.

## Read first

1. The first entry of `git worktree list` is the main checkout. Read its
   `internal_use/memory/README.md`. If missing, carry on.
2. Read [Before you open a pull request](CONTRIBUTING.md#before-you-open-a-pull-request)
   and [What blocks a merge](CONTRIBUTING.md#what-blocks-a-merge).
3. Read only the guides your task needs.

| Before work on | Read |
|---|---|
| The window, web page or collector | [Interface design](docs/interface-design.md) |
| A window page | [Window guidelines](CONTRIBUTING.md#looks-words-and-keys) and [interface review](docs/interface-review.md) |
| The web page | [Its tools](tools/web/README.md) |
| Window text | [Translation](docs/07_translating.md) |
| Any crate | The part of the [architecture](docs/06_architecture.md) you change |
| A device's reports | `docs/devices/<device>-protocol.md` |
| What the OCTO does with a setting | [Measured behaviour](docs/devices/octo-protocol.md#measured-behaviour) |
| A device without support yet | [Adding a device](docs/devices/adding-a-device.md) |
| A real device | [Testing on a real device](CONTRIBUTING.md#testing-on-a-real-device) |
| Automation, logs and exports | [Automation](docs/02_automation-behaviour.md) |
| Overview pages and page files | [Page editing](docs/03_page-editing.md) |
| Home Assistant's API | [Home Assistant](docs/04_home-assistant.md) |
| Data collection | [Telemetry](docs/05_telemetry.md) |
| User instructions | [User guide](docs/01_user-guide.md) |
| A dependency or borrowed work | [Licences](CONTRIBUTING.md#using-other-projects-work) |
| An autonomous batch | [Campaign controls](tools/roadmap/README.md) |
| A release | [Release steps](docs/08_releasing.md) |

## The whole change

Check each path and report which changed.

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

## Code

- A new `coldplatectl` command, option or device write needs the owner's
  word.
- If a recheck finds new issues, ask the latest ChatGPT Astra model, at
  high reasoning effort, which ones users will likely encounter.
  Fix only those.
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

## Git and publishing

- Publish within the task's or private rules' authority. Push only
  the assigned branch, never with `--all` or `--mirror`. Merge after
  checks and independent review.
- Commit no [recordings, real serial numbers or personal details](CONTRIBUTING.md#never-in-the-repository).
  Take and decompile [nothing from Aqua Computer](CONTRIBUTING.md#nothing-from-aqua-computer).
- Tags, releases and making the repository public need the owner's word.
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

## Thanks

Thank you to the [T3 Code contributors](https://github.com/pingdotgg/t3code)
for sharing [their guide](https://github.com/pingdotgg/t3code/blob/main/AGENTS.md).
The maintainer's note comes directly from it.
