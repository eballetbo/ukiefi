// SPDX-License-Identifier: Apache-2.0
// Copyright (C) 2025-2026 The UKIEFI Authors

//! Platform constants for QEMU AArch64 `virt` machine.

/// MMIO region: 0x0 .. DRAM_BASE
pub const MMIO_START: usize = 0x0000_0000;
pub const MMIO_END: usize = 0x4000_0000;

/// PL011 UART base address (QEMU virt default).
pub const PL011_BASE: usize = 0x0900_0000;

/// PL031 RTC base address (QEMU virt default).
pub const PL031_BASE: Option<usize> = Some(0x0901_0000);

/// DRAM region starts immediately after MMIO (used via `layout::map::dram::START`).
#[allow(dead_code)]
pub const DRAM_BASE: usize = MMIO_END;

/// Virtual address space ceiling for page tables (2 TiB).
pub const VA_END: usize = 0x20_000_000_000;

/// Default 32-bit PCI BAR allocation window.
pub const PCI_BAR_POOL_START: u64 = 0x1000_0000;
pub const PCI_BAR_POOL_END: u64 = 0x3eff_ffff;

/// virtio-MMIO region (QEMU virt machine default: 32 slots, each 0x200).
pub const VIRTIO_MMIO_BASE: u64 = 0x0a00_0000;
pub const VIRTIO_MMIO_SIZE: u64 = 0x200;
pub const VIRTIO_MMIO_COUNT: u64 = 32;
