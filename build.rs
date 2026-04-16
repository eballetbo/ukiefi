// SPDX-License-Identifier: Apache-2.0
// Copyright (C) 2025-2026 The UKIEFI Authors

fn main() {
    println!("cargo:rerun-if-changed=aarch64-unknown-none.json");
    println!("cargo:rerun-if-changed=aarch64-unknown-none.ld");

    let ld_script = "aarch64-unknown-none.ld";

    println!("cargo:rustc-link-arg=--script={ld_script}");
}
