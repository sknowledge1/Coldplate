# Changes

## Unreleased

- `coldplatectl probe` now names the running kernel and lists Aqua Computer
  devices that are plugged in but that Linux gave no hidraw node, instead of
  saying no device was found. For an aquaero it points to the kernel bug in
  Linux 7.3.5 and later, 6.18.64 and later, and 6.12.118 and later that
  causes this (#1).

## 0.1.0 (beta, 2026-11-28)

First release.
