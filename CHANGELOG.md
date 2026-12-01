# Changes

## 0.1.2 (beta, 2026-12-01)

- The window is light when the desktop states no light or dark preference,
  unless its GTK theme is a dark one. Before, it was dark.
- The AppImage updates itself, much like T3 Code does: it looks on GitHub for
  a new version 15 seconds after it starts and every four hours, shows a
  button in the navigation when there is one, downloads it on a click, checks
  it against `SHA256SUMS` and, once you say so, replaces itself and restarts.
  Settings has a new Updates section with a switch for the automatic check.
  The Flatpak says when a new version is out.
- The AppImage carries update information, and each release has a `.zsync`
  file, so AppImageUpdate and similar tools can update it too.

## 0.1.1 (beta, 2026-12-01)

- The AppImage brings the libraries its window needs that not every system
  has: libxkbcommon, libxkbcommon-x11, libxcb-xkb, libXcursor, libXi,
  libXrender, libXfixes, libXext and libwayland-egl. It uses them only where
  the system has none of its own. Before, it quit at start on systems
  without libxkbcommon-x11.
- Aqua Computer devices are now found even when no Linux driver took them and
  Linux made no hidraw node for them. Before, `coldplatectl probe` said no
  device was found and the window did not list them. `probe` now lists them
  with their report descriptor, names the running kernel and says why the
  node is missing, and the window says the device's sensors cannot be read.
  This is what happens to some aquaero units since Linux 7.3.5 (#1).

## 0.1.0 (beta, 2026-11-28)

First release.
