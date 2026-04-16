// SPDX-License-Identifier: Apache-2.0
// Copyright © 2019 Intel Corporation
// Copyright (C) 2025-2026 The UKIEFI Authors

use crate::block::{Error as BlockError, SectorBuf, SectorRead};

#[repr(C, packed)]
/// GPT header
struct Header {
    signature: u64,
    _revision: u32,
    _header_size: u32,
    _header_crc: u32,
    _reserved: u32,
    _current_lba: u64,
    _backup_lba: u64,
    first_usable_lba: u64,
    _last_usable_lba: u64,
    _disk_guid: [u8; 16],
    first_part_lba: u64,
    part_count: u32,
    _part_entry_size: u32,
    _part_crc: u32,
}

#[repr(C, packed)]
#[derive(Clone, Copy, Default)]
pub struct PartitionEntry {
    pub type_guid: [u8; 16],
    pub guid: [u8; 16],
    pub first_lba: u64,
    pub last_lba: u64,
    _flags: u64,
    _partition_name: [u32; 18],
}

impl PartitionEntry {
    pub fn is_efi_partition(&self) -> bool {
        // GUID is C12A7328-F81F-11D2-BA4B-00A0C93EC93B in mixed-endian
        // 0-3, 4-5, 6-7 are LE, 8-19, and 10-15 are BE
        self.type_guid
            == [
                0x28, 0x73, 0x2a, 0xc1, // LE C12A7328
                0x1f, 0xf8, // LE F81F
                0xd2, 0x11, // LE 11D2
                0xba, 0x4b, // BE BA4B
                0x00, 0xa0, 0xc9, 0x3e, 0xc9, 0x3b, // BE 00A0C93EC93B
            ]
    }
}

#[derive(Debug)]
pub enum Error {
    #[allow(dead_code)]
    Block(BlockError),
    HeaderNotFound,
    ViolatesSpecification,
    ExceededPartitionCount,
    NoEFIPartition,
}

pub fn get_partitions(r: &dyn SectorRead, parts_out: &mut [PartitionEntry]) -> Result<u32, Error> {
    let mut data = SectorBuf::new();
    match r.read(1, data.as_mut_bytes()) {
        Ok(_) => {}
        Err(e) => {
            log::warn!("GPT: read sector 1 failed: {e:?}");
            return Err(Error::Block(e));
        }
    };

    let h =
        // SAFETY: Buffer is a full 512-byte sector; Header is repr(C, packed) matching the GPT on-disk format.
        unsafe { &*(data.as_bytes().as_ptr() as *const Header) };

    // GPT magic constant
    if h.signature != 0x5452_4150_2049_4645u64 {
        log::warn!("GPT: invalid signature (not a GPT disk)");
        return Err(Error::HeaderNotFound);
    }

    let first_usable_lba = h.first_usable_lba;
    if first_usable_lba < 34 {
        log::warn!("GPT: first_usable_lba ({first_usable_lba}) < 34, violates spec");
        return Err(Error::ViolatesSpecification);
    }

    let part_count = h.part_count;
    let mut checked_part_count = 0;

    let first_part_lba = h.first_part_lba;

    let mut current_part = 0u32;

    for lba in first_part_lba..first_usable_lba {
        match r.read(lba, data.as_mut_bytes()) {
            Ok(_) => {}
            Err(e) => {
                log::warn!("GPT: read partition entry LBA {lba} failed: {e:?}");
                return Err(Error::Block(e));
            }
        }

        let entries_per_sector =
            crate::block::SectorBuf::len() / core::mem::size_of::<PartitionEntry>();
        let parts =
            // SAFETY: Buffer is a full sector and PartitionEntry is repr(C, packed) matching GPT partition entries.
            unsafe {
                core::slice::from_raw_parts(
                    data.as_bytes().as_ptr() as *const PartitionEntry,
                    entries_per_sector,
                )
            };

        for p in parts {
            if p.guid == [0; 16] {
                continue;
            }
            if current_part as usize >= parts_out.len() {
                return Err(Error::ExceededPartitionCount);
            }
            parts_out[current_part as usize] = *p;
            current_part += 1;
        }

        checked_part_count += entries_per_sector as u32;
        if checked_part_count >= part_count {
            break;
        }
    }

    Ok(current_part)
}

/// Find EFI partition
pub fn find_efi_partition(r: &dyn SectorRead) -> Result<(u64, u64), Error> {
    // Assume no more than 16 partitions on the disk
    let mut parts = [PartitionEntry::default(); 16];

    let part_count = get_partitions(r, &mut parts)? as usize;

    for p in parts[..part_count].iter() {
        if p.is_efi_partition() {
            return Ok((p.first_lba, p.last_lba));
        }
    }

    log::warn!("GPT: no EFI system partition found");
    Err(Error::NoEFIPartition)
}
