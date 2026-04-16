// SPDX-License-Identifier: Apache-2.0
// Copyright (C) 2023 Akira Moroo
// Copyright (C) 2025-2026 The UKIEFI Authors

use aarch64_cpu::registers::*;

pub fn setup_simd() {
    CPACR_EL1.modify_no_read(CPACR_EL1.extract(), CPACR_EL1::FPEN::TrapNothing);
}
