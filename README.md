# ukiefi

A minimal, Rust-based UEFI firmware that bridges ARM Trusted Firmware (ATF) and [ukiboot](https://gitlab.com/CentOS/automotive/src/ukiboot) on AArch64 virtual machines (QEMU/KVM).

**ukiefi provides the minimal UEFI environment that `ukiboot` requires to perform A/B slot-aware UKI booting in the [AutoSD](https://autosd.sig.centos.org/) automotive distribution.**

## Boot Chain

```
ATF (BL33) ──> ukiefi ──> ukiboot ──> UKI ──> Linux
```

1. **ATF** loads `ukiefi` as its BL33 non-secure payload.
2. **ukiefi** initializes the MMU, virtio-blk (MMIO or PCI), and constructs a mock UEFI System Table.
3. **ukiboot** (`\EFI\BOOT\BOOTAA64.EFI`) runs on top of that UEFI environment, selects the active A/B slot, and chain-loads the UKI.
4. **Linux** boots from the Unified Kernel Image.

## Key Features

* **Minimal UEFI surface:** Provides just enough Boot Services (`LoadImage`, `StartImage`, `CalculateCrc32`, Block I/O, Partition Info) to satisfy `ukiboot` without the overhead of EDK2/OVMF.
* **AArch64 native:** MMU setup, SIMD enable, PL011 serial, PL031 RTC, virtio-blk (MMIO and PCI) -- all targeting the QEMU `virt` machine.
* **UKI interception:** Detects Unified Kernel Images at `LoadImage` time and can bypass the EFI stub to boot Linux natively for maximum speed.

## Getting Started

### Prerequisites

A pinned nightly Rust toolchain is specified in `rust-toolchain.toml` and will be installed automatically by `rustup` on the first build. No manual toolchain setup is needed.

### Building

The target and `build-std` settings are configured in `.cargo/config.toml`, so a plain `cargo build` is all that's needed:

```bash
cargo build --release
```

The compiled firmware binary will be at `target/aarch64-unknown-none/release/ukiefi-qemu`.

> **Note:** `cargo test` is not supported. The `build-std = ["core"]` setting
> required for cross-compiling this `no_std` binary conflicts with the test
> harness, which needs `std` on the host.

### Running with QEMU

You need two files:
* **`flash.bin`** -- ATF pflash image (contains BL1/BL2/BL31 with `ukiefi` as BL33).
* **disk image** -- a QCOW2 or raw image with a valid GPT containing an EFI System Partition with `\EFI\BOOT\BOOTAA64.EFI` (the `ukiboot` payload).

The easiest way to run is via the built-in Cargo runner:

```bash
cargo run --release -- flash.bin disk.qcow2
```

By default the runner uses **virtio-MMIO** transport. To use **virtio-PCI** instead, set the `VIRTIO_TRANSPORT` environment variable:

```bash
VIRTIO_TRANSPORT=pci cargo run --release -- flash.bin disk.qcow2
```

Or invoke QEMU directly:

```bash
qemu-system-aarch64 \
    -nographic -machine virt,secure=on -cpu cortex-a57 -m 1024 -smp 2 \
    -global virtio-mmio.force-legacy=false \
    -drive if=pflash,format=raw,unit=0,file=flash.bin \
    -device loader,file=./target/aarch64-unknown-none/release/ukiefi-qemu,addr=0x40600000 \
    -drive id=os,file=disk.qcow2,if=none \
    -device virtio-blk-device,drive=os
```

> **Note:** QEMU's `virt` machine defaults to virtio-MMIO v1 (legacy). The
> `-global virtio-mmio.force-legacy=false` flag is required to use the modern
> v2 transport that ukiefi expects.

## Documentation

* [ARCHITECTURE.md](docs/ARCHITECTURE.md) -- detailed boot flow and hardware constraints
* [EFI_SERVICES.md](docs/EFI_SERVICES.md) -- implemented UEFI protocols and services

## Acknowledgments

* Originally derived from [rust-hypervisor-firmware](https://github.com/cloud-hypervisor/rust-hypervisor-firmware) by the Cloud Hypervisor project. The codebase has since diverged significantly to target AArch64 bare-metal and the AutoSD boot chain.
* Designed for the [CentOS Automotive](https://autosd.sig.centos.org/) ecosystem alongside [ukiboot](https://gitlab.com/CentOS/automotive/src/ukiboot).
