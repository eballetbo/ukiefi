# UKIEFI

> **WARNING: Unsupported Engineering Sample -- Use At Your Own Risk**
>
> This project is an **experimental prototype** created for research and
> exploration purposes only.  It is **not** production-ready, **not**
> officially supported, and comes with **no warranties or guarantees** of
> any kind.  APIs, boot behavior, and hardware support may change or
> break without notice.  If you use this code, you accept full
> responsibility for any consequences.

A minimal, Rust-based UEFI firmware for AArch64 that bridges platform
firmware and [ukiboot](https://gitlab.com/CentOS/automotive/src/ukiboot)
to boot Linux Unified Kernel Images (UKI) in the
[AutoSD](https://autosd.sig.centos.org/) automotive distribution.

## Boot Chain

```
Platform firmware ──> ukiefi ──> ukiboot ──> UKI ──> Linux
```

1. **Platform firmware** (ATF, hypervisor, or other loader) places
   ukiefi in DRAM and transfers execution at EL1 with the FDT pointer
   in x0.
2. **ukiefi** initializes the MMU, serial console, and virtio-blk
   storage, then constructs a minimal UEFI System Table.
3. **ukiboot** (`\EFI\BOOT\BOOTAA64.EFI`) runs on top of that UEFI
   environment, selects the active A/B slot, and chain-loads the UKI.
4. **Linux** boots from the Unified Kernel Image.

## Key Features

* **Minimal UEFI surface:** Provides just enough Boot Services
  (`LoadImage`, `StartImage`, `CalculateCrc32`, Block I/O, Partition
  Info) to satisfy ukiboot without the overhead of EDK2/OVMF.
* **AArch64 native:** MMU setup, SIMD enable, PL011 serial, PL031
  RTC, virtio-blk (MMIO and PCI).
* **Multi-platform:** Supports QEMU AArch64 `virt`, QNX Hypervisor
  7.1 guests, and NXP S32G bare-metal (ATF BL33).
* **UKI interception:** Detects Unified Kernel Images at `LoadImage`
  time and can bypass the EFI stub to boot Linux natively.

## Getting Started

### Prerequisites

A pinned nightly Rust toolchain is specified in `rust-toolchain.toml`
and will be installed automatically by `rustup` on the first build.
No manual toolchain setup is needed.

> **Note:** `cargo test` is not supported.  The `build-std = ["core"]`
> setting required for cross-compiling this `no_std` binary conflicts
> with the test harness, which needs `std` on the host.

### Building

```bash
# QEMU (default platform)
cargo build --release

# NXP S32G
cargo build-s32g --release

# QNX Hypervisor
cargo build-qnx --release
```

Binaries are produced at:
- `target/aarch64-unknown-none/release/ukiefi-qemu`
- `target/aarch64-unknown-none/release/ukiefi-s32g`
- `target/aarch64-unknown-none/release/ukiefi-qnx`

### Quick Start (QEMU)

```bash
cargo run --release -- flash.bin disk.qcow2
```

See [docs/TESTING.md](docs/TESTING.md) for all run options, virtio
transport selection, QNX instructions, and troubleshooting.

## Supported Platforms

| Platform              | Storage Transport        | UART     | RTC   |
|-----------------------|--------------------------|----------|-------|
| QEMU AArch64 `virt`  | virtio-blk (PCI or MMIO) | PL011    | PL031 |
| NXP S32G (ATF BL33)  | eMMC via USDHC (DDR52)   | LinFlexD | --    |
| QNX Hypervisor 7.1   | virtio-blk (MMIO)        | PL011    | --    |

## Documentation

* [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) -- boot flow, memory
  layout, and AArch64 constraints
* [docs/qemu/ARCHITECTURE.md](docs/qemu/ARCHITECTURE.md) -- QEMU
  platform details
* [docs/s32g/ARCHITECTURE.md](docs/s32g/ARCHITECTURE.md) -- NXP S32G
  platform details
* [docs/qnx/ARCHITECTURE.md](docs/qnx/ARCHITECTURE.md) -- QNX
  Hypervisor platform details
* [docs/EFI_SERVICES.md](docs/EFI_SERVICES.md) -- implemented UEFI
  protocols and services
* [docs/TESTING.md](docs/TESTING.md) -- manual testing guide

## Acknowledgments

* Originally derived from
  [rust-hypervisor-firmware](https://github.com/cloud-hypervisor/rust-hypervisor-firmware)
  by the Cloud Hypervisor project.  The codebase has since diverged
  significantly to target AArch64 bare-metal and the AutoSD boot chain.
* Designed for the
  [CentOS Automotive](https://autosd.sig.centos.org/) ecosystem
  alongside [ukiboot](https://gitlab.com/CentOS/automotive/src/ukiboot).
