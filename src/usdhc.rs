// SPDX-License-Identifier: Apache-2.0
// Copyright (C) 2025-2026 The UKIEFI Authors

//! NXP USDHC (Ultra Secured Digital Host Controller) driver for eMMC.
//!
//! Register layout and initialization sequence derived from ATF's
//! `drivers/nxp/s32/mmc/s32_mmc.c`. Uses PIO for single-block reads
//! and SDMA for multi-block reads, with polling for completion (no IRQs).

use crate::block::{self, SectorRead};

const SECTOR_SIZE: usize = 512;

// --- MC_ME (Mode Entry module) for peripheral clock gating ---
// ATF: plat/nxp/s32/s32cc/include/s32cc_mc_me.h
const MC_ME_BASE: usize = 0x4008_8000;
const MC_ME_CTL_KEY: usize = MC_ME_BASE;
const MC_ME_CTL_KEY_VAL: u32 = 0x0000_5AF0;
const MC_ME_CTL_KEY_INV: u32 = 0x0000_A50F;
const MC_ME_PRTN0_BASE: usize = MC_ME_BASE + 0x100;
const MC_ME_PRTN0_COFB0_CLKEN: usize = MC_ME_PRTN0_BASE + 0x30;
const MC_ME_PRTN0_COFB0_STAT: usize = MC_ME_PRTN0_BASE + 0x10;
const MC_ME_PRTN0_PUPD: usize = MC_ME_PRTN0_BASE + 0x04;
const USDHC_COFB_BIT: u32 = 1 << 0; // S32_MC_ME_USDHC_REQ = 0

// --- USDHC register offsets (from peripheral base) ---
const DS_ADDR: usize = 0x00;
const BLK_ATT: usize = 0x04;
const CMDARG: usize = 0x08;
const CMD_XFR_TYP: usize = 0x0C;
const CMD_RSP0: usize = 0x10;
const CMD_RSP1: usize = 0x14;
const CMD_RSP2: usize = 0x18;
const CMD_RSP3: usize = 0x1C;
const DATA_PORT: usize = 0x20;
const PRES_STATE: usize = 0x24;
const PROT_CTRL: usize = 0x28;
const SYS_CTRL: usize = 0x2C;
const INT_STATUS: usize = 0x30;
const INT_STATUS_EN: usize = 0x34;
const INT_SIGNAL_EN: usize = 0x38;
const WTMK_LVL: usize = 0x44;
const MIX_CTRL: usize = 0x48;
const DLL_CTRL: usize = 0x60;
const CLK_TUNE_CTRL_STATUS: usize = 0x68;
const VEND_SPEC: usize = 0xC0;
const MMC_BOOT: usize = 0xC4;

// --- BLK_ATT ---
const fn blk_att_blkcnt(n: u32) -> u32 {
    (n & 0xffff) << 16
}
const fn blk_att_blksize(n: u32) -> u32 {
    n & 0x1fff
}

// --- CMD_XFR_TYP ---
const fn cmd_index(n: u32) -> u32 {
    (n & 0x3f) << 24
}
const fn cmd_rsptyp(n: u32) -> u32 {
    (n & 0x3) << 16
}
const CMD_DPSEL: u32 = 1 << 21;
const CMD_CICEN: u32 = 1 << 20;
const CMD_CCCEN: u32 = 1 << 19;

const RSPTYP_NONE: u32 = 0;
const RSPTYP_136: u32 = 1;
const RSPTYP_48: u32 = 2;
const RSPTYP_48_BUSY: u32 = 3;

// --- PRES_STATE ---
const PRES_CIHB: u32 = 1 << 0;
const PRES_CDIHB: u32 = 1 << 1;
const PRES_DLA: u32 = 1 << 2;
const PRES_SDSTB: u32 = 1 << 3;
const PRES_BWEN: u32 = 1 << 10;
const PRES_BREN: u32 = 1 << 11;

// --- PROT_CTRL ---
const PROT_EMODE_LE: u32 = 1 << 5;
const PROT_DTW_MASK: u32 = 0x6;
const PROT_DTW_8: u32 = 1 << 2;

// --- SYS_CTRL ---
const SYS_RSTA: u32 = 1 << 24;
const SYS_RSTC: u32 = 1 << 25;
const SYS_RSTD: u32 = 1 << 26;
const SYS_INITA: u32 = 1 << 27;
const fn sys_dtocv(n: u32) -> u32 {
    (n & 0xf) << 16
}
const SYS_DTOCV_MASK: u32 = 0xf << 16;
const fn sys_sdclkfs(n: u32) -> u32 {
    (n & 0xff) << 8
}
const SYS_SDCLKFS_MASK: u32 = 0xff << 8;
const fn sys_dvs(n: u32) -> u32 {
    (n & 0xf) << 4
}
const SYS_DVS_MASK: u32 = 0xf << 4;

// --- INT_STATUS ---
const INT_CC: u32 = 1 << 0;
const INT_TC: u32 = 1 << 1;
const INT_CTOE: u32 = 1 << 16;
const INT_CCE: u32 = 1 << 17;
const INT_CEBE: u32 = 1 << 18;
const INT_CIE: u32 = 1 << 19;
const INT_DTOE: u32 = 1 << 20;
const INT_DCE: u32 = 1 << 21;
const INT_DEBE: u32 = 1 << 22;
const INT_DMAE: u32 = 1 << 28;
const INT_DINT: u32 = 1 << 3;
const INT_CMD_ERROR: u32 = INT_CTOE | INT_CCE | INT_CEBE | INT_CIE;
const INT_DATA_ERROR: u32 = INT_DTOE | INT_DCE | INT_DEBE | INT_DMAE;
const INT_CLEAR_MASK: u32 = INT_CC | INT_TC | INT_DINT | INT_CMD_ERROR | INT_DATA_ERROR;

// --- MIX_CTRL ---
const MIX_DMAEN: u32 = 1 << 0;
const MIX_BCEN: u32 = 1 << 1;
const MIX_DDR_EN: u32 = 1 << 3;
const MIX_DTDSEL: u32 = 1 << 4;
const MIX_MSBSEL: u32 = 1 << 5;

// --- VEND_SPEC ---
const VEND_SPEC_INIT: u32 = 0x2000_7809;

// --- WTMK_LVL ---
const fn wr_wml(n: u32) -> u32 {
    (n & 0xff) << 16
}

// --- MMC commands ---
const CMD0_GO_IDLE: u32 = 0;
const CMD1_SEND_OP_COND: u32 = 1;
const CMD2_ALL_SEND_CID: u32 = 2;
const CMD3_SET_RELATIVE_ADDR: u32 = 3;
const CMD6_SWITCH: u32 = 6;
const CMD7_SELECT_CARD: u32 = 7;
const CMD8_SEND_EXT_CSD: u32 = 8;
const CMD9_SEND_CSD: u32 = 9;
const CMD12_STOP_TRANSMISSION: u32 = 12;
const CMD13_SEND_STATUS: u32 = 13;
const CMD17_READ_SINGLE: u32 = 17;
const CMD18_READ_MULTIPLE: u32 = 18;
const CMD24_WRITE_SINGLE: u32 = 24;

// --- OCR bits ---
const OCR_POWERUP: u32 = 1 << 31;
const OCR_SECTOR_MODE: u32 = 1 << 30;
const OCR_VDD_MIN_2V7: u32 = 0x00FF_8000;
const OCR_VDD_MIN_1V7: u32 = 1 << 7;

// --- Card status (CMD13 response) ---
const STATUS_CURRENT_STATE_MASK: u32 = 0xf << 9;
const STATUS_STATE_TRAN: u32 = 4 << 9;
const STATUS_READY_FOR_DATA: u32 = 1 << 8;

// --- EXT_CSD switch argument ---
const EXTCSD_WRITE_BYTES: u32 = 0x03 << 24;
const EXTCSD_CMD_SET_NORMAL: u32 = 0;
const fn extcsd_cmd(idx: u32) -> u32 {
    (idx & 0xff) << 16
}
const fn extcsd_value(val: u32) -> u32 {
    (val & 0xff) << 8
}
const EXTCSD_BUS_WIDTH: u32 = 183;
const EXTCSD_BUS_WIDTH_8: u32 = 2;
const EXTCSD_BUS_WIDTH_DDR_8: u32 = 6;
const EXTCSD_HS_TIMING: u32 = 185;
const EXTCSD_HS_TIMING_HS: u32 = 1;

// --- Clock frequencies ---
const IDENTIFICATION_FREQ: u32 = 400_000;
const MMC_FULL_SPEED_FREQ: u32 = 26_000_000;
const MMC_HS_FREQ: u32 = 52_000_000;

const MMC_RCA: u32 = 6;

#[derive(Debug)]
pub enum Error {
    Timeout,
    CommandError(#[allow(dead_code)] u32),
    DataError(#[allow(dead_code)] u32),
    CardNotReady,
    NoSectorMode,
}

/// NXP USDHC block device for eMMC (read-only, PIO+SDMA, polling).
pub struct UsdhcDevice {
    base: usize,
    clk_hz: u64,
    sector_count: u64,
    sector_addressing: bool,
    ddr_mode: bool,
}

impl UsdhcDevice {
    pub const fn new(base: usize, clk_hz: u64) -> Self {
        Self {
            base,
            clk_hz,
            sector_count: 0,
            sector_addressing: false,
            ddr_mode: false,
        }
    }

    // --- register helpers ---

    fn read32(&self, offset: usize) -> u32 {
        unsafe { core::ptr::read_volatile((self.base + offset) as *const u32) }
    }

    fn write32(&self, offset: usize, val: u32) {
        unsafe { core::ptr::write_volatile((self.base + offset) as *mut u32, val) }
    }

    fn delay_us(&self, us: u64) {
        let start = crate::timer::elapsed_us();
        while crate::timer::elapsed_us().wrapping_sub(start) < us {}
    }

    fn mmio_read(addr: usize) -> u32 {
        unsafe { core::ptr::read_volatile(addr as *const u32) }
    }

    fn mmio_write(addr: usize, val: u32) {
        unsafe { core::ptr::write_volatile(addr as *mut u32, val) }
    }

    /// Clean + invalidate data cache lines covering `[start, start+size)`.
    /// Use before DMA to push dirty data to DRAM and discard cached lines.
    fn cache_flush(start: usize, size: usize) {
        const CACHE_LINE: usize = 64;
        let mut addr = start & !(CACHE_LINE - 1);
        let end = start + size;
        while addr < end {
            unsafe { core::arch::asm!("dc civac, {0}", in(reg) addr) };
            addr += CACHE_LINE;
        }
        unsafe { core::arch::asm!("dsb sy") };
    }

    /// Invalidate data cache lines covering `[start, start+size)`.
    /// Use after DMA-to-memory so the CPU sees the DMA'd data instead of
    /// stale prefetched lines.  Does NOT clean first — avoids writing
    /// stale cached data back over the DMA'd content.
    fn cache_invalidate(start: usize, size: usize) {
        const CACHE_LINE: usize = 64;
        let mut addr = start & !(CACHE_LINE - 1);
        let end = start + size;
        while addr < end {
            unsafe { core::arch::asm!("dc ivac, {0}", in(reg) addr) };
            addr += CACHE_LINE;
        }
        unsafe { core::arch::asm!("dsb sy") };
    }

    /// Trigger MC_ME hardware update (CTL_KEY write sequence).
    fn mc_me_apply() {
        Self::mmio_write(MC_ME_CTL_KEY, MC_ME_CTL_KEY_VAL);
        Self::mmio_write(MC_ME_CTL_KEY, MC_ME_CTL_KEY_INV);
    }

    /// Enable the USDHC peripheral clock via MC_ME partition 0, COFB0 bit 0.
    /// Mirrors ATF's `mc_me_enable_partition_block(PRTN0, USDHC_REQ)`.
    fn enable_usdhc_clock(&self) {
        // Check if the clock is already enabled
        let stat = Self::mmio_read(MC_ME_PRTN0_COFB0_STAT);
        if stat & USDHC_COFB_BIT != 0 {
            return;
        }

        // Set the clock-enable request bit
        let clken = Self::mmio_read(MC_ME_PRTN0_COFB0_CLKEN);
        Self::mmio_write(MC_ME_PRTN0_COFB0_CLKEN, clken | USDHC_COFB_BIT);

        // Request partition config update (PCUD)
        let pupd = Self::mmio_read(MC_ME_PRTN0_PUPD);
        Self::mmio_write(MC_ME_PRTN0_PUPD, pupd | 1); // PCUD = bit 0

        // Trigger the update
        Self::mc_me_apply();

        // Wait until COFB0_STAT reflects the enabled clock
        let start = crate::timer::elapsed_us();
        while Self::mmio_read(MC_ME_PRTN0_COFB0_STAT) & USDHC_COFB_BIT == 0 {
            if crate::timer::elapsed_us().wrapping_sub(start) > 100_000 {
                break;
            }
        }
    }

    /// Configure the USDHC module clock via MC_CGM0 MUX14.
    ///
    /// Tries to use PERIPH_DFS3 (PLL-derived, 800 MHz -> 400 MHz module
    /// clock) for full eMMC performance.  Falls back to FIRC (48 MHz) if
    /// the PERIPH_PLL isn't locked (shouldn't happen — ATF configures it
    /// for the UART clock even on QSPI boot).
    fn setup_module_clock(&mut self) {
        // --- MC_CGM0 MUX14 registers ---
        const MC_CGM0_BASE: usize = 0x4003_0000;
        const MUX14_CSC: usize = MC_CGM0_BASE + 0x300 + 14 * 0x40;
        const MUX14_CSS: usize = MUX14_CSC + 0x4;
        const MUX14_DC0: usize = MC_CGM0_BASE + 0x308 + 14 * 0x40;
        const MUX14_DIV_UPD_STAT: usize = MC_CGM0_BASE + 0x33C + 14 * 0x40;

        const SELCTL_MASK: u32 = 0x3F00_0000;
        const SELCTL_SHIFT: u32 = 24;
        const CLK_SW: u32 = 1 << 2;
        const SELSTAT_MASK: u32 = 0x3F00_0000;
        const SELSTAT_SHIFT: u32 = 24;
        const SWIP: u32 = 1 << 16;
        const SWTRG_MASK: u32 = 0x000E_0000;
        const SWTRG_SHIFT: u32 = 17;
        const SWTRG_SUCCESS: u32 = 1;

        const DC_DE: u32 = 1 << 31;
        const DC_DIV_SHIFT: u32 = 16;

        const SEL_FIRC: u32 = 0;
        const SEL_PERIPH_DFS3: u32 = 28;
        const FIRC_FREQ: u64 = 48_000_000;
        const DFS3_MODULE_FREQ: u64 = 400_000_000;

        // --- PERIPH_PLL registers ---
        const PERIPH_PLL_BASE: usize = 0x4003_C000;
        const PERIPH_PLL_SR: usize = PERIPH_PLL_BASE + 0x04;
        const PLL_LOCK: u32 = 1 << 2;

        // --- PERIPH_DFS registers (port 2 = DFS3) ---
        const PERIPH_DFS_BASE: usize = 0x4005_8000;
        const DFS_PORTSR: usize = PERIPH_DFS_BASE + 0x0C;
        const DFS_PORTOLSR: usize = PERIPH_DFS_BASE + 0x10;
        const DFS_PORTRESET: usize = PERIPH_DFS_BASE + 0x14;
        const DFS_CTL: usize = PERIPH_DFS_BASE + 0x18;
        const DFS_DVPORT2: usize = PERIPH_DFS_BASE + 0x1C + 2 * 4;
        const DFS3_PORT_BIT: u32 = 1 << 2;
        const DFS_CTL_RESET: u32 = 1 << 1;
        // 800 MHz from 2 GHz VCO: factor=1.25, MFI=1, MFN=9
        const DFS3_MFI: u32 = 1;
        const DFS3_MFN: u32 = 9;

        // If MUX14 is already on DFS3 and active, nothing to do
        let css = Self::mmio_read(MUX14_CSS);
        let selstat = (css & SELSTAT_MASK) >> SELSTAT_SHIFT;
        let swtrg = (css & SWTRG_MASK) >> SWTRG_SHIFT;
        if selstat == SEL_PERIPH_DFS3 && swtrg == SWTRG_SUCCESS {
            log::trace!("USDHC MUX14: PERIPH_DFS3 already active (clk_hz={})", self.clk_hz);
            return;
        }

        // Determine which clock source to use
        let (mux_sel, mux_freq, div_val) =
            if Self::mmio_read(PERIPH_PLL_SR) & PLL_LOCK != 0 {
                // PLL locked — configure DFS3 and use it
                if self.enable_periph_dfs3(
                    DFS_PORTSR, DFS_PORTOLSR, DFS_PORTRESET, DFS_CTL,
                    DFS_DVPORT2, DFS3_PORT_BIT, DFS_CTL_RESET,
                    DFS3_MFI, DFS3_MFN,
                ) {
                    (SEL_PERIPH_DFS3, DFS3_MODULE_FREQ, 1u32) // ÷2: 800/2 = 400 MHz
                } else {
                    log::warn!("DFS3 config failed, falling back to FIRC");
                    (SEL_FIRC, FIRC_FREQ, 0u32) // ÷1
                }
            } else {
                log::warn!("PERIPH_PLL not locked, using FIRC ({})", FIRC_FREQ);
                (SEL_FIRC, FIRC_FREQ, 0u32) // ÷1
            };

        self.clk_hz = mux_freq;

        // Wait for any ongoing switch
        let start = crate::timer::elapsed_us();
        while Self::mmio_read(MUX14_CSS) & SWIP != 0 {
            if crate::timer::elapsed_us().wrapping_sub(start) > 100_000 {
                break;
            }
        }

        // Request clock switch to the chosen source
        let mut csc = Self::mmio_read(MUX14_CSC);
        csc &= !SELCTL_MASK;
        csc |= (mux_sel << SELCTL_SHIFT) | CLK_SW;
        Self::mmio_write(MUX14_CSC, csc);

        let start = crate::timer::elapsed_us();
        while Self::mmio_read(MUX14_CSC) & CLK_SW != 0 {
            if crate::timer::elapsed_us().wrapping_sub(start) > 100_000 {
                log::error!("MUX14: CLK_SW did not clear");
                return;
            }
        }

        let start = crate::timer::elapsed_us();
        while Self::mmio_read(MUX14_CSS) & SWIP != 0 {
            if crate::timer::elapsed_us().wrapping_sub(start) > 100_000 {
                log::error!("MUX14: SWIP did not clear");
                return;
            }
        }

        let css = Self::mmio_read(MUX14_CSS);
        let swtrg = (css & SWTRG_MASK) >> SWTRG_SHIFT;
        if swtrg != SWTRG_SUCCESS {
            log::error!("MUX14: switch failed, SWTRG={}", swtrg);
            return;
        }

        // Configure MUX14 divider (DE=1, DIV=div_val -> divide by div_val+1)
        Self::mmio_write(MUX14_DC0, DC_DE | (div_val << DC_DIV_SHIFT));
        let start = crate::timer::elapsed_us();
        while Self::mmio_read(MUX14_DIV_UPD_STAT) & 1 != 0 {
            if crate::timer::elapsed_us().wrapping_sub(start) > 100_000 {
                log::error!("MUX14: divider update did not complete");
                return;
            }
        }

        let source_name = if mux_sel == SEL_PERIPH_DFS3 { "PERIPH_DFS3" } else { "FIRC" };
        log::trace!("USDHC MUX14: switched to {} (module_clk={} Hz)", source_name, mux_freq);
    }

    /// Configure PERIPH_DFS port 2 (DFS3) for 800 MHz output.
    /// Returns true on success.
    fn enable_periph_dfs3(
        &self,
        portsr: usize,
        portolsr: usize,
        portreset: usize,
        ctl: usize,
        dvport: usize,
        port_bit: u32,
        ctl_reset: u32,
        mfi: u32,
        mfn: u32,
    ) -> bool {
        // Check if port is already running with the right config
        let sr = Self::mmio_read(portsr);
        let olsr = Self::mmio_read(portolsr);
        let cur_dv = Self::mmio_read(dvport);
        let want_dv = (mfi << 8) | mfn;
        if sr & port_bit != 0 && olsr & port_bit == 0 && cur_dv == want_dv {
            return true; // already configured
        }

        let first_port = sr == 0; // no ports active → need full DFS init

        // Reset this port (or all ports if DFS is being initialized)
        let mask = if first_port { 0x3F } else { port_bit };
        Self::mmio_write(portolsr, mask);
        Self::mmio_write(portreset, mask);

        // Wait for port to go inactive
        let start = crate::timer::elapsed_us();
        while Self::mmio_read(portsr) & mask != 0 {
            if crate::timer::elapsed_us().wrapping_sub(start) > 100_000 {
                log::error!("DFS3: port did not stop");
                return false;
            }
        }

        // If first init, reset the entire DFS block
        if first_port {
            Self::mmio_write(ctl, ctl_reset);
        }

        // Program the divider: output = VCO / (2 * (MFI + MFN/36))
        Self::mmio_write(dvport, (mfi << 8) | mfn);

        // Release the DFS block from reset if we reset it
        if first_port {
            Self::mmio_write(ctl, !ctl_reset);
        }

        // Release the port from reset
        let pr = Self::mmio_read(portreset) & !port_bit;
        Self::mmio_write(portreset, pr);

        // Wait for port to become active
        let start = crate::timer::elapsed_us();
        while Self::mmio_read(portsr) & port_bit == 0 {
            if crate::timer::elapsed_us().wrapping_sub(start) > 100_000 {
                log::error!("DFS3: port did not lock");
                return false;
            }
        }

        // Check for loss-of-lock
        if Self::mmio_read(portolsr) & port_bit != 0 {
            log::error!("DFS3: loss of lock detected");
            return false;
        }

        true
    }

    fn wait_bits_clear(&self, reg: usize, bits: u32, timeout_us: u64) -> Result<(), Error> {
        let start = crate::timer::elapsed_us();
        while self.read32(reg) & bits != 0 {
            if crate::timer::elapsed_us().wrapping_sub(start) > timeout_us {
                return Err(Error::Timeout);
            }
        }
        Ok(())
    }

    fn wait_bits_set(&self, reg: usize, bits: u32, timeout_us: u64) -> Result<(), Error> {
        let start = crate::timer::elapsed_us();
        while self.read32(reg) & bits != bits {
            if crate::timer::elapsed_us().wrapping_sub(start) > timeout_us {
                return Err(Error::Timeout);
            }
        }
        Ok(())
    }

    // --- clock programming ---

    fn set_clock(&self, freq_hz: u32) {
        self.wait_bits_set(PRES_STATE, PRES_SDSTB, 100_000).ok();

        // When DDR_EN is set the hardware applies an implicit ÷2 after the
        // programmable dividers.  Compensate by targeting 2× the desired
        // frequency so the bus clock comes out correct.
        let target = if self.ddr_mode { freq_hz * 2 } else { freq_hz };

        let sdhc_clk = self.clk_hz as u32;
        let mut prediv = 1u32;
        let mut div = 1u32;

        while prediv < 256 {
            let mut d = 1u32;
            while d <= 16 {
                if sdhc_clk / (prediv * d) <= target {
                    div = d;
                    break;
                }
                d += 1;
            }
            if sdhc_clk / (prediv * div) <= target {
                break;
            }
            prediv <<= 1;
        }
        prediv >>= 1;
        div -= 1;

        self.wait_bits_set(PRES_STATE, PRES_SDSTB, 100_000).ok();

        let mut sys = self.read32(SYS_CTRL);
        sys &= !(SYS_SDCLKFS_MASK | SYS_DVS_MASK);
        sys |= sys_sdclkfs(prediv) | sys_dvs(div);
        self.write32(SYS_CTRL, sys);

        self.wait_bits_set(PRES_STATE, PRES_SDSTB, 100_000).ok();
    }

    fn set_bus_width_8(&self) {
        let mut prot = self.read32(PROT_CTRL);
        prot &= !PROT_DTW_MASK;
        prot |= PROT_DTW_8;
        self.write32(PROT_CTRL, prot);
    }

    // --- command engine ---

    fn send_cmd(&self, cmd_idx: u32, arg: u32, resp_type: u32) -> Result<[u32; 4], Error> {
        self.write32(INT_STATUS, INT_CLEAR_MASK);

        self.wait_bits_clear(PRES_STATE, PRES_CIHB | PRES_CDIHB | PRES_DLA, 500_000)?;

        let mut mix = self.read32(MIX_CTRL);
        mix &= MIX_DDR_EN;

        let mut xfr = cmd_index(cmd_idx);

        match resp_type {
            RSPTYP_NONE => {}
            RSPTYP_136 => {
                xfr |= cmd_rsptyp(RSPTYP_136) | CMD_CCCEN;
            }
            RSPTYP_48 => {
                xfr |= cmd_rsptyp(RSPTYP_48) | CMD_CICEN | CMD_CCCEN;
            }
            RSPTYP_48_BUSY => {
                xfr |= cmd_rsptyp(RSPTYP_48_BUSY) | CMD_CICEN | CMD_CCCEN;
            }
            _ => {}
        }

        self.write32(MIX_CTRL, mix);
        self.write32(CMDARG, arg);
        self.write32(CMD_XFR_TYP, xfr);

        let start = crate::timer::elapsed_us();
        loop {
            let st = self.read32(INT_STATUS);
            if st & INT_CMD_ERROR != 0 {
                self.write32(INT_STATUS, INT_CMD_ERROR);
                self.reset_cmd_line();
                return Err(Error::CommandError(st & INT_CMD_ERROR));
            }
            if st & INT_CC != 0 {
                self.write32(INT_STATUS, INT_CC);
                break;
            }
            if crate::timer::elapsed_us().wrapping_sub(start) > 1_000_000 {
                return Err(Error::Timeout);
            }
        }

        if resp_type == RSPTYP_136 {
            Ok([
                self.read32(CMD_RSP0),
                self.read32(CMD_RSP1),
                self.read32(CMD_RSP2),
                self.read32(CMD_RSP3),
            ])
        } else {
            Ok([self.read32(CMD_RSP0), 0, 0, 0])
        }
    }

    /// Send CMD1 with R3 (no CRC/index check).
    fn send_cmd_r3(&self, cmd_idx: u32, arg: u32) -> Result<u32, Error> {
        self.write32(INT_STATUS, INT_CLEAR_MASK);
        self.wait_bits_clear(PRES_STATE, PRES_CIHB | PRES_CDIHB | PRES_DLA, 500_000)?;

        let mut mix = self.read32(MIX_CTRL);
        mix &= MIX_DDR_EN;
        self.write32(MIX_CTRL, mix);

        let xfr = cmd_index(cmd_idx) | cmd_rsptyp(RSPTYP_48);
        self.write32(CMDARG, arg);
        self.write32(CMD_XFR_TYP, xfr);

        let start = crate::timer::elapsed_us();
        loop {
            let st = self.read32(INT_STATUS);
            if st & INT_CC != 0 {
                self.write32(INT_STATUS, INT_CC);
                break;
            }
            if st & INT_CMD_ERROR != 0 {
                self.write32(INT_STATUS, INT_CMD_ERROR);
                let mut sys = self.read32(SYS_CTRL);
                sys |= SYS_RSTC;
                self.write32(SYS_CTRL, sys);
                self.wait_bits_clear(SYS_CTRL, SYS_RSTC, 100_000).ok();
                return Err(Error::CommandError(st & INT_CMD_ERROR));
            }
            if crate::timer::elapsed_us().wrapping_sub(start) > 1_000_000 {
                return Err(Error::Timeout);
            }
        }
        Ok(self.read32(CMD_RSP0))
    }

    /// Issue a data-read command via PIO (programmed I/O).
    /// Used for small transfers (CMD8, CMD17) where DMA cache-coherency
    /// overhead isn't worth it and correctness is straightforward.
    fn send_data_cmd_pio(
        &self,
        cmd_idx: u32,
        arg: u32,
        buf: &mut [u8],
        block_count: u32,
    ) -> Result<(), Error> {
        let total_words = (block_count as usize * SECTOR_SIZE) / 4;

        self.write32(INT_STATUS, 0xFFFF_FFFF);
        self.wait_bits_clear(PRES_STATE, PRES_CIHB | PRES_CDIHB | PRES_DLA, 500_000)?;

        let mut mix = self.read32(MIX_CTRL);
        mix &= MIX_DDR_EN;
        mix |= MIX_DTDSEL;
        if block_count > 1 {
            mix |= MIX_BCEN | MIX_MSBSEL;
        }
        self.write32(MIX_CTRL, mix);

        self.write32(BLK_ATT, blk_att_blkcnt(block_count) | blk_att_blksize(SECTOR_SIZE as u32));

        let xfr = cmd_index(cmd_idx)
            | cmd_rsptyp(RSPTYP_48)
            | CMD_DPSEL
            | CMD_CICEN
            | CMD_CCCEN;
        self.write32(CMDARG, arg);
        self.write32(CMD_XFR_TYP, xfr);

        // Wait for command complete
        let start = crate::timer::elapsed_us();
        loop {
            let st = self.read32(INT_STATUS);
            if st & INT_CMD_ERROR != 0 {
                self.write32(INT_STATUS, INT_CMD_ERROR);
                self.reset_cmd_line();
                return Err(Error::CommandError(st & INT_CMD_ERROR));
            }
            if st & INT_CC != 0 {
                self.write32(INT_STATUS, INT_CC);
                break;
            }
            if crate::timer::elapsed_us().wrapping_sub(start) > 1_000_000 {
                return Err(Error::Timeout);
            }
        }

        // PIO: read data from DATA_PORT one word at a time
        let fifo = (self.base + DATA_PORT) as *const u32;
        let mut off = 0usize;
        let mut words_left = total_words;
        while words_left > 0 {
            self.wait_bits_set(PRES_STATE, PRES_BREN, 1_000_000)?;
            let burst = core::cmp::min(words_left, 128);
            for _ in 0..burst {
                let val = unsafe { fifo.read_volatile() };
                buf[off..off + 4].copy_from_slice(&val.to_le_bytes());
                off += 4;
            }
            words_left -= burst;
        }

        // Wait for transfer complete
        let tc_timeout = 2_000_000 + (block_count as u64) * 1_000;
        let start = crate::timer::elapsed_us();
        loop {
            let st = self.read32(INT_STATUS);
            if st & INT_DATA_ERROR != 0 {
                self.write32(INT_STATUS, INT_DATA_ERROR);
                self.reset_data_line();
                return Err(Error::DataError(st & INT_DATA_ERROR));
            }
            if st & INT_TC != 0 {
                self.write32(INT_STATUS, INT_TC);
                break;
            }
            if crate::timer::elapsed_us().wrapping_sub(start) > tc_timeout {
                return Err(Error::Timeout);
            }
        }

        Ok(())
    }

    /// Issue a single-block data-write command via PIO (programmed I/O).
    fn send_write_cmd_pio(
        &self,
        cmd_idx: u32,
        arg: u32,
        buf: &[u8],
    ) -> Result<(), Error> {
        let total_words = SECTOR_SIZE / 4;

        self.write32(INT_STATUS, 0xFFFF_FFFF);
        self.wait_bits_clear(PRES_STATE, PRES_CIHB | PRES_CDIHB | PRES_DLA, 500_000)?;

        let mut mix = self.read32(MIX_CTRL);
        mix &= MIX_DDR_EN;
        // No MIX_DTDSEL: direction = host-to-card (write)
        self.write32(MIX_CTRL, mix);

        self.write32(BLK_ATT, blk_att_blkcnt(1) | blk_att_blksize(SECTOR_SIZE as u32));

        let xfr = cmd_index(cmd_idx)
            | cmd_rsptyp(RSPTYP_48)
            | CMD_DPSEL
            | CMD_CICEN
            | CMD_CCCEN;
        self.write32(CMDARG, arg);
        self.write32(CMD_XFR_TYP, xfr);

        let start = crate::timer::elapsed_us();
        loop {
            let st = self.read32(INT_STATUS);
            if st & INT_CMD_ERROR != 0 {
                self.write32(INT_STATUS, INT_CMD_ERROR);
                self.reset_cmd_line();
                return Err(Error::CommandError(st & INT_CMD_ERROR));
            }
            if st & INT_CC != 0 {
                self.write32(INT_STATUS, INT_CC);
                break;
            }
            if crate::timer::elapsed_us().wrapping_sub(start) > 1_000_000 {
                return Err(Error::Timeout);
            }
        }

        // PIO: write data to DATA_PORT one word at a time
        let fifo = (self.base + DATA_PORT) as *mut u32;
        let mut off = 0usize;
        let mut words_left = total_words;
        while words_left > 0 {
            self.wait_bits_set(PRES_STATE, PRES_BWEN, 1_000_000)?;
            let burst = core::cmp::min(words_left, 128);
            for _ in 0..burst {
                let val = u32::from_le_bytes(buf[off..off + 4].try_into().unwrap());
                unsafe { fifo.write_volatile(val) };
                off += 4;
            }
            words_left -= burst;
        }

        // Wait for transfer complete
        let start = crate::timer::elapsed_us();
        loop {
            let st = self.read32(INT_STATUS);
            if st & INT_DATA_ERROR != 0 {
                self.write32(INT_STATUS, INT_DATA_ERROR);
                self.reset_data_line();
                return Err(Error::DataError(st & INT_DATA_ERROR));
            }
            if st & INT_TC != 0 {
                self.write32(INT_STATUS, INT_TC);
                break;
            }
            if crate::timer::elapsed_us().wrapping_sub(start) > 2_000_000 {
                return Err(Error::Timeout);
            }
        }

        Ok(())
    }

    /// Issue a multi-block data-read command via SDMA and wait for transfer complete.
    /// Used for large bulk reads (CMD18) where DMA throughput matters.
    fn send_data_cmd_dma(
        &self,
        cmd_idx: u32,
        arg: u32,
        buf: &mut [u8],
        block_count: u32,
    ) -> Result<(), Error> {
        let total_bytes = block_count as usize * SECTOR_SIZE;
        let buf_addr = buf.as_ptr() as usize;

        // Flush + invalidate destination so no dirty/stale lines interfere with DMA
        Self::cache_flush(buf_addr, total_bytes);

        self.write32(INT_STATUS, 0xFFFF_FFFF);
        self.wait_bits_clear(PRES_STATE, PRES_CIHB | PRES_CDIHB | PRES_DLA, 500_000)?;

        let mut mix = self.read32(MIX_CTRL);
        mix &= MIX_DDR_EN;
        mix |= MIX_DTDSEL | MIX_DMAEN | MIX_BCEN | MIX_MSBSEL;
        self.write32(MIX_CTRL, mix);

        self.write32(DS_ADDR, buf_addr as u32);
        self.write32(BLK_ATT, blk_att_blkcnt(block_count) | blk_att_blksize(SECTOR_SIZE as u32));

        let xfr = cmd_index(cmd_idx)
            | cmd_rsptyp(RSPTYP_48)
            | CMD_DPSEL
            | CMD_CICEN
            | CMD_CCCEN;
        self.write32(CMDARG, arg);
        self.write32(CMD_XFR_TYP, xfr);

        // Wait for command complete
        let start = crate::timer::elapsed_us();
        loop {
            let st = self.read32(INT_STATUS);
            if st & INT_CMD_ERROR != 0 {
                self.write32(INT_STATUS, INT_CMD_ERROR);
                self.reset_cmd_line();
                return Err(Error::CommandError(st & INT_CMD_ERROR));
            }
            if st & INT_CC != 0 {
                self.write32(INT_STATUS, INT_CC);
                break;
            }
            if crate::timer::elapsed_us().wrapping_sub(start) > 1_000_000 {
                return Err(Error::Timeout);
            }
        }

        // Wait for transfer complete. SDMA may fire DINT on system-address
        // boundary crossings; re-program DS_ADDR to continue.
        let tc_timeout = 2_000_000 + (block_count as u64) * 1_000;
        let start = crate::timer::elapsed_us();
        loop {
            let st = self.read32(INT_STATUS);
            if st & INT_DATA_ERROR != 0 {
                self.write32(INT_STATUS, INT_DATA_ERROR);
                self.reset_data_line();
                return Err(Error::DataError(st & INT_DATA_ERROR));
            }
            if st & INT_DINT != 0 {
                // SDMA boundary: re-write DS_ADDR so transfer resumes
                let next_addr = self.read32(DS_ADDR);
                self.write32(DS_ADDR, next_addr);
                self.write32(INT_STATUS, INT_DINT);
            }
            if st & INT_TC != 0 {
                self.write32(INT_STATUS, INT_TC | INT_DINT);
                break;
            }
            if crate::timer::elapsed_us().wrapping_sub(start) > tc_timeout {
                return Err(Error::Timeout);
            }
        }

        // Invalidate so CPU sees DMA'd data instead of stale cached lines
        Self::cache_invalidate(buf_addr, total_bytes);

        Ok(())
    }

    fn reset_cmd_line(&self) {
        let mut sys = self.read32(SYS_CTRL);
        sys |= SYS_RSTC;
        self.write32(SYS_CTRL, sys);
        self.wait_bits_clear(SYS_CTRL, SYS_RSTC, 100_000).ok();
    }

    fn reset_data_line(&self) {
        let mut sys = self.read32(SYS_CTRL);
        sys |= SYS_RSTD;
        self.write32(SYS_CTRL, sys);
        self.wait_bits_clear(SYS_CTRL, SYS_RSTD, 100_000).ok();
    }

    // --- SIUL2 pad mux configuration ---
    //
    // ATF only sets up SDHC pinctrl when booting from eMMC.  When booting
    // from QSPI the pads are left in their default GPIO state and no
    // SD clock / CMD / data signals reach the eMMC.
    //
    // Pin mapping taken from ATF s32_pinctrl.c `sdhc_pinconfs[]`.

    fn setup_pinctrl() {
        const SIUL2_0_MSCR_BASE: usize = 0x4009_C240;
        const SIUL2_0_IMCR_BASE: usize = 0x4009_CA40;

        const ALT1: u32 = 1;
        const ALT2: u32 = 2;

        // SRE=150 MHz | OBE | IBE | PUE (pull-down)
        const BASE_CFG: u32 = (5 << 14) | (1 << 21) | (1 << 19) | (1 << 13);
        // SRE=150 MHz | OBE | IBE | PUS | PUE (pull-up)
        const PULLUP_CFG: u32 = (5 << 14) | (1 << 21) | (1 << 19) | (1 << 12) | (1 << 13);
        // SRE=150 MHz | OBE | PUE (pull-down) — for reset line
        const RST_CFG: u32 = (5 << 14) | (1 << 21) | (1 << 13);

        fn mscr(pin: usize) -> usize { SIUL2_0_MSCR_BASE + pin * 4 }
        fn imcr(pin: usize) -> usize { SIUL2_0_IMCR_BASE + (pin - 512) * 4 }

        // (MSCR pin, MSCR value, optional IMCR pin, IMCR value)
        let pins: &[(usize, u32, usize, u32)] = &[
            (46, ALT1 | BASE_CFG,   0, 0),            // SD0_CLK
            (47, ALT1 | PULLUP_CFG, 515, ALT2),       // SD0_CMD
            (48, ALT1 | PULLUP_CFG, 516, ALT2),       // SD0_D0
            (49, ALT1 | PULLUP_CFG, 517, ALT2),       // SD0_D1
            (50, ALT1 | PULLUP_CFG, 520, ALT2),       // SD0_D2
            (51, ALT1 | PULLUP_CFG, 521, ALT2),       // SD0_D3
            (52, ALT1 | PULLUP_CFG, 522, ALT2),       // SD0_D4
            (53, ALT1 | PULLUP_CFG, 523, ALT2),       // SD0_D5
            (54, ALT1 | PULLUP_CFG, 519, ALT2),       // SD0_D6
            (55, ALT1 | PULLUP_CFG, 518, ALT2),       // SD0_D7
            (56, ALT1 | RST_CFG,    524, ALT2),       // SD0_RST
        ];

        for &(mscr_pin, mscr_val, imcr_pin, imcr_val) in pins {
            Self::mmio_write(mscr(mscr_pin), mscr_val);
            if imcr_pin != 0 {
                Self::mmio_write(imcr(imcr_pin), imcr_val);
            }
        }
    }

    // --- host initialization ---

    fn host_init(&self) -> Result<(), Error> {
        self.write32(SYS_CTRL, self.read32(SYS_CTRL) | SYS_RSTA);
        self.wait_bits_clear(SYS_CTRL, SYS_RSTA, 500_000)?;

        self.write32(MMC_BOOT, 0);
        self.write32(MIX_CTRL, 0);
        self.write32(CLK_TUNE_CTRL_STATUS, 0);
        self.write32(VEND_SPEC, VEND_SPEC_INIT);
        self.write32(DLL_CTRL, 0);
        self.write32(INT_STATUS, 0xFFFF_FFFF);

        self.set_clock(IDENTIFICATION_FREQ);

        self.wait_bits_clear(PRES_STATE, PRES_CIHB | PRES_CDIHB, 500_000)?;

        // Send 80 clock cycles
        let mut sys = self.read32(SYS_CTRL);
        sys |= SYS_INITA;
        self.write32(SYS_CTRL, sys);
        self.wait_bits_clear(SYS_CTRL, SYS_INITA, 500_000)?;

        self.write32(INT_STATUS_EN, INT_CLEAR_MASK);
        self.write32(INT_SIGNAL_EN, 0);
        self.write32(PROT_CTRL, PROT_EMODE_LE);

        sys = self.read32(SYS_CTRL);
        sys &= !SYS_DTOCV_MASK;
        sys |= sys_dtocv(0xd);
        self.write32(SYS_CTRL, sys);

        let wml = self.read32(WTMK_LVL) | wr_wml(64);
        self.write32(WTMK_LVL, wml);

        Ok(())
    }

    // --- eMMC card enumeration ---

    fn card_init(&mut self) -> Result<(), Error> {
        self.send_cmd(CMD0_GO_IDLE, 0, RSPTYP_NONE)?;
        self.delay_us(2000);

        let ocr_arg = OCR_SECTOR_MODE | OCR_VDD_MIN_2V7 | OCR_VDD_MIN_1V7;
        let mut ocr = 0u32;
        for _ in 0..1000 {
            ocr = self.send_cmd_r3(CMD1_SEND_OP_COND, ocr_arg)?;
            if ocr & OCR_POWERUP != 0 {
                break;
            }
            self.delay_us(1000);
        }
        if ocr & OCR_POWERUP == 0 {
            return Err(Error::CardNotReady);
        }
        self.sector_addressing = ocr & OCR_SECTOR_MODE != 0;
        if !self.sector_addressing {
            return Err(Error::NoSectorMode);
        }

        self.send_cmd(CMD2_ALL_SEND_CID, 0, RSPTYP_136)?;
        self.send_cmd(CMD3_SET_RELATIVE_ADDR, MMC_RCA << 16, RSPTYP_48)?;
        self.send_cmd(CMD9_SEND_CSD, MMC_RCA << 16, RSPTYP_136)?;
        self.send_cmd(CMD7_SELECT_CARD, MMC_RCA << 16, RSPTYP_48_BUSY)?;
        self.wait_tran_state()?;

        let switch_arg = EXTCSD_WRITE_BYTES
            | extcsd_cmd(EXTCSD_BUS_WIDTH)
            | extcsd_value(EXTCSD_BUS_WIDTH_8)
            | EXTCSD_CMD_SET_NORMAL;
        self.send_cmd(CMD6_SWITCH, switch_arg, RSPTYP_48_BUSY)?;
        self.wait_tran_state()?;

        self.set_bus_width_8();
        self.set_clock(MMC_FULL_SPEED_FREQ);

        let hs_arg = EXTCSD_WRITE_BYTES
            | extcsd_cmd(EXTCSD_HS_TIMING)
            | extcsd_value(EXTCSD_HS_TIMING_HS)
            | EXTCSD_CMD_SET_NORMAL;
        self.send_cmd(CMD6_SWITCH, hs_arg, RSPTYP_48_BUSY)?;
        self.wait_tran_state()?;
        self.set_clock(MMC_HS_FREQ);

        // Switch to DDR 8-bit mode for double data rate at 52 MHz
        let ddr_arg = EXTCSD_WRITE_BYTES
            | extcsd_cmd(EXTCSD_BUS_WIDTH)
            | extcsd_value(EXTCSD_BUS_WIDTH_DDR_8)
            | EXTCSD_CMD_SET_NORMAL;
        self.send_cmd(CMD6_SWITCH, ddr_arg, RSPTYP_48_BUSY)?;
        self.wait_tran_state()?;

        // Enable DDR in the host controller before re-setting the clock;
        // the hardware applies an implicit ÷2 when DDR_EN is set.
        let mix = self.read32(MIX_CTRL);
        self.write32(MIX_CTRL, mix | MIX_DDR_EN);
        self.ddr_mode = true;
        self.set_clock(MMC_HS_FREQ);

        let mut ext_csd = [0u8; SECTOR_SIZE];
        self.send_data_cmd_pio(CMD8_SEND_EXT_CSD, 0, &mut ext_csd, 1)?;
        self.wait_tran_state()?;

        self.sector_count = u32::from_le_bytes([
            ext_csd[212],
            ext_csd[213],
            ext_csd[214],
            ext_csd[215],
        ]) as u64;

        Ok(())
    }

    fn wait_tran_state(&self) -> Result<(), Error> {
        for _ in 0..10000 {
            let resp = self.send_cmd(CMD13_SEND_STATUS, MMC_RCA << 16, RSPTYP_48)?;
            let state = resp[0] & STATUS_CURRENT_STATE_MASK;
            if state == STATUS_STATE_TRAN && resp[0] & STATUS_READY_FOR_DATA != 0 {
                return Ok(());
            }
            self.delay_us(100);
        }
        Err(Error::CardNotReady)
    }

    // --- public API ---

    pub fn init(&mut self) -> Result<(), Error> {
        Self::setup_pinctrl();
        self.enable_usdhc_clock();
        self.setup_module_clock();
        self.host_init()?;
        self.card_init()?;
        log::trace!(
            "eMMC: {} sectors ({} MiB), sector-addressed={}",
            self.sector_count,
            self.sector_count / 2048,
            self.sector_addressing,
        );
        Ok(())
    }

    pub fn capacity_sectors(&self) -> u64 {
        self.sector_count
    }

    fn read_sectors(&self, sector: u64, buf: &mut [u8]) -> Result<(), block::Error> {
        let total = buf.len() / SECTOR_SIZE;
        if total == 0 || buf.len() % SECTOR_SIZE != 0 {
            return Err(block::Error::InvalidDataBufSize);
        }

        const MAX_BLKCNT: usize = 0xFFFF;
        let mut offset = 0usize;
        let mut sec = sector;
        let mut remaining = total;

        while remaining > 0 {
            let count = core::cmp::min(remaining, MAX_BLKCNT);
            let addr = if self.sector_addressing { sec } else { sec * SECTOR_SIZE as u64 };
            let chunk = &mut buf[offset..offset + count * SECTOR_SIZE];

            if count == 1 {
                self.send_data_cmd_pio(CMD17_READ_SINGLE, addr as u32, chunk, 1)
                    .map_err(|_| block::Error::BlockIO)?;
            } else {
                self.send_data_cmd_dma(CMD18_READ_MULTIPLE, addr as u32, chunk, count as u32)
                    .map_err(|_| block::Error::BlockIO)?;
                self.send_cmd(CMD12_STOP_TRANSMISSION, 0, RSPTYP_48_BUSY)
                    .map_err(|_| block::Error::BlockIO)?;
            }

            offset += count * SECTOR_SIZE;
            sec += count as u64;
            remaining -= count;
        }
        Ok(())
    }
}

impl SectorRead for UsdhcDevice {
    fn read(&self, sector: u64, data: &mut [u8]) -> Result<(), block::Error> {
        if data.len() != SECTOR_SIZE {
            return Err(block::Error::InvalidDataBufSize);
        }
        self.read_sectors(sector, data)
    }

    fn read_contiguous(&self, start_sector: u64, data: &mut [u8]) -> Result<(), block::Error> {
        self.read_sectors(start_sector, data)
    }

    fn capacity_sectors(&self) -> u64 {
        self.sector_count
    }
}

impl block::SectorWrite for UsdhcDevice {
    fn write(&self, sector: u64, data: &mut [u8]) -> Result<(), block::Error> {
        if data.len() != SECTOR_SIZE {
            return Err(block::Error::InvalidDataBufSize);
        }
        let addr = if self.sector_addressing { sector } else { sector * SECTOR_SIZE as u64 };
        self.send_write_cmd_pio(CMD24_WRITE_SINGLE, addr as u32, data)
            .map_err(|_| block::Error::BlockIO)
    }

    fn flush(&self) -> Result<(), block::Error> {
        Ok(())
    }
}
