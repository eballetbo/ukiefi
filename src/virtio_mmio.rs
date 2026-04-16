// SPDX-License-Identifier: Apache-2.0
// Copyright (C) 2025-2026 The UKIEFI Authors

//! Virtio transport over MMIO (virtio-mmio), as defined in the virtio spec
//! section 4.2.  Used on platforms that expose virtio devices as memory-mapped
//! regions (e.g. QEMU `-device virtio-blk-device` or QNX Hypervisor
//! `vdev virtio-blk loc …`).

use crate::mem::MemoryRegion;
use crate::virtio::{Error as VirtioError, VirtioTransport};

// Register offsets (virtio-mmio v2, non-legacy)
const MAGIC_VALUE: u64 = 0x000;
const VERSION: u64 = 0x004;
const DEVICE_ID: u64 = 0x008;
const DEVICE_FEATURES: u64 = 0x010;
const DEVICE_FEATURES_SEL: u64 = 0x014;
const DRIVER_FEATURES: u64 = 0x020;
const DRIVER_FEATURES_SEL: u64 = 0x024;
const QUEUE_SEL: u64 = 0x030;
const QUEUE_NUM_MAX: u64 = 0x034;
const QUEUE_NUM: u64 = 0x038;
const QUEUE_READY: u64 = 0x044;
const QUEUE_NOTIFY: u64 = 0x050;
#[allow(dead_code)]
const INTERRUPT_ACK: u64 = 0x064;
const STATUS: u64 = 0x070;
const QUEUE_DESC_LOW: u64 = 0x080;
const QUEUE_DESC_HIGH: u64 = 0x084;
const QUEUE_AVAIL_LOW: u64 = 0x090;
const QUEUE_AVAIL_HIGH: u64 = 0x094;
const QUEUE_USED_LOW: u64 = 0x0a0;
const QUEUE_USED_HIGH: u64 = 0x0a4;
const CONFIG: u64 = 0x100;

#[allow(dead_code)]
const VIRTIO_MMIO_MAGIC: u32 = 0x7472_6976; // "virt"

pub struct VirtioMmioTransport {
    region: MemoryRegion,
}

impl VirtioMmioTransport {
    pub fn new(base: u64, size: u64) -> Self {
        Self {
            region: MemoryRegion::new(base, size),
        }
    }
}

impl VirtioTransport for VirtioMmioTransport {
    fn init(&mut self, device_type: u32) -> Result<(), VirtioError> {
        let magic = self.region.io_read_u32(MAGIC_VALUE);
        if magic != VIRTIO_MMIO_MAGIC {
            log::warn!("virtio-mmio: bad magic {magic:#x} (expected {VIRTIO_MMIO_MAGIC:#x})");
            return Err(VirtioError::UnsupportedDevice);
        }

        let version = self.region.io_read_u32(VERSION);
        if version != 2 {
            log::warn!("virtio-mmio: version {version} not supported (need 2)");
            return Err(VirtioError::LegacyOnly);
        }

        let dev_id = self.region.io_read_u32(DEVICE_ID);
        if dev_id != device_type {
            log::warn!("virtio-mmio: device type {dev_id} != expected {device_type}");
            return Err(VirtioError::UnsupportedDevice);
        }

        Ok(())
    }

    fn get_status(&self) -> u32 {
        self.region.io_read_u32(STATUS)
    }

    fn set_status(&self, value: u32) {
        self.region.io_write_u32(STATUS, value);
    }

    fn add_status(&self, value: u32) {
        self.set_status(self.get_status() | value);
    }

    fn reset(&self) {
        self.set_status(0);
    }

    fn get_features(&self) -> u64 {
        self.region.io_write_u32(DEVICE_FEATURES_SEL, 0);
        let lo = self.region.io_read_u32(DEVICE_FEATURES);
        self.region.io_write_u32(DEVICE_FEATURES_SEL, 1);
        let hi = self.region.io_read_u32(DEVICE_FEATURES);
        u64::from(lo) | (u64::from(hi) << 32)
    }

    fn set_features(&self, features: u64) {
        self.region.io_write_u32(DRIVER_FEATURES_SEL, 0);
        self.region.io_write_u32(DRIVER_FEATURES, features as u32);
        self.region.io_write_u32(DRIVER_FEATURES_SEL, 1);
        self.region.io_write_u32(DRIVER_FEATURES, (features >> 32) as u32);
    }

    fn set_queue(&self, queue: u16) {
        self.region.io_write_u32(QUEUE_SEL, u32::from(queue));
    }

    fn get_queue_max_size(&self) -> u16 {
        self.region.io_read_u32(QUEUE_NUM_MAX) as u16
    }

    fn set_queue_size(&self, queue_size: u16) {
        self.region.io_write_u32(QUEUE_NUM, u32::from(queue_size));
    }

    fn set_descriptors_address(&self, addr: u64) {
        self.region.io_write_u32(QUEUE_DESC_LOW, addr as u32);
        self.region.io_write_u32(QUEUE_DESC_HIGH, (addr >> 32) as u32);
    }

    fn set_avail_ring(&self, addr: u64) {
        self.region.io_write_u32(QUEUE_AVAIL_LOW, addr as u32);
        self.region.io_write_u32(QUEUE_AVAIL_HIGH, (addr >> 32) as u32);
    }

    fn set_used_ring(&self, addr: u64) {
        self.region.io_write_u32(QUEUE_USED_LOW, addr as u32);
        self.region.io_write_u32(QUEUE_USED_HIGH, (addr >> 32) as u32);
    }

    fn set_queue_enable(&self) {
        self.region.io_write_u32(QUEUE_READY, 1);
    }

    fn notify_queue(&self, queue: u16) {
        self.region.io_write_u32(QUEUE_NOTIFY, u32::from(queue));
    }

    fn read_device_config(&self, offset: u64) -> u32 {
        self.region.io_read_u32(CONFIG + offset)
    }
}
