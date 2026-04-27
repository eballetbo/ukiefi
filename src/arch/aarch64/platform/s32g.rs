// SPDX-License-Identifier: Apache-2.0
// Copyright (C) 2025-2026 The UKIEFI Authors

//! Platform constants for NXP S32G SoC (bare-metal, ATF BL33).
//!
//! ATF loads ukiefi as BL33 from FIP on QSPI, entering at EL1 or EL2
//! (configurable via `S32_BL33_AT_EL2` in ATF build) with the FDT
//! pointer in x0.  The default BL33 entry point is `0xF8FA_0000`
//! (configurable via `BL33_ENTRYPOINT` in ATF build).
//!
//! Reference: `third-party/atf-nxp-auto/plat/nxp/s32/s32cc/include/s32cc_platform_def.h`

/// MMIO region: 0x0 .. DRAM_BASE.
/// Covers all S32G peripherals (LinFlexD, USDHC, GIC, etc.).
pub const MMIO_START: usize = 0x0000_0000;
pub const MMIO_END: usize = 0x8000_0000;

/// LinFlexD UART base addresses.
pub const LINFLEX0_BASE: usize = 0x401C_8000;
#[allow(dead_code)]
pub const LINFLEX1_BASE: usize = 0x401C_C000;

/// Default UART: LinFlexD0 (matches ATF `S32_LINFLEX_MODULE = 0`).
/// Exposed as `PL011_BASE` for layout.rs compatibility; the actual driver
/// selected at compile time is LinFlexD, not PL011.
pub const PL011_BASE: usize = LINFLEX0_BASE;

/// No PL031 RTC on S32G.
pub const PL031_BASE: Option<usize> = None;

/// DRAM starts at 0x8000_0000 (first 2 GiB bank).
#[allow(dead_code)]
pub const DRAM_BASE: usize = MMIO_END;

/// Virtual address space ceiling for page tables (4 GiB).
/// Covers MMIO (0x0..0x8000_0000) and DRAM (0x8000_0000..0xFFFF_FFFF).
/// A 2 TiB space would place ~256 MiB of page tables in BSS, pushing the
/// stack past the end of the first DRAM bank.
pub const VA_END: usize = 0x1_0000_0000;

/// USDHC base address and size.
#[allow(dead_code)]
pub const USDHC_BASE: u64 = 0x402F_0000;
#[allow(dead_code)]
pub const USDHC_SIZE: u64 = 0x1_0000;

/// USDHC peripheral clock frequency (Hz).
/// Configured by ukiefi via PERIPH_DFS3 → MUX14 (÷2) when booting from QSPI.
/// Matches `S32CC_SDHC_CLK_FREQ` used by ATF/U-Boot.
pub const USDHC_CLK_HZ: u64 = 400_000_000;

/// LinFlexD baud clock frequency (Hz), as configured by ATF.
#[allow(dead_code)]
pub const UART_CLOCK_HZ: u64 = 125_000_000;

/// QSPI NOR flash is memory-mapped at CPU address 0x0 (512 MiB window).
/// The board DTB for Linux lives in the "DTB" partition at this offset.
pub const QSPI_DTB_ADDR: usize = 0x0138_0000;
pub const QSPI_DTB_MAX_SIZE: usize = 0x3_0000; // 192 KiB

/// SCMI shared-memory transport buffer (SMT) base address.
/// From the DT `scmi { shmem = <&scmi_tx_buf> }` → reserved-memory region.
pub const SCMI_SHMEM_BASE: usize = 0xD000_0000;

/// SMC function ID for SCMI messages (`arm,smc-id` in the DT).
pub const SCMI_SMC_FUNC_ID: u64 = 0xC200_00FE;

/// SCMI clock IDs for GMAC0 (RGMII mode).
/// Values from `dt-bindings/clock/s32cc-scmi-clock.h`.
pub const SCMI_CLK_GMAC0_TS: u32 = 15;
pub const SCMI_CLK_GMAC0_RX_RGMII: u32 = 18;
pub const SCMI_CLK_GMAC0_TX_RGMII: u32 = 19;
pub const SCMI_CLK_GMAC0_AXI: u32 = 24;

/// No virtio on bare-metal S32G.
pub const VIRTIO_MMIO_BASE: u64 = 0;
pub const VIRTIO_MMIO_SIZE: u64 = 0;
pub const VIRTIO_MMIO_COUNT: u64 = 0;

/// No PCI on this platform; kept for compilation.
#[allow(dead_code)]
pub const PCI_BAR_POOL_START: u64 = 0;
#[allow(dead_code)]
pub const PCI_BAR_POOL_END: u64 = 0;
