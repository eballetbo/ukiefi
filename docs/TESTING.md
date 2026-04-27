# Testing Guide

All UKIEFI testing is currently manual.  Automated unit tests are not
supported because `build-std = ["core"]` (required for this `no_std`
cross-compiled binary) conflicts with the Rust test harness, which
needs `std` on the host.

## Platform-Specific Guides

Each supported platform has its own testing document covering build
instructions, running, expected output, and common failures:

- **[QEMU AArch64 `virt`](qemu/TESTING.md)** -- virtio-MMIO and
  virtio-PCI transports, Cargo runner integration, direct QEMU
  command lines.
- **[NXP S32G](s32g/TESTING.md)** -- ATF FIP build, QSPI flashing,
  eMMC partitioning, serial console verification.
- **[QNX Hypervisor 7.1](qnx/TESTING.md)** -- QVM configuration,
  DTB extraction, guest launch.

## Verification Checklist

For each platform, a successful boot should show:

1. ukiefi banner appears (e.g. `Booting ukiefi v0.5.0 (FDT)`).
2. Block device is configured (virtio-blk or eMMC).
3. EFI System Partition is found and filesystem mounted.
4. `BOOTAA64.EFI` is loaded and executed.
5. ukiboot proceeds to load the UKI and boot Linux (if the disk
   image contains a valid UKI).

## Debug vs Release Builds

Both debug and release builds can be tested with the same platform
setup.  Debug builds are significantly larger and include
`debug_assert!` checks, which can surface issues not visible in
release mode.  Release builds show only NOTICE and ERROR messages on
the serial console.
