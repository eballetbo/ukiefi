# QNX Hypervisor 7.1 -- Testing Guide

## Prerequisites

- QNX Hypervisor 7.1 host with `/sbin/qvm`.
- **Disk image** (raw partition or file) -- GPT-partitioned with an EFI
  System Partition containing `\EFI\BOOT\BOOTAA64.EFI` (the ukiboot
  payload) and a UKI image.

## Building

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

## QVM configuration

Create a QVM configuration file based on
[guest.qvm](guest.qvm).  The critical settings are:

- `ram 0x40000000,512m` -- guest DRAM must start at `0x40000000`.
- `vdev pl011 loc 0x09000000` -- UART address must match `PL011_BASE`.
- `vdev virtio-blk loc 0x0a000000` -- must match `VIRTIO_MMIO_BASE`.
- `guest load 0x40600000,ukiefi-qnx` -- load address must match
  `ram_min` in the linker script.

## Running

Copy the binary to the QNX host and launch:

```bash
cp target/aarch64-unknown-none/release/ukiefi-qnx /path/on/qnx/
/sbin/qvm @guest.qvm
```

## Extracting the generated DTB

QNX Hypervisor generates a DTB at VM startup.  To inspect it without
actually booting the guest:

```bash
/sbin/qvm @guest.qvm set fdt-dump-file /tmp/guest.dtb dryrun
dtc -I dtb -O dts /tmp/guest.dtb
```

This is useful for verifying that the virtual device addresses in the
DTB match the QVM configuration and ukiefi platform constants.

## Expected output (successful boot)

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

## Common failures

| Symptom | Cause | Fix |
|---------|-------|-----|
| Only `GICH: SR hardware assist enabled`, no further output | `guest load` address does not match `ram_min` in linker script | Ensure `guest load 0x40600000,...` matches the linker script |
| `FDT: from_ptr(...) failed: BufferTooSmall` | FDT pointer (x0) does not point to a valid DTB | Verify the binary has the ARM64 kernel image header (magic at offset 0x38); qvm only sets x0 for kernel boot images |
| Silent hang after `SIMD, MMU, serial initialized` | FDT is clobbered before relocation (page table maps FDT region as read-only) | Check that `paging.rs` maps the FDT region as ReadWrite |
| `Unable to boot from any virtio-blk device` | `vdev virtio-blk loc` address does not match `VIRTIO_MMIO_BASE` | Align QVM config with `qnx.rs` constants |
| No serial output at all | UART address mismatch or binary not loaded | Verify `vdev pl011 loc` matches `PL011_BASE`; check `guest load` address |
