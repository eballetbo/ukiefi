// SPDX-License-Identifier: Apache-2.0
// Copyright (C) 2022 Akira Moroo
// Copyright (c) 2021-2022 Andre Richter <andre.o.richter@gmail.com>
// Copyright (C) 2025-2026 The UKIEFI Authors

use core::{
    cell::{SyncUnsafeCell, UnsafeCell},
    ops::{Range, RangeInclusive},
};

use crate::layout::{MemoryAttribute, MemoryDescriptor, MemoryLayout};

use super::paging::*;
use super::platform;

extern "Rust" {
    static code_start: UnsafeCell<()>;
    static code_end: UnsafeCell<()>;
    static data_start: UnsafeCell<()>;
    static data_end: UnsafeCell<()>;
    static stack_start: UnsafeCell<()>;
    static stack_end: UnsafeCell<()>;
}

pub mod map {
    use super::platform;

    pub const END: usize = platform::VA_END;

    pub mod mmio {
        use super::platform;
        pub const START: usize = platform::MMIO_START;
        pub const PL011_START: usize = platform::PL011_BASE;
        #[allow(dead_code)]
        pub const PL031_AVAILABLE: bool = platform::PL031_BASE.is_some();
        /// Meaningless when `PL031_AVAILABLE` is false; guarded at call sites.
        pub const PL031_START: usize = match platform::PL031_BASE {
            Some(addr) => addr,
            None => 0,
        };
        pub const END: usize = platform::MMIO_END;
    }

    pub mod dram {
        pub const FDT_SIZE: usize = 0x0020_0000;
        pub const ACPI_SIZE: usize = 0x0020_0000;

        pub const START: usize = super::mmio::END;
        pub const FDT_START: usize = START;
        pub const ACPI_START: usize = FDT_START + FDT_SIZE;
        pub const KERNEL_START: usize = ACPI_START + ACPI_SIZE;
        pub const END: usize = super::END;
    }
}

pub type KernelAddrSpace = AddressSpace<{ map::END }>;

const NUM_MEM_RANGES: usize = 2;

pub static LAYOUT: KernelVirtualLayout<NUM_MEM_RANGES> = KernelVirtualLayout::new(
    map::END - 1,
    [
        TranslationDescriptor {
            name: "Device MMIO",
            virtual_range: RangeInclusive::new(map::mmio::START, map::mmio::END - 1),
            physical_range_translation: Translation::Identity,
            attribute_fields: AttributeFields {
                mem_attributes: MemAttributes::Device,
                acc_perms: AccessPermissions::ReadWrite,
                execute_never: true,
            },
        },
        TranslationDescriptor {
            name: "System Memory",
            virtual_range: RangeInclusive::new(map::dram::START, map::dram::END - 1),
            physical_range_translation: Translation::Identity,
            attribute_fields: AttributeFields {
                mem_attributes: MemAttributes::CacheableDRAM,
                acc_perms: AccessPermissions::ReadWrite, // RWX: kernel/initrd are loaded then executed in-place
                execute_never: false,
            },
        },
    ],
);

pub fn virt_mem_layout() -> &'static KernelVirtualLayout<NUM_MEM_RANGES> {
    &LAYOUT
}

pub fn mmio_range() -> Range<usize> {
    map::mmio::START..map::mmio::END
}

pub fn reserved_range() -> Range<usize> {
    map::dram::START..map::dram::KERNEL_START
}

static CODE_RANGE_CACHE: SyncUnsafeCell<Option<Range<usize>>> = SyncUnsafeCell::new(None);

pub fn code_range() -> Range<usize> {
    // SAFETY: Firmware boot is effectively single-threaded here; linker symbols are fixed after load.
    unsafe {
        let slot = &mut *CODE_RANGE_CACHE.get();
        if slot.is_none() {
            *slot = Some((code_start.get() as usize)..(code_end.get() as usize));
        }
        slot.as_ref().unwrap().clone()
    }
}

pub fn data_range() -> Range<usize> {
    unsafe { (data_start.get() as _)..(data_end.get() as _) }
}

pub fn stack_range() -> Range<usize> {
    unsafe { (stack_start.get() as _)..(stack_end.get() as _) }
}

const NUM_MEM_DESCS: usize = 5;

pub static MEM_LAYOUT: MemoryLayout<NUM_MEM_DESCS> = [
    MemoryDescriptor {
        name: "MMIO",
        range: mmio_range,
        attribute: MemoryAttribute::Mmio,
    },
    MemoryDescriptor {
        name: "Reserved",
        range: reserved_range,
        attribute: MemoryAttribute::Unusable,
    },
    MemoryDescriptor {
        name: "Code",
        range: code_range,
        attribute: MemoryAttribute::Code,
    },
    MemoryDescriptor {
        name: "Data",
        range: data_range,
        attribute: MemoryAttribute::Data,
    },
    MemoryDescriptor {
        name: "Stack",
        range: stack_range,
        attribute: MemoryAttribute::Data,
    },
];
