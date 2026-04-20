// SPDX-License-Identifier: Apache-2.0
// Copyright (C) 2024 Akira Moroo
// Copyright (C) 2025-2026 The UKIEFI Authors

pub struct Logger;

impl log::Log for Logger {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.level() <= log::max_level()
    }

    fn log(&self, record: &log::Record) {
        if self.enabled(record.metadata()) {
            let prefix = match record.level() {
                log::Level::Error => "ERROR:   ",
                log::Level::Warn => "WARNING: ",
                log::Level::Info => "NOTICE:  ",
                log::Level::Debug => "INFO:    ",
                log::Level::Trace => "VERBOSE: ",
            };
            let ms = crate::timer::elapsed_ms();
            log!("[{:>5}.{:03}] {}{}", ms / 1000, ms % 1000, prefix, record.args());
        }
    }

    fn flush(&self) {}
}

pub fn init() {
    log::set_logger(&Logger).expect("Failed to set logger");
    if cfg!(debug_assertions) {
        log::set_max_level(log::LevelFilter::Trace);
    } else {
        log::set_max_level(log::LevelFilter::Error);
    }
}
