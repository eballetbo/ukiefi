// SPDX-License-Identifier: Apache-2.0
// Copyright (C) 2024 Akira Moroo
// Copyright (C) 2025-2026 The UKIEFI Authors

pub struct DateTime {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

impl DateTime {
    pub fn from_unix(timestamp: u64) -> Self {
        const SECONDS_PER_DAY: u64 = 86400;
        const SECONDS_PER_HOUR: u64 = 3600;
        const SECONDS_PER_MINUTE: u64 = 60;

        let mut days = timestamp / SECONDS_PER_DAY;
        let rem_seconds = timestamp % SECONDS_PER_DAY;

        let hour = (rem_seconds / SECONDS_PER_HOUR) as u8;
        let rem_seconds = rem_seconds % SECONDS_PER_HOUR;
        let minute = (rem_seconds / SECONDS_PER_MINUTE) as u8;
        let second = (rem_seconds % SECONDS_PER_MINUTE) as u8;

        // Start from 1970-01-01
        let mut year = 1970;
        loop {
            let leap = (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0);
            let days_in_year = if leap { 366 } else { 365 };
            if days < days_in_year {
                break;
            }
            days -= days_in_year;
            year += 1;
        }

        let mut month = 1;
        loop {
            let days_in_month = match month {
                1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
                4 | 6 | 9 | 11 => 30,
                2 => {
                    if (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0) {
                        29
                    } else {
                        28
                    }
                }
                _ => 0,
            };
            if days < days_in_month {
                break;
            }
            days -= days_in_month;
            month += 1;
        }

        let day = (days + 1) as u8;

        Self {
            year: year as u16,
            month: month as u8,
            day,
            hour,
            minute,
            second,
        }
    }
}