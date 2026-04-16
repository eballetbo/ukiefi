// SPDX-License-Identifier: Apache-2.0
// Copyright (C) 2025-2026 The UKIEFI Authors

//! Minimal FDT (Flattened Device Tree) binary patcher.
//!
//! Patches the `/chosen` node to inject `bootargs`, `linux,initrd-start`,
//! and `linux,initrd-end` properties required by the AArch64 Linux boot
//! protocol.

const FDT_MAGIC: u32 = 0xd00d_feed;
const FDT_BEGIN_NODE: u32 = 0x0000_0001;
const FDT_END_NODE: u32 = 0x0000_0002;
const FDT_PROP: u32 = 0x0000_0003;
const FDT_NOP: u32 = 0x0000_0004;

const FDT_HEADER_SIZE: usize = 40;
const MAX_FDT_SIZE: usize = 64 * 1024;

fn be32(buf: &[u8], off: usize) -> u32 {
    u32::from_be_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]])
}

fn put_be32(buf: &mut [u8], off: usize, val: u32) {
    buf[off..off + 4].copy_from_slice(&val.to_be_bytes());
}

fn align4(n: usize) -> usize {
    (n + 3) & !3
}

fn cstr_len(buf: &[u8], off: usize) -> usize {
    let mut i = off;
    while i < buf.len() && buf[i] != 0 {
        i += 1;
    }
    i - off
}

/// Scan the struct block to find the byte offset just past the
/// FDT_BEGIN_NODE + name of the first depth-1 node named `target`.
fn find_node_content_offset(
    buf: &[u8],
    struct_off: usize,
    struct_size: usize,
    target: &[u8],
) -> Option<usize> {
    let end = struct_off + struct_size;
    let mut pos = struct_off;
    let mut depth: i32 = 0;

    while pos + 4 <= end {
        let token = be32(buf, pos);
        pos += 4;
        match token {
            FDT_BEGIN_NODE => {
                let name_len = cstr_len(buf, pos);
                let name = &buf[pos..pos + name_len];
                let next = pos + align4(name_len + 1);
                if depth == 1 && name == target {
                    return Some(next);
                }
                depth += 1;
                pos = next;
            }
            FDT_END_NODE => {
                depth -= 1;
            }
            FDT_PROP => {
                if pos + 8 > end {
                    return None;
                }
                let val_len = be32(buf, pos) as usize;
                pos += 8 + align4(val_len);
            }
            FDT_NOP => {}
            _ => return None,
        }
    }
    None
}

/// Search the strings block for an existing NUL-terminated string.
fn find_string(strings: &[u8], target: &[u8]) -> Option<u32> {
    let tlen = target.len();
    if strings.len() < tlen + 1 {
        return None;
    }
    for i in 0..=strings.len() - tlen - 1 {
        if &strings[i..i + tlen] == target && strings[i + tlen] == 0 {
            return Some(i as u32);
        }
    }
    None
}

/// Append a NUL-terminated string to `extra_strings`.
/// Returns the nameoff relative to the combined strings block.
fn alloc_string(
    orig_size: usize,
    extra_strings: &mut [u8],
    extra_len: &mut usize,
    s: &[u8],
) -> u32 {
    let off = orig_size + *extra_len;
    extra_strings[*extra_len..*extra_len + s.len()].copy_from_slice(s);
    extra_strings[*extra_len + s.len()] = 0;
    *extra_len += s.len() + 1;
    off as u32
}

/// Write a FDT_PROP token sequence into `out` at `pos`. Returns new position.
fn write_prop(out: &mut [u8], pos: usize, nameoff: u32, value: &[u8]) -> usize {
    put_be32(out, pos, FDT_PROP);
    put_be32(out, pos + 4, value.len() as u32);
    put_be32(out, pos + 8, nameoff);
    let data_start = pos + 12;
    out[data_start..data_start + value.len()].copy_from_slice(value);
    let end = data_start + value.len();
    let aligned = align4(end);
    for b in &mut out[end..aligned] {
        *b = 0;
    }
    aligned
}

/// Patch the FDT, reading from `fdt_src` and writing the result to `fdt_dst`.
///
/// The source (`fdt_src`) may be in read-only memory (e.g. the FDT region
/// is mapped read-only in the page tables). The destination (`fdt_dst`)
/// must be writable and have at least `MAX_FDT_SIZE` bytes of space.
///
/// Returns the total size of the patched FDT written to `fdt_dst`.
///
/// # Safety
///
/// Both pointers must be valid and non-overlapping.  `fdt_dst` must have
/// at least `MAX_FDT_SIZE` bytes of writable space.
pub unsafe fn patch_chosen(
    fdt_src: *const u8,
    fdt_dst: *mut u8,
    cmdline: &[u8],
    initrd_start: u64,
    initrd_end: u64,
) -> Result<usize, &'static str> {
    // --- 1. Read and validate the original header ---
    let orig = core::slice::from_raw_parts(fdt_src, FDT_HEADER_SIZE);
    if be32(orig, 0) != FDT_MAGIC {
        return Err("bad FDT magic");
    }
    let total_size = be32(orig, 4) as usize;
    if !(FDT_HEADER_SIZE..=MAX_FDT_SIZE).contains(&total_size) {
        return Err("FDT size out of range");
    }

    let struct_off = be32(orig, 8) as usize;
    let strings_off = be32(orig, 12) as usize;
    let struct_size = be32(orig, 36) as usize;
    let strings_size = be32(orig, 32) as usize;

    // --- 2. Copy original FDT into a static work buffer (read-only source) ---
    static mut WORK: [u8; MAX_FDT_SIZE] = [0u8; MAX_FDT_SIZE];
    #[allow(static_mut_refs)]
    let work = &mut WORK;
    let src_slice = core::slice::from_raw_parts(fdt_src, total_size);
    work[..total_size].copy_from_slice(src_slice);

    // --- 3. Locate /chosen content start ---
    let chosen_content =
        find_node_content_offset(work, struct_off, struct_size, b"chosen")
            .ok_or("no /chosen node")?;

    // --- 4. Resolve property-name string offsets ---
    let orig_strings = &work[strings_off..strings_off + strings_size];
    let mut extra_strings = [0u8; 128];
    let mut extra_len: usize = 0;

    let noff_bootargs = find_string(orig_strings, b"bootargs")
        .unwrap_or_else(|| alloc_string(strings_size, &mut extra_strings, &mut extra_len, b"bootargs"));
    let noff_initrd_start = find_string(orig_strings, b"linux,initrd-start")
        .unwrap_or_else(|| alloc_string(strings_size, &mut extra_strings, &mut extra_len, b"linux,initrd-start"));
    let noff_initrd_end = find_string(orig_strings, b"linux,initrd-end")
        .unwrap_or_else(|| alloc_string(strings_size, &mut extra_strings, &mut extra_len, b"linux,initrd-end"));

    // --- 5. Compute sizes and check bounds ---
    let prop_bytes = (12 + align4(cmdline.len()))
        + (12 + align4(8))
        + (12 + align4(8));
    let struct_end = struct_off + struct_size;
    let new_struct_size = struct_size + prop_bytes;
    let new_strings_size = strings_size + extra_len;
    let new_strings_off = if strings_off >= struct_end {
        strings_off + prop_bytes
    } else {
        strings_off
    };
    let new_total_size = new_strings_off + new_strings_size;
    if new_total_size > MAX_FDT_SIZE {
        return Err("patched FDT too large");
    }

    // --- 6. Build the output at fdt_dst (reading from `work`) ---
    let out = core::slice::from_raw_parts_mut(fdt_dst, MAX_FDT_SIZE);

    // 6a. Copy everything before /chosen's content.
    out[..chosen_content].copy_from_slice(&work[..chosen_content]);
    let mut wp = chosen_content;

    // 6b. Write the three new properties.
    wp = write_prop(out, wp, noff_bootargs, cmdline);

    let is_be = initrd_start.to_be_bytes();
    wp = write_prop(out, wp, noff_initrd_start, &is_be);

    let ie_be = initrd_end.to_be_bytes();
    wp = write_prop(out, wp, noff_initrd_end, &ie_be);

    // 6c. Copy the rest of the struct block.
    let remaining = struct_end - chosen_content;
    out[wp..wp + remaining].copy_from_slice(&work[chosen_content..struct_end]);
    wp += remaining;

    // 6d. Preserve any gap between struct end and strings start.
    if strings_off > struct_end {
        let gap = strings_off - struct_end;
        out[wp..wp + gap].copy_from_slice(&work[struct_end..strings_off]);
        wp += gap;
    }

    // 6e. Copy original strings, then append new strings.
    out[wp..wp + strings_size].copy_from_slice(&work[strings_off..strings_off + strings_size]);
    wp += strings_size;
    if extra_len > 0 {
        out[wp..wp + extra_len].copy_from_slice(&extra_strings[..extra_len]);
        wp += extra_len;
    }

    // --- 7. Patch the header ---
    put_be32(out, 4, wp as u32);
    put_be32(out, 12, new_strings_off as u32);
    put_be32(out, 32, new_strings_size as u32);
    put_be32(out, 36, new_struct_size as u32);

    Ok(wp)
}
