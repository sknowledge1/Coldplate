# Coldplate Device Collector

The collector makes a virtual copy of every Aqua Computer device you own.
With the copies, we can build and test Coldplate without having your
hardware. Nothing is changed or sent without your yes.

| You have | Start it |
|---|---|
| Coldplate 0.8.0 or newer | Choose **Help → Create Device Report** |
| An older Coldplate, a Flatpak or nothing installed | Download the collector for [Windows](https://raw.githubusercontent.com/sknowledge1/Coldplate/main/collect_devices/coldplate-collect.exe) or [Linux](https://raw.githubusercontent.com/sknowledge1/Coldplate/main/collect_devices/Coldplate-Collect.AppImage). It needs no installation |

On Linux, allow the download to run in its file properties and open it
outside Flatpak. Older versions of Coldplate make only a text report. A
Flatpak cannot run the tests.

Happy to run Windows in a virtual machine? Take
[the recorder](https://github.com/sknowledge1/virtual_devices/blob/main/docs/recording.md)
first, as it also records every page of the Windows software. Everyone else
takes the collector.

## The run

<p>
<a href="../docs/screenshots/collector/start-light.png"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/screenshots/collector/start-dark.png"><img src="../docs/screenshots/collector/start-light.png" alt="The collector's first page" width="260"></picture></a>
<a href="../docs/screenshots/collector/check-light.png"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/screenshots/collector/check-dark.png"><img src="../docs/screenshots/collector/check-light.png" alt="The page where you check your devices" width="260"></picture></a>
<a href="../docs/screenshots/collector/report-light.png"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/screenshots/collector/report-dark.png"><img src="../docs/screenshots/collector/report-light.png" alt="The page where you send the copy" width="260"></picture></a>
</p>

<sub>Pictures from <code>--demo</code> with made-up devices, where nothing is sent.</sub>

1. **Questions.** Say what is connected to each output and whether aquabus cables
   connect your devices. If a pump shares an output with fans, choose
   **Pump and fans**. An output left at **Not sure** is treated like a pump.
   Questions about displays, lights, sensors and cables are optional.
2. **[Tests](#tests).** On Linux, the collector can try how your devices
   react. It shows the changes and the minutes, then asks for each device.
   Without a yes, that device is only read.
3. **[Check](#what-becomes-public).** You see what the copy holds, your typed
   answers, every name that was replaced and what was left out. Untick a
   device to leave it out. If virtual_devices already has recordings of your
   model and firmware, say whether one is of the same device. The copy then only adds what is missing
   there. If that folder already has test results, yours stay on your computer.
4. **[Send](#sending).** You see each file. One last yes opens a pull request in
   [virtual_devices](https://github.com/sknowledge1/virtual_devices) from
   your GitHub login. You can also just save the copy.

Reading takes two minutes. The tests take from a minute to half an hour for
each device. You can leave the computer alone meanwhile. A run with tests is
saved as soon as they end. If you close the collector before you send it, the
collector offers it again when you next open it.

If Linux does not let the collector read your devices, it can install
[Coldplate’s udev rule](../README.md#install). Your system asks for the
administrator password once. A Flatpak cannot install the rule.

On Windows, administrator rights are not needed. The run only reads there.
Windows hides two USB descriptions. The copy holds rebuilt ones and says so.

## Tests

Tests change settings of your devices and put them back. Fans and pumps run
at different powers. This shows how fast they react and what a device does
when the computer goes silent.

- OCTO, QUADRO, D5 NEXT, high flow NEXT, aquaero 5 and 6, LEAKSHIELD,
  aquastream XT, farbwerk 360 and VISION have tests. All others are only read.
- Firmware updates, factory resets and alarms are never part of a test.
- Pumps keep at least 20 %. So does an output answered **Pump and fans** or
  left at **Not sure**. Stopping a pump for ten seconds is a separate
  question, and you watch it at the computer. It is asked only for a pump
  alone on its output. On others, the speed shown may be that of a fan.
- Your settings are saved on disk before the first change. At the end, the
  collector compares every byte.
- First, one fan has to return to 100 % by itself. If it does not, nothing
  on that device runs below 60 %. The same holds for a QUADRO unless you say
  that its alarms are off, because Coldplate cannot read them.
- You can test a device again. Only a complete new run replaces the results
  of a complete one.
- Coldplate and other programs cannot see a device during its test. Leave
  the computer on and idle. It stays awake.

What can go wrong, and what happens then:

| If | Then |
|---|---|
| Water, processor or graphics card gets too warm, the flow halves, a pump loses its speed signal or an alarm goes off | The tests stop. Pumps run at 100 % first, then your settings return |
| You stop the tests or close the window | Your settings return first |
| The collector crashes | A second process puts your settings back |
| The computer hangs or restarts | Your settings return at your next login. Until then, an OCTO or QUADRO raises slowed outputs to 100 % by itself. A D5 NEXT does so when its water gets warmer. No other device ran below 60 % |
| A pump does not start again | The collector tells you at once to switch the computer off. Your settings return after the next login |
| Another program changed a setting after the tests | The collector asks before it touches that setting |

Leave the collector in its folder until the run has ended, because the login
start needs it. You can also open the collector again. It then offers to put
your settings back. Some computers show no processor temperature, so the
collector cannot watch it there. A copy without tests helps too.

## What becomes public

A copy holds USB descriptions, settings, two minutes of readings, the test
results and your answers as you typed them. On Windows it can also hold
[pages of the Windows software](#pages-of-the-windows-software).

| What | In the copy |
|---|---|
| Serial numbers | Made-up numbers such as `10000-00001` |
| Names of fans, sensors and profiles | `Name1`, `Name2` and so on |
| Device keys of aquastream XT, poweradjust 3, high flow USB and mps flow | Zeros |
| Pictures on a display | Left out |
| Bytes nobody can explain yet | Zeros, unless you tick the box for them. They could hold something private that we cannot recognise. A report whose unexplained bytes may hold half a serial number is then left out |
| Readings, start counts and running times | As read |

The collector also looks for your user name, computer name, home folder and
mail addresses. If an answer holds one, you change it before the run goes on.
If a report holds one, the collector makes no copy and says where.
`device.json` lists every place that was replaced.

The full recording holds your serial numbers and names. Do not share it. It
stays in `~/.local/state/coldplate-collect/` on Linux and
`%LOCALAPPDATA%\coldplate-collect\` on Windows, even if no copy could be made.
During the tests, the way back to your settings is there too. Delete the
folder only after a finished run. Its folder `packages` holds the copies you
have not sent. Delete one there if you do not want to send it.

## Sending

- For a copy, the collector asks GitHub at the start which recordings
  virtual_devices has. That request says nothing about your devices. Without
  an answer, the number of your folder is the date, so that it replaces nobody
  else's.
- If you say that one of them is of the same device, the collector may
  download that one folder to compare it with yours. Without that answer, it
  loads no recording.
- GitHub opens in your browser and asks for a short code. The collector never
  asks for your password. Enter only a code your own collector shows you.
- GitHub’s sign-in gives write access to all your public repositories. There
  is no smaller choice for it. The collector uses the access once and does
  not store it. You can
  [remove it](https://github.com/settings/connections/applications/Ov23li5QGweVRWtEisM4)
  afterwards.
- You see the account, the destination, the files and your typed answers
  before the last yes.
- The pull request is public and shows your GitHub user name. So is the fork,
  your account's own copy of virtual_devices. What was public once can stay
  readable after you delete it.
- Without the sign-in, the collector guides you through an upload in your
  browser.
- Without a GitHub account, the copy stays on your computer.

## Pages of the Windows software

They show us how your device should look in Coldplate.

1. Open the Windows software as usual, not as administrator. Close its dialogs.
2. On **Check Your Devices**, choose **Read the Pages**.
3. Leave the mouse and keyboard alone for about a minute for each device. Its
   window comes to the front and goes through the pages by itself.

The collector records only the pages of the devices you ticked. To find
them, it briefly opens two pages of every device. It chooses entries in
lists but never uses a control. It compares your settings after each page
and leaves the pages out if one changed. Only pages the Windows software
shows you can be read.

## If a device is missing

A copy of some of your devices helps too. Choose **Try Again** or check
[Linux USB access](../README.md#install). You can also
[describe your device on #68](https://github.com/sknowledge1/Coldplate/issues/68).
Name the model, what it connects to and what you want to do.
Keep diagnostic output, screenshots, backups and the full recording private.
Older versions may suggest sharing `coldplatectl probe` output. Keep it private.

## The text report

Untick the copy on the first page for a short report instead. It
takes ten seconds, changes nothing and is never sent by itself. You can paste
it into [issue #68](https://github.com/sknowledge1/Coldplate/issues/68).
**Ask for This Page** on a dimmed page opens it with that page's name in it.
The report leaves out serial numbers, custom names, paths and raw USB reports.

Before **Create Report**, open **Add More Details**. You can use either option.

- Tick **Listen for two minutes** to observe normal use.
  Choose **Mark an Event Now** when something happens on its own.
  Never trigger an alarm for it.
- **Choose Backup…** reads an existing backup from the Windows software
  on your computer. Only the model, versions, item types, counts and sizes
  go into the report. **Remove Backup** leaves it out.
  See [which backup formats need checking](https://github.com/sknowledge1/Coldplate/issues/66).

## Terminal

Run one command. For downloads, use the folder containing the file.

| System | Command |
|---|---|
| Installed Coldplate | `coldplatectl collect` |
| Coldplate AppImage | `./Coldplate-x86_64.AppImage coldplatectl collect` (use your filename) |
| Coldplate Flatpak | `flatpak run --command=coldplatectl io.github.sknowledge1.Coldplate collect` |
| Standalone Linux | `./Coldplate-Collect.AppImage --cli` |
| Windows PowerShell | `.\coldplate-collect.exe --cli` |

On Linux, the terminal goes through the same steps as the window. With its
input or output in a file or pipe, it prints the text report and changes
nothing. On Windows, it always prints the text report. Open the window there
to make a copy.

Add `--demo` to try the whole run with made-up devices and a made-up GitHub
account. It touches no device and sends nothing. Keep reports marked
**example only** and copies of made-up devices for practice.

## Build from source

Use the complete Coldplate checkout. The [Windows](source/Windows) and
[Linux](source/Linux) folders contain their device readers and build scripts.
They share the [window and report code](source), Coldplate’s protocol libraries,
fonts and translations.

From the repository root on Linux, use [the development container](../README.md#build-from-source).
Both builds write to `dist/`.

- Linux needs Podman. Run `collect_devices/source/Linux/build.sh`.
- Windows needs `mingw64-gcc` and `mingw64-binutils` in the development container.
  Run `tools/dev rustup target add x86_64-pc-windows-gnu`, then
  `collect_devices/source/Windows/build.sh`. Keep `dist/coldplate-collect-licenses/`
  with the executable.

See the [licence](../LICENSE), [font licence](../crates/coldplate-ui/ui/fonts/LICENSE-NotoSans.txt)
and [third-party notices](source/THIRD-PARTY-NOTICES.txt).
