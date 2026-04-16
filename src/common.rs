// SPDX-License-Identifier: Apache-2.0
// Copyright © 2019 Intel Corporation
// Copyright (C) 2025-2026 The UKIEFI Authors

#[macro_export]
macro_rules! container_of {
    ($ptr:ident, $container:ty, $field:ident) => {{
        (($ptr as usize) - core::mem::offset_of!($container, $field)) as *const $container
    }};
}

#[macro_export]
macro_rules! container_of_mut {
    ($ptr:ident, $container:ty, $field:ident) => {{
        (($ptr as usize) - core::mem::offset_of!($container, $field)) as *mut $container
    }};
}



pub fn ascii_strip(s: &[u8]) -> &str {
    core::str::from_utf8(s)
        .unwrap_or("")
        .trim_matches(char::from(0))
}

pub fn ucs2_as_ascii_length(input: *const u16) -> usize {
    const MAX_LEN: usize = 4096;
    let mut len = 0;
    loop {
        if len >= MAX_LEN {
            break;
        }
        let v = (unsafe { *(((input as u64) + (2 * len as u64)) as *const u16) } & 0xffu16) as u8;

        if v == 0 {
            break;
        }
        len += 1;
    }
    len
}

pub fn ascii_length(input: &str) -> usize {
    let mut len = 0;
    for c in input.chars() {
        if c == '\0' {
            break;
        }
        len += 1;
    }
    len
}

pub fn ucs2_to_ascii(input: *const u16, output: &mut [u8]) {
    let mut i: usize = 0;
    assert!(output.len() >= ucs2_as_ascii_length(input));
    while i < output.len() {
        unsafe {
            output[i] = (*(((input as u64) + (2 * i as u64)) as *const u16) & 0xffu16) as u8;
        }
        if output[i] == 0 {
            break;
        }
        i += 1;
    }
}

pub fn ascii_to_ucs2(input: &str, output: &mut [u16]) {
    assert!(output.len() >= input.len() * 2);

    for (i, c) in input.bytes().enumerate() {
        output[i] = u16::from(c);
    }
}
