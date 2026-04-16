// SPDX-License-Identifier: Apache-2.0
// Copyright (C) 2022 Akira Moroo
// Copyright (C) 2025-2026 The UKIEFI Authors

use atomic_refcell::AtomicRefCell;
use crate::{arch::aarch64::layout::map, mem, time::DateTime};

static RTC: AtomicRefCell<Pl031> = AtomicRefCell::new(Pl031::new(map::mmio::PL031_START));

struct Pl031 {
    region: mem::MemoryRegion,
}

impl Pl031 {
    const RTCDR: u64 = 0x000;

    pub const fn new(base: usize) -> Self {
        Self {
            region: mem::MemoryRegion::new(base as u64, 0x1000),
        }
    }

    fn read_timestamp(&self) -> u32 {
        self.region.io_read_u32(Self::RTCDR)
    }

    pub fn read_date(&self) -> Result<(u8, u8, u8), ()> {
        let timestamp = self.read_timestamp();
        let datetime = DateTime::from_unix(timestamp as u64);
        Ok((
            (datetime.year - 2000) as u8,
            datetime.month,
            datetime.day,
        ))
    }

    pub fn read_time(&self) -> Result<(u8, u8, u8), ()> {
        let timestamp = self.read_timestamp();
        let datetime = DateTime::from_unix(timestamp as u64);
        Ok((datetime.hour, datetime.minute, datetime.second))
    }
}

pub fn read_date() -> Result<(u8, u8, u8), ()> {
    RTC.borrow_mut().read_date()
}

pub fn read_time() -> Result<(u8, u8, u8), ()> {
    RTC.borrow_mut().read_time()
}
