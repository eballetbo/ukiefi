// SPDX-License-Identifier: Apache-2.0
// Copyright (C) 2022 Akira Moroo
// Copyright (C) 2025-2026 The UKIEFI Authors

use super::layout::map;
use core::arch::global_asm;

global_asm!(include_str!("ram64.s"),
    FDT_START = const map::dram::FDT_START);
