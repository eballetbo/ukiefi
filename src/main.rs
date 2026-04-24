// SPDX-License-Identifier: Apache-2.0
// Copyright © 2019 Intel Corporation
// Copyright (C) 2025-2026 The UKIEFI Authors

//! # ukiefi -- Minimal UEFI firmware for AArch64
//!
//! ## Error handling convention
//!
//! * **`panic!`** indicates a firmware bug or an invariant violation that cannot
//!   be recovered from (e.g. corrupted allocator state, failed identity-map
//!   setup). The system halts.
//! * **`Result<_, Error>`** is used in the boot path (`boot_from_device`) where
//!   the caller can try the next device.
//! * **EFI `Status` codes** are returned from UEFI service callbacks, matching
//!   the UEFI specification error model.

#![feature(stmt_expr_attributes)]
#![feature(sync_unsafe_cell)]
#![no_std]
#![no_main]
#![cfg_attr(not(feature = "log-serial"), allow(unused_variables, unused_imports))]

use core::panic::PanicInfo;

use crate::arch::aarch64::layout::code_range;

#[macro_use]
mod serial;

#[macro_use]
mod common;

mod arch;
mod block;
mod bootinfo;
mod efi;
mod fat;
mod fdt;
mod fdt_patcher;
mod layout;
mod logger;
mod mem;
mod part;
mod pci;
mod pe;
mod rtc;
mod rtc_pl031;
mod time;
mod timer;
#[cfg(feature = "platform-s32g")]
mod scmi;
#[cfg(feature = "platform-s32g")]
mod uart_linflex;
#[cfg(feature = "platform-s32g")]
mod usdhc;
#[cfg(not(feature = "platform-s32g"))]
mod uart_pl011;
mod virtio;
mod virtio_mmio;

#[cfg(feature = "log-panic")]
#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    log!("PANIC: {}", info);
    loop {}
}

#[cfg(not(feature = "log-panic"))]
#[panic_handler]
fn panic(_: &PanicInfo) -> ! {
    loop {}
}

use crate::arch::aarch64::platform;

#[cfg(feature = "platform-qemu")]
const VIRTIO_PCI_VENDOR_ID: u16 = 0x1af4;
#[cfg(feature = "platform-qemu")]
const VIRTIO_PCI_BLOCK_DEVICE_ID: u16 = 0x1042;

#[cfg(feature = "platform-qemu")]
/// Default PCI 32-bit BAR allocation window when FDT doesn't provide one.
const PCI_BAR_POOL_START: u64 = platform::PCI_BAR_POOL_START;
#[cfg(feature = "platform-qemu")]
const PCI_BAR_POOL_END: u64 = platform::PCI_BAR_POOL_END;

#[allow(dead_code)]
#[derive(Debug)]
enum Error {
    Virtio(virtio::Error),
    Partition(part::Error),
    Fat(fat::Error),
    Pe(pe::Error),
    ImageTooLarge,
}

fn boot_from_block(
    device: &dyn block::SectorRead,
    writer: Option<&dyn block::SectorWrite>,
    info: &dyn bootinfo::Info,
) -> Result<(), Error> {
    let (start, end) = match part::find_efi_partition(device) {
        Ok(p) => p,
        Err(err) => {
            log::error!("Failed to find EFI partition: {err:?}");
            return Err(Error::Partition(err));
        }
    };
    log::trace!("Found EFI partition");

    let mut f = fat::Filesystem::new(device, start, end);
    if let Err(err) = f.init() {
        log::error!("Failed to create filesystem: {err:?}");
        return Err(Error::Fat(err));
    }
    log::trace!("Filesystem ready");
    log::trace!("Using EFI boot");

    let mut file = match f.open(efi::EFI_BOOT_PATH) {
        Ok(file) => file,
        Err(err) => {
            log::error!("Failed to load default EFI binary: {err:?}");
            return Err(Error::Fat(err));
        }
    };
    log::trace!("Found bootloader: {}", efi::EFI_BOOT_PATH);

    let mut l = pe::Loader::new(&mut file);

    let (entry_addr, load_addr, size) = match l.load(info.kernel_load_addr()) {
        Ok(load_info) => load_info,
        Err(err) => {
            log::error!("Error loading executable: {err:?}");
            return Err(Error::Pe(err));
        }
    };

    if code_range().start < (info.kernel_load_addr() + size) as usize {
        log::error!("Error Boot Image is too large");
        return Err(Error::ImageTooLarge);
    }

    log::trace!("Executable loaded");
    efi::efi_exec(entry_addr, load_addr, size, info, &f, device, writer);
    Ok(())
}

fn boot_from_device(
    device: &mut block::VirtioBlockDevice,
    info: &dyn bootinfo::Info,
) -> Result<(), Error> {
    if let Err(err) = device.init() {
        log::trace!("Error configuring block device: {err:?}");
        return Err(Error::Virtio(err));
    }
    log::trace!(
        "Virtio block device configured, capacity: {} sectors",
        device.get_capacity()
    );
    boot_from_block(device, Some(device), info)
}

/// Toggle GPIO6 as a boot timing marker.
///
/// Each boot stage toggles the pin so the scope shows an edge regardless
/// of the previous level. ATF BL2 drives the first edge; this toggle
/// marks the instant ukiefi begins executing.
#[cfg(feature = "platform-s32g")]
fn gpio6_timing_marker() {
    const SIUL2_0_BASE: usize = 0x4009_C000;
    const MSCR6: usize = SIUL2_0_BASE + 0x240 + 6 * 4;
    const PGPDO0: usize = SIUL2_0_BASE + 0x1700;
    const OBE: u32 = 1 << 21;
    const PIN6_BIT: u32 = 1 << 25;

    // SAFETY: SIUL2 is in the always-on power domain and is accessible at
    // its physical address before the MMU is enabled (identity-mapped later).
    unsafe {
        core::ptr::write_volatile(MSCR6 as *mut u32, OBE);
        let val = core::ptr::read_volatile(PGPDO0 as *const u32);
        core::ptr::write_volatile(PGPDO0 as *mut u32, val ^ PIN6_BIT);
    }
}

#[no_mangle]
pub extern "C" fn rust64_start(x0: *const u8) -> ! {
    #[cfg(feature = "platform-s32g")]
    gpio6_timing_marker();
    timer::capture_boot_tick();
    arch::aarch64::simd::setup_simd();
    arch::aarch64::paging::setup();

    // On S32G ATF already configured LinFlexD0; re-initialising here would
    // reprogram the baud-rate dividers and corrupt the output.
    #[cfg(not(feature = "platform-s32g"))]
    serial::PORT.borrow_mut().init();
    logger::init();
    log::info!("Booting ukiefi v{}", env!("CARGO_PKG_VERSION"));

    let info = fdt::StartInfo::new(
        x0,
        Some(arch::aarch64::layout::map::dram::ACPI_START as u64),
        arch::aarch64::layout::map::dram::KERNEL_START as u64,
        &crate::arch::aarch64::layout::MEM_LAYOUT[..],
        None,
    );

    #[cfg(feature = "platform-qemu")]
    if let Some((base, length)) = info.find_compatible_region(&["pci-host-ecam-generic"]) {
        log::trace!("PCI ECAM at {:#x}, length {:#x}", base as u64, length);
        pci::init(base as u64, length as u64);
    } else {
        log::warn!("No pci-host-ecam-generic node found in FDT, skipping PCI init");
    }

    main(&info)
}


fn main(info: &dyn bootinfo::Info) -> ! {

    #[cfg(feature = "platform-s32g")]
    boot_via_emmc(info);

    #[cfg(feature = "platform-qemu")]
    boot_via_pci(info);

    boot_via_mmio(info);

    panic!("Unable to boot from any block device")
}

#[cfg(feature = "platform-s32g")]
fn boot_via_emmc(info: &dyn bootinfo::Info) {
    let mut emmc = usdhc::UsdhcDevice::new(
        platform::USDHC_BASE as usize,
        platform::USDHC_CLK_HZ,
    );
    if let Err(e) = emmc.init() {
        log::error!("eMMC init failed: {e:?}");
        return;
    }
    if let Err(e) = boot_from_block(&emmc, Some(&emmc), info) {
        log::error!("eMMC boot failed: {e:?}");
    }
}

#[cfg(feature = "platform-qemu")]
fn boot_via_pci(info: &dyn bootinfo::Info) {
    let mut next_address = info.pci_bar_memory().map(|m| m.addr).or(Some(PCI_BAR_POOL_START));
    let max_address = info.pci_bar_memory().map(|m| m.addr + m.size).or(Some(PCI_BAR_POOL_END));

    pci::with_devices(
        VIRTIO_PCI_VENDOR_ID,
        VIRTIO_PCI_BLOCK_DEVICE_ID,
        |mut pci_device| {
            pci_device.init();

            next_address = pci_device.allocate_bars(next_address);
            if next_address > max_address {
                panic!("PCI BAR allocation space exceeded")
            }

            let mut pci_transport = pci::VirtioPciTransport::new(pci_device);
            let mut device = block::VirtioBlockDevice::new(&mut pci_transport);
            boot_from_device(&mut device, info).is_ok()
        },
    );
}

fn boot_via_mmio(info: &dyn bootinfo::Info) {
    for i in 0..platform::VIRTIO_MMIO_COUNT {
        let base = platform::VIRTIO_MMIO_BASE + i * platform::VIRTIO_MMIO_SIZE;
        let mut transport = virtio_mmio::VirtioMmioTransport::new(base, platform::VIRTIO_MMIO_SIZE);
        let mut device = block::VirtioBlockDevice::new(&mut transport);
        if boot_from_device(&mut device, info).is_ok() {
            return;
        }
    }
}
