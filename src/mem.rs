// SPDX-License-Identifier: Apache-2.0
// Copyright © 2019 Intel Corporation
// Copyright (C) 2025-2026 The UKIEFI Authors

#[derive(Default)]
/// Provides a checked way to access memory offsets from a range of raw memory
pub struct MemoryRegion {
    base: u64,
    length: u64,
}

impl MemoryRegion {
    pub const fn new(base: u64, length: u64) -> MemoryRegion {
        MemoryRegion { base, length }
    }

    /// Take a slice and turn it into a region of memory
    pub fn from_bytes(data: &[u8]) -> MemoryRegion {
        MemoryRegion {
            base: data.as_ptr() as u64,
            length: data.len() as u64,
        }
    }

    /// Expose a section of the memory region as a read-only slice
    pub fn as_slice<T>(&self, offset: u64, length: u64) -> &[T] {
        debug_assert!(
            (offset + (length * core::mem::size_of::<T>() as u64)) <= self.length,
            "as_slice OOB: base={:#x} off={:#x} len={length:#x} sizeof={} region={:#x}",
            self.base, offset, core::mem::size_of::<T>(), self.length
        );
        unsafe { core::slice::from_raw_parts((self.base + offset) as *const T, length as usize) }
    }

    /// Expose a section of the memory region as a mutable slice
    pub fn as_mut_slice<T>(&mut self, offset: u64, length: u64) -> &mut [T] {
        debug_assert!(
            (offset + (length * core::mem::size_of::<T>() as u64)) <= self.length,
            "as_mut_slice OOB: base={:#x} off={:#x} len={length:#x} sizeof={} region={:#x}",
            self.base, offset, core::mem::size_of::<T>(), self.length
        );
        unsafe { core::slice::from_raw_parts_mut((self.base + offset) as *mut T, length as usize) }
    }

    /// Read a value from a given offset
    fn read<T>(&self, offset: u64) -> T
    where
        T: Copy + Sized,
    {
        debug_assert!((offset + (core::mem::size_of::<T>() - 1) as u64) < self.length);
        let ptr: *const T = core::ptr::with_exposed_provenance((self.base + offset) as usize);
        unsafe { ptr.read_unaligned() }
    }

    /// Read a single word at a given offset
    pub fn read_u16(&self, offset: u64) -> u16 {
        self.read(offset)
    }

    /// Read a single dword at a given offset
    pub fn read_u32(&self, offset: u64) -> u32 {
        self.read(offset)
    }

    // Read a single qword at a given offset
    pub fn read_u64(&self, offset: u64) -> u64 {
        self.read(offset)
    }

    /// Write a value at the given offset
    pub fn write<T>(&self, offset: u64, value: T)
    where
        T: Sized,
    {
        debug_assert!((offset + (core::mem::size_of::<T>() - 1) as u64) < self.length);
        let ptr: *mut T = core::ptr::with_exposed_provenance_mut((self.base + offset) as usize);
        unsafe { core::ptr::write_unaligned(ptr, value) }
    }

    /// Write a single byte at given offset
    #[allow(dead_code)]
    pub fn write_u8(&self, offset: u64, value: u8) {
        self.write(offset, value)
    }

    /// Write a single qword at given offset
    pub fn write_u64(&self, offset: u64, value: u64) {
        self.write(offset, value)
    }

    /// Read a value at given offset with a mechanism suitable for MMIO
    fn io_read<T>(&self, offset: u64) -> T
    where
        T: Copy + Sized,
    {
        assert!((offset + (core::mem::size_of::<T>() - 1) as u64) < self.length);
        let ptr: *const T = core::ptr::with_exposed_provenance((self.base + offset) as usize);
        unsafe { ptr.read_volatile() }
    }

    /// Read a single byte at given offset with a mechanism suitable for MMIO
    pub fn io_read_u8(&self, offset: u64) -> u8 {
        self.io_read(offset)
    }

    /// Read a single word at given offset with a mechanism suitable for MMIO
    pub fn io_read_u16(&self, offset: u64) -> u16 {
        self.io_read(offset)
    }

    /// Read a single dword at given offset with a mechanism suitable for MMIO
    pub fn io_read_u32(&self, offset: u64) -> u32 {
        self.io_read(offset)
    }

    /// Write a value at given offset using a mechanism suitable for MMIO
    pub fn io_write<T>(&self, offset: u64, value: T)
    where
        T: Sized,
    {
        assert!((offset + (core::mem::size_of::<T>() - 1) as u64) < self.length);
        let ptr: *mut T = core::ptr::with_exposed_provenance_mut((self.base + offset) as usize);
        unsafe { core::ptr::write_volatile(ptr, value) }
    }

    /// Write a single byte at given offset with a mechanism suitable for MMIO
    pub fn io_write_u8(&self, offset: u64, value: u8) {
        self.io_write(offset, value)
    }

    /// Write a single word at given offset with a mechanism suitable for MMIO
    pub fn io_write_u16(&self, offset: u64, value: u16) {
        self.io_write(offset, value)
    }

    /// Write a single dword at given offset with a mechanism suitable for MMIO
    pub fn io_write_u32(&self, offset: u64, value: u32) {
        self.io_write(offset, value)
    }

}
