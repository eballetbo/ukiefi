# QEMU AArch64 `virt` Machine -- Architecture Overview

UKIEFI runs on the QEMU AArch64 `virt` machine, loaded as the BL33
non-secure payload by ARM Trusted Firmware (ATF).  ATF is responsible
for early SoC initialization, exception-level transitions, and handing
control to UKIEFI at EL1.

## Boot Flow

```mermaid
flowchart TD
    ATF_BL1["ATF BL1 (ROM)"] -->|"loads BL2"| ATF_BL2["ATF BL2"]
    ATF_BL2 -->|"loads BL31 + BL33"| ATF_BL31["ATF BL31 (EL3 runtime)"]
    ATF_BL31 -->|"x0=FDT, EL1, pc=0x40600000"| entry["ram64_start"]
    entry --> simd["setup_simd"]
    simd --> mmu["paging::setup (identity-map MMU)"]
    mmu --> serial["PL011 UART init"]
    serial --> fdt_parse["Parse + relocate FDT to 0x40000000"]
    fdt_parse --> pci_init["PCI ECAM discovery (from FDT)"]
    pci_init --> virtio["virtio-blk init (PCI or MMIO)"]
    virtio --> gpt["GPT partition scan"]
    gpt --> fat["Mount FAT filesystem"]
    fat --> pe["Load PE bootloader (BOOTAA64.EFI)"]
    pe --> ukiboot["Transfer control to ukiboot"]
    ukiboot --> uki["Load UKI (.linux + .initrd + .cmdline)"]
    uki --> patch["Patch FDT (bootargs, initrd addresses)"]
    patch --> linux["Boot Linux kernel"]
```

## Firmware Loading

QEMU does not natively load UKIEFI as part of the ATF FIP.  Instead,
two separate mechanisms cooperate:

1. **pflash** (`-drive if=pflash`) -- contains the ATF image (BL1,
   BL2, BL31) with a BL33 entry point configured to `0x40600000`.
2. **loader device** (`-device loader,file=ukiefi-qemu,addr=0x40600000`)
   -- places the ukiefi binary at the expected BL33 address in guest
   RAM before execution begins.

ATF BL31 drops from EL3 to EL1 and jumps to the BL33 entry point with
the FDT pointer in x0, following the ARM64 boot protocol.

## Physical Memory Map

The QEMU `virt` machine defines a fixed physical address space.  The
platform constants in `src/arch/aarch64/platform/qemu_virt.rs` and
the linker script `aarch64-unknown-none.ld` must match this layout.

```
 Physical Address Space (QEMU virt)
 ===================================

 0x0000_0000 +---------------------------+
             |   Device MMIO region      |  (mapped as Device memory, XN)
             |                           |
 0x0900_0000 |   PL011 UART              |  QEMU virt default
 0x0901_0000 |   PL031 RTC               |  QEMU virt default
 0x0A00_0000 |   virtio-MMIO slots       |  32 slots x 0x200 bytes each
             |   (0x0A00_0000..0x0A00_3E00)
             |                           |
 0x1000_0000 |   PCI 32-bit BAR pool     |  PCI_BAR_POOL_START
             |   ...                     |
 0x3EFF_FFFF |                           |  PCI_BAR_POOL_END
             |                           |
 0x4000_0000 +---------------------------+  <-- DRAM start (1 GiB, -m 1024)
             |   FDT reserved slot       |  2 MiB (dram::FDT_START)
 0x4020_0000 +---------------------------+
             |   ACPI reserved slot      |  2 MiB (dram::ACPI_START)
 0x4040_0000 +---------------------------+  <-- KERNEL_START / PAYLOAD_START
             |   PE bootloader load area |  ukiboot loaded here by PE loader
             |   (also: FDT_PATCH_ADDR)  |
             |   ...                     |
             |   KERNEL_LOAD_ADDR        |  KERNEL_START + 0x01C0_0000
             |   ...                     |
             |   INITRD_LOAD_ADDR        |  KERNEL_START + 0x05C0_0000
             |   ...                     |
 0x4060_0000 +---------------------------+  <-- ram_min (ukiefi binary linked here)
             |   .text.boot              |  ram64_start entry point
             |   .text                   |
             |   .data / .rodata / .bss  |
             |   .stack (128 KiB)        |
             |   ukiefi_end              |
             +---------------------------+
             |   Free DRAM               |  used for UKI loading, etc.
             |                           |
 0x7FFF_FFFF +---------------------------+  <-- DRAM end (1 GiB)
```

## Key Addresses

| Symbol              | Address        | Source                         |
|---------------------|----------------|--------------------------------|
| MMIO_START          | `0x0000_0000`  | `qemu_virt.rs`                 |
| PL011_BASE          | `0x0900_0000`  | `qemu_virt.rs`                 |
| PL031_BASE          | `0x0901_0000`  | `qemu_virt.rs`                 |
| VIRTIO_MMIO_BASE    | `0x0A00_0000`  | `qemu_virt.rs` (32 slots)      |
| PCI_BAR_POOL_START  | `0x1000_0000`  | `qemu_virt.rs`                 |
| PCI_BAR_POOL_END    | `0x3EFF_FFFF`  | `qemu_virt.rs`                 |
| MMIO_END / DRAM_BASE| `0x4000_0000`  | `qemu_virt.rs`                 |
| FDT_START           | `0x4000_0000`  | `layout.rs` (= dram::START)    |
| ACPI_START          | `0x4020_0000`  | `layout.rs`                    |
| KERNEL_START        | `0x4040_0000`  | `layout.rs` / linker script    |
| ram_min             | `0x4060_0000`  | linker script                  |
| DRAM end            | `0x7FFF_FFFF`  | QEMU `-m 1024`                 |

## Devices

The QEMU `virt` machine provides the following devices used by ukiefi:

| Device      | Type         | Address        | Transport | Notes                     |
|-------------|--------------|----------------|-----------|---------------------------|
| UART        | PL011        | `0x0900_0000`  | MMIO      | Serial console            |
| RTC         | PL031        | `0x0901_0000`  | MMIO      | Wall-clock time for EFI    |
| Block       | virtio-blk   | varies         | PCI or MMIO | Disk image access        |
| PCI host    | ECAM         | from FDT       | --        | PCI config space           |

### Virtio Transport Selection

ukiefi supports two virtio transports on QEMU, controlled by the
`VIRTIO_TRANSPORT` environment variable in `qemu-runner.sh`:

- **MMIO** (default) -- uses `-device virtio-blk-device` with
  `-global virtio-mmio.force-legacy=false` to ensure v2 (modern)
  transport.  ukiefi scans up to 32 MMIO slots starting at
  `0x0A000000`.
- **PCI** -- uses `-device virtio-blk-pci`.  ukiefi discovers the PCI
  ECAM base from the FDT (`pci-host-ecam-generic` compatible string),
  enumerates devices, and allocates BARs from the 32-bit pool.

The boot path tries PCI first (if the `platform-qemu` feature is
enabled), then falls back to MMIO scanning.

## FDT Handling

ATF passes the FDT pointer in x0 following the ARM64 boot protocol.
QEMU typically places the DTB at a fixed address near the start of
DRAM.

1. The FDT pointer is received in x0 (preserved by `ram64.s`).
2. `fdt::StartInfo::new()` relocates the FDT to `dram::FDT_START`
   (`0x4000_0000`) if it is not already there.
3. The FDT is parsed to discover PCI ECAM base/size and PCI BAR
   ranges, enabling dynamic hardware discovery.
4. Later, the FDT is patched with `bootargs`, `initrd-start/end`
   before handing off to Linux.

## Build and Run

```bash
# Build (debug)
cargo build

# Build (release)
cargo build --release

# Run with virtio-MMIO (default)
cargo run --release -- flash.bin disk.qcow2

# Run with virtio-PCI
VIRTIO_TRANSPORT=pci cargo run --release -- flash.bin disk.qcow2
```

The binary is produced at `target/aarch64-unknown-none/release/ukiefi-qemu`.

See [qemu-runner.sh](../../qemu-runner.sh) for the full QEMU command line.
