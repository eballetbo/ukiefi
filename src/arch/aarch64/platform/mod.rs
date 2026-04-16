// SPDX-License-Identifier: Apache-2.0
// Copyright (C) 2025-2026 The UKIEFI Authors

//! Platform-specific constants selected at compile time via Cargo features.

#[cfg(feature = "platform-qemu")]
mod qemu_virt;
#[cfg(feature = "platform-qemu")]
pub use qemu_virt::*;

#[cfg(feature = "platform-qnx")]
mod qnx;
#[cfg(feature = "platform-qnx")]
pub use qnx::*;
