// SPDX-License-Identifier: Apache-2.0
// Copyright © 2019 Intel Corporation
// Copyright (C) 2025-2026 The UKIEFI Authors

// Inspired by https://github.com/phil-opp/blog_os/blob/post-03/src/vga_buffer.rs
// from Philipp Oppermann

use core::fmt;

use atomic_refcell::AtomicRefCell;

use crate::arch::aarch64::layout::map;

#[cfg(feature = "platform-s32g")]
use crate::uart_linflex::LinFlex as Uart;
#[cfg(not(feature = "platform-s32g"))]
use crate::uart_pl011::Pl011 as Uart;

pub static PORT: AtomicRefCell<Uart> = AtomicRefCell::new(Uart::new(map::mmio::PL011_START));


pub struct Serial;
impl fmt::Write for Serial {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        PORT.borrow_mut().write_str(s)
    }
}

#[macro_export]
macro_rules! log {
    ($($arg:tt)*) => {{
        use core::fmt::Write;
        #[cfg(feature = "log-serial")]
        writeln!($crate::serial::Serial, $($arg)*).unwrap();
    }};
}
