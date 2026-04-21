// SPDX-License-Identifier: Apache-2.0
// Copyright © 2019 Intel Corporation
// Copyright (C) 2025-2026 The UKIEFI Authors

use core::cell::RefCell;

use crate::virtio::{Error as VirtioError, VirtioTransport};

const QUEUE_SIZE: usize = 16;

#[repr(C)]
#[repr(align(16))]
#[derive(Default)]
/// A virtio queue entry descriptor
struct Desc {
    addr: u64,
    length: u32,
    flags: u16,
    next: u16,
}

#[repr(C)]
#[repr(align(2))]
#[derive(Default)]
/// The virtio available ring
struct AvailRing {
    flags: u16,
    idx: u16,
    ring: [u16; QUEUE_SIZE],
}

#[repr(C)]
#[repr(align(4))]
#[derive(Default)]
/// The virtio used ring
struct UsedRing {
    flags: u16,
    idx: u16,
    ring: [UsedElem; QUEUE_SIZE],
}

#[repr(C)]
#[derive(Default)]
/// A single element in the used ring
struct UsedElem {
    id: u32,
    len: u32,
}

#[repr(C)]
#[repr(align(64))]
/// Device driver for virtio block over any transport
pub struct VirtioBlockDevice<'a> {
    transport: &'a mut dyn VirtioTransport,
    state: RefCell<DriverState>,
    read_only: bool,
}

#[repr(C)]
#[repr(align(64))]
#[derive(Default)]
struct DriverState {
    descriptors: [Desc; QUEUE_SIZE],
    avail: AvailRing,
    used: UsedRing,
    next_head: usize,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    BlockIO,
    NoDataBuf,
    InvalidDataBufSize,

    BlockNotSupported,
}

#[repr(C)]
/// Header used for virtio block requests
struct BlockRequestHeader {
    request: u32,
    reserved: u32,
    sector: u64,
}

#[repr(C)]
/// Footer used for virtio block requests
struct BlockRequestFooter {
    status: u8,
}

const SECTOR_SIZE: usize = 512;

#[repr(C)]
#[derive(Clone)]
pub struct SectorBuf([u8; SECTOR_SIZE]);

impl SectorBuf {
    pub const fn new() -> Self {
        Self([0_u8; SECTOR_SIZE])
    }

    #[inline]
    pub const fn len() -> usize {
        SECTOR_SIZE
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    pub fn as_mut_bytes(&mut self) -> &mut [u8] {
        &mut self.0
    }
}

pub trait SectorRead {
    /// Read a single sector (512 bytes) from the block device. `data` must be
    /// exactly 512 bytes long.
    fn read(&self, sector: u64, data: &mut [u8]) -> Result<(), Error>;

    /// Read multiple contiguous sectors into `data`. `data.len()` must be a
    /// multiple of [`SectorBuf::len`].
    fn read_contiguous(&self, start_sector: u64, data: &mut [u8]) -> Result<(), Error>;

    /// Total number of 512-byte sectors on the device.
    fn capacity_sectors(&self) -> u64;
}

pub trait SectorWrite {
    /// Write a single sector (512 bytes) from the block device. `data` must be
    /// exactly 512 bytes long.
    fn write(&self, sector: u64, data: &mut [u8]) -> Result<(), Error>;
    fn flush(&self) -> Result<(), Error>;
}

#[derive(PartialEq, Eq, Copy, Clone)]
enum RequestType {
    Read = 0,
    Write = 1,
    Flush = 4,
}

impl<'a> VirtioBlockDevice<'a> {
    pub fn new(transport: &'a mut dyn VirtioTransport) -> VirtioBlockDevice<'a> {
        VirtioBlockDevice {
            transport,
            state: RefCell::new(DriverState::default()),
            read_only: false,
        }
    }

    pub fn init(&mut self) -> Result<(), VirtioError> {
        const VIRTIO_SUBSYSTEM_BLOCK: u32 = 0x2;
        const VIRTIO_F_VERSION_1: u64 = 1 << 32;
        const VIRTIO_BLK_F_RO: u64 = 1 << 5;

        const VIRTIO_STATUS_RESET: u32 = 0;
        const VIRTIO_STATUS_ACKNOWLEDGE: u32 = 1;
        const VIRTIO_STATUS_DRIVER: u32 = 2;
        const VIRTIO_STATUS_FEATURES_OK: u32 = 8;
        const VIRTIO_STATUS_DRIVER_OK: u32 = 4;
        const VIRTIO_STATUS_FAILED: u32 = 128;

        // Initialise the transport
        self.transport.init(VIRTIO_SUBSYSTEM_BLOCK)?;

        // Reset device
        self.transport.set_status(VIRTIO_STATUS_RESET);

        // Acknowledge
        self.transport.add_status(VIRTIO_STATUS_ACKNOWLEDGE);

        // And advertise driver
        self.transport.add_status(VIRTIO_STATUS_DRIVER);

        // Request device features
        let device_features = self.transport.get_features();

        if device_features & VIRTIO_F_VERSION_1 != VIRTIO_F_VERSION_1 {
            log::warn!("virtio-blk: device only supports legacy interface");
            self.transport.add_status(VIRTIO_STATUS_FAILED);
            return Err(VirtioError::LegacyOnly);
        }

        // Detect if device is read-only
        self.read_only = (device_features & VIRTIO_BLK_F_RO) == VIRTIO_BLK_F_RO;

        // Don't support any advanced features for now
        let supported_features = VIRTIO_F_VERSION_1 | VIRTIO_BLK_F_RO;

        // Report driver features
        self.transport
            .set_features(device_features & supported_features);

        self.transport.add_status(VIRTIO_STATUS_FEATURES_OK);
        if self.transport.get_status() & VIRTIO_STATUS_FEATURES_OK != VIRTIO_STATUS_FEATURES_OK {
            log::warn!("virtio-blk: feature negotiation failed");
            self.transport.add_status(VIRTIO_STATUS_FAILED);
            return Err(VirtioError::FeatureNegotiationFailed);
        }

        // Program queues
        self.transport.set_queue(0);

        let max_queue = self.transport.get_queue_max_size();

        // Hardcoded queue size to QUEUE_SIZE at the moment
        if max_queue < QUEUE_SIZE as u16 {
            log::warn!("virtio-blk: device max queue size {max_queue} < {QUEUE_SIZE}");
            self.transport.add_status(VIRTIO_STATUS_FAILED);
            return Err(VirtioError::QueueTooSmall);
        }
        self.transport.set_queue_size(QUEUE_SIZE as u16);

        // Update all queue parts
        let state = self.state.borrow_mut();
        let addr = state.descriptors.as_ptr() as u64;
        self.transport.set_descriptors_address(addr);

        let addr = (&state.avail as *const _) as u64;
        self.transport.set_avail_ring(addr);

        let addr = (&state.used as *const _) as u64;
        self.transport.set_used_ring(addr);

        // Confirm queue
        self.transport.set_queue_enable();

        // Report driver ready
        self.transport.add_status(VIRTIO_STATUS_DRIVER_OK);

        log::trace!("virtio-blk ready, read_only={}", self.read_only);
        Ok(())
    }

    // Number of sectors that this device holds
    pub fn get_capacity(&self) -> u64 {
        u64::from(self.transport.read_device_config(0))
            | u64::from(self.transport.read_device_config(4)) << 32
    }

    /// Read multiple contiguous sectors into a buffer. `data.len()` must be
    /// a multiple of SECTOR_SIZE.
    pub fn read_contiguous(&self, start_sector: u64, data: &mut [u8]) -> Result<(), Error> {
        if data.is_empty() || data.len() % SECTOR_SIZE != 0 {
            return Err(Error::InvalidDataBufSize);
        }

        const VIRTQ_DESC_F_NEXT: u16 = 1;
        const VIRTQ_DESC_F_WRITE: u16 = 2;
        const VIRTIO_BLK_S_OK: u8 = 0;

        let header = BlockRequestHeader {
            request: RequestType::Read as u32,
            reserved: 0,
            sector: start_sector,
        };

        let footer = BlockRequestFooter { status: 0 };

        let mut state = self.state.borrow_mut();

        let header_idx = state.next_head;
        let data_idx = (header_idx + 1) % QUEUE_SIZE;
        let status_idx = (data_idx + 1) % QUEUE_SIZE;

        // Header descriptor
        state.descriptors[header_idx].addr = (&header as *const _) as u64;
        state.descriptors[header_idx].length = core::mem::size_of::<BlockRequestHeader>() as u32;
        state.descriptors[header_idx].flags = VIRTQ_DESC_F_NEXT;
        state.descriptors[header_idx].next = data_idx as u16;

        // Data descriptor - covers all sectors at once
        state.descriptors[data_idx].addr = data.as_ptr() as u64;
        state.descriptors[data_idx].length = data.len() as u32;
        state.descriptors[data_idx].flags = VIRTQ_DESC_F_NEXT | VIRTQ_DESC_F_WRITE;
        state.descriptors[data_idx].next = status_idx as u16;

        // Status descriptor
        state.descriptors[status_idx].addr = (&footer as *const _) as u64;
        state.descriptors[status_idx].length = core::mem::size_of::<BlockRequestFooter>() as u32;
        state.descriptors[status_idx].flags = VIRTQ_DESC_F_WRITE;
        state.descriptors[status_idx].next = 0;

        let avail_index = state.avail.idx;
        state.avail.ring[(avail_index % QUEUE_SIZE as u16) as usize] = header_idx as u16;
        core::sync::atomic::fence(core::sync::atomic::Ordering::Acquire);
        state.avail.idx = state.avail.idx.wrapping_add(1);
        state.next_head = (status_idx + 1) % QUEUE_SIZE;

        self.transport.notify_queue(0);

        // SAFETY: Used ring was set up during virtqueue initialization
        while unsafe { core::ptr::read_volatile(&state.used.idx) } != state.avail.idx {
            core::sync::atomic::fence(core::sync::atomic::Ordering::Acquire);
        }

        if footer.status == VIRTIO_BLK_S_OK {
            Ok(())
        } else {
            log::warn!(
                "virtio-blk: multi-sector read error status={:#x} at sector {start_sector}",
                footer.status
            );
            Err(Error::BlockIO)
        }
    }

    fn request(
        &self,
        sector: u64,
        data: Option<&mut [u8]>,
        request: RequestType,
    ) -> Result<(), Error> {
        const VIRTQ_DESC_F_NEXT: u16 = 1;
        const VIRTQ_DESC_F_WRITE: u16 = 2;

        const VIRTIO_BLK_S_OK: u8 = 0;
        const VIRTIO_BLK_S_IOERR: u8 = 1;
        const VIRTIO_BLK_S_UNSUPP: u8 = 2;

        let header = BlockRequestHeader {
            request: request as u32,
            reserved: 0,
            sector,
        };

        let footer = BlockRequestFooter { status: 0 };

        let mut state = self.state.borrow_mut();

        let next_head = state.next_head;
        let header_idx = next_head;
        let mut next_idx = (header_idx + 1) % QUEUE_SIZE;

        // Header descriptor
        let d = &mut state.descriptors[header_idx];
        d.addr = (&header as *const _) as u64;
        d.length = core::mem::size_of::<BlockRequestHeader>() as u32;
        d.flags = VIRTQ_DESC_F_NEXT;

        if request != RequestType::Flush {
            // Data descriptor (read/write only)
            let data_idx = next_idx;
            next_idx = (data_idx + 1) % QUEUE_SIZE;
            let d = &mut state.descriptors[data_idx];
            match data {
                None => {
                    return Err(Error::NoDataBuf);
                }
                Some(data) => {
                    if data.len() != SectorBuf::len() {
                        return Err(Error::InvalidDataBufSize);
                    }
                    d.addr = data.as_ptr() as u64;
                    d.length = SectorBuf::len() as u32;
                }
            }
            d.flags = VIRTQ_DESC_F_NEXT
                | if request == RequestType::Read {
                    VIRTQ_DESC_F_WRITE
                } else {
                    0
                };
            d.next = next_idx as u16;
            state.descriptors[header_idx].next = data_idx as u16;
        } else {
            state.descriptors[header_idx].next = next_idx as u16;
        }

        // Status descriptor
        let status_idx = next_idx;
        let d = &mut state.descriptors[status_idx];
        d.addr = (&footer as *const _) as u64;
        d.length = core::mem::size_of::<BlockRequestFooter>() as u32;
        d.flags = VIRTQ_DESC_F_WRITE;
        d.next = 0;

        // Update ring to point to head of chain
        let avail_index = state.avail.idx;
        state.avail.ring[(avail_index % QUEUE_SIZE as u16) as usize] = header_idx as u16;
        core::sync::atomic::fence(core::sync::atomic::Ordering::Acquire);

        state.avail.idx = state.avail.idx.wrapping_add(1);

        // Next free descriptor to use
        state.next_head = (status_idx + 1) % QUEUE_SIZE;

        // Notify queue has been updated
        self.transport.notify_queue(0);

        // Check for the completion of the request
        // SAFETY: Used ring address was set up during virtqueue initialization and points to device-shared memory.
        while unsafe { core::ptr::read_volatile(&state.used.idx) } != state.avail.idx {
            core::sync::atomic::fence(core::sync::atomic::Ordering::Acquire);
        }

        match footer.status {
            VIRTIO_BLK_S_OK => Ok(()),
            VIRTIO_BLK_S_IOERR => {
                log::warn!("virtio-blk: I/O error on sector {sector}");
                Err(Error::BlockIO)
            }
            VIRTIO_BLK_S_UNSUPP => {
                log::warn!("virtio-blk: unsupported request on sector {sector}");
                Err(Error::BlockNotSupported)
            }
            status => {
                log::warn!("virtio-blk: unknown status {status:#x} on sector {sector}");
                Err(Error::BlockNotSupported)
            }
        }
    }
}

impl<'a> SectorRead for VirtioBlockDevice<'a> {
    fn read(&self, sector: u64, data: &mut [u8]) -> Result<(), Error> {
        self.request(sector, Some(data), RequestType::Read)
    }

    fn read_contiguous(&self, start_sector: u64, data: &mut [u8]) -> Result<(), Error> {
        VirtioBlockDevice::read_contiguous(self, start_sector, data)
    }

    fn capacity_sectors(&self) -> u64 {
        self.get_capacity()
    }
}

impl<'a> SectorWrite for VirtioBlockDevice<'a> {
    fn write(&self, sector: u64, data: &mut [u8]) -> Result<(), Error> {
        if self.read_only {
            return Err(Error::BlockNotSupported);
        }
        self.request(sector, Some(data), RequestType::Write)
    }

    fn flush(&self) -> Result<(), Error> {
        if self.read_only {
            return Err(Error::BlockNotSupported);
        }
        self.request(0, None, RequestType::Flush)
    }
}
