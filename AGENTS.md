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

## Find your way

1. The first entry of `git worktree list` is the main checkout. Read its
   `internal_use/memory/README.md`. If missing, carry on.
2. For a question, open the page below that owns the answer. Read only the
   section you need. The architecture page, the user guide, CONTRIBUTING and
   the OCTO page start with an index.
3. Before you change something, read
   [Before you open a pull request](CONTRIBUTING.md#before-you-open-a-pull-request),
   [What gets fixed](CONTRIBUTING.md#what-gets-fixed) and
   [What blocks a merge](CONTRIBUTING.md#what-blocks-a-merge).

| About | Page |
|---|---|
| Which crate or file does what | [Architecture](docs/06_architecture.md#which-part-does-what) |
| What was tried on real hardware | [TESTED.md](TESTED.md) |
| A device's bytes, limits and refusals | `docs/devices/<device>-protocol.md` |
| What the OCTO does with a setting | [Measured behaviour](docs/devices/octo-protocol.md#measured-behaviour) |
| A device without support yet | [Adding a device](docs/devices/adding-a-device.md) |
| Trying a change without hardware | `tools/dev cargo run -p coldplate-ui -- --demo` opens the window on made-up devices. Check it with the [isolated demo](tools/verify/README.md#drive-one-window). No demo proves a device write |
| A real device | [Testing on a real device](CONTRIBUTING.md#testing-on-a-real-device) |
| A window page | [Window guidelines](CONTRIBUTING.md#looks-words-and-keys), [interface design](docs/11_interface-design.md) and [interface review](docs/12_interface-review.md) |
| The web page or collector | [Interface design](docs/11_interface-design.md) and the web page's [tools](tools/web/README.md) |
| Automation, logs, exports | [Automation](docs/02_automation-behaviour.md) |
| Overview pages and page files | [Page editing](docs/03_page-editing.md) |
| Other topics | [Home Assistant](docs/04_home-assistant.md), [telemetry](docs/05_telemetry.md), [translation](docs/07_translating.md), [releases](docs/08_releasing.md), [`coldplatectl`](docs/10_command-line.md) |
| How a user does something | [User guide](docs/01_user-guide.md) and `docs/devices/guide/` |
| Checks, fuzzing and pictures | [Local verification](tools/verify/README.md) |
| A dependency or borrowed work | [Licences](CONTRIBUTING.md#using-other-projects-work) |

## The whole change

Go through [the places a change can reach](CONTRIBUTING.md#the-whole-change)
and report what changed. For writes, recovery, permissions or shared
state, check every row.

## Code

- A new `coldplatectl` command, option or device write needs the owner's
  word.
- Try the change as a user would. For a setting, check that window, service
  and device agree. Undo it, then check after a restart.
- Reproduce a bug, fix it, then repeat the steps. Ask the
  [reviewer's count](CONTRIBUTING.md#what-gets-fixed) for a fault nobody
  reported.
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
  the assigned branch, never with `--all` or `--mirror`.
- Stop at ready: checks passed, independent review done, pull request open.
  Merge only if the owner named you as the merging thread.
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
