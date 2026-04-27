# Architecture Overview

UKIEFI is a minimal, Rust-based UEFI firmware for AArch64 that bridges
platform firmware and [ukiboot](https://gitlab.com/CentOS/automotive/src/ukiboot)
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

## AArch64 Constraints

The ARM64 boot path imposes strict requirements that ukiefi must
satisfy before handing off to ukiboot:

| Constraint           | AArch64 Behavior                          | Impact                                  |
|----------------------|-------------------------------------------|-----------------------------------------|
| **Exception level**  | EL1, EL2, EL3 are architecturally distinct | ukiefi assumes EL1; the loader must drop to EL1 before entry |
| **Memory alignment** | SIMD reads in Device memory trigger Data Aborts | The MMU must be enabled to mark RAM as Normal cacheable memory |
| **Cache coherency**  | Data and Instruction caches are separate   | MMU must be active, or explicit cache maintenance is required before jumping to loaded payloads |

## Core Initialization Sequence

Regardless of platform, ukiefi always performs the same early init:

1. **SIMD enable** -- `CPACR_EL1` configured to allow floating-point
   and Advanced SIMD at EL1.
2. **MMU setup** -- Identity-mapped page tables covering the MMIO
   region (Device-nGnRnE) and DRAM (Normal cacheable).  Uses L2
   (512 MiB granule) entries for large regions and L3 (4 KiB) pages
   where fine-grained permissions are needed.
3. **Serial init** -- Platform UART (PL011 or LinFlexD) initialized
   for console output.
4. **FDT parse + relocate** -- The FDT received in x0 is relocated to
   a safe reserved slot at the start of DRAM, then parsed for hardware
   discovery.
5. **Storage init** -- block device configured (virtio-blk via PCI or
   MMIO transport on QEMU/QNX, eMMC via USDHC on S32G).
6. **GPT + FAT** -- EFI System Partition located and mounted.
7. **PE load** -- `BOOTAA64.EFI` loaded and executed with the
   constructed UEFI System Table.

## Memory Layout (common structure)

All platforms share the same DRAM layout relative to `dram::START`:

```
 dram::START +---------------------------+
             |   FDT reserved slot       |  2 MiB (dram::FDT_START)
             +---------------------------+
             |   ACPI reserved slot      |  2 MiB (dram::ACPI_START)
             +---------------------------+  <-- KERNEL_START / PAYLOAD_START
             |   PE bootloader load area |
             |   Patched FDT             |  FDT_PATCH_ADDR = KERNEL_START
             |   Kernel image            |  KERNEL_START + 0x01C0_0000
             |   initrd                  |  KERNEL_START + 0x05C0_0000
             +---------------------------+  <-- ram_min (ukiefi binary)
             |   .text.boot / .text      |
             |   .data / .rodata / .bss  |
             |   .stack (128 KiB)        |
             +---------------------------+
             |   Free DRAM               |
             +---------------------------+
```

The absolute addresses for `dram::START`, `ram_min`, and MMIO regions
vary per platform.  See the platform-specific documents below.

## Platform-Specific Details

Each supported platform has its own architecture document covering
the full memory map, device addresses, FDT handling, and build
instructions:

- **[QEMU AArch64 `virt`](qemu/ARCHITECTURE.md)** -- ATF boot chain,
  PCI ECAM discovery, dual virtio transport (PCI and MMIO), PL031 RTC.
- **[NXP S32G](s32g/ARCHITECTURE.md)** -- Bare-metal ATF BL33, eMMC via
  USDHC (DDR52), PERIPH_DFS3 clock configuration, LinFlexD UART.
- **[QNX Hypervisor 7.1](qnx/ARCHITECTURE.md)** -- Hypervisor guest
  boot, virtio-blk MMIO only, FDT relocation from below `ram_min`.
