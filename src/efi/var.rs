// SPDX-License-Identifier: Apache-2.0
// Copyright (C) 2021 Akira Moroo
// Copyright (C) 2025-2026 The UKIEFI Authors

use heapless::Vec;
use r_efi::efi;

const MAX_VAR_NAME: usize = 64;
const MAX_VAR_DATA: usize = 1024;
const MAX_VAR_NUM: usize = 128;

#[derive(Debug)]
struct Descriptor {
    name: Vec<u16, MAX_VAR_NAME>,
    guid: efi::Guid,
    attr: u32,
    data: Vec<u8, MAX_VAR_DATA>,
}

impl Descriptor {
    const fn new() -> Self {
        Self {
            name: Vec::new(),
            guid: efi::Guid::from_fields(0, 0, 0, 0, 0, &[0; 6]),
            attr: 0,
            data: Vec::new(),
        }
    }
}

pub struct VariableAllocator {
    allocations: Vec<Descriptor, MAX_VAR_NUM>,
}

impl VariableAllocator {
    pub const fn new() -> Self {
        Self {
            allocations: Vec::new(),
        }
    }

    fn find(&self, name: *const u16, guid: *const efi::Guid) -> Option<usize> {
        if name.is_null() || guid.is_null() {
            return None;
        }
        let len = crate::common::ucs2_as_ascii_length(name);
        if len == 0 {
            return None;
        }

        let s = unsafe { core::slice::from_raw_parts(name, len + 1) };
        let mut name: Vec<u16, MAX_VAR_NAME> = Vec::new();
        if name.extend_from_slice(s).is_err() {
            return None;
        }
        let guid = unsafe { &*guid };
        (0..self.allocations.len())
            .find(|&i| name == self.allocations[i].name && guid == &self.allocations[i].guid)
    }

    pub fn get(
        &mut self,
        name: *const efi::Char16,
        guid: *const efi::Guid,
        attr: *mut u32,
        size: *mut usize,
        data: *mut core::ffi::c_void,
    ) -> efi::Status {
        if name.is_null() || guid.is_null() || size.is_null() {
            return efi::Status::INVALID_PARAMETER;
        }
        let index = match self.find(name, guid) {
            Some(i) => i,
            None => return efi::Status::NOT_FOUND,
        };
        let a = &self.allocations[index];
        unsafe {
            if *size < a.data.len() {
                *size = a.data.len();
                return efi::Status::BUFFER_TOO_SMALL;
            }
        }

        assert!(!a.data.is_empty());
        unsafe {
            if !attr.is_null() {
                *attr = a.attr;
            }
            *size = a.data.len();

            let data = core::slice::from_raw_parts_mut(data as *mut u8, a.data.len());
            data.clone_from_slice(&a.data);
        }

        efi::Status::SUCCESS
    }

    pub fn set(
        &mut self,
        name: *const efi::Char16,
        guid: *const efi::Guid,
        attr: u32,
        size: usize,
        data: *const core::ffi::c_void,
    ) -> efi::Status {
        if name.is_null() || guid.is_null() {
            return efi::Status::INVALID_PARAMETER;
        }
        let len = crate::common::ucs2_as_ascii_length(name);
        if len == 0 {
            return efi::Status::INVALID_PARAMETER;
        }
        let Some(index) = self.find(name, guid) else {
            if size == 0 {
                return efi::Status::NOT_FOUND;
            }
            if data.is_null() {
                return efi::Status::INVALID_PARAMETER;
            }
            let mut a = Descriptor::new();
            let name = unsafe { core::slice::from_raw_parts(name, len + 1) };
            if a.name.extend_from_slice(name).is_err() {
                return efi::Status::OUT_OF_RESOURCES;
            }
            a.guid = unsafe { *guid };
            a.attr = attr & !efi::VARIABLE_APPEND_WRITE;
            let src = unsafe { core::slice::from_raw_parts(data as *const u8, size) };
            if a.data.extend_from_slice(src).is_err() {
                return efi::Status::OUT_OF_RESOURCES;
            }

            if self.allocations.push(a).is_err() {
                return efi::Status::OUT_OF_RESOURCES;
            }

            return efi::Status::SUCCESS;
        };

        if attr & efi::VARIABLE_APPEND_WRITE != 0 {
            if size == 0 {
                return efi::Status::SUCCESS;
            }
            if data.is_null() {
                return efi::Status::INVALID_PARAMETER;
            }
            let a = &mut self.allocations[index];
            let attr = attr & !efi::VARIABLE_APPEND_WRITE;
            if a.attr != attr {
                return efi::Status::INVALID_PARAMETER;
            }
            let src = unsafe { core::slice::from_raw_parts(data as *const u8, size) };
            if a.data.extend_from_slice(src).is_err() {
                return efi::Status::OUT_OF_RESOURCES;
            }
            return efi::Status::SUCCESS;
        }

        if attr == 0 || size == 0 {
            self.allocations.remove(index);
            return efi::Status::SUCCESS;
        }

        let a = &mut self.allocations[index];
        if attr != a.attr {
            return efi::Status::INVALID_PARAMETER;
        }
        a.data.clear();
        let src = unsafe { core::slice::from_raw_parts(data as *const u8, size) };
        if a.data.extend_from_slice(src).is_err() {
            return efi::Status::OUT_OF_RESOURCES;
        }

        efi::Status::SUCCESS
    }
}