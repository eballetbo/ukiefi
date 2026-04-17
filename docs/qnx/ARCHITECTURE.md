# QNX Hypervisor Guest -- Architecture Overview

UKIEFI runs as a QNX Hypervisor 7.1 guest VM. The hypervisor creates a virtual
machine with emulated devices, generates a DTB, and starts execution directly.

## Boot Flow

```mermaid
flowchart TD
    QNX["QNX Hypervisor (host, EL2)"]
    QNX -->|"creates VM, loads binary at ram_min"| guest_load["guest load 0x40600000,ukiefi-qnx"]
    QNX -->|"generates DTB, sets x0=FDT ptr"| entry["ram64_start (EL1)"]
    entry --> simd["setup_simd"]
    simd --> mmu["paging::setup (identity-map MMU)"]
    mmu --> serial["PL011 UART init"]
    serial --> fdt_parse["Parse + relocate FDT to 0x40000000"]
    fdt_parse --> virtio["virtio-blk init (MMIO @ 0x0a000000)"]
    virtio --> gpt["GPT partition scan"]
    gpt --> fat["Mount FAT filesystem"]
    fat --> pe["Load PE bootloader (BOOTAA64.EFI)"]
    pe --> ukiboot["Transfer control to ukiboot"]
    ukiboot --> uki["Load UKI (.linux + .initrd + .cmdline)"]
    uki --> patch["Patch FDT (bootargs, initrd addresses)"]
    patch --> linux["Boot Linux kernel"]
```

## Guest Memory Map

The guest physical address space is defined by the QVM configuration
(`ram`, `vdev loc` directives) and must match the platform constants in
`src/arch/aarch64/platform/qnx.rs` and the linker script
`aarch64-unknown-none-qnx.ld`.

```
 Guest Physical Address Space
 ============================

 0x0000_0000 +---------------------------+
             |   Device MMIO region      |  (mapped as Device memory, XN)
             |                           |
 0x0900_0000 |   PL011 UART              |  vdev pl011 loc 0x09000000
 0x0A00_0000 |   virtio-blk MMIO         |  vdev virtio-blk loc 0x0a000000
             |                           |
 0x4000_0000 +---------------------------+  <-- DRAM start (ram 0x40000000,512m)
             |   FDT reserved slot       |  2 MiB -- FDT relocated here early in boot
 0x4020_0000 +---------------------------+
             |   ACPI reserved slot      |  2 MiB
 0x4040_0000 +---------------------------+  <-- KERNEL_START / PAYLOAD_START
             |   PE bootloader load area |  ukiboot loaded here by PE loader
             |   (also: FDT_PATCH_ADDR)  |
             |   ...                     |
             |   KERNEL_LOAD_ADDR        |  KERNEL_START + 0x01C0_0000
             |   ...                     |
             |   INITRD_LOAD_ADDR        |  KERNEL_START + 0x05C0_0000
             |   ...                     |
 0x405F_F978 |   (QVM-placed DTB)        |  original DTB from hypervisor (in x0)
 0x4060_0000 +---------------------------+  <-- ram_min (ukiefi binary linked here)
             |   .text.boot              |  ram64_start entry point
             |   .text                   |
             |   .data / .rodata / .bss  |
             |   .stack (128 KiB)        |
             |   ukiefi_end              |
             +---------------------------+
             |   Free DRAM               |  used for UKI loading, etc.
             |                           |
 0x5FFF_FFFF +---------------------------+  <-- DRAM end (512 MiB)
```

## Key Addresses

| Symbol              | Address        | Source                         |
|---------------------|----------------|--------------------------------|
| MMIO_START          | `0x0000_0000`  | `qnx.rs`                      |
| PL011_BASE          | `0x0900_0000`  | `qnx.rs` / QVM `vdev pl011`   |
| VIRTIO_MMIO_BASE    | `0x0A00_0000`  | `qnx.rs` / QVM `vdev virtio-blk` |
| MMIO_END / DRAM_BASE| `0x4000_0000`  | `qnx.rs` / QVM `ram`          |
| FDT_START           | `0x4000_0000`  | `layout.rs` (= dram::START)   |
| ACPI_START          | `0x4020_0000`  | `layout.rs`                   |
| KERNEL_START        | `0x4040_0000`  | `layout.rs` / linker script   |
| ram_min             | `0x4060_0000`  | linker script                 |
| DRAM end            | `0x5FFF_FFFF`  | QVM `ram 0x40000000,512m`      |

## Virtual Devices

The QNX Hypervisor provides virtual devices to the guest via `vdev`
directives in the QVM configuration:

| Device      | Type         | Address        | IRQ     | Notes                     |
|-------------|--------------|----------------|---------|---------------------------|
| UART        | PL011        | `0x0900_0000`  | GIC:33  | Serial console            |
| Block       | virtio-blk   | `0x0A00_0000`  | GIC:48  | MMIO transport, maps host partition |

The hypervisor generates a DTB describing these devices and passes its
address in x0 at guest entry.  There is no PCI bus and no PL031 RTC.

## FDT Handling

QNX Hypervisor places the DTB just below the `guest load` address
(i.e. just below `ram_min`).  To prevent the DTB from being clobbered:

1. The FDT pointer is received in x0 from the hypervisor (preserved
   by `ram64.s`).
2. `fdt::StartInfo::new()` relocates the FDT early to `dram::FDT_START`
   (`0x4000_0000`), a 2 MiB reserved slot that is never used for
   loading.
3. All subsequent FDT access (parsing, patching) uses the relocated
   copy.

## Build and Run

```bash
# Build (debug)
cargo build-qnx

# Build (release)
cargo build-qnx --release

# Binary location
target/aarch64-unknown-none/release/ukiefi-qnx
```

On the QNX host, copy the binary and run:

```bash
cp ukiefi-qnx /path/on/qnx/
/sbin/qvm @guest.qvm
```

See [guest.qvm](guest.qvm) for the reference QVM configuration.
