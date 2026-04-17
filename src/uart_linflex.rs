// SPDX-License-Identifier: Apache-2.0
// Copyright (C) 2025-2026 The UKIEFI Authors

//! NXP LinFlexD UART driver (transmit-only).
//!
//! Ported from ATF `drivers/nxp/console/linflex_console.S`.
//! The driver re-initialises the UART from scratch so it works even if
//! ATF left the peripheral in an unexpected state.  Pinmux and peripheral
//! clocks are assumed to be configured by earlier firmware (ATF BL2).

use core::fmt;

const LINCR1: usize = 0x00;
const LINSR: usize = 0x08;
const UARTCR: usize = 0x10;
const UARTSR: usize = 0x14;
const LINFBRR: usize = 0x24;
const LINIBRR: usize = 0x28;
const BDRL: usize = 0x38;
const UARTPTO: usize = 0x50;

const LINCR1_INIT: u32 = 1 << 0;
const LINCR1_MME: u32 = 1 << 4;

const LINSR_LINS_MASK: u32 = 0x0000_F000;
const LINSR_LINS_INITMODE: u32 = 0x0000_1000;

const UARTCR_UART: u32 = 1 << 0;
const UARTCR_WL0: u32 = 1 << 1;
const UARTCR_PC0: u32 = 1 << 3;
const UARTCR_TXEN: u32 = 1 << 4;
const UARTCR_RXEN: u32 = 1 << 5;
const UARTCR_PC1: u32 = 1 << 6;
const UARTCR_TFBM: u32 = 1 << 8;
const UARTCR_RFBM: u32 = 1 << 9;
const UARTCR_TFC_MASK: u32 = 0b111 << 13;

const UARTSR_DTF: u32 = 1 << 1;

/// Full UARTCR value for 8N1, TX+RX, FIFO mode.
const UARTCR_FULL: u32 =
    UARTCR_PC1 | UARTCR_RXEN | UARTCR_TXEN | UARTCR_PC0 | UARTCR_WL0 | UARTCR_UART | UARTCR_TFBM | UARTCR_RFBM;

pub struct LinFlex {
    base: usize,
}

impl LinFlex {
    pub const fn new(base: usize) -> Self {
        Self { base }
    }

    fn read32(&self, offset: usize) -> u32 {
        unsafe { core::ptr::read_volatile((self.base + offset) as *const u32) }
    }

    fn write32(&self, offset: usize, val: u32) {
        unsafe { core::ptr::write_volatile((self.base + offset) as *mut u32, val) }
    }

    /// Initialise the LinFlexD peripheral for UART mode.
    ///
    /// `clock_hz` is the LIN baud clock frequency and `baud` is the desired
    /// baud rate (typically 115200).
    pub fn init_with_baud(&mut self, clock_hz: u64, baud: u64) {
        // Enter init mode
        self.write32(LINCR1, LINCR1_INIT);
        self.write32(LINCR1, LINCR1_MME | LINCR1_INIT);

        // Wait for init mode
        while (self.read32(LINSR) & LINSR_LINS_MASK) != LINSR_LINS_INITMODE {}

        // Enable UART mode (minimal, for baud programming)
        self.write32(UARTCR, UARTCR_UART);

        // Program baud rate dividers (ldiv_mult = 16 when ROSE is clear)
        let ldiv_mult: u64 = 16;
        let dividr = baud * ldiv_mult;
        let ibr = clock_hz / dividr;
        let remainder = clock_hz % dividr;
        let fbr = ((remainder << 4) / dividr) & 0xF;
        self.write32(LINIBRR, ibr as u32);
        self.write32(LINFBRR, fbr as u32);

        // Preset timeout
        self.write32(UARTPTO, 0xF);

        // Full UART config: 8-bit, no parity, TX/RX, FIFO mode
        self.write32(UARTCR, UARTCR_FULL);

        // Exit init mode (clear INIT, keep MME)
        let cr1 = self.read32(LINCR1);
        self.write32(LINCR1, cr1 & !LINCR1_INIT);
    }

    /// No-op init for the case where ATF already configured the UART.
    /// Matches the `Pl011::init()` signature so serial.rs can call it uniformly.
    pub fn init(&mut self) {
        // Re-initialise with the S32G default clock and baud rate.
        // The constants come from ATF: S32_UART_CLOCK_HZ = 125 MHz,
        // S32_LINFLEX_BAUDRATE = 115200.
        self.init_with_baud(125_000_000, 115_200);
    }

    /// Transmit a single byte (FIFO mode, blocking).
    pub fn send(&mut self, data: u8) {
        // Wait until TX FIFO has space (DTF == 0 means ready in FIFO mode)
        while (self.read32(UARTSR) & UARTSR_DTF) != 0 {}
        // Write byte to data register
        unsafe {
            core::ptr::write_volatile((self.base + BDRL) as *mut u8, data);
        }
    }

    /// Wait until the TX FIFO is fully drained.
    #[allow(dead_code)]
    pub fn flush(&self) {
        while (self.read32(UARTCR) & UARTCR_TFC_MASK) != 0 {}
    }
}

impl fmt::Write for LinFlex {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        for byte in s.bytes() {
            if byte == b'\n' {
                self.send(b'\r');
            }
            self.send(byte);
        }
        Ok(())
    }
}
