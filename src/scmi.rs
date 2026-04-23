// SPDX-License-Identifier: Apache-2.0
// Copyright (C) 2025-2026 The UKIEFI Authors

//! Minimal SCMI (System Control and Management Interface) client over SMC.
//!
//! Talks to ATF's SCMI agent via the SMT (Shared Memory Transport) mailbox
//! at a platform-defined address, using synchronous SMC calls.  Only the
//! CLOCK protocol commands needed to pre-enable peripheral clocks before
//! Linux boot are implemented.

use core::arch::asm;
use core::ptr::{read_volatile, write_volatile};

/// SCMI protocol IDs.
const SCMI_PROTOCOL_CLOCK: u32 = 0x14;

/// SCMI clock command IDs.
const SCMI_CLOCK_RATE_SET: u32 = 0x05;
const SCMI_CLOCK_CONFIG_SET: u32 = 0x07;

/// CLOCK_RATE_SET flags: synchronous, auto-round.
const CLOCK_RATE_SET_ROUND_AUTO: u32 = 1 << 3;

/// CLOCK_CONFIG_SET attributes: enable.
const CLOCK_CONFIG_ENABLE: u32 = 1;

/// SMT header status flags.
const SMT_STATUS_FREE: u32 = 1 << 0;
const SMT_STATUS_ERROR: u32 = 1 << 1;

/// Pack an SMT message_header word.
///
/// Layout: `[17:10] protocol_id | [9:8] msg_type (0=cmd) | [7:0] msg_id`
fn smt_message_header(protocol_id: u32, msg_id: u32) -> u32 {
    (protocol_id << 10) | msg_id
}

/// SMT shared-memory layout (28-byte header + payload[]).
///
/// ```text
/// offset  field
/// 0x00    reserved0
/// 0x04    status
/// 0x08    reserved1 (u64)
/// 0x10    flags
/// 0x14    length          (= 4 + payload_bytes)
/// 0x18    message_header
/// 0x1C    payload[0]
/// 0x20    payload[1]  ...
/// ```
const SMT_BUF_SIZE: usize = 128;

struct SmtChannel {
    base: *mut u32,
}

impl SmtChannel {
    fn new(base: usize) -> Self {
        Self { base: base as *mut u32 }
    }

    unsafe fn write_field(&self, word_offset: usize, val: u32) {
        write_volatile(self.base.add(word_offset), val);
    }

    unsafe fn read_field(&self, word_offset: usize) -> u32 {
        read_volatile(self.base.add(word_offset))
    }

    /// Clean D-cache for the entire SMT buffer so ATF sees our writes.
    unsafe fn cache_clean(&self) {
        let base = self.base as u64;
        let mut addr = base;
        let end = base + SMT_BUF_SIZE as u64;
        while addr < end {
            asm!("dc cvac, {0}", in(reg) addr);
            addr += 64; // cache line size
        }
        asm!("dsb sy");
    }

    /// Invalidate D-cache for the entire SMT buffer so we read ATF's response.
    unsafe fn cache_invalidate(&self) {
        let base = self.base as u64;
        let mut addr = base;
        let end = base + SMT_BUF_SIZE as u64;
        while addr < end {
            asm!("dc ivac, {0}", in(reg) addr);
            addr += 64;
        }
        asm!("dsb sy");
    }

    /// Wait until the channel is free (status bit 0 set).
    unsafe fn wait_free(&self) -> bool {
        for _ in 0..100_000u32 {
            self.cache_invalidate();
            if self.read_field(1) & SMT_STATUS_FREE != 0 {
                return true;
            }
        }
        false
    }

    /// Send an SCMI command and return the SCMI status from payload[0].
    ///
    /// `smc_func_id` is the SMC function ID from the DT (`arm,smc-id`).
    /// `protocol_id` / `msg_id` identify the SCMI command.
    /// `payload` is the agent-to-platform payload (excluding message_header).
    unsafe fn send(
        &self,
        smc_func_id: u64,
        protocol_id: u32,
        msg_id: u32,
        payload: &[u32],
    ) -> i32 {
        if !self.wait_free() {
            log::warn!("SCMI: channel busy");
            return -1;
        }

        // Clear status (mark channel busy).
        self.write_field(1, 0); // status = 0

        // flags = 0 (polling, no interrupt).
        self.write_field(4, 0);

        // length = sizeof(message_header) + payload bytes.
        let length = 4 + (payload.len() as u32) * 4;
        self.write_field(5, length);

        // message_header.
        self.write_field(6, smt_message_header(protocol_id, msg_id));

        // payload words starting at offset 7.
        for (i, &w) in payload.iter().enumerate() {
            self.write_field(7 + i, w);
        }

        // Flush our writes to physical memory so ATF (EL3) can see them.
        self.cache_clean();

        // Issue the SMC.  a0 = func_id; a1–a7 are zero / unused.
        let mut ret: u64;
        asm!(
            "smc #0",
            inout("x0") smc_func_id => ret,
            out("x1") _,
            out("x2") _,
            out("x3") _,
        );

        // Invalidate cache so we read ATF's response from physical memory.
        self.cache_invalidate();

        // Wait for ATF to mark the channel free again.
        if !self.wait_free() {
            log::warn!("SCMI: no response");
            return -1;
        }

        // Check for transport-level error.
        if self.read_field(1) & SMT_STATUS_ERROR != 0 {
            log::warn!("SCMI: transport error (status={:#x})", self.read_field(1));
            return -1;
        }

        // SCMI status is the first word of the response payload.
        self.read_field(7) as i32
    }
}

/// Pre-enable a set of SCMI clocks before booting Linux.
///
/// For each `(clock_id, rate_hz)` pair, sends `CLOCK_RATE_SET` followed by
/// `CLOCK_CONFIG_SET(enable)`.  If `rate_hz` is zero only the enable is sent.
pub fn enable_clocks(shmem_base: usize, smc_func_id: u64, clocks: &[(u32, u64)]) {
    let ch = SmtChannel::new(shmem_base);

    for &(clock_id, rate_hz) in clocks {
        unsafe {
            if rate_hz != 0 {
                // CLOCK_RATE_SET payload: flags, clock_id, rate_lo, rate_hi
                let payload = [
                    CLOCK_RATE_SET_ROUND_AUTO,
                    clock_id,
                    rate_hz as u32,
                    (rate_hz >> 32) as u32,
                ];
                let status = ch.send(
                    smc_func_id,
                    SCMI_PROTOCOL_CLOCK,
                    SCMI_CLOCK_RATE_SET,
                    &payload,
                );
                if status != 0 {
                    log::warn!("SCMI: CLOCK_RATE_SET({}, {} Hz) failed: {}", clock_id, rate_hz, status);
                    continue;
                }
            }

            // CLOCK_CONFIG_SET payload: clock_id, attributes(enable)
            let payload = [clock_id, CLOCK_CONFIG_ENABLE];
            let status = ch.send(
                smc_func_id,
                SCMI_PROTOCOL_CLOCK,
                SCMI_CLOCK_CONFIG_SET,
                &payload,
            );
            if status != 0 {
                log::warn!("SCMI: CLOCK_CONFIG_SET({}) failed: {}", clock_id, status);
            }
        }
    }
}
