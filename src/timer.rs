// SPDX-License-Identifier: Apache-2.0
// Copyright (C) 2025-2026 The UKIEFI Authors

//! Boot timer using the AArch64 Generic Timer (CNTPCT_EL0 / CNTFRQ_EL0).
//!
//! The physical counter runs from reset with no initialization required.
//! Call [`capture_boot_tick`] once at the earliest opportunity in Rust,
//! then use [`elapsed_us`] or [`elapsed_ms`] to get wall-clock time
//! since that baseline.

use core::sync::atomic::{AtomicU64, Ordering};

static BOOT_TICK: AtomicU64 = AtomicU64::new(0);

#[inline(always)]
fn cntpct() -> u64 {
    let cnt: u64;
    unsafe { core::arch::asm!("mrs {}, cntpct_el0", out(reg) cnt, options(nomem, nostack)) };
    cnt
}

#[inline(always)]
fn cntfrq() -> u64 {
    let freq: u64;
    unsafe { core::arch::asm!("mrs {}, cntfrq_el0", out(reg) freq, options(nomem, nostack)) };
    freq
}

/// Snapshot the current counter value as the boot baseline.
pub fn capture_boot_tick() {
    BOOT_TICK.store(cntpct(), Ordering::Relaxed);
}

/// Microseconds elapsed since [`capture_boot_tick`].
#[allow(dead_code)]
pub fn elapsed_us() -> u64 {
    let delta = cntpct().wrapping_sub(BOOT_TICK.load(Ordering::Relaxed));
    let freq = cntfrq();
    if freq == 0 {
        return 0;
    }
    delta / (freq / 1_000_000)
}

/// Milliseconds elapsed since [`capture_boot_tick`].
pub fn elapsed_ms() -> u64 {
    let delta = cntpct().wrapping_sub(BOOT_TICK.load(Ordering::Relaxed));
    let freq = cntfrq();
    if freq == 0 {
        return 0;
    }
    (delta / (freq / 1_000)) as u64
}
