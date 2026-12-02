# Flow Window: Coldplate's icon

A water block's housing with a window in which the coolant flows. Made for
this project, under the project's licence.

Three finishes and a symbolic icon, each laid out like an icon theme
folder:

| Folder | Finish |
|---|---|
| `copper/` | Copper housing, coolant in colour. The one the packages install. |
| `black/` | Black with a white edge. |
| `white/` | White with a black edge. |
| `symbolic/` | One colour, which the desktop sets to match its own icons. Only `hicolor/symbolic/apps/io.github.sknowledge1.Coldplate-symbolic.svg`. |

Each finish holds `hicolor/scalable/apps/io.github.sknowledge1.Coldplate.svg`
and PNGs with a clear background at 16, 22, 24, 32, 48, 64, 128, 256 and
512 pixels under `hicolor/<size>x<size>/apps/`.

| Used by | What |
|---|---|
| Both packages | The copper SVG as the application's icon. |
| The Flatpak | Also the black and white SVGs, as `io.github.sknowledge1.Coldplate-black` and `-white`. Its manifest should also install the symbolic icon. |
| The AppImage | Also the symbolic icon, for desktops that show applications in one colour. |
| `crates/coldplate-ui/src/icon.rs` | Builds in all three finishes: the 64 pixel PNGs for the tray icon (and, in the Flatpak, the window's icon), and the SVGs for the setting that gives the task bar another finish outside the Flatpak. |
| Other packagers | The other PNG sizes. |
