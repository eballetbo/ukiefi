// SPDX-License-Identifier: Apache-2.0
// Copyright © 2019 Intel Corporation
// Copyright (C) 2025-2026 The UKIEFI Authors

use core::cell::RefCell;

use crate::{
    block::{Error as BlockError, SectorBuf, SectorRead},
};

#[repr(C, packed)]
struct Header {
    _magic: [u8; 3],
    _identifier: [u8; 8],
    bytes_per_sector: u16,
    sectors_per_cluster: u8,
    reserved_sectors: u16,
    fat_count: u8,
    root_dir_count: u16,
    legacy_sectors: u16,
    _media_type: u8,
    legacy_sectors_per_fat: u16,
    _sectors_per_track: u16,
    _head_count: u16,
    _hidden_sectors: u32,
    sectors: u32,
}

#[repr(C, packed)]
struct Fat32Header {
    _header: Header,
    sectors_per_fat: u32,
    _flags: u16,
    _version: u16,
    root_cluster: u32,
    _fsinfo_sector: u16,
    _backup_boot_sector: u16,
    _reserved: [u8; 12],
    _drive_no: u8,
    _nt_flags: u8,
    _signature: u8,
    _serial: u32,
    _volume: [u8; 11],
    _id: [u8; 8],
}

#[repr(C, packed)]
struct FatDirectory {
    name: [u8; 11],
    flags: u8,
    _unused1: [u8; 8],
    cluster_high: u16,
    _unused2: [u8; 4],
    cluster_low: u16,
    size: u32,
}

#[repr(C, packed)]
struct FatLongNameEntry {
    seq: u8,
    name: [u16; 5],
    _attr: u8,
    r#_type: u8,
    _checksum: u8,
    name2: [u16; 6],
    _cluster: u16,
    name3: [u16; 2],
}

pub struct DirectoryEntry {
    name: [u8; 11],
    long_name: [u8; 255],
    file_type: FileType,
    size: u32,
    cluster: u32,
}

impl Default for DirectoryEntry {
    fn default() -> Self {
        DirectoryEntry {
            name: [0; 11],
            long_name: [0; 255],
            file_type: FileType::File,
            size: 0,
            cluster: 0,
        }
    }
}



#[derive(Debug, PartialEq, Eq)]
enum FatType {
    Unknown,
    FAT12,
    FAT16,
    FAT32,
}

pub struct Filesystem<'a> {
    device: &'a dyn SectorRead,
    start: u64,
    last: u64,
    bytes_per_sector: u32,
    sectors: u32,
    fat_type: FatType,
    clusters: u32,
    sectors_per_fat: u32,
    sectors_per_cluster: u32,
    fat_count: u32,
    root_dir_sectors: u32,
    first_fat_sector: u32,
    first_data_sector: u32,
    data_sector_count: u32,
    #[allow(unused)]
    data_cluster_count: u32,
    root_cluster: u32, // FAT32 only
    fat_cache: RefCell<(u32, SectorBuf)>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Block(BlockError),
    Unsupported,
    NotFound,
    EndOfFile,
    InvalidOffset,
    NodeTypeMismatch,
}

#[derive(Debug, PartialEq, Eq)]
enum FileType {
    File,
    Directory,
}

pub enum Node<'a> {
    File(File<'a>),
    Directory(Directory<'a>),
}

impl<'a> From<File<'a>> for Node<'a> {
    fn from(from: File<'a>) -> Node<'a> {
        Node::File(from)
    }
}

impl<'a> From<Directory<'a>> for Node<'a> {
    fn from(from: Directory<'a>) -> Node<'a> {
        Node::Directory(from)
    }
}

impl<'a> TryFrom<Node<'a>> for File<'a> {
    type Error = Error;

    fn try_from(from: Node<'a>) -> Result<Self, Self::Error> {
        match from {
            Node::File(f) => Ok(f),
            _ => Err(Self::Error::NodeTypeMismatch),
        }
    }
}

impl<'a> TryFrom<Node<'a>> for Directory<'a> {
    type Error = Error;

    fn try_from(from: Node<'a>) -> Result<Self, Self::Error> {
        match from {
            Node::Directory(d) => Ok(d),
            _ => Err(Self::Error::NodeTypeMismatch),
        }
    }
}

pub struct File<'a> {
    filesystem: &'a Filesystem<'a>,
    start_cluster: u32,
    active_cluster: u32,
    sector_offset: u64,
    size: u32,
    position: u32,
}

#[derive(Clone)]
pub struct Directory<'a> {
    filesystem: &'a Filesystem<'a>,
    cluster: Option<u32>,
    first_sector: u32,
    sector: u32,
    offset: usize,
    sector_cache: Option<(u32, SectorBuf)>,
}

fn ucs2_to_ascii(input: &[u16]) -> [u8; 255] {
    let mut output: [u8; 255] = [0; 255];
    let mut i: usize = 0;
    while i < output.len() {
        output[i] = (input[i] & 0xffu16) as u8;
        if output[i] == 0 {
            break;
        }
        i += 1;
    }
    output
}

pub fn is_absolute_path(path: &str) -> bool {
    if path.starts_with('/') || path.starts_with('\\') {
        return true;
    }
    false
}

fn name_to_str(input: &str, output: &mut [u8]) {
    let pat: &[_] = &[' ', '\0'];
    let input = input.trim_matches(pat);
    let len = crate::common::ascii_length(input);
    assert!(len <= output.len());
    if input == "." || input == ".." || len > 12 {
        output[..len].clone_from_slice(input.as_bytes());
        return;
    }

    let mut i = 0;
    for b in output.iter_mut() {
        *b = match input.as_bytes()[i] {
            b'\0' => break,
            b' ' => {
                i = 8;
                b'.'
            }
            c => {
                i += 1;
                c
            }
        };
        if i >= len {
            break;
        }
    }

    // If name is exactly 11 characters long then ensure separator is correctly added
    if (output[10] >= b'a' && output[10] <= b'z' || output[10] >= b'A' && output[10] <= b'Z')
        && output[7] != b' '
        && output[7] != b'.'
    {
        output[11] = output[10];
        output[10] = output[9];
        output[9] = output[8];
        output[8] = b'.';
    }
}

impl<'a> Read for Node<'a> {
    fn read(&mut self, data: &mut [u8]) -> Result<u32, Error> {
        match self {
            Self::File(file) => file.read(data),
            Self::Directory(_) => Err(Error::Unsupported),
        }
    }
    fn seek(&mut self, position: u32) -> Result<(), Error> {
        match self {
            Self::File(file) => file.seek(position),
            Self::Directory(directory) => directory.seek(position),
        }
    }
    fn get_size(&self) -> u32 {
        match self {
            Self::File(file) => file.get_size(),
            Self::Directory(_) => SectorBuf::len() as u32,
        }
    }
}

impl<'a> Directory<'a> {
    fn read_next(&mut self, data: &mut [u8]) -> Result<(), Error> {
        assert_eq!(data.len(), SectorBuf::len());

        let sector = if self.cluster.is_some() {
            if self.sector >= self.filesystem.sectors_per_cluster {
                match self.filesystem.next_cluster(self.cluster.unwrap()) {
                    Ok(new_cluster) => {
                        self.cluster = Some(new_cluster);
                        self.sector = 0;
                        self.offset = 0;
                    }
                    Err(e) => {
                        return Err(e);
                    }
                }
            }
            self.sector
                + self
                    .filesystem
                    .first_sector_of_cluster(self.cluster.unwrap())
        } else {
            self.sector
        };

        if let Some((cached, buf)) = &self.sector_cache {
            if *cached == sector {
                data.copy_from_slice(buf.as_bytes());
                return Ok(());
            }
        }

        match self.filesystem.read(u64::from(sector), data) {
            Ok(_) => {}
            Err(e) => return Err(Error::Block(e)),
        }
        let mut buf = SectorBuf::new();
        buf.as_mut_bytes().copy_from_slice(data);
        self.sector_cache = Some((sector, buf));

        Ok(())
    }

    // Checks if there are any other entries.
    pub fn has_next(&mut self) -> Result<bool, Error> {
        let mut data = SectorBuf::new();

        match self.read_next(data.as_mut_bytes()) {
            Ok(_) => {}
            Err(e) => {
                return Err(e);
            }
        };

        let dirs: &[FatDirectory] =
            // SAFETY: Buffer is sector-aligned and large enough; struct layout matches the on-disk FAT directory format.
            unsafe {
                core::slice::from_raw_parts(
                    data.as_bytes().as_ptr() as *const FatDirectory,
                    SectorBuf::len() / 32,
                )
            };

        let d = &dirs[self.offset];

        // Last entry
        if d.name[0] == 0x0 {
            return Ok(false);
        }

        Ok(true)
    }

    // Returns and then increments to point to the next one, may return EndOfFile if
    // this is the last entry
    pub fn next_entry(&mut self) -> Result<DirectoryEntry, Error> {
        let mut long_entry = [0u16; 260];
        loop {
            let mut data = SectorBuf::new();

            match self.read_next(data.as_mut_bytes()) {
                Ok(_) => {}
                Err(e) => {
                    return Err(e);
                }
            };

            let num_dirs = SectorBuf::len() / 32;

            let dirs: &[FatDirectory] =
                // SAFETY: Buffer is sector-aligned and large enough; struct layout matches the on-disk FAT directory format.
                unsafe {
                    core::slice::from_raw_parts(
                        data.as_bytes().as_ptr() as *const FatDirectory,
                        num_dirs,
                    )
                };

            let lfns: &[FatLongNameEntry] =
                // SAFETY: Buffer is sector-aligned and large enough; struct layout matches the on-disk FAT directory format.
                unsafe {
                    core::slice::from_raw_parts(
                        data.as_bytes().as_ptr() as *const FatLongNameEntry,
                        num_dirs,
                    )
                };

            for i in self.offset..dirs.len() {
                let d = &dirs[i];
                // Last entry
                if d.name[0] == 0x0 {
                    return Err(Error::EndOfFile);
                }
                // Directory unused
                if d.name[0] == 0xe5 {
                    continue;
                }
                // LFN entry
                if d.flags == 0x0f {
                    // DOS starts sequences as 1. LFN entries come in reverse order before
                    // actual entry so populate the slice using the sequence.
                    let raw_seq = (lfns[i].seq & 0x1f) as usize;
                    if raw_seq == 0 || raw_seq * 13 > long_entry.len() {
                        continue;
                    }
                    let lfn_seq = raw_seq - 1;
                    let lfn_block = &mut long_entry[lfn_seq * 13..(lfn_seq + 1) * 13];

                    // Need explicit copy to avoid borrowing packed structure
                    let name = lfns[i].name;
                    let s = &mut lfn_block[0..5];
                    s.copy_from_slice(&name);

                    let name2 = lfns[i].name2;
                    let s = &mut lfn_block[5..11];
                    s.copy_from_slice(&name2);

                    let name3 = lfns[i].name3;
                    let s = &mut lfn_block[11..13];
                    s.copy_from_slice(&name3);

                    continue;
                }

                let entry = DirectoryEntry {
                    name: d.name,
                    file_type: if d.flags & 0x10 == 0x10 {
                        FileType::Directory
                    } else {
                        FileType::File
                    },
                    cluster: (u32::from(d.cluster_high)) << 16 | u32::from(d.cluster_low),
                    size: d.size,
                    long_name: ucs2_to_ascii(&long_entry[..]),
                };

                self.offset = i + 1;
                if self.offset >= num_dirs {
                    self.sector += (self.offset / num_dirs) as u32;
                    self.offset %= num_dirs;
                }
                return Ok(entry);
            }
            self.sector += 1;
            self.offset = 0;
        }
    }

    pub fn next_node(&mut self) -> Result<(Node<'_>, [u8; 12]), Error> {
        let de = self.next_entry()?;
        let mut name = [0_u8; 12];
        let de_name = core::str::from_utf8(&de.name).unwrap_or("????????.???");
        name_to_str(de_name, &mut name);

        match de.file_type {
            FileType::Directory => Ok((
                self.filesystem.get_directory(de.cluster).unwrap().into(),
                name,
            )),
            FileType::File => Ok((
                self.filesystem
                    .get_file(de.cluster, de.size)
                    .unwrap()
                    .into(),
                name,
            )),
        }
    }

    pub fn open(&self, path: &str) -> Result<Node<'_>, Error> {
        let root = self.filesystem.root().unwrap();
        let dir = if is_absolute_path(path) { &root } else { self };
        self.filesystem.open_from(dir, path)
    }

    pub fn seek(&mut self, offset: u32) -> Result<(), Error> {
        if offset != 0 {
            return Err(Error::Unsupported);
        }
        self.sector = self.first_sector;
        self.offset = 0;
        Ok(())
    }
}

pub trait Read {
    fn read(&mut self, data: &mut [u8]) -> Result<u32, Error>;
    fn seek(&mut self, offset: u32) -> Result<(), Error>;
    fn get_size(&self) -> u32;
}

impl<'a> Read for File<'a> {
    fn read(&mut self, data: &mut [u8]) -> Result<u32, Error> {
        assert_eq!(data.len(), SectorBuf::len());

        if self.position >= self.size {
            return Err(Error::EndOfFile);
        }

        if self.sector_offset == u64::from(self.filesystem.sectors_per_cluster) {
            match self.filesystem.next_cluster(self.active_cluster) {
                Err(e) => {
                    return Err(e);
                }
                Ok(cluster) => {
                    self.active_cluster = cluster;
                    self.sector_offset = 0;
                }
            }
        }

        let cluster_start = self.filesystem.first_sector_of_cluster(self.active_cluster);

        match self
            .filesystem
            .read(u64::from(cluster_start) + self.sector_offset, data)
        {
            Err(e) => Err(Error::Block(e)),
            Ok(()) => {
                self.sector_offset += 1;
                let sector_size = SectorBuf::len() as u32;
                if (self.position + sector_size) > self.size {
                    let bytes_read = self.size - self.position;
                    self.position = self.size;
                    Ok(bytes_read)
                } else {
                    self.position += sector_size;
                    Ok(sector_size)
                }
            }
        }
    }

    fn seek(&mut self, position: u32) -> Result<(), Error> {
        let sector_size = SectorBuf::len() as u32;
        if position % sector_size != 0 {
            return Err(Error::InvalidOffset);
        }

        if position >= self.size {
            return Err(Error::EndOfFile);
        }

        // Beyond, reset to zero and come back
        if position < self.position {
            self.position = 0;
            self.sector_offset = 0;
            self.active_cluster = self.start_cluster;
        }

        // Like read but without reading, follow cluster chain if we reach end of
        // cluster
        while self.position != position {
            if self.sector_offset == u64::from(self.filesystem.sectors_per_cluster) {
                match self.filesystem.next_cluster(self.active_cluster) {
                    Err(e) => {
                        return Err(e);
                    }
                    Ok(cluster) => {
                        self.active_cluster = cluster;
                        self.sector_offset = 0;
                    }
                }
            }

            self.sector_offset += 1;
            self.position += sector_size;
        }

        Ok(())
    }
    fn get_size(&self) -> u32 {
        self.size
    }
}

impl<'a> SectorRead for Filesystem<'a> {
    fn read(&self, sector: u64, data: &mut [u8]) -> Result<(), crate::block::Error> {
        if self.start + sector > self.last {
            log::warn!("FAT: sector {} past partition end (start={}, last={})", sector, self.start, self.last);
            Err(crate::block::Error::BlockIO)
        } else {
            self.device.read(self.start + sector, data)
        }
    }

    fn read_contiguous(&self, start_sector: u64, data: &mut [u8]) -> Result<(), crate::block::Error> {
        let sector_len = SectorBuf::len();
        if data.is_empty() || data.len() % sector_len != 0 {
            return Err(crate::block::Error::InvalidDataBufSize);
        }
        let n = (data.len() / sector_len) as u64;
        let end_sector = start_sector + n - 1;
        if self.start + start_sector > self.last || self.start + end_sector > self.last {
            log::warn!(
                "FAT: sector range {}..={} past partition end (start={}, last={})",
                start_sector,
                end_sector,
                self.start,
                self.last
            );
            Err(crate::block::Error::BlockIO)
        } else {
            SectorRead::read_contiguous(self.device, self.start + start_sector, data)
        }
    }

    fn capacity_sectors(&self) -> u64 {
        self.last - self.start + 1
    }
}

// Do a case-insensitive match on the name with the 8.3 format that you get from
// FAT. In the FAT directory entry the "." isn't stored and any gaps are padded
// with " ".
fn compare_short_name(name: &str, de: &DirectoryEntry) -> bool {
    let name = name.trim_matches(char::from(0));
    // 8.3 (plus 1 for the separator)
    if crate::common::ascii_length(name) > 12 {
        return false;
    }

    let mut i = 0;
    for a in name.as_bytes().iter() {
        // Handle cases which are 11 long but not 8.3 (e.g "loader.conf")
        if i == 11 {
            return false;
        }

        if *a == b'\0' {
            break;
        }

        // Jump to the extension
        if *a == b'.' {
            i = 8;
            continue;
        }

        let b = de.name[i];
        if !a.eq_ignore_ascii_case(&b) {
            return false;
        }

        i += 1;
    }
    while i < 11 {
        if de.name[i] != b' ' {
            return false;
        }
        i += 1;
    }
    true
}

fn compare_name(name: &str, de: &DirectoryEntry) -> bool {
    if compare_short_name(name, de) {
        return true;
    }
    let nlen = name.len();
    nlen < de.long_name.len()
        && de.long_name[..nlen] == *name.as_bytes()
        && de.long_name[nlen] == 0
}

impl<'a> Filesystem<'a> {
    pub fn new(device: &'a dyn SectorRead, start: u64, last: u64) -> Filesystem<'a> {
        Filesystem {
            device,
            start,
            last,
            bytes_per_sector: 0,
            sectors: 0,
            fat_type: FatType::Unknown,
            clusters: 0,
            sectors_per_fat: 0,
            sectors_per_cluster: 0,
            fat_count: 0,
            root_dir_sectors: 0,
            first_fat_sector: 0,
            first_data_sector: 0,
            data_sector_count: 0,
            data_cluster_count: 0,
            root_cluster: 0,
            fat_cache: RefCell::new((u32::MAX, SectorBuf::new())),
        }
    }

    fn read_fat_sector(&self, sector: u32) -> Result<core::cell::Ref<'_, (u32, SectorBuf)>, Error> {
        {
            let cache = self.fat_cache.borrow();
            if cache.0 == sector {
                return Ok(cache);
            }
        }
        let mut cache = self.fat_cache.borrow_mut();
        match self.read(u64::from(sector), cache.1.as_mut_bytes()) {
            Ok(_) => {}
            Err(e) => return Err(Error::Block(e)),
        }
        cache.0 = sector;
        drop(cache);
        Ok(self.fat_cache.borrow())
    }

    pub fn init(&mut self) -> Result<(), Error> {
        const FAT12_MAX: u32 = 0xff5;
        const FAT16_MAX: u32 = 0xfff5;

        let mut data = SectorBuf::new();
        match self.read(0, data.as_mut_bytes()) {
            Ok(_) => {}
            Err(e) => {
                log::warn!("FAT: read boot sector failed: {e:?}");
                return Err(Error::Block(e));
            }
        };

        let h =
            // SAFETY: Buffer contains a full sector; struct layout matches the FAT BPB on-disk format.
            unsafe { &*(data.as_bytes().as_ptr() as *const Header) };

        self.bytes_per_sector = u32::from(h.bytes_per_sector);
        self.fat_count = u32::from(h.fat_count);
        self.sectors_per_cluster = u32::from(h.sectors_per_cluster);
        self.root_dir_sectors = (u32::from(h.root_dir_count * 32)).div_ceil(self.bytes_per_sector);

        self.sectors_per_fat = if h.legacy_sectors_per_fat == 0 {
            let h32 =
                // SAFETY: Buffer contains a full sector; struct layout matches the FAT BPB on-disk format.
                unsafe { &*(data.as_bytes().as_ptr() as *const Fat32Header) };
            h32.sectors_per_fat
        } else {
            u32::from(h.legacy_sectors_per_fat)
        };

        self.sectors = if h.legacy_sectors == 0 {
            h.sectors
        } else {
            u32::from(h.legacy_sectors)
        };

        self.first_fat_sector = u32::from(h.reserved_sectors);
        self.first_data_sector =
            self.first_fat_sector + (self.fat_count * self.sectors_per_fat) + self.root_dir_sectors;
        self.data_sector_count = self.sectors - self.first_data_sector;
        self.data_cluster_count = self.data_sector_count / self.bytes_per_sector;

        self.clusters = self.data_sector_count / u32::from(h.sectors_per_cluster);

        self.fat_type = if self.clusters < FAT12_MAX {
            FatType::FAT12
        } else if self.clusters < FAT16_MAX {
            FatType::FAT16
        } else {
            FatType::FAT32
        };

        if self.fat_type == FatType::FAT32 {
            let h32 =
                // SAFETY: Buffer contains a full sector; struct layout matches the FAT BPB on-disk format.
                unsafe { &*(data.as_bytes().as_ptr() as *const Fat32Header) };
            self.root_cluster = h32.root_cluster;
        }

        log::trace!("FAT: detected {:?}, clusters={}, sectors_per_cluster={}",
            self.fat_type, self.clusters, self.sectors_per_cluster);
        Ok(())
    }

    fn next_cluster(&self, cluster: u32) -> Result<u32, Error> {
        match self.fat_type {
            FatType::FAT12 => {
                let fat_offset = cluster + (cluster / 2); // equivalent of x 1.5
                let fat_sector = self.first_fat_sector + (fat_offset / self.bytes_per_sector);
                let offset = fat_offset % self.bytes_per_sector;

                let (lower_data, upper_data) = {
                    let cache_ref = self.read_fat_sector(fat_sector)?;
                    let b = cache_ref.1.as_bytes();
                    let lower_data = b[offset as usize] as u16;
                    if offset < (SectorBuf::len() - 1) as u32 {
                        (lower_data, b[offset as usize + 1] as u16)
                    } else {
                        core::mem::drop(cache_ref);
                        let mut data2 = SectorBuf::new();
                        match self.read(u64::from(fat_sector) + 1, data2.as_mut_bytes()) {
                            Ok(_) => {}
                            Err(e) => return Err(Error::Block(e)),
                        }
                        (lower_data, data2.as_bytes()[0] as u16)
                    }
                };

                let next_cluster_raw = lower_data | (upper_data << 8);

                let next_cluster = if cluster % 2 == 0 {
                    next_cluster_raw & 0xfff
                } else {
                    next_cluster_raw >> 4
                };
                if next_cluster >= 0xff8 {
                    Err(Error::EndOfFile)
                } else {
                    Ok(u32::from(next_cluster))
                }
            }
            FatType::FAT16 => {
                let fat_offset = cluster * 2;
                let fat_sector = self.first_fat_sector + (fat_offset / self.bytes_per_sector);
                let offset = (fat_offset % self.bytes_per_sector) as usize;

                let next_cluster = {
                    let cache_ref = self.read_fat_sector(fat_sector)?;
                    let bytes = cache_ref.1.as_bytes();
                    let lo = bytes[offset];
                    if offset + 1 < bytes.len() {
                        u16::from_le_bytes([lo, bytes[offset + 1]])
                    } else {
                        core::mem::drop(cache_ref);
                        let mut data2 = SectorBuf::new();
                        match self.read(u64::from(fat_sector + 1), data2.as_mut_bytes()) {
                            Ok(_) => {}
                            Err(e) => return Err(Error::Block(e)),
                        }
                        u16::from_le_bytes([lo, data2.as_bytes()[0]])
                    }
                };

                if next_cluster >= 0xfff8 {
                    Err(Error::EndOfFile)
                } else {
                    Ok(u32::from(next_cluster))
                }
            }
            FatType::FAT32 => {
                let fat_offset = cluster * 4;
                let fat_sector = self.first_fat_sector + (fat_offset / self.bytes_per_sector);
                let offset = (fat_offset % self.bytes_per_sector) as usize;
                let sector_len = SectorBuf::len();

                let next_cluster = {
                    let cache_ref = self.read_fat_sector(fat_sector)?;
                    let bytes = cache_ref.1.as_bytes();
                    let mut raw = [0u8; 4];
                    let avail = core::cmp::min(4, sector_len - offset);
                    raw[..avail].copy_from_slice(&bytes[offset..offset + avail]);
                    if avail < 4 {
                        core::mem::drop(cache_ref);
                        let mut data2 = SectorBuf::new();
                        match self.read(u64::from(fat_sector + 1), data2.as_mut_bytes()) {
                            Ok(_) => {}
                            Err(e) => return Err(Error::Block(e)),
                        }
                        raw[avail..].copy_from_slice(&data2.as_bytes()[..4 - avail]);
                    }
                    u32::from_le_bytes(raw) & 0x0fff_ffff
                };
                if next_cluster >= 0x0fff_fff8 {
                    Err(Error::EndOfFile)
                } else {
                    Ok(next_cluster)
                }
            }

            _ => Err(Error::Unsupported),
        }
    }

    fn first_sector_of_cluster(&self, cluster: u32) -> u32 {
        debug_assert!(cluster >= 2, "invalid cluster number: {cluster}");
        ((cluster.saturating_sub(2)) * self.sectors_per_cluster) + self.first_data_sector
    }

    pub fn root(&self) -> Result<Directory<'_>, Error> {
        match self.fat_type {
            FatType::FAT12 | FatType::FAT16 => {
                let root_directory_start = self.first_data_sector - self.root_dir_sectors;
                Ok(Directory {
                    filesystem: self,
                    cluster: None,
                    first_sector: root_directory_start,
                    sector: root_directory_start,
                    offset: 0,
                    sector_cache: None,
                })
            }
            FatType::FAT32 => Ok(Directory {
                filesystem: self,
                cluster: Some(self.root_cluster),
                first_sector: 0,
                sector: 0,
                offset: 0,
                sector_cache: None,
            }),
            _ => Err(Error::Unsupported),
        }
    }

    fn get_file(&self, cluster: u32, size: u32) -> Result<File<'_>, Error> {
        Ok(File {
            filesystem: self,
            start_cluster: cluster,
            active_cluster: cluster,
            sector_offset: 0,
            size,
            position: 0,
        })
    }

    fn get_directory(&self, cluster: u32) -> Result<Directory<'_>, Error> {
        Ok(Directory {
            filesystem: self,
            cluster: Some(cluster),
            first_sector: 0,
            sector: 0,
            offset: 0,
            sector_cache: None,
        })
    }

    pub fn open(&self, path: &str) -> Result<Node<'_>, Error> {
        // path must be absolute path
        assert!(is_absolute_path(path));
        self.open_from(&self.root().unwrap(), path)
    }

    fn open_from(&self, from: &Directory, path: &str) -> Result<Node<'_>, Error> {
        let len = crate::common::ascii_length(path);
        assert!(len < 256);
        let mut p = [0_u8; 256];
        let mut residual = if !is_absolute_path(path) {
            p[0] = b'/';
            p[1..1 + len].clone_from_slice(&path.as_bytes()[..len]);
            core::str::from_utf8(&p).unwrap()
        } else {
            path
        };

        let mut current_dir = from.clone();
        loop {
            current_dir.seek(0)?;

            // sub is the directory or file name
            // residual is what is left
            let sub = match &residual[1..]
                .find('/')
                .or_else(|| (residual[1..]).find('\\'))
            {
                None => {
                    let sub = &residual[1..];
                    residual = "";
                    sub
                }
                Some(x) => {
                    // +1 due to above find working on substring
                    let sub = &residual[1..=*x];
                    residual = &residual[(*x + 1)..];
                    sub
                }
            };

            if sub.is_empty() {
                return Err(Error::NotFound);
            }

            loop {
                match current_dir.next_entry() {
                    Err(Error::EndOfFile) => return Err(Error::NotFound),
                    Err(e) => return Err(e),
                    Ok(de) => {
                        if compare_name(sub, &de) {
                            match de.file_type {
                                FileType::Directory => {
                                    if residual.is_empty() {
                                        return Ok(self.get_directory(de.cluster).unwrap().into());
                                    }
                                    current_dir = self.get_directory(de.cluster).unwrap();
                                    break;
                                }
                                FileType::File => {
                                    return Ok(self.get_file(de.cluster, de.size).unwrap().into())
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
