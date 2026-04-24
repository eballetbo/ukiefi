// SPDX-License-Identifier: Apache-2.0
// Copyright © 2019 Intel Corporation
// Copyright (C) 2025-2026 The UKIEFI Authors

use core::ffi::c_void;

use r_efi::{
    efi::{self, Status},
    protocols::{
        block_io::{Media, Protocol as BlockIoProtocol},
        device_path::{HardDriveMedia, Protocol as DevicePathProtocol},
        partition_info::Protocol as PartitionInfoProtocol,
    },
};

use crate::{
    block::{SectorBuf, SectorRead, SectorWrite},
    part::{get_partitions, PartitionEntry},
};

const MAX_READ_CHUNK: usize = 32 * 1024 * 1024;

#[allow(dead_code)]
#[repr(C, packed)]
pub struct ControllerDevicePathProtocol {
    pub device_path: DevicePathProtocol,
    pub controller: u32,
}

#[repr(C)]
pub struct BlockWrapper<'a> {
    hw: super::HandleWrapper,
    block: &'a dyn SectorRead,
    writer: Option<&'a dyn SectorWrite>,
    media: Media,
    pub proto: BlockIoProtocol,
    pub partition_info: Option<PartitionInfoProtocol>,
    // The ordering of these paths are very important, along with the C
    // representation as the device path "flows" from the first.
    pub controller_path: ControllerDevicePathProtocol,
    pub disk_paths: [HardDriveMedia; 2],
    start_lba: u64,
}

pub struct BlockWrappers<'a> {
    pub wrappers: [*mut BlockWrapper<'a>; 16],
    pub count: usize,
}

pub extern "efiapi" fn reset(_: *mut BlockIoProtocol, _: efi::Boolean) -> Status {
    Status::UNSUPPORTED
}

pub extern "efiapi" fn read_blocks(
    proto: *mut BlockIoProtocol,
    _: u32,
    start: u64,
    size: usize,
    buffer: *mut c_void,
) -> Status {
    let wrapper = container_of!(proto, BlockWrapper, proto);
    let wrapper = unsafe { &*wrapper };

    let block_size = wrapper.media.block_size as usize;
    if block_size == 0 || size % block_size != 0 {
        return Status::INVALID_PARAMETER;
    }
    let mut bytes_read = 0;
    let mut current_lba = wrapper.start_lba + start;
    let mut region = crate::mem::MemoryRegion::new(buffer as u64, size as u64);

    while bytes_read < size {
        let current_chunk = core::cmp::min(MAX_READ_CHUNK, size - bytes_read);
        let blocks_to_read = current_chunk / block_size;
        let chunk_bytes = blocks_to_read * block_size;

        let data = region.as_mut_slice(bytes_read as u64, chunk_bytes as u64);
        match SectorRead::read_contiguous(wrapper.block, current_lba, data) {
            Ok(()) => {}
            Err(_) => {
                return Status::DEVICE_ERROR;
            }
        }

        current_lba += blocks_to_read as u64;
        bytes_read += chunk_bytes;
    }

    Status::SUCCESS
}

pub extern "efiapi" fn write_blocks(
    proto: *mut BlockIoProtocol,
    _: u32,
    start: u64,
    size: usize,
    buffer: *mut c_void,
) -> Status {
    let wrapper = container_of!(proto, BlockWrapper, proto);
    let wrapper = unsafe { &*wrapper };

    let writer = match wrapper.writer {
        Some(w) => w,
        None => return Status::UNSUPPORTED,
    };

    let block_size = wrapper.media.block_size as usize;
    if block_size == 0 || size % block_size != 0 {
        return Status::INVALID_PARAMETER;
    }

    let sector_size = SectorBuf::len();
    let total_sectors = size / sector_size;
    let region = crate::mem::MemoryRegion::new(buffer as u64, size as u64);

    for i in 0..total_sectors {
        let offset = (i * sector_size) as u64;
        let mut sector_buf = SectorBuf::new();
        sector_buf
            .as_mut_bytes()
            .copy_from_slice(region.as_slice(offset, sector_size as u64));

        let lba = wrapper.start_lba + start + i as u64;
        if writer.write(lba, sector_buf.as_mut_bytes()).is_err() {
            return Status::DEVICE_ERROR;
        }
    }

    Status::SUCCESS
}

pub extern "efiapi" fn flush_blocks(proto: *mut BlockIoProtocol) -> Status {
    let wrapper = container_of!(proto, BlockWrapper, proto);
    let wrapper = unsafe { &*wrapper };

    match wrapper.writer {
        Some(w) => match w.flush() {
            Ok(()) => Status::SUCCESS,
            Err(_) => Status::DEVICE_ERROR,
        },
        None => Status::SUCCESS,
    }
}

impl<'a> BlockWrapper<'a> {
    pub fn new(
        block: &'a dyn SectorRead,
        writer: Option<&'a dyn SectorWrite>,
        partition_number: u32,
        start_lba: u64,
        last_lba: u64,
        part_entry: Option<crate::part::PartitionEntry>,
    ) -> *mut BlockWrapper<'a> {
        let last_block = if partition_number == 0 {
            block.capacity_sectors().saturating_sub(1)
        } else {
            last_lba - start_lba
        };

        let (status, new_address) = super::ALLOCATOR
            .borrow_mut()
            .allocate_pool(efi::LOADER_DATA, core::mem::size_of::<BlockWrapper>());
        assert!(status == Status::SUCCESS);

        let bw = new_address as *mut BlockWrapper;

        unsafe {
            *bw = BlockWrapper {
                hw: super::HandleWrapper {
                    handle_type: super::HandleType::Block,
                },
                block,
                writer,
                media: Media {
                    media_id: 0,
                    removable_media: false,
                    media_present: true,
                    logical_partition: partition_number > 0,
                    read_only: false,
                    write_caching: false,
                    block_size: SectorBuf::len() as u32,
                    io_align: 0,
                    last_block,
                    lowest_aligned_lba: 0,
                    logical_blocks_per_physical_block: 1,
                    optimal_transfer_length_granularity: 1,
                },
                proto: BlockIoProtocol {
                    revision: 0x0001_0000, // EFI_BLOCK_IO_PROTOCOL_REVISION
                    media: core::ptr::null(),
                    reset,
                    read_blocks,
                    write_blocks,
                    flush_blocks,
                },
                partition_info: if let Some(p) = part_entry {
                    let mut info_bytes = [0u8; 128];
                    core::ptr::copy_nonoverlapping(
                        &p as *const _ as *const u8,
                        info_bytes.as_mut_ptr(),
                        128,
                    );
                    Some(PartitionInfoProtocol {
                        revision: 0x0001000, // 0x1000 due to UEFI Spec typo
                        partition_type: 2, // TYPE_GPT
                        system: if p.is_efi_partition() { 1 } else { 0 },
                        reserved: [0; 7],
                        info: info_bytes,
                    })
                } else {
                    None
                },
                start_lba,
                controller_path: ControllerDevicePathProtocol {
                    device_path: DevicePathProtocol {
                        r#type: 1,
                        sub_type: 5,
                        length: [8, 0],
                    },
                    controller: 0,
                },
                // full disk vs partition
                disk_paths: if partition_number == 0 {
                    [
                        HardDriveMedia {
                            header: DevicePathProtocol {
                                r#type: r_efi::protocols::device_path::TYPE_END,
                                sub_type: 0xff, // End of full path
                                length: [4, 0],
                            },
                            partition_number: 0,
                            partition_format: 0x0,
                            partition_start: 0,
                            partition_size: 0,
                            partition_signature: [0; 16],
                            signature_type: 0,
                        },
                        HardDriveMedia {
                            header: DevicePathProtocol {
                                r#type: r_efi::protocols::device_path::TYPE_END,
                                sub_type: 0xff, // End of full path
                                length: [4, 0],
                            },
                            partition_number: 0,
                            partition_format: 0x0,
                            partition_start: 0,
                            partition_size: 0,
                            partition_signature: [0; 16],
                            signature_type: 0,
                        },
                    ]
                } else {
                    [
                        HardDriveMedia {
                            header: DevicePathProtocol {
                                r#type: r_efi::protocols::device_path::TYPE_MEDIA,
                                sub_type: 1,
                                length: [42, 0],
                            },
                            partition_number,
                            partition_format: 0x02, // GPT
                            partition_start: start_lba,
                            partition_size: last_lba - start_lba + 1,
                            partition_signature: part_entry.unwrap().guid,
                            signature_type: 0x02,
                        },
                        HardDriveMedia {
                            header: DevicePathProtocol {
                                r#type: r_efi::protocols::device_path::TYPE_END,
                                sub_type: 0xff, // End of full path
                                length: [4, 0],
                            },
                            partition_number: 0,
                            partition_format: 0x0,
                            partition_start: 0,
                            partition_size: 0,
                            partition_signature: [0; 16],
                            signature_type: 0,
                        },
                    ]
                },
            };

            (*bw).proto.media = &(*bw).media;
        }
        bw
    }
}

pub fn populate_block_wrappers<'a>(
    wrappers: &mut BlockWrappers<'a>,
    block: &'a dyn SectorRead,
    writer: Option<&'a dyn SectorWrite>,
) -> Option<u32> {
    let mut parts = [PartitionEntry::default(); 16];

    wrappers.wrappers[0] = BlockWrapper::new(block, writer, 0, 0, 0, None);

    let mut efi_part_id = None;
    let part_count = match get_partitions(block, &mut parts) {
        Ok(count) => count,
        Err(e) => {
            log::error!("Failed to read partition table: {e:?}");
            wrappers.count = 1;
            return None;
        }
    };
    for i in 0..part_count {
        let p = parts[i as usize];
        log::trace!("Partition {}: type GUID {:02X?}", i + 1, p.type_guid);
        wrappers.wrappers[i as usize + 1] = BlockWrapper::new(
            block,
            writer,
            i + 1,
            p.first_lba,
            p.last_lba,
            Some(p),
        );
        if p.is_efi_partition() {
            efi_part_id = Some(i + 1);
        }
    }
    wrappers.count = part_count as usize + 1;
    efi_part_id
}
