# QEMU AArch64 `virt` -- Testing Guide

## Prerequisites

- `qemu-system-aarch64` (QEMU 7.0+ recommended)
- **ATF pflash image** (`flash.bin`) -- ARM Trusted Firmware image
  containing BL1/BL2/BL31, with the BL33 entry point configured to
  `0x40600000`.
- **Disk image** (`disk.qcow2` or raw) -- GPT-partitioned image with
  an EFI System Partition containing `\EFI\BOOT\BOOTAA64.EFI` (the
  ukiboot payload) and a UKI image.

## Building

```bash
# Debug build (default features: platform-qemu, log-serial, log-panic)
cargo build

# Release build
cargo build --release
```

The binary is produced at:
- Debug: `target/aarch64-unknown-none/debug/ukiefi-qemu`
- Release: `target/aarch64-unknown-none/release/ukiefi-qemu`

## Running via Cargo runner

The built-in `qemu-runner.sh` script is configured as the Cargo runner
in `.cargo/config.toml`, so `cargo run` launches QEMU automatically:

```bash
cargo run --release -- flash.bin disk.qcow2
```

## Virtio transport selection

ukiefi supports two virtio transports on QEMU.  The `VIRTIO_TRANSPORT`
environment variable controls which one `qemu-runner.sh` uses:

| Value   | QEMU flags                                           | ukiefi path          |
|---------|------------------------------------------------------|----------------------|
| `mmio`  | `-global virtio-mmio.force-legacy=false -device virtio-blk-device` | PCI first (no device found), then MMIO scan |
| `pci`   | `-device virtio-blk-pci,disable-legacy=on`           | PCI discovery via ECAM |

### Test with virtio-MMIO (default)

```bash
cargo run --release -- flash.bin disk.qcow2
```

or explicitly:

```bash
VIRTIO_TRANSPORT=mmio cargo run --release -- flash.bin disk.qcow2
```

### Test with virtio-PCI

```bash
VIRTIO_TRANSPORT=pci cargo run --release -- flash.bin disk.qcow2
```

## Running QEMU directly

If you need full control over the QEMU command line, bypass the Cargo
runner:

### virtio-MMIO

```bash
qemu-system-aarch64 \
    -nographic \
    -machine virt,secure=on \
    -cpu cortex-a57 \
    -m 1024 \
    -smp 2 \
    -global virtio-mmio.force-legacy=false \
    -drive if=pflash,format=raw,unit=0,file=flash.bin \
    -device loader,file=target/aarch64-unknown-none/release/ukiefi-qemu,addr=0x40600000 \
    -drive id=os,file=disk.qcow2,if=none \
    -device virtio-blk-device,drive=os
```

> **Note:** The `-global virtio-mmio.force-legacy=false` flag is
> required.  QEMU defaults to virtio-MMIO v1 (legacy), but ukiefi
> only supports the modern v2 transport.

### virtio-PCI

```bash
qemu-system-aarch64 \
    -nographic \
    -machine virt,secure=on \
    -cpu cortex-a57 \
    -m 1024 \
    -smp 2 \
    -drive if=pflash,format=raw,unit=0,file=flash.bin \
    -device loader,file=target/aarch64-unknown-none/release/ukiefi-qemu,addr=0x40600000 \
    -drive id=os,file=disk.qcow2,if=none \
    -device virtio-blk-pci,drive=os,disable-legacy=on,disable-modern=off
```

## Debug vs release builds

Both debug and release builds can be tested with the same QEMU setup.
Debug builds are significantly larger and include `debug_assert!`
checks, which can surface issues not visible in release mode:

```bash
# Debug build + run
cargo run -- flash.bin disk.qcow2

# Release build + run
cargo run --release -- flash.bin disk.qcow2
```

## Expected output (successful boot)

A successful QEMU boot produces output similar to:

```
NOTICE:  Booting ukiefi v0.5.0 (FDT)
VERBOSE: Found PCI device vendor=1af4 device=1042 in slot=N
VERBOSE: Virtio block device configured, capacity: NNNN sectors
VERBOSE: Found EFI partition
VERBOSE: Filesystem ready
VERBOSE: Using EFI boot
NOTICE:  Found bootloader: \EFI\BOOT\BOOTAA64.EFI
VERBOSE: Executable loaded
...
```

## Common failures

| Symptom | Cause | Fix |
|---------|-------|-----|
| `virtio-mmio: version 1 not supported` | Missing `-global virtio-mmio.force-legacy=false` | Add the flag to the QEMU command |
| `Unable to boot from any virtio-blk device` | No virtio-blk device found on any transport | Check QEMU `-device` flags; ensure disk image path is correct |
| `Failed to find EFI partition` | Disk image has no GPT or no EFI System Partition | Rebuild the disk image with a valid GPT + ESP |
| `Failed to load default EFI binary` | ESP does not contain `\EFI\BOOT\BOOTAA64.EFI` | Verify the ukiboot binary is in the correct path on the ESP |
| Panic in `debug_assert!` (debug builds only) | Firmware bug surfaced by debug checks | Report with full panic message; test with release build as workaround |
