// SPDX-License-Identifier: Apache-2.0
// Copyright © 2019 Intel Corporation
// Copyright (C) 2025-2026 The UKIEFI Authors

use crate::{block::SectorBuf, mem::MemoryRegion};

pub const DOS_MAGIC: u16 = 0x5A4D;
pub const PE_SIGNATURE: u32 = 0x0000_4550;
pub const E_LFANEW_OFFSET: usize = 0x3C;
pub const SECTION_HEADER_SIZE: usize = 40;

pub struct Loader<'a> {
    file: &'a mut dyn crate::fat::Read,
    num_sections: u16,
    image_base: u64,
    image_size: u32,
}

#[derive(Debug)]
pub enum Error {
    FileError,
    InvalidExecutable,
}

#[repr(C, packed)]
pub struct Section {
    pub name: [u8; 8],
    pub virt_size: u32,
    pub virt_address: u32,
    pub raw_size: u32,
    pub raw_offset: u32,
    pub _unused: [u8; 16],
}

impl<'a> Loader<'a> {
    const MACHINE_TYPE: u16 = 0xaa64;
    const OPTIONAL_HEADER_MAGIC: u16 = 0x20b; // PE32+

    pub fn new(file: &'a mut dyn crate::fat::Read) -> Loader<'a> {
        Loader {
            file,
            num_sections: 0,
            image_base: 0,
            image_size: 0,
        }
    }

    pub fn load(&mut self, load_addr: u64) -> Result<(u64, u64, u64), Error> {
        const HEADER_SIZE: usize = 1024;
        let mut data = [0_u8; HEADER_SIZE];
        assert!(data.len() % 512 == 0);

        let mut buf = SectorBuf::new();
        match self.file.read(buf.as_mut_bytes()) {
            Ok(_) => {}
            Err(_) => return Err(Error::FileError),
        }
        let sector_size = SectorBuf::len();
        if data.len() <= sector_size {
            data.copy_from_slice(&buf.as_bytes()[..HEADER_SIZE]);
        } else if data.len() == sector_size * 2 {
            // The sector size is 512
            data[..sector_size].copy_from_slice(buf.as_bytes());
            match self.file.read(buf.as_mut_bytes()) {
                Ok(_) => {
                    data[sector_size..].copy_from_slice(buf.as_bytes());
                }
                Err(_) => return Err(Error::FileError),
            }
        } else {
            // Unsupported sector size
            return Err(Error::FileError);
        }

        let dos_region = MemoryRegion::from_bytes(&data);

        if dos_region.read_u16(0) != DOS_MAGIC {
            log::warn!("PE: invalid DOS magic");
            return Err(Error::InvalidExecutable);
        }

        let pe_header_offset = dos_region.read_u32(E_LFANEW_OFFSET as u64);

        if pe_header_offset >= sector_size as u32 {
            log::warn!("PE: e_lfanew ({pe_header_offset:#x}) out of range");
            return Err(Error::InvalidExecutable);
        }

        let pe_region = MemoryRegion::from_bytes(&data[pe_header_offset as usize..]);

        if pe_region.read_u32(0) != PE_SIGNATURE {
            log::warn!("PE: invalid PE signature");
            return Err(Error::InvalidExecutable);
        }

        let machine = pe_region.read_u16(4);
        if machine != Self::MACHINE_TYPE {
            log::warn!("PE: unsupported machine type {machine:#x} (expected {:#x})", Self::MACHINE_TYPE);
            return Err(Error::InvalidExecutable);
        }

        self.num_sections = pe_region.read_u16(6);

        let optional_header_size = pe_region.read_u16(20);
        let optional_region = MemoryRegion::from_bytes(&data[(24 + pe_header_offset) as usize..]);

        if optional_region.read_u16(0) != Self::OPTIONAL_HEADER_MAGIC {
            log::warn!("PE: invalid optional header magic");
            return Err(Error::InvalidExecutable);
        }

        let entry_point = optional_region.read_u32(16);

        self.image_base = optional_region.read_u64(24);
        let address = if self.image_base != 0 {
            // The image has desired load address
            self.image_base
        } else {
            load_addr
        };
        self.image_size = optional_region.read_u32(56);
        let size_of_headers = optional_region.read_u32(60);

        let sections_offset =
            (24 + pe_header_offset + u32::from(optional_header_size)) as usize;
        let sections_needed = self.num_sections as usize * core::mem::size_of::<Section>();
        if sections_offset + sections_needed > data.len() {
            log::warn!("PE: section table extends past header buffer");
            return Err(Error::InvalidExecutable);
        }
        let sections = &data[sections_offset..];
        let sections: &[Section] =
            // SAFETY: Bounds checked above; Section is repr(C, packed) matching PE section headers.
            unsafe {
                core::slice::from_raw_parts(
                    sections.as_ptr() as *const Section,
                    self.num_sections as usize,
                )
            };

        let image_info = (
            address + u64::from(entry_point),
            address,
            u64::from(self.image_size),
        );

        let mut loaded_region = MemoryRegion::new(address, u64::from(self.image_size));

        // Copy the already-read header bytes first, then read only the remainder
        let already_read = core::cmp::min(data.len(), size_of_headers as usize);
        loaded_region
            .as_mut_slice(0, already_read as u64)
            .copy_from_slice(&data[..already_read]);

        if (size_of_headers as usize) > already_read {
            match self.file.seek(already_read as u32) {
                Ok(_) => {}
                Err(_) => return Err(Error::FileError),
            }
            let mut header_offset = already_read as u64;
            while header_offset < u64::from(size_of_headers) {
                match self
                    .file
                    .read(loaded_region.as_mut_slice(header_offset, sector_size as u64))
                {
                    Ok(_) => {}
                    Err(_) => {
                        return Err(Error::FileError);
                    }
                }
                header_offset += sector_size as u64;
            }
        }

        for section in sections {
            let zero_slice: &mut [u8] = loaded_region.as_mut_slice(
                u64::from(section.virt_address),
                u64::from(section.virt_size),
            );
            zero_slice.fill(0);

            let raw_offset = section.raw_offset;
            if raw_offset % sector_size as u32 != 0 {
                log::warn!("PE: skipping section at raw_offset {raw_offset:#x} (not sector-aligned)");
                continue;
            }

            match self.file.seek(section.raw_offset) {
                Ok(_) => {}
                Err(_) => return Err(Error::FileError),
            }

            let mut section_data = SectorBuf::new();

            let mut section_offset = 0;
            let section_size = core::cmp::min(section.raw_size, section.virt_size);
            while section_offset < section_size {
                let remaining_bytes =
                    core::cmp::min(section_size - section_offset, sector_size as u32);
                match self.file.read(section_data.as_mut_bytes()) {
                    Ok(_) => {}
                    Err(_) => {
                        return Err(Error::FileError);
                    }
                }

                let l: &mut [u8] = loaded_region.as_mut_slice(
                    u64::from(section.virt_address + section_offset),
                    u64::from(remaining_bytes),
                );
                l.copy_from_slice(&section_data.as_bytes()[0..remaining_bytes as usize]);
                section_offset += remaining_bytes;
            }
        }

        let base_diff = address as i64 - self.image_base as i64;

        let num_data_dirs = optional_region.read_u32(108);
        if num_data_dirs < 5 {
            // No base relocation table entry
            return Ok(image_info);
        }
        let reloc_dir_virt_addr = optional_region.read_u32(152);
        let reloc_dir_size = optional_region.read_u32(156);
        if reloc_dir_virt_addr == 0 || reloc_dir_size == 0 {
            // No base relocation table available
            return Ok(image_info);
        }
        for section in sections {
            if section.virt_address == reloc_dir_virt_addr
                && section.raw_offset % sector_size as u32 != 0
            {
                // This section is not loaded
                return Ok(image_info);
            }
        }

        let section_size = reloc_dir_size;
        let l: &mut [u8] =
            loaded_region.as_mut_slice(u64::from(reloc_dir_virt_addr), u64::from(section_size));

        let reloc_region = MemoryRegion::from_bytes(l);

        let mut section_bytes_remaining = section_size;
        let mut offset = 0;
        while section_bytes_remaining > 0 {
            let page_rva = reloc_region.read_u32(offset);
            let block_size = reloc_region.read_u32(offset + 4);
            if block_size < 8 || block_size > section_bytes_remaining {
                break;
            }
            let mut block_offset = 8;
            while block_offset < block_size {
                let entry = reloc_region.read_u16(offset + u64::from(block_offset));

                let entry_type = entry >> 12;
                let entry_offset = entry & 0xfff;

                if entry_type == 10 {
                    let location = u64::from(page_rva + u32::from(entry_offset));
                    let value = loaded_region.read_u64(location);
                    loaded_region.write_u64(location, (value as i64 + base_diff) as u64);
                }

                block_offset += 2;
            }

            section_bytes_remaining -= block_size;
            offset += u64::from(block_size);
        }

        Ok(image_info)
    }
}

