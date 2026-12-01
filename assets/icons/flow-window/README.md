# Flow Window: Coldplate's icon

The picture is a water block's housing with a window in which the coolant
flows. It was made for this project and stands under the project's licence.

Three finishes, each laid out like an icon theme folder:

| Folder | Finish |
|---|---|
| `copper/` | Copper housing, coolant in colour. The one the packages install. |
| `black/` | Black with a white edge. |
| `white/` | White with a black edge. |
| `symbolic/` | One colour, which the desktop sets to match its own icons. Only `hicolor/symbolic/apps/io.github.sknowledge1.Coldplate-symbolic.svg`. |

Each holds `hicolor/scalable/apps/io.github.sknowledge1.Coldplate.svg` and
PNGs with a clear background at 16, 22, 24, 32, 48, 64, 128, 256 and 512
pixels under `hicolor/<size>x<size>/apps/`.

What uses them:

- Both packages install the copper SVG as the application's icon. The
  Flatpak also installs the black and white SVGs as
  `io.github.sknowledge1.Coldplate-black` and `-white`. The AppImage also
  installs the symbolic icon, for desktops that show applications in one
  colour; the Flatpak's manifest should too.
- `crates/coldplate-ui/src/icon.rs` builds all three in: the 64 pixel PNGs
  for the tray icon (and, in the Flatpak, the window's icon), and the SVGs
  for the setting that gives the task bar another finish outside the
  Flatpak.
- The other PNG sizes are kept for whoever packages Coldplate elsewhere.
