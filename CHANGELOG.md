# Changes

## Unreleased

- Aqua Computer devices are now found even when no Linux driver took them and
  Linux made no hidraw node for them. Before, `coldplatectl probe` said no
  device was found and the window did not list them. `probe` now lists them
  with their report descriptor, names the running kernel and says why the
  node is missing, and the window says the device's sensors cannot be read.
  This is what happens to some aquaero units since Linux 7.3.5 (#1).

## 0.1.0 (beta, 2026-11-28)

First release.
