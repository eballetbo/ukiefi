// SPDX-License-Identifier: Apache-2.0
// Copyright (C) 2022 Akira Moroo
// Copyright (C) 2025-2026 The UKIEFI Authors

use fdt::Fdt;

use crate::{
    bootinfo::{EntryType, Info, MemoryEntry},
    layout::MemoryDescriptor,
};

pub struct StartInfo<'a> {
    acpi_rsdp_addr: Option<u64>,
    fdt_entry: MemoryEntry,
    fdt: Fdt<'a>,
    kernel_load_addr: u64,
    memory_layout: &'static [MemoryDescriptor],
    pci_bar_memory: Option<MemoryEntry>,
}

impl StartInfo<'_> {
    pub fn new(
        ptr: *const u8,
        acpi_rsdp_addr: Option<u64>,
        kernel_load_addr: u64,
        memory_layout: &'static [MemoryDescriptor],
        pci_bar_memory: Option<MemoryEntry>,
    ) -> Self {
        use crate::arch::aarch64::layout::map::dram;

        // Relocate the FDT to the reserved slot at dram::FDT_START so it
        // survives PE loading at KERNEL_START.  The loader / hypervisor
        // may place the DTB anywhere in DRAM (e.g. just below the
        // firmware image), which can overlap the PE load area.
        let fdt_dst = dram::FDT_START as *mut u8;
        let fdt_ptr = if ptr != fdt_dst as *const u8 {
            // SAFETY: ptr is a valid FDT from the loader; FDT_START is
            // a reserved 2 MiB region in DRAM that nothing else uses.
            unsafe {
                let tmp = Fdt::from_ptr(ptr).unwrap_or_else(|e| {
                    log::error!("FDT: from_ptr({ptr:p}) failed: {e:?}");
                    panic!("Failed to parse device tree: {e:?}");
                });
                let size = tmp.total_size();
                assert!(
                    size <= dram::FDT_SIZE,
                    "FDT too large ({size:#x}) for reserved slot ({:#x})",
                    dram::FDT_SIZE
                );
                core::ptr::copy_nonoverlapping(ptr, fdt_dst, size);
                log::trace!("FDT relocated from {ptr:p} to {fdt_dst:p} ({size:#x} bytes)");
            }
            fdt_dst as *const u8
        } else {
            ptr
        };

        let fdt =
            // SAFETY: fdt_ptr now points to the reserved FDT region in DRAM.
            unsafe {
                match Fdt::from_ptr(fdt_ptr) {
                    Ok(fdt) => fdt,
                    Err(e) => {
                        log::error!("FDT: from_ptr({fdt_ptr:p}) failed: {e:?}");
                        panic!("Failed to create device tree object: {e:?}");
                    }
                }
            };

        let fdt_entry = MemoryEntry {
            addr: fdt_ptr as u64,
            size: fdt.total_size() as u64,
            entry_type: EntryType::Reserved,
        };

        Self {
            fdt_entry,
            fdt,
            acpi_rsdp_addr,
            kernel_load_addr,
            memory_layout,
            pci_bar_memory,
        }
    }

    pub fn find_compatible_region(&self, with: &[&str]) -> Option<(*const u8, usize)> {
        let node = self.fdt.find_compatible(with)?;
        if let Some(region) = node.reg()?.next() {
            return Some((region.starting_address, region.size?));
        }
        None
    }
}

impl Info for StartInfo<'_> {
    fn name(&self) -> &str {
        "FDT"
    }

    fn rsdp_addr(&self) -> Option<u64> {
        self.acpi_rsdp_addr
    }

    fn fdt_reservation(&self) -> Option<MemoryEntry> {
        Some(self.fdt_entry)
    }



    fn num_entries(&self) -> usize {
        let nodes = self.fdt.find_all_nodes("/memory");
        let regions = nodes.flat_map(|n| n.reg().expect("FDT /memory node missing reg property"));
        regions.count()
    }

    fn entry(&self, idx: usize) -> MemoryEntry {
        let nodes = self.fdt.find_all_nodes("/memory");
        let regions = nodes.flat_map(|n| n.reg().expect("FDT /memory node missing reg property"));
        for (i, region) in regions.enumerate() {
            if i == idx {
                return MemoryEntry {
                    addr: region.starting_address as u64,
                    size: region.size.expect("FDT /memory region missing size") as u64,
                    entry_type: EntryType::Ram,
                };
            }
        }
        log::error!("FDT: no memory entry at index {idx}");
        panic!("No valid memory entry found");
    }

    fn kernel_load_addr(&self) -> u64 {
        self.kernel_load_addr
    }

    fn memory_layout(&self) -> &'static [MemoryDescriptor] {
        self.memory_layout
    }

    fn pci_bar_memory(&self) -> Option<MemoryEntry> {
        self.pci_bar_memory
    }
}
