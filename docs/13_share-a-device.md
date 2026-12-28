# Share a copy of your devices

Choose **one** way to make a virtual copy of your devices for our tests.

- [Without a Windows VM](#without-a-windows-vm) — use the collector on Linux or Windows. Reading takes two minutes.
- [With a Windows VM](#with-a-windows-vm) — let the Linux recorder set up a Windows virtual machine and try the controls on a copy. Allow one to three hours.

## Without a Windows VM

1. **Open the collector.** In Coldplate 0.8.0 or newer, choose **Help → Create Device Report**.
   If that shows the **Collector** page, choose **Download and Open Collector**.
   You can also get the collector from its
   [latest release](https://github.com/sknowledge1/Coldplate_collector/releases/latest). No installation needed.

   | Download | How to open it |
   |---|---|
   | Linux: `Coldplate-Collect-…-x86_64.AppImage` | In the file’s properties, allow it to run as a program. Open it outside Flatpak. |
   | Windows: `coldplate-collect-….exe` | Double-click the file. |

2. **Choose Create Copy** and answer the questions about your setup.
   On Linux, [optional tests](https://github.com/sknowledge1/Coldplate_collector#tests) change settings
   and put them back. Each device needs your permission.
   Choose **Continue Without Tests** to skip them. Flatpak users can
   run the tests with the standalone AppImage above.
3. **Check your devices.** Untick any you want to leave out. On Windows,
   you can also [read the pages](https://github.com/sknowledge1/Coldplate_collector#pages-of-the-windows-software).
   Review [what becomes public](https://github.com/sknowledge1/Coldplate_collector#what-becomes-public), including your answers.
4. **Share or save.** Choose **Sign In with GitHub**, check the files and
   choose **Send Now** to open a [public pull request](https://github.com/sknowledge1/Coldplate_collector#sending)
   in [virtual_devices](https://github.com/sknowledge1/virtual_devices).
   Choose **Save Only…** to keep the copy on your computer.

<p>
<a href="screenshots/collector/start-light.png"><picture><source media="(prefers-color-scheme: dark)" srcset="screenshots/collector/start-dark.png"><img src="screenshots/collector/start-light.png" alt="Step 2: the collector's first page" width="260"></picture></a>
<a href="screenshots/collector/check-light.png"><picture><source media="(prefers-color-scheme: dark)" srcset="screenshots/collector/check-dark.png"><img src="screenshots/collector/check-light.png" alt="Step 3: the page where you check your devices" width="260"></picture></a>
<a href="screenshots/collector/report-light.png"><picture><source media="(prefers-color-scheme: dark)" srcset="screenshots/collector/report-dark.png"><img src="screenshots/collector/report-light.png" alt="Step 4: the page where you send the copy" width="260"></picture></a>
</p>

<sub>Pictures from <code>--demo</code> with made-up devices, where nothing is sent.
Device missing? See the <a href="https://github.com/sknowledge1/Coldplate_collector#if-a-device-is-missing">collector's page</a>.</sub>

## With a Windows VM

The recorder sets up a Windows virtual machine (VM) on your Linux PC.
It opens the pages of the Windows software and tries each control.
Changes stay in the virtual copy.

1. [Check the requirements](https://github.com/sknowledge1/virtual_devices/blob/main/docs/recording.md#what-it-needs).
   The Windows software registers your device online with the manufacturer.
2. [Check your cooling](https://github.com/sknowledge1/virtual_devices/blob/main/docs/recording.md#your-device-is-only-read).
   Linux temporarily loses access to the device. Fans and pumps using
   software sensors may switch to fallback power.
3. [Follow the recorder guide](https://github.com/sknowledge1/virtual_devices/blob/main/docs/recording.md#what-it-does)
   on Linux. Use `python3 -m recorder` for the Windows VM.
   Let the recorder handle USB. Never attach the real device to Windows yourself.
4. [Review the files](https://github.com/sknowledge1/virtual_devices/blob/main/docs/recording.md#what-becomes-public)
   and [choose what to send](https://github.com/sknowledge1/virtual_devices/blob/main/docs/recording.md#choose-what-to-send)
   in a public pull request to [virtual_devices](https://github.com/sknowledge1/virtual_devices).
   Keep the raw recording in `local/` private.

## Request a feature or report a problem

A [description on #68](https://github.com/sknowledge1/Coldplate/issues/68)
also helps. Name the model, connections and missing feature.
Never change your cooling or settings by hand for us.
Keep serial numbers, personal details, diagnostic output, backups
and screenshots private. In public, type the labels and units.
Share a cropped, redacted picture only through an agreed private channel.

- [Request a missing reading or control](https://github.com/sknowledge1/Coldplate/issues/new?template=device-support.yml).
  If you sent a copy, link your pull request.
- [Report a bug](https://github.com/sknowledge1/Coldplate/issues/new?template=bug.yml) or
  [report a security problem privately](../SECURITY.md).
- To work on support, see [Adding a device](devices/adding-a-device.md)
  and [Testing on a real device](../CONTRIBUTING.md#testing-on-a-real-device).
