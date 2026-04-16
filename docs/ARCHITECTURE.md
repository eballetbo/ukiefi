# Architecture & Boot Flow Specification

## 1. System Objective
The goal is to boot a Linux Unified Kernel Image (UKI) via a custom EFI bootloader (`ukiboot`) running on top of a minimal, Rust-based firmware environment (`ukiefi`). The system runs within QEMU AArch64 virtual machines, utilizing Virtio for storage and PCIe (ECAM) for device transport.

---

## 2. The AArch64 Architecture

The ARM64 boot path is significantly more rigid than x86_64. The architecture is unforgiving regarding memory alignment, cache coherency, and CPU privilege levels. The success of this boot flow depends on correctly setting up the EL1 environment before handing off to the UEFI bootloader.

### Hardware State at Handoff
* **Execution Mode:** Exception Level 1 (EL1). *Crucial: Booting in EL2 without a dedicated hypervisor trampoline will cause fatal memory management failures down the line.*
* **Caches:** Architecturally separate Data and Instruction caches.
* **Memory Management:** The MMU (Memory Management Unit) must be explicitly enabled to convert raw RAM into standard memory, allowing cacheability and unaligned SIMD operations.

### The Boot Flow
1. **ATF / VMM Boot:** ARM Trusted Firmware (or QEMU via `-device loader`) loads `ukiefi` into memory at the designated address and transfers execution at EL1.
2. **Firmware Initialization:** `ukiefi` wakes up. Because it is natively in EL1, its setup code successfully configures the MMU and enables SIMD/Floating Point registers.
3. **The 32-bit PCI Fallback:** `ukiefi` parses the FDT passed by QEMU in register `x0`. Because `ukiefi` lacks a complex 64-bit PCIe allocator, it relies on a hardcoded fallback pool (`0x1000_0000` to `0x3eff_ffff`) within the 32-bit address space. This successfully programs the Virtio device BARs.
4. **Bootloader Execution:** `ukiefi` extracts `\EFI\BOOT\BOOTAA64.EFI` (`ukiboot`) from the virtual disk to RAM.
5. **The Memory Safety Net:** Because `ukiefi` successfully engaged the EL1 MMU in step 2, RAM is treated as standard cacheable memory. When `ukiboot` executes AArch64 SIMD instructions (like `ldp q30, q31` to copy EFI GUIDs), the hardware safely allows the unaligned memory reads.
6. **Payload Handoff:** `ukiboot` chains into the Linux UKI, routing output to the `ttyAMA0` (PL011) serial port.

---

## 3. Architectural Constraints

The following hardware constraints dictate the firmware and QEMU design:

| Feature | AArch64 Behavior | Impact on the Stack |
| :--- | :--- | :--- |
| **Cache Coherency** | Manual (Data and Instruction caches are physically divorced). | AArch64 requires the MMU to be active, or explicit `dc cvau` / `ic ivau` assembly instructions must be executed before jumping to loaded payloads. |
| **Memory Alignment** | Strict. Unaligned reads (especially SIMD) in raw Device Memory trigger fatal Data Aborts. | The MMU *must* be correctly initialized in EL1 to convert raw RAM into standard memory before `ukiboot` executes. |
| **PCIe Allocation** | Minimal VMM-dependent allocator. | QEMU must run with `highmem=off` to force PCI windows into standard 32-bit address spaces that `ukiefi` can map. |
| **Privilege Levels** | EL1, EL2, EL3. | `ukiefi` assumes EL1. Booting via raw silicon chains (TF-A) that drop payloads into EL2 requires proper configuration to land in EL1. |
