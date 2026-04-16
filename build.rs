// SPDX-License-Identifier: Apache-2.0
// Copyright (C) 2025-2026 The UKIEFI Authors

fn main() {
    println!("cargo:rerun-if-changed=aarch64-unknown-none.json");
    println!("cargo:rerun-if-changed=aarch64-unknown-none.ld");
    println!("cargo:rerun-if-changed=aarch64-unknown-none-qnx.ld");
    println!("cargo:rerun-if-changed=aarch64-unknown-none-s32g.ld");

    let ld_script = if cfg!(feature = "platform-s32g") {
        "aarch64-unknown-none-s32g.ld"
    } else if cfg!(feature = "platform-qnx") {
        "aarch64-unknown-none-qnx.ld"
    } else {
        "aarch64-unknown-none.ld"
    };

    println!("cargo:rustc-link-arg=--script={ld_script}");
}
