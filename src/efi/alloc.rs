// SPDX-License-Identifier: Apache-2.0
// Copyright © 2019 Intel Corporation
// Copyright (C) 2025-2026 The UKIEFI Authors

use r_efi::efi::{self, AllocateType, MemoryDescriptor, MemoryType, Status};

#[derive(Copy, Clone)]
struct Allocation {
    in_use: bool,
    next_allocation: Option<usize>,
    descriptor: MemoryDescriptor,
}

const MAX_ALLOCATIONS: usize = 512;

/// Minimum physical address for ALLOCATE_ANY_PAGES to avoid low-memory regions.
const MIN_ANY_PAGES_ADDR: u64 = 0x10_0000;

#[derive(Copy, Clone)]
pub struct Allocator {
    allocations: [Allocation; MAX_ALLOCATIONS],
    key: usize,
    first_allocation: Option<usize>,
    last_allocation: Option<usize>,
    page_size: u64,
}

impl Allocator {
    pub const fn new(page_size: u64) -> Allocator {
        let allocation = Allocation {
            in_use: false,
            next_allocation: None,
            descriptor: MemoryDescriptor {
                r#type: 0,
                physical_start: 0,
                virtual_start: 0,
                number_of_pages: 0,
                attribute: 0,
            },
        };
        Allocator {
            allocations: [allocation; MAX_ALLOCATIONS],
            key: 0,
            first_allocation: None,
            last_allocation: None,
            page_size,
        }
    }

    pub fn page_count(&self, size: usize) -> u64 {
        size.div_ceil(self.page_size as usize) as u64
    }

    // Assume called in order with non-overlapping sections.
    pub fn add_initial_allocation(
        &mut self,
        memory_type: MemoryType,
        page_count: u64,
        address: u64,
        attributes: u64,
    ) -> Status {
        self.key += 1;

        let next = if self.first_allocation.is_none() {
            0
        } else {
            let n = self.find_free_allocation();
            if n == MAX_ALLOCATIONS {
                log::warn!("add_initial_allocation: allocator full (MAX_ALLOCATIONS={MAX_ALLOCATIONS})");
                return Status::OUT_OF_RESOURCES;
            }
            n
        };

        let a = &mut self.allocations[next];
        a.in_use = true;
        a.next_allocation = None;
        a.descriptor.r#type = memory_type;
        a.descriptor.number_of_pages = page_count;
        a.descriptor.physical_start = address;
        a.descriptor.attribute = attributes;

        if let Some(last) = self.last_allocation {
            self.allocations[last].next_allocation = Some(next);
        } else {
            self.first_allocation = Some(next);
        }
        self.last_allocation = Some(next);

        Status::SUCCESS
    }

    fn find_free_allocation(&mut self) -> usize {
        let mut free_allocation = MAX_ALLOCATIONS;
        for i in 0..self.allocations.len() {
            if !self.allocations[i].in_use {
                free_allocation = i;
                break;
            }
        }
        free_allocation
    }

    // Find the descriptor that can contain the desired allocation
    fn find_free_memory(
        &mut self,
        allocation_type: AllocateType,
        page_count: u64,
        address: u64,
    ) -> Option<usize> {
        let mut cur = self.first_allocation;
        while cur.is_some() {
            let a = &mut self.allocations[cur.unwrap()];

            if a.descriptor.r#type != efi::CONVENTIONAL_MEMORY {
                cur = a.next_allocation;
                continue;
            }

            let alloc_bottom = a.descriptor.physical_start;
            let alloc_top = alloc_bottom + self.page_size * a.descriptor.number_of_pages;

            match allocation_type {
                efi::ALLOCATE_ADDRESS => {
                    let req_bottom = address;
                    let req_top = req_bottom + self.page_size * page_count;

                    if req_bottom >= alloc_bottom && req_top <= alloc_top {
                        return cur;
                    }
                }
                efi::ALLOCATE_ANY_PAGES => {
                    if a.descriptor.number_of_pages >= page_count
                        && a.descriptor.physical_start > MIN_ANY_PAGES_ADDR
                    {
                        return cur;
                    }
                }
                efi::ALLOCATE_MAX_ADDRESS => {
                    let req_bottom = a.descriptor.physical_start;
                    let req_top = req_bottom + self.page_size * page_count;

                    if a.descriptor.number_of_pages >= page_count && req_top <= address {
                        return cur;
                    }
                }
                _ => {
                    return None;
                }
            }

            cur = a.next_allocation;
        }

        None
    }

    // Splits an allocation preserving all fields with pages in the first half.
    fn split_allocation(&mut self, orig: usize, pages: u64) -> Option<usize> {
        let new = self.find_free_allocation();
        if new == MAX_ALLOCATIONS {
            return None;
        }

        let old_orig_next = self.allocations[orig].next_allocation;

        // Copy fields from one being split into new half with exception of pages.
        self.allocations[new].in_use = true;
        self.allocations[new].next_allocation = self.allocations[orig].next_allocation;
        self.allocations[new].descriptor.number_of_pages =
            self.allocations[orig].descriptor.number_of_pages - pages;
        self.allocations[new].descriptor.r#type = self.allocations[orig].descriptor.r#type;
        self.allocations[new].descriptor.attribute = self.allocations[orig].descriptor.attribute;

        // Update details on original
        self.allocations[orig].next_allocation = Some(new);
        self.allocations[orig].descriptor.number_of_pages = pages;

        // Update address on new
        self.allocations[new].descriptor.physical_start =
            self.allocations[orig].descriptor.physical_start + self.page_size * pages;

        if old_orig_next.is_none() {
            self.last_allocation = Some(new);
        }

        Some(new)
    }

    pub fn find_free_pages(
        &mut self,
        allocate_type: AllocateType,
        page_count: u64,
        address: u64,
    ) -> Option<u64> {
        self.find_free_memory(allocate_type, page_count, address)
            .map(|dest| self.allocations[dest].descriptor.physical_start)
    }

    pub fn allocate_pages(
        &mut self,
        allocate_type: AllocateType,
        memory_type: MemoryType,
        page_count: u64,
        address: u64,
    ) -> (Status, u64) {
        let dest = self.find_free_memory(allocate_type, page_count, address);

        if dest.is_none() {
            log::trace!("allocate_pages: no free memory for {page_count} pages at {address:#x}");
            return (Status::OUT_OF_RESOURCES, 0);
        }

        self.key += 1;

        let dest = dest.unwrap();

        // Identical special case
        if self.allocations[dest].descriptor.number_of_pages == page_count {
            self.allocations[dest].descriptor.r#type = memory_type;
            return (
                Status::SUCCESS,
                self.allocations[dest].descriptor.physical_start,
            );
        }

        let assigned;
        match allocate_type {
            efi::ALLOCATE_ADDRESS => {
                // Most complex: Three cases: at beginning, at end, in the middle.

                // If allocating at the beginning, can just ignore 2nd half as is already marked as free
                if self.allocations[dest].descriptor.physical_start == address {
                    let split = self.split_allocation(dest, page_count);
                    if split.is_none() {
                        return (Status::OUT_OF_RESOURCES, 0);
                    }
                    assigned = dest
                } else {
                    // Work out how pages in the desired address and split at that
                    let pages = (address - self.allocations[dest].descriptor.physical_start)
                        / self.page_size;
                    let split = self.split_allocation(dest, pages);
                    if split.is_none() {
                        return (Status::OUT_OF_RESOURCES, 0);
                    }
                    let split = split.unwrap();

                    // If second half bigger than we need, split again but ignore that bit
                    if self.allocations[split].descriptor.number_of_pages > page_count {
                        let second_split = self.split_allocation(split, page_count);
                        if second_split.is_none() {
                            return (Status::OUT_OF_RESOURCES, 0);
                        }
                    }

                    assigned = split
                }
            }
            efi::ALLOCATE_MAX_ADDRESS | efi::ALLOCATE_ANY_PAGES => {
                // With the more general allocation we always put at the start of the range
                let split = self.split_allocation(dest, page_count);
                if split.is_none() {
                    return (Status::OUT_OF_RESOURCES, 0);
                }

                assigned = dest;
            }
            _ => {
                return (Status::INVALID_PARAMETER, 0);
            }
        }

        self.allocations[assigned].descriptor.r#type = memory_type;
        self.allocations[assigned].descriptor.attribute |= match memory_type {
            efi::RUNTIME_SERVICES_CODE | efi::RUNTIME_SERVICES_DATA => r_efi::efi::MEMORY_RUNTIME,
            _ => 0,
        };

        (
            Status::SUCCESS,
            self.allocations[assigned].descriptor.physical_start,
        )
    }

    fn merge_free_memory(&mut self) {
        let mut cur = self.first_allocation;

        while cur.is_some() {
            let next_allocation = self.allocations[cur.unwrap()].next_allocation;

            if next_allocation.is_none() {
                return;
            }

            let current = cur.unwrap();
            let next = next_allocation.unwrap();

            // If next allocation has the same type and are contiguous then merge
            if self.allocations[current].descriptor.r#type == efi::CONVENTIONAL_MEMORY
                && self.allocations[next].descriptor.r#type == efi::CONVENTIONAL_MEMORY
                && self.allocations[next].descriptor.physical_start
                    == self.allocations[current].descriptor.physical_start
                        + self.allocations[current].descriptor.number_of_pages * self.page_size
            {
                // Add pages into the current one.
                self.allocations[cur.unwrap()].descriptor.number_of_pages +=
                    self.allocations[next].descriptor.number_of_pages;
                // Update next
                self.allocations[current].next_allocation = self.allocations[next].next_allocation;
                if self.last_allocation == Some(next) {
                    self.last_allocation = Some(current);
                }
                // Mark as unused
                self.allocations[next].in_use = false;
            // Keep cur the same so as to handle the case that we've got 3 free blocks in a row
            } else {
                cur = next_allocation;
            }
        }
    }

    pub fn free_pages(&mut self, address: u64) -> Status {
        let mut cur = self.first_allocation;

        while cur.is_some() {
            let a = &mut self.allocations[cur.unwrap()];

            if address == a.descriptor.physical_start {
                a.descriptor.r#type = efi::CONVENTIONAL_MEMORY;
                self.merge_free_memory();
                return Status::SUCCESS;
            }
            cur = a.next_allocation;
        }

        log::trace!("free_pages: address {address:#x} not found");
        Status::NOT_FOUND
    }

    pub fn allocate_pool(&mut self, memory_type: MemoryType, size: usize) -> (Status, u64) {
        let page_count = (size as u64).div_ceil(self.page_size);
        let (status, address) =
            self.allocate_pages(efi::ALLOCATE_ANY_PAGES, memory_type, page_count, 0);

        (status, address)
    }

    pub fn free_pool(&mut self, address: u64) -> Status {
        self.free_pages(address)
    }

    pub fn get_descriptor_count(&self) -> usize {
        let mut count = 0;
        let mut cur = self.first_allocation;

        while cur.is_some() {
            cur = self.allocations[cur.unwrap()].next_allocation;
            count += 1;
        }

        count
    }

    pub fn get_descriptors(&self, out: &mut [MemoryDescriptor]) -> usize {
        let mut count = 0;
        let mut cur = self.first_allocation;

        while let Some(idx) = cur {
            if count >= out.len() {
                break;
            }
            out[count] = self.allocations[idx].descriptor;
            cur = self.allocations[idx].next_allocation;
            count += 1;
        }

        count
    }

    pub fn update_virtual_addresses(&mut self, descriptors: &[MemoryDescriptor]) -> Status {
        for d in descriptors.iter() {
            let mut cur = self.first_allocation;
            let mut found = false;
            while let Some(idx) = cur {
                if self.allocations[idx].descriptor.physical_start == d.physical_start {
                    self.allocations[idx].descriptor.virtual_start = d.virtual_start;
                    found = true;
                    break;
                }
                cur = self.allocations[idx].next_allocation;
            }
            if !found {
                log::warn!("update_virtual_addresses: descriptor phys {:#x} not found in allocator", d.physical_start);
                return Status::NOT_FOUND;
            }
        }

        Status::SUCCESS
    }

    pub fn get_map_key(&self) -> usize {
        self.key
    }

    pub fn convert_internal_pointer(
        &self,
        descriptors: &[MemoryDescriptor],
        ptr: u64,
    ) -> Option<u64> {
        for descriptor in descriptors.iter() {
            let start = descriptor.physical_start;
            let end = descriptor.physical_start + descriptor.number_of_pages * self.page_size;
            if start <= ptr && ptr < end {
                return Some(ptr - descriptor.physical_start + descriptor.virtual_start);
            }
        }
        None
    }
}
