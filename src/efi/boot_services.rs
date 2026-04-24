// SPDX-License-Identifier: Apache-2.0
// Copyright © 2019 Intel Corporation
// Copyright (C) 2025-2026 The UKIEFI Authors

use core::{cell::SyncUnsafeCell, ffi::c_void, mem::size_of, ptr::null_mut};

use r_efi::{
    efi::{
        self, AllocateType, Boolean, Char16, Event, EventNotify, Guid, Handle, InterfaceType,
        LocateSearchType, MemoryDescriptor, MemoryType, OpenProtocolInformationEntry,
        PhysicalAddress, Status, TimerDelay, Tpl,
    },
    protocols::{
        device_path::Protocol as DevicePathProtocol,
        partition_info::PROTOCOL_GUID as EFI_PARTITION_INFO_PROTOCOL_GUID,
    },
};

use crate::arch::aarch64::layout::map::dram;
use crate::fat;
use crate::pe::{DOS_MAGIC, E_LFANEW_OFFSET, PE_SIGNATURE, SECTION_HEADER_SIZE};

use super::{
    block, device_path::DevicePath, file, mem_file, new_image_handle, HandleType, HandleWrapper,
    LoadedImageWrapper, ALLOCATOR, BLOCK_WRAPPERS, ST,
};

/// Where the patched FDT is written (writable DRAM, safely below the kernel).
const FDT_PATCH_ADDR: usize = dram::KERNEL_START;
/// Where the kernel image is copied for native aarch64 boot.
const KERNEL_LOAD_ADDR: usize = dram::KERNEL_START + 0x01C0_0000;
/// Where the initrd is copied for native aarch64 boot.
const INITRD_LOAD_ADDR: usize = dram::KERNEL_START + 0x05C0_0000;

pub static mut BS: SyncUnsafeCell<efi::BootServices> = SyncUnsafeCell::new(efi::BootServices {
    hdr: efi::TableHeader {
        signature: efi::BOOT_SERVICES_SIGNATURE,
        revision: efi::BOOT_SERVICES_REVISION,
        header_size: size_of::<efi::BootServices>() as u32,
        crc32: 0, // Not validated by ukiboot or systemd-boot
        reserved: 0,
    },
    raise_tpl,
    restore_tpl,
    allocate_pages,
    free_pages,
    get_memory_map,
    allocate_pool,
    free_pool,
    create_event,
    set_timer,
    wait_for_event,
    signal_event,
    close_event,
    check_event,
    install_protocol_interface,
    reinstall_protocol_interface,
    uninstall_protocol_interface,
    handle_protocol,
    register_protocol_notify,
    locate_handle,
    locate_device_path,
    install_configuration_table,
    load_image,
    start_image,
    exit,
    unload_image,
    exit_boot_services,
    get_next_monotonic_count,
    stall,
    set_watchdog_timer,
    connect_controller,
    disconnect_controller,
    open_protocol,
    close_protocol,
    open_protocol_information,
    protocols_per_handle,
    locate_handle_buffer,
    locate_protocol,
    install_multiple_protocol_interfaces,
    uninstall_multiple_protocol_interfaces,
    calculate_crc32,
    copy_mem,
    set_mem,
    create_event_ex,
    reserved: null_mut(),
});

const INVALID_GUID: Guid = Guid::from_fields(0, 0, 0, 0, 0, &[0_u8; 6]);
const MAX_CT_ENTRIES: usize = 8;
pub static mut CT: SyncUnsafeCell<[efi::ConfigurationTable; MAX_CT_ENTRIES]> = SyncUnsafeCell::new(
    [efi::ConfigurationTable {
        vendor_guid: INVALID_GUID,
        vendor_table: null_mut(),
    }; MAX_CT_ENTRIES],
);

pub extern "efiapi" fn raise_tpl(_: Tpl) -> Tpl {
    0
}

pub extern "efiapi" fn restore_tpl(_: Tpl) {}

pub extern "efiapi" fn allocate_pages(
    allocate_type: AllocateType,
    memory_type: MemoryType,
    pages: usize,
    address: *mut PhysicalAddress,
) -> Status {
    if address.is_null() {
        return Status::INVALID_PARAMETER;
    }
    let (status, new_address) =
        ALLOCATOR
            .borrow_mut()
            .allocate_pages(allocate_type, memory_type, pages as u64, unsafe {
                *address
            });
    if status == Status::SUCCESS {
        unsafe {
            *address = new_address;
        }
    }
    status
}

pub extern "efiapi" fn free_pages(address: PhysicalAddress, _: usize) -> Status {
    ALLOCATOR.borrow_mut().free_pages(address)
}

pub extern "efiapi" fn get_memory_map(
    memory_map_size: *mut usize,
    out: *mut MemoryDescriptor,
    key: *mut usize,
    descriptor_size: *mut usize,
    descriptor_version: *mut u32,
) -> Status {
    if memory_map_size.is_null() {
        return Status::INVALID_PARAMETER;
    }

    if !descriptor_size.is_null() {
        unsafe {
            *descriptor_size = size_of::<MemoryDescriptor>();
        }
    }

    if !descriptor_version.is_null() {
        unsafe {
            *descriptor_version = efi::MEMORY_DESCRIPTOR_VERSION;
        }
    }

    let allocator = ALLOCATOR.borrow();
    let count = allocator.get_descriptor_count();
    let map_size = size_of::<MemoryDescriptor>() * count;
    if unsafe { *memory_map_size } < map_size {
        unsafe {
            *memory_map_size = map_size;
        }
        return Status::BUFFER_TOO_SMALL;
    }

    if key.is_null() {
        return Status::INVALID_PARAMETER;
    }

    let out = unsafe { core::slice::from_raw_parts_mut(out, count) };
    let count = allocator.get_descriptors(out);
    let map_size = size_of::<MemoryDescriptor>() * count;
    unsafe {
        *memory_map_size = map_size;
        *key = allocator.get_map_key();
    }

    Status::SUCCESS
}

pub extern "efiapi" fn allocate_pool(
    memory_type: MemoryType,
    size: usize,
    address: *mut *mut c_void,
) -> Status {
    if address.is_null() {
        return Status::INVALID_PARAMETER;
    }
    let (status, new_address) = ALLOCATOR.borrow_mut().allocate_pool(memory_type, size);

    if status == Status::SUCCESS {
        unsafe {
            *address = new_address as *mut c_void;
        }
    }

    status
}

pub extern "efiapi" fn free_pool(ptr: *mut c_void) -> Status {
    ALLOCATOR.borrow_mut().free_pool(ptr as u64)
}

pub extern "efiapi" fn create_event(
    _: u32,
    _: Tpl,
    _: Option<EventNotify>,
    _: *mut c_void,
    _: *mut Event,
) -> Status {
    Status::UNSUPPORTED
}

pub extern "efiapi" fn set_timer(_: Event, _: TimerDelay, _: u64) -> Status {
    Status::UNSUPPORTED
}

pub extern "efiapi" fn wait_for_event(_: usize, _: *mut Event, _: *mut usize) -> Status {
    Status::UNSUPPORTED
}

pub extern "efiapi" fn signal_event(_: Event) -> Status {
    Status::UNSUPPORTED
}

pub extern "efiapi" fn close_event(_: Event) -> Status {
    Status::UNSUPPORTED
}

pub extern "efiapi" fn check_event(_: Event) -> Status {
    Status::UNSUPPORTED
}

const SHIM_LOCK_PROTOCOL_GUID: Guid = Guid::from_fields(
    0x605d_ab50,
    0xe046,
    0x4300,
    0xab,
    0xb6,
    &[0x3d, 0xd8, 0x10, 0xdd, 0x8b, 0x23],
);

pub extern "efiapi" fn install_protocol_interface(
    _: *mut Handle,
    guid: *mut Guid,
    _: InterfaceType,
    _: *mut c_void,
) -> Status {
    if guid.is_null() {
        return Status::INVALID_PARAMETER;
    }
    if unsafe { *guid } == SHIM_LOCK_PROTOCOL_GUID {
        Status::SUCCESS
    } else {
        Status::UNSUPPORTED
    }
}

pub extern "efiapi" fn reinstall_protocol_interface(
    _: Handle,
    _: *mut Guid,
    _: *mut c_void,
    _: *mut c_void,
) -> Status {
    Status::NOT_FOUND
}

pub extern "efiapi" fn uninstall_protocol_interface(
    _: Handle,
    _: *mut Guid,
    _: *mut c_void,
) -> Status {
    Status::NOT_FOUND
}

pub extern "efiapi" fn handle_protocol(
    handle: Handle,
    guid: *mut Guid,
    out: *mut *mut c_void,
) -> Status {
    open_protocol(handle, guid, out, null_mut(), null_mut(), 0)
}

pub extern "efiapi" fn register_protocol_notify(
    _: *mut Guid,
    _: Event,
    _: *mut *mut c_void,
) -> Status {
    Status::UNSUPPORTED
}

pub extern "efiapi" fn locate_handle(
    _: LocateSearchType,
    guid: *mut Guid,
    _: *mut c_void,
    size: *mut usize,
    handles: *mut Handle,
) -> Status {
    if size.is_null() {
        return Status::INVALID_PARAMETER;
    }
    let is_block_io = !guid.is_null() && unsafe { *guid } == r_efi::protocols::block_io::PROTOCOL_GUID;
    let is_part_info = !guid.is_null() && unsafe { *guid } == EFI_PARTITION_INFO_PROTOCOL_GUID;
    
    if is_block_io || is_part_info {
        #[allow(static_mut_refs)]
        let count = unsafe { BLOCK_WRAPPERS.get_mut().count };
        
        let mut match_count = 0;
        let mut matched_handles = [core::ptr::null_mut() as Handle; 16];
        
        for i in 0..count {
            #[allow(static_mut_refs)]
            let wrapper = unsafe { BLOCK_WRAPPERS.get_mut().wrappers[i] };
            if is_part_info && unsafe { (*wrapper).partition_info.is_none() } {
                continue;
            }
            matched_handles[match_count] = wrapper as Handle;
            match_count += 1;
        }

        if unsafe { *size } < size_of::<Handle>() * match_count {
            unsafe { *size = size_of::<Handle>() * match_count };
            return Status::BUFFER_TOO_SMALL;
        }

        let handles_out =
            unsafe { core::slice::from_raw_parts_mut(handles, *size / size_of::<Handle>()) };

        handles_out[0..match_count].copy_from_slice(&matched_handles[0..match_count]);

        unsafe { *size = size_of::<Handle>() * match_count };

        return if match_count > 0 { Status::SUCCESS } else { Status::NOT_FOUND };
    }

    Status::UNSUPPORTED
}

pub extern "efiapi" fn locate_device_path(
    _: *mut Guid,
    _: *mut *mut DevicePathProtocol,
    _: *mut *mut c_void,
) -> Status {
    Status::NOT_FOUND
}

pub extern "efiapi" fn install_configuration_table(guid: *mut Guid, table: *mut c_void) -> Status {
    if guid.is_null() {
        return Status::INVALID_PARAMETER;
    }
    #[allow(static_mut_refs)]
    let st = unsafe { ST.get_mut() };
    #[allow(static_mut_refs)]
    let ct = unsafe { CT.get_mut() };
    let count = st.number_of_table_entries;

    // Search for existing entry with matching GUID
    for i in 0..count {
        if ct[i].vendor_guid == unsafe { *guid } {
            if table.is_null() {
                // Delete: shift subsequent entries down to keep table contiguous
                for j in i..count - 1 {
                    ct[j] = ct[j + 1];
                }
                ct[count - 1].vendor_guid = INVALID_GUID;
                ct[count - 1].vendor_table = null_mut();
                st.number_of_table_entries -= 1;
            } else {
                ct[i].vendor_table = table;
            }
            return Status::SUCCESS;
        }
    }

    if table.is_null() {
        return Status::NOT_FOUND;
    }

    if count >= MAX_CT_ENTRIES {
        return Status::OUT_OF_RESOURCES;
    }

    ct[count].vendor_guid = unsafe { *guid };
    ct[count].vendor_table = table;
    st.number_of_table_entries += 1;
    Status::SUCCESS
}

struct UkiSections<'a> {
    linux: &'a [u8],
    initrd: &'a [u8],
    cmdline: &'a [u8],
}

/// Parse UKI sections from a raw (on-disk) PE image using `PointerToRawData` offsets.
fn try_parse_uki_from_raw(raw: &[u8]) -> Option<UkiSections<'_>> {
    let source_size = raw.len();
    if source_size <= E_LFANEW_OFFSET + 4 {
        return None;
    }
    let dos_magic = u16::from_le_bytes([raw[0], raw[1]]);
    if dos_magic != DOS_MAGIC {
        return None;
    }
    let pe_offset = u32::from_le_bytes([
        raw[E_LFANEW_OFFSET], raw[E_LFANEW_OFFSET+1],
        raw[E_LFANEW_OFFSET+2], raw[E_LFANEW_OFFSET+3],
    ]) as usize;
    if pe_offset + 24 >= source_size {
        return None;
    }
    let pe_magic = u32::from_le_bytes([
        raw[pe_offset], raw[pe_offset+1], raw[pe_offset+2], raw[pe_offset+3],
    ]);
    if pe_magic != PE_SIGNATURE {
        return None;
    }
    let num_sections = u16::from_le_bytes([raw[pe_offset+6], raw[pe_offset+7]]) as usize;
    let opt_header_size = u16::from_le_bytes([raw[pe_offset+20], raw[pe_offset+21]]) as usize;
    let sections_start = pe_offset + 24 + opt_header_size;

    let mut linux: Option<&[u8]> = None;
    let mut initrd: Option<&[u8]> = None;
    let mut cmdline: Option<&[u8]> = None;

    for i in 0..num_sections {
        let s = sections_start + i * SECTION_HEADER_SIZE;
        if s + SECTION_HEADER_SIZE > source_size { break; }
        let name = &raw[s..s+8];
        let virt_size = u32::from_le_bytes([raw[s+8], raw[s+9], raw[s+10], raw[s+11]]) as usize;
        let raw_size = u32::from_le_bytes([raw[s+16], raw[s+17], raw[s+18], raw[s+19]]) as usize;
        let raw_offset = u32::from_le_bytes([raw[s+20], raw[s+21], raw[s+22], raw[s+23]]) as usize;
        let section_size = if virt_size > 0 { virt_size } else { raw_size };
        let avail = source_size.saturating_sub(raw_offset);
        let sz = core::cmp::min(section_size, avail);
        if sz == 0 { continue; }
        let slice = &raw[raw_offset..raw_offset + sz];

        if name == b".linux\0\0" {
            linux = Some(slice);
        } else if name == b".initrd\0" {
            initrd = Some(slice);
        } else if name == b".cmdline" {
            cmdline = Some(slice);
        }
    }

    let linux = linux?;
    Some(UkiSections {
        linux,
        initrd: initrd.unwrap_or(&[]),
        cmdline: cmdline.unwrap_or(&[]),
    })
}

/// Parse UKI sections from a memory-loaded PE image using `VirtualAddress` offsets.
///
/// # Safety
/// `image_base` must point to a valid, fully loaded PE image of `image_size` bytes.
unsafe fn try_parse_uki_from_loaded<'a>(image_base: u64, image_size: u64) -> Option<UkiSections<'a>> {
    let dos_magic = *(image_base as *const u16);
    if dos_magic != DOS_MAGIC {
        return None;
    }
    let pe_offset = *((image_base + E_LFANEW_OFFSET as u64) as *const u32);
    if pe_offset as u64 >= image_size {
        return None;
    }
    let pe_header = image_base + pe_offset as u64;
    let pe_magic = *(pe_header as *const u32);
    if pe_magic != PE_SIGNATURE {
        return None;
    }
    let num_sections = *((pe_header + 6) as *const u16);
    let opt_header_size = *((pe_header + 20) as *const u16);
    let sections_ptr = pe_header + 24 + opt_header_size as u64;
    let sections = core::slice::from_raw_parts(
        sections_ptr as *const crate::pe::Section,
        num_sections as usize,
    );

    let mut linux: Option<&[u8]> = None;
    let mut initrd: Option<&[u8]> = None;
    let mut cmdline: Option<&[u8]> = None;

    for s in sections {
        let section_size = if s.virt_size > 0 { s.virt_size } else { s.raw_size } as usize;
        if section_size == 0 { continue; }
        let slice = core::slice::from_raw_parts(
            (image_base + s.virt_address as u64) as *const u8,
            section_size,
        );
        if s.name == *b".linux\0\0" {
            linux = Some(slice);
        } else if s.name == *b".initrd\0" {
            initrd = Some(slice);
        } else if s.name == *b".cmdline" {
            cmdline = Some(slice);
        }
    }

    let linux = linux?;
    Some(UkiSections {
        linux,
        initrd: initrd.unwrap_or(&[]),
        cmdline: cmdline.unwrap_or(&[]),
    })
}

/// Configure SIUL2 pads for GMAC0 RGMII mode.
///
/// U-Boot's GMAC driver probe applies pinctrl before enabling clocks via SCMI.
/// The input mux registers (IMCR) route the external PHY's RX_CLK signal to
/// `GMAC0_EXT_RX`, which ATF's MC_CGM6 mux 2 selects on S32G3.  Without
/// this routing the mux switch to SELCTL=38 fails because the hardware cannot
/// verify the clock source.
///
/// Pin mapping from ATF DTS `gmac0_pins`, `gmac0_rgmii_pins`, `gmac0_mdio_pins`
/// groups in `third-party/atf-nxp-auto/fdts/s32g.dtsi`.
#[cfg(feature = "platform-s32g")]
fn setup_gmac_pinctrl() {
    const SIUL2_0_MSCR_BASE: usize = 0x4009_C240;
    const SIUL2_0_IMCR_BASE: usize = 0x4009_CA40;

    const FUNC0: u32 = 0;
    const FUNC1: u32 = 1;
    const FUNC2: u32 = 2;

    const OBE: u32 = 1 << 21;  // Output Buffer Enable
    const ODE: u32 = 1 << 20;  // Open Drain Enable
    const IBE: u32 = 1 << 19;  // Input Buffer Enable
    const SRE: u32 = 4 << 14;  // Slew Rate = 166 MHz (S32CC_FAST_SLEW_166MHZ)
    const PUS: u32 = 1 << 12;  // Pull-Up Select
    const PUE: u32 = 1 << 13;  // Pull Enable

    fn mscr(pin: usize) -> usize { SIUL2_0_MSCR_BASE + pin * 4 }
    fn imcr(pin: usize) -> usize { SIUL2_0_IMCR_BASE + (pin - 512) * 4 }

    fn w(addr: usize, val: u32) {
        unsafe { core::ptr::write_volatile(addr as *mut u32, val) };
    }

    // gmac0_mdio_pins: MDC (pin 60, output) and MDIO (pin 61, bidirectional)
    w(mscr(60), FUNC1 | OBE | SRE);
    w(mscr(61), FUNC1 | ODE | OBE | IBE | SRE);
    w(imcr(527), FUNC2);

    // gmac0_rgmii_pins: RGMII TX_CLK (pin 66, output with pull-up)
    w(mscr(66), FUNC1 | OBE | SRE | PUS | PUE);

    // gmac0_pins grp1: TX data/control (pins 67-71, output)
    for pin in 67..=71u32 {
        w(mscr(pin as usize), FUNC1 | OBE | SRE);
    }

    // gmac0_pins grp2: RX data/control (pins 72-77, input)
    for pin in 72..=77u32 {
        w(mscr(pin as usize), FUNC0 | IBE | SRE);
    }

    // gmac0_pins grp3: input mux routing external signals to GMAC0
    for &imcr_pin in &[538usize, 529, 530, 531, 532, 533, 534, 535] {
        w(imcr(imcr_pin), FUNC2);
    }
}

/// Pre-enable GMAC0 clocks via SCMI so the Linux `s32-dwmac` driver can probe.
///
/// Configures RGMII pinctrl first (so the external RX clock reaches the SoC),
/// then enables clocks in U-Boot's order: AXI bus clock, RX (rate + enable),
/// TX (rate + enable), and timestamp.
#[cfg(feature = "platform-s32g")]
fn enable_scmi_clocks() {
    use crate::arch::aarch64::platform;

    setup_gmac_pinctrl();

    const MHZ: u64 = 1_000_000;

    let clocks: &[(u32, u64)] = &[
        (platform::SCMI_CLK_GMAC0_AXI,      0),           // enable only
        (platform::SCMI_CLK_GMAC0_RX_RGMII, 125 * MHZ),  // rate + enable
        (platform::SCMI_CLK_GMAC0_TX_RGMII, 125 * MHZ),  // rate + enable
        (platform::SCMI_CLK_GMAC0_TS,       200 * MHZ),   // rate + enable
    ];

    crate::scmi::enable_clocks(
        platform::SCMI_SHMEM_BASE,
        platform::SCMI_SMC_FUNC_ID,
        clocks,
    );
}

/// Load the board DTB from the QSPI NOR "DTB" partition (memory-mapped) into DRAM.
///
/// QSPI flash is mapped as Device memory, which has strict access rules (no
/// unaligned or wide NEON loads).  We copy byte-by-byte with volatile reads
/// into `FDT_START` (overwriting the ATF DTB, which is no longer needed at
/// this point).  Returns the DRAM pointer on success.
#[cfg(feature = "platform-s32g")]
fn load_qspi_dtb() -> Option<*const u8> {
    use crate::arch::aarch64::platform;

    const FDT_MAGIC: u32 = 0xd00d_feed;

    let src = platform::QSPI_DTB_ADDR as *const u8;
    let magic = unsafe { core::ptr::read_volatile(src as *const u32) };
    if u32::from_be(magic) != FDT_MAGIC {
        log::warn!("QSPI DTB: bad magic at {:#x} ({:#010x})", platform::QSPI_DTB_ADDR, magic);
        return None;
    }

    let total_size = unsafe { core::ptr::read_volatile(src.add(4) as *const u32) };
    let total_size = u32::from_be(total_size) as usize;
    if total_size < 48 || total_size > platform::QSPI_DTB_MAX_SIZE {
        log::warn!("QSPI DTB: invalid size {} (max {})", total_size, platform::QSPI_DTB_MAX_SIZE);
        return None;
    }

    let dst = dram::FDT_START as *mut u8;
    unsafe {
        for i in 0..total_size {
            let b = core::ptr::read_volatile(src.add(i));
            core::ptr::write(dst.add(i), b);
        }
    }

    log::trace!("Using board DTB from QSPI ({} bytes at {:#x})", total_size, platform::QSPI_DTB_ADDR);
    Some(dst as *const u8)
}

/// Build the final command line from UKI sections and boot via the native aarch64 protocol.
fn boot_uki(sections: UkiSections<'_>) -> ! {
    log::trace!("Intercepted UKI, booting Linux natively");
    log::trace!(".linux size={}, .initrd size={}, .cmdline size={}",
        sections.linux.len(), sections.initrd.len(), sections.cmdline.len());

    let mut final_cmdline = [0u8; 4096];
    let mut cmdline_clean = sections.cmdline;
    while let Some(&0) = cmdline_clean.last() {
        cmdline_clean = &cmdline_clean[..cmdline_clean.len() - 1];
    }
    let mut len = core::cmp::min(cmdline_clean.len(), final_cmdline.len());
    final_cmdline[..len].copy_from_slice(&cmdline_clean[..len]);

    let suffix = b" androidboot.slot_suffix=_a";
    if len + suffix.len() <= final_cmdline.len() {
        final_cmdline[len..len + suffix.len()].copy_from_slice(suffix);
        len += suffix.len();
    }

    if len < final_cmdline.len() {
        final_cmdline[len] = 0;
        len += 1;
    }

    #[cfg(feature = "platform-s32g")]
    let fdt_address = load_qspi_dtb().unwrap_or(dram::FDT_START as *const u8);
    #[cfg(not(feature = "platform-s32g"))]
    let fdt_address = dram::FDT_START as *const u8;

    #[cfg(feature = "platform-s32g")]
    enable_scmi_clocks();

    boot_native_aarch64(sections.linux, sections.initrd, &final_cmdline[..len], fdt_address);
}

pub fn boot_native_aarch64(
    linux_section: &[u8],
    initrd_section: &[u8],
    cmdline_section: &[u8],
    fdt_address: *const u8,
) -> ! {
    use core::arch::asm;
    use core::ptr::copy;

    log::info!("Transferring control to kernel at {:#x}", KERNEL_LOAD_ADDR);

    // SAFETY: Target addresses are within DRAM; cache maintenance ensures
    // coherency before MMU-off transition.  `ptr::copy` is used instead of
    // `copy_nonoverlapping` because the UKI source buffer (allocated by
    // load_image) may overlap with the fixed destination addresses when the
    // UKI is large (e.g. >50 MiB).  Initrd must be copied first — the
    // kernel destination range clobbers the region of the UKI buffer where
    // the initrd source data lives.
    //
    // `black_box` prevents LLVM from proving the source and destination
    // don't alias (they DO overlap), which would let it replace `memmove`
    // with a forward `memcpy` and corrupt the image.
    unsafe {
        let initrd_load_addr = INITRD_LOAD_ADDR as *mut u8;
        copy(
            core::hint::black_box(initrd_section.as_ptr()),
            core::hint::black_box(initrd_load_addr),
            initrd_section.len(),
        );

        let kernel_load_addr = KERNEL_LOAD_ADDR as *mut u8;
        copy(
            core::hint::black_box(linux_section.as_ptr()),
            core::hint::black_box(kernel_load_addr),
            linux_section.len(),
        );

        let initrd_start = initrd_load_addr as u64;
        let initrd_end = initrd_start + initrd_section.len() as u64;

        let patched_fdt = FDT_PATCH_ADDR as *mut u8;

        let fdt_size = match crate::fdt_patcher::patch_chosen(
            fdt_address, patched_fdt, cmdline_section, initrd_start, initrd_end,
        ) {
            Ok(size) => size as u64,
            Err(e) => {
                log::error!("FDT patching failed: {e}");
                0
            }
        };

        // Clean D-Cache to PoC so the kernel can read everything with MMU off.
        for &(base, size) in &[
            (kernel_load_addr as u64, linux_section.len() as u64),
            (initrd_load_addr as u64, initrd_section.len() as u64),
            (patched_fdt as u64, fdt_size),
        ] {
            let mut curr = base;
            let end = base + size;
            while curr < end {
                asm!("dc cvac, {0}", in(reg) curr);
                curr += 64;
            }
        }
        asm!("dsb sy", "isb");

        // GPIO6 boot timing marker: toggle right before jumping to the
        // kernel.  Paired with the toggle at `rust64_start`, this second
        // edge brackets ukiefi execution on a scope.
        #[cfg(feature = "platform-s32g")]
        {
            const SIUL2_0_PGPDO0: usize = 0x4009_D700;
            const PIN6_BIT: u32 = 1 << 25;
            let val = core::ptr::read_volatile(SIUL2_0_PGPDO0 as *const u32);
            core::ptr::write_volatile(SIUL2_0_PGPDO0 as *mut u32, val ^ PIN6_BIT);
        }

        asm!(
            "mrs x4, sctlr_el1",
            "bic x4, x4, #1",        // Clear M bit (MMU OFF)
            "bic x4, x4, #(1 << 2)", // Clear C bit (D-Cache OFF)
            "msr sctlr_el1, x4",
            "isb",

            "mov x1, xzr",
            "mov x2, xzr",
            "mov x3, xzr",
            "br x5",

            in("x0") patched_fdt,
            in("x5") kernel_load_addr,
            options(noreturn)
        );
    }
}


pub extern "efiapi" fn load_image(
    _boot_policy: Boolean,
    parent_image_handle: Handle,
    device_path: *mut DevicePathProtocol,
    source_buffer: *mut c_void,
    source_size: usize,
    image_handle: *mut Handle,
) -> Status {
    log::trace!("load_image: source_buffer={source_buffer:?}, source_size={source_size}");
    let dp_ref = unsafe { &*device_path };
    let parsed_dp = DevicePath::parse(dp_ref);
    log::trace!("load_image: device_path parsed OK");

    if !source_buffer.is_null() && source_size > 0 {
        log::trace!("load_image: loading from SourceBuffer at {:#x}, size={}", source_buffer as u64, source_size);

        let raw = unsafe { core::slice::from_raw_parts(source_buffer as *const u8, source_size) };
        if let Some(uki) = try_parse_uki_from_raw(raw) {
            boot_uki(uki);
        }

        // Not a UKI - fall through to normal PE loading
        let mut file = mem_file::MemoryFile::new(source_buffer as u64, source_size as u32);
        return load_from_file(
            &mut file,
            &parsed_dp,
            parent_image_handle,
            core::ptr::null_mut(),
            image_handle,
        );
    }

    match &parsed_dp {
        dp @ DevicePath::File(path) => {
            let path = crate::common::ascii_strip(path);

            let li = parent_image_handle as *const LoadedImageWrapper;
            let dh = unsafe { (*li).proto.device_handle };
            let wrapped_fs_ref = unsafe { &*(dh as *const file::FileSystemWrapper) };
            let device_handle = wrapped_fs_ref as *const _ as Handle;

            let mut file = match wrapped_fs_ref.fs.open(path) {
                Ok(file) => file,
                Err(_) => return Status::DEVICE_ERROR,
            };

            load_from_file(
                &mut file,
                dp,
                parent_image_handle,
                device_handle,
                image_handle,
            )
        }
        dp @ DevicePath::Memory(_memory_type, start, end) => {
            let mut file = mem_file::MemoryFile::new(*start, (*end - *start) as u32);
            load_from_file(&mut file, dp, parent_image_handle, core::ptr::null_mut(), image_handle)
        }
        _ => Status::UNSUPPORTED,
    }
}

fn load_from_file(
    file: &mut dyn fat::Read,
    dp: &DevicePath,
    parent_image_handle: *mut c_void,
    device_handle: *mut c_void,
    image_handle: *mut *mut c_void,
) -> Status {
    let file_size_bytes = file.get_size();
    log::trace!("load_from_file: file_size={file_size_bytes} bytes");
    let file_size = ALLOCATOR.borrow_mut().page_count(file_size_bytes as usize);
    log::trace!("load_from_file: page_count={file_size}");
    // Get free pages address
    let load_addr =
        match ALLOCATOR
            .borrow_mut()
            .find_free_pages(efi::ALLOCATE_ANY_PAGES, file_size, 0)
        {
            Some(a) => a,
            None => {
                log::warn!("load_from_file: OUT_OF_RESOURCES, no free pages for {file_size} pages");
                return Status::OUT_OF_RESOURCES;
            }
        };
    log::trace!("load_from_file: allocated at load_addr={load_addr:#x}");

    let mut l = crate::pe::Loader::new(file);
    log::trace!("load_from_file: calling pe::Loader::load({load_addr:#x})");
    let (entry_addr, load_addr, load_size) = match l.load(load_addr) {
        Ok(load_info) => load_info,
        Err(e) => {
            log::error!("load_from_file: PE load failed: {e:?}");
            return Status::DEVICE_ERROR;
        }
    };
    log::trace!("load_from_file: PE loaded at {load_addr:#x}, size={load_size}, entry={entry_addr:#x}");
    ALLOCATOR.borrow_mut().allocate_pages(
        efi::ALLOCATE_ADDRESS,
        efi::LOADER_CODE,
        file_size,
        load_addr,
    );

    let image = new_image_handle(
        dp.generate(),
        parent_image_handle,
        device_handle,
        load_addr,
        load_size,
        entry_addr,
    );

    unsafe { *image_handle = image as *mut c_void };
    log::trace!("load_from_file: image handle created at {:?}", image as *mut c_void);

    Status::SUCCESS
}

pub extern "efiapi" fn start_image(
    image_handle: Handle,
    _: *mut usize,
    _: *mut *mut Char16,
) -> Status {
    let wrapped_handle = image_handle as *const LoadedImageWrapper;
    let image_base = unsafe { (*wrapped_handle).proto.image_base } as u64;
    let image_size = unsafe { (*wrapped_handle).proto.image_size };

    log::trace!("Starting image at {image_base:#x}, size={image_size}");

    if image_base != 0 {
        if let Some(uki) = unsafe { try_parse_uki_from_loaded(image_base, image_size) } {
            boot_uki(uki);
        }
    }

    let address = unsafe { (*wrapped_handle).entry_point };
    let ptr = address as *const ();
    let code: extern "efiapi" fn(Handle, *mut efi::SystemTable) -> Status =
        // SAFETY: Entry point was set during PE load; loaded image handle points to a valid LoadedImageWrapper allocated by load_image.
        unsafe { core::mem::transmute(ptr) };
    #[allow(static_mut_refs)]
    (code)(image_handle, unsafe { ST.get() })
}

pub extern "efiapi" fn exit(_: Handle, _: Status, _: usize, _: *mut Char16) -> Status {
    Status::UNSUPPORTED
}

pub extern "efiapi" fn unload_image(_: Handle) -> Status {
    Status::UNSUPPORTED
}

pub extern "efiapi" fn exit_boot_services(_: Handle, _: usize) -> Status {
    Status::SUCCESS
}

pub extern "efiapi" fn get_next_monotonic_count(_: *mut u64) -> Status {
    Status::DEVICE_ERROR
}

pub extern "efiapi" fn stall(_microseconds: usize) -> Status {
    // No platform-specific delay implementation for AArch64; simply return success.
    Status::SUCCESS
}


pub extern "efiapi" fn set_watchdog_timer(_: usize, _: u64, _: usize, _: *mut Char16) -> Status {
    Status::UNSUPPORTED
}

pub extern "efiapi" fn connect_controller(
    _: Handle,
    _: *mut Handle,
    _: *mut DevicePathProtocol,
    _: Boolean,
) -> Status {
    Status::UNSUPPORTED
}

pub extern "efiapi" fn disconnect_controller(_: Handle, _: Handle, _: Handle) -> Status {
    Status::UNSUPPORTED
}

pub extern "efiapi" fn open_protocol(
    handle: Handle,
    guid: *mut Guid,
    out: *mut *mut c_void,
    _: Handle,
    _: Handle,
    _: u32,
) -> Status {
    if handle.is_null() || guid.is_null() || out.is_null() {
        return Status::INVALID_PARAMETER;
    }
    let hw = handle as *const HandleWrapper;
    let handle_type = unsafe { (*hw).handle_type };
    if unsafe { *guid } == r_efi::protocols::loaded_image::PROTOCOL_GUID
        && handle_type == HandleType::LoadedImage
    {
        unsafe {
            *out = &mut (*(handle as *mut LoadedImageWrapper)).proto as *mut _ as *mut c_void;
        }
        return Status::SUCCESS;
    }

    if unsafe { *guid } == r_efi::protocols::loaded_image_device_path::PROTOCOL_GUID
        && handle_type == HandleType::LoadedImage
    {
        unsafe {
            *out = (*(handle as *mut LoadedImageWrapper)).proto.file_path as *mut c_void;
        }
        return Status::SUCCESS;
    }

    if unsafe { *guid } == r_efi::protocols::simple_file_system::PROTOCOL_GUID
        && handle_type == HandleType::FileSystem
    {
        unsafe {
            *out = &mut (*(handle as *mut file::FileSystemWrapper)).proto as *mut _ as *mut c_void;
        }
        return Status::SUCCESS;
    }

    if unsafe { *guid } == r_efi::protocols::device_path::PROTOCOL_GUID
        && handle_type == HandleType::Block
    {
        unsafe {
            *out = &mut (*(handle as *mut block::BlockWrapper)).controller_path as *mut _
                as *mut c_void;
        }

        return Status::SUCCESS;
    }

    if unsafe { *guid } == r_efi::protocols::device_path::PROTOCOL_GUID
        && handle_type == HandleType::FileSystem
    {
        unsafe {
            if let Some(block_part_id) = (*(handle as *mut file::FileSystemWrapper)).block_part_id {
                *out = (&mut (*(#[allow(static_mut_refs)]
                BLOCK_WRAPPERS.get_mut().wrappers[block_part_id as usize]))
                    .controller_path) as *mut _ as *mut c_void;

                return Status::SUCCESS;
            }
        }
    }

    if unsafe { *guid } == r_efi::protocols::block_io::PROTOCOL_GUID
        && handle_type == HandleType::Block
    {
        unsafe {
            *out = &mut (*(handle as *mut block::BlockWrapper)).proto as *mut _ as *mut c_void;
        }

        return Status::SUCCESS;
    }

    if unsafe { *guid } == EFI_PARTITION_INFO_PROTOCOL_GUID
        && handle_type == HandleType::Block
    {
        unsafe {
            let bw = handle as *mut block::BlockWrapper;
            // Using 'if let' safely borrows the inner struct directly
            if let Some(ref mut part_info) = (*bw).partition_info {
                *out = part_info as *mut _ as *mut c_void;
                return Status::SUCCESS;
            }
        }
        // Fallthrough to UNSUPPORTED if partition_info is None (raw disk)
    }

    Status::UNSUPPORTED
}

pub extern "efiapi" fn close_protocol(_: Handle, _: *mut Guid, _: Handle, _: Handle) -> Status {
    Status::SUCCESS
}

pub extern "efiapi" fn open_protocol_information(
    _: Handle,
    _: *mut Guid,
    _: *mut *mut OpenProtocolInformationEntry,
    _: *mut usize,
) -> Status {
    Status::UNSUPPORTED
}

pub extern "efiapi" fn protocols_per_handle(
    _: Handle,
    _: *mut *mut *mut Guid,
    _: *mut usize,
) -> Status {
    Status::UNSUPPORTED
}

pub extern "efiapi" fn locate_handle_buffer(
    search_type: LocateSearchType,
    guid: *mut Guid,
    search_key: *mut c_void,
    no_handles: *mut usize,
    buffer: *mut *mut Handle,
) -> Status {
    let mut size = 0;
    let mut status = locate_handle(search_type, guid, search_key, &mut size, null_mut());
    
    if status != Status::BUFFER_TOO_SMALL {
        return status;
    }
    
    let mut allocated_buffer: *mut c_void = null_mut();
    status = allocate_pool(efi::LOADER_DATA, size, &mut allocated_buffer);
    
    if status != Status::SUCCESS {
        return status;
    }
    
    status = locate_handle(search_type, guid, search_key, &mut size, allocated_buffer as *mut Handle);
    
    if status == Status::SUCCESS {
        unsafe {
            *no_handles = size / core::mem::size_of::<Handle>();
            *buffer = allocated_buffer as *mut Handle;
        }
    } else {
        free_pool(allocated_buffer);
    }
    
    status
}

pub extern "efiapi" fn locate_protocol(
    _guid: *mut Guid,
    _: *mut c_void,
    _out: *mut *mut c_void,
) -> Status {
    // Return NOT_FOUND instead of UNSUPPORTED: the Linux kernel EFI stub
    // treats UNSUPPORTED as a fatal error, while NOT_FOUND is expected for
    // protocols that are simply not installed.
    Status::NOT_FOUND
}

pub extern "efiapi" fn install_multiple_protocol_interfaces(
    _: *mut Handle,
    _: *mut c_void,
    _: *mut c_void,
) -> Status {
    Status::UNSUPPORTED
}

pub extern "efiapi" fn uninstall_multiple_protocol_interfaces(
    _: Handle,
    _: *mut c_void,
    _: *mut c_void,
) -> Status {
    Status::UNSUPPORTED
}

const CRC32_TABLE: [u32; 256] = {
    let mut table = [0u32; 256];
    let mut i = 0u32;
    while i < 256 {
        let mut crc = i;
        let mut j = 0;
        while j < 8 {
            if crc & 1 != 0 {
                crc = (crc >> 1) ^ 0xEDB88320;
            } else {
                crc >>= 1;
            }
            j += 1;
        }
        table[i as usize] = crc;
        i += 1;
    }
    table
};

pub extern "efiapi" fn calculate_crc32(
    data: *mut c_void,
    data_size: usize,
    crc32: *mut u32,
) -> Status {
    if data.is_null() || data_size == 0 || crc32.is_null() {
        return Status::INVALID_PARAMETER;
    }

    let bytes =
        // SAFETY: Caller guarantees data/data_size describe a valid readable buffer per UEFI spec.
        unsafe { core::slice::from_raw_parts(data as *const u8, data_size) };
    let mut crc: u32 = 0xFFFFFFFF;

    for &byte in bytes {
        let index = ((crc ^ byte as u32) & 0xFF) as usize;
        crc = (crc >> 8) ^ CRC32_TABLE[index];
    }

    // SAFETY: Caller guarantees crc32 points to a valid writable u32 per UEFI spec.
    unsafe {
        *crc32 = crc ^ 0xFFFFFFFF;
    }

    Status::SUCCESS
}

pub extern "efiapi" fn copy_mem(dst: *mut c_void, src: *mut c_void, count: usize) {
    unsafe { core::ptr::copy(src as *const u8, dst as *mut u8, count) }
}

pub extern "efiapi" fn set_mem(dst: *mut c_void, count: usize, val: u8) {
    unsafe { core::ptr::write_bytes(dst as *mut u8, val, count) }
}

pub extern "efiapi" fn create_event_ex(
    _: u32,
    _: Tpl,
    _: Option<EventNotify>,
    _: *const c_void,
    _: *const Guid,
    _: *mut Event,
) -> Status {
    Status::UNSUPPORTED
}
