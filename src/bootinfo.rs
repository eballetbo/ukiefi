// SPDX-License-Identifier: Apache-2.0
// Copyright (C) 2022 Akira Moroo
// Copyright (C) 2025-2026 The UKIEFI Authors

use crate::layout::MemoryDescriptor;

// Common data needed for all boot paths
pub trait Info {
    // Name of this boot protocol
    fn name(&self) -> &str;
    // Starting address of the Root System Descriptor Pointer
    fn rsdp_addr(&self) -> Option<u64> {
        None
    }
    // Address/size of FDT used for booting
    fn fdt_reservation(&self) -> Option<MemoryEntry> {
        None
    }

    // Methods to access the Memory map
    fn num_entries(&self) -> usize;
    fn entry(&self, idx: usize) -> MemoryEntry;
    // Where to load kernel
    fn kernel_load_addr(&self) -> u64;
    // Reference to memory layout
    fn memory_layout(&self) -> &'static [MemoryDescriptor];
    // MMIO address space that can be used for PCI BARs if needed
    fn pci_bar_memory(&self) -> Option<MemoryEntry> {
        None
    }
}

#[derive(Clone, Copy)]
pub struct MemoryEntry {
    pub addr: u64,
    pub size: u64,
    pub entry_type: EntryType,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum EntryType {
    Ram,
    Reserved,
}
