// SPDX-License-Identifier: Apache-2.0
// Copyright (C) 2025-2026 The UKIEFI Authors

//! Platform constants for a QNX Hypervisor 7.1 guest.
//!
//! Guest physical addresses are configured in the QVM configuration file.
//! The values below match the reference `qnx/guest.qvm` configuration.
//! Nothing here is SoC-specific; the same config works on any host that
//! runs QNX Hypervisor 7.1.

/// MMIO region: 0x0 .. DRAM_BASE
pub const MMIO_START: usize = 0x0000_0000;
pub const MMIO_END: usize = 0x4000_0000;

/// PL011 UART base address (must match `vdev pl011 loc` in QVM config).
pub const PL011_BASE: usize = 0x0900_0000;

/// PL031 RTC is not available on QNX Hypervisor 7.1.
pub const PL031_BASE: Option<usize> = None;

/// DRAM region starts at 0x4000_0000, matching `ram 0x40000000,512m` in QVM config.
#[allow(dead_code)]
pub const DRAM_BASE: usize = MMIO_END;

/// Virtual address space ceiling for page tables (2 TiB).
pub const VA_END: usize = 0x20_000_000_000;

/// virtio-blk MMIO region (must match `vdev virtio-blk loc` in QVM config).
pub const VIRTIO_MMIO_BASE: u64 = 0x0a00_0000;
pub const VIRTIO_MMIO_SIZE: u64 = 0x200;
pub const VIRTIO_MMIO_COUNT: u64 = 1;

/// No PCI on this platform; BAR constants are unused but kept for compilation.
pub const PCI_BAR_POOL_START: u64 = 0;
pub const PCI_BAR_POOL_END: u64 = 0;
