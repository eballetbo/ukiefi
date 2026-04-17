# Testing Guide

All UKIEFI testing is currently manual.  Automated unit tests are not
supported because `build-std = ["core"]` (required for this `no_std`
cross-compiled binary) conflicts with the Rust test harness, which
needs `std` on the host.

This document describes how to manually verify UKIEFI on each
supported platform.

## Prerequisites

### Artifacts

You need two external artifacts that are not part of this repository:

- **ATF pflash image** (`flash.bin`) -- ARM Trusted Firmware image
  containing BL1/BL2/BL31, with the BL33 entry point configured to
  `0x40600000`.  Only needed for QEMU.
- **Disk image** (`disk.qcow2` or raw) -- GPT-partitioned image with
  an EFI System Partition containing `\EFI\BOOT\BOOTAA64.EFI` (the
  ukiboot payload) and a UKI image.

### Host tools

- `qemu-system-aarch64` (QEMU 7.0+ recommended) for QEMU testing.
- QNX Hypervisor 7.1 host with `/sbin/qvm` for QNX testing.

---

## QEMU

### Building

```bash
# Debug build (default features: platform-qemu, log-serial, log-panic)
cargo build

# Release build
cargo build --release
```

The binary is produced at:
- Debug: `target/aarch64-unknown-none/debug/ukiefi-qemu`
- Release: `target/aarch64-unknown-none/release/ukiefi-qemu`

### Running via Cargo runner

The built-in `qemu-runner.sh` script is configured as the Cargo runner
in `.cargo/config.toml`, so `cargo run` launches QEMU automatically:

```bash
cargo run --release -- flash.bin disk.qcow2
```

### Virtio transport selection

ukiefi supports two virtio transports on QEMU.  The `VIRTIO_TRANSPORT`
environment variable controls which one `qemu-runner.sh` uses:

| Value   | QEMU flags                                           | ukiefi path          |
|---------|------------------------------------------------------|----------------------|
| `mmio`  | `-global virtio-mmio.force-legacy=false -device virtio-blk-device` | PCI first (no device found), then MMIO scan |
| `pci`   | `-device virtio-blk-pci,disable-legacy=on`           | PCI discovery via ECAM |

#### Test with virtio-MMIO (default)

```bash
cargo run --release -- flash.bin disk.qcow2
```

or explicitly:

```bash
VIRTIO_TRANSPORT=mmio cargo run --release -- flash.bin disk.qcow2
```

#### Test with virtio-PCI

```bash
VIRTIO_TRANSPORT=pci cargo run --release -- flash.bin disk.qcow2
```

### Running QEMU directly

If you need full control over the QEMU command line, bypass the Cargo
runner:

#### virtio-MMIO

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

#### virtio-PCI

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

### Debug vs release builds

Both debug and release builds can be tested with the same QEMU setup.
Debug builds are significantly larger and include `debug_assert!`
checks, which can surface issues not visible in release mode:

```bash
# Debug build + run
cargo run -- flash.bin disk.qcow2

# Release build + run
cargo run --release -- flash.bin disk.qcow2
```

### Expected output (successful boot)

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

### Common failures

| Symptom | Cause | Fix |
|---------|-------|-----|
| `virtio-mmio: version 1 not supported` | Missing `-global virtio-mmio.force-legacy=false` | Add the flag to the QEMU command |
| `Unable to boot from any virtio-blk device` | No virtio-blk device found on any transport | Check QEMU `-device` flags; ensure disk image path is correct |
| `Failed to find EFI partition` | Disk image has no GPT or no EFI System Partition | Rebuild the disk image with a valid GPT + ESP |
| `Failed to load default EFI binary` | ESP does not contain `\EFI\BOOT\BOOTAA64.EFI` | Verify the ukiboot binary is in the correct path on the ESP |
| Panic in `debug_assert!` (debug builds only) | Firmware bug surfaced by debug checks | Report with full panic message; test with release build as workaround |

---

## QNX Hypervisor 7.1

### Building

Use the `build-qnx` Cargo alias, which selects the `platform-qnx`
feature and disables `platform-qemu`:

```bash
# Debug build
cargo build-qnx

# Release build
cargo build-qnx --release
```

The binary is produced at:
- Debug: `target/aarch64-unknown-none/debug/ukiefi-qnx`
- Release: `target/aarch64-unknown-none/release/ukiefi-qnx`

### QVM configuration

Create a QVM configuration file based on
[docs/qnx/guest.qvm](qnx/guest.qvm).  The critical settings are:

- `ram 0x40000000,512m` -- guest DRAM must start at `0x40000000`.
- `vdev pl011 loc 0x09000000` -- UART address must match `PL011_BASE`.
- `vdev virtio-blk loc 0x0a000000` -- must match `VIRTIO_MMIO_BASE`.
- `guest load 0x40600000,ukiefi-qnx` -- load address must match
  `ram_min` in the linker script.

### Running

Copy the binary to the QNX host and launch:

```bash
cp target/aarch64-unknown-none/release/ukiefi-qnx /path/on/qnx/
/sbin/qvm @guest.qvm
```

### Extracting the generated DTB

QNX Hypervisor generates a DTB at VM startup.  To inspect it without
actually booting the guest:

```bash
/sbin/qvm @guest.qvm set fdt-dump-file /tmp/guest.dtb dryrun
dtc -I dtb -O dts /tmp/guest.dtb
```

This is useful for verifying that the virtual device addresses in the
DTB match the QVM configuration and ukiefi platform constants.

### Expected output (successful boot)

```
GICH: SR hardware assist enabled
VERBOSE: SIMD, MMU, serial initialized
NOTICE:  Booting ukiefi v0.5.0 (FDT)
VERBOSE: Virtio block device configured, capacity: NNNN sectors
VERBOSE: Found EFI partition
VERBOSE: Filesystem ready
VERBOSE: Using EFI boot
NOTICE:  Found bootloader: \EFI\BOOT\BOOTAA64.EFI
VERBOSE: Executable loaded
...
```

### Common failures

| Symptom | Cause | Fix |
|---------|-------|-----|
| Only `GICH: SR hardware assist enabled`, no further output | `guest load` address does not match `ram_min` in linker script | Ensure `guest load 0x40600000,...` matches the linker script |
| `FDT: from_ptr(...) failed: BufferTooSmall` | FDT pointer (x0) does not point to a valid DTB | Verify the binary has the ARM64 kernel image header (magic at offset 0x38); qvm only sets x0 for kernel boot images |
| Silent hang after `SIMD, MMU, serial initialized` | FDT is clobbered before relocation (page table maps FDT region as read-only) | Check that `paging.rs` maps the FDT region as ReadWrite |
| `Unable to boot from any virtio-blk device` | `vdev virtio-blk loc` address does not match `VIRTIO_MMIO_BASE` | Align QVM config with `qnx.rs` constants |
| No serial output at all | UART address mismatch or binary not loaded | Verify `vdev pl011 loc` matches `PL011_BASE`; check `guest load` address |

---

## Test Matrix

When making changes to ukiefi, the following combinations should be
tested to ensure no regressions:

| Platform | Transport | Build   | Command |
|----------|-----------|---------|---------|
| QEMU     | MMIO      | debug   | `cargo ruukiefi
For each combination, confirm:

1. ukiefi banner appears: `Booting ukiefi v0.5.0 (FDT)`
2. virtio-blk device is configured (capacity reported)
3. EFI partition is found and filesystem mounted
4. `BOOTAA64.EFI` is loaded and executed
5. ukiboot proceeds to load the UKI and boot Linux (if disk image
   contains a valid UKI)
