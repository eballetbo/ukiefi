# NXP S32G (Bare-Metal ATF BL33) -- Architecture Overview

UKIEFI runs on the NXP S32G SoC as the BL33 non-secure payload, loaded
by ARM Trusted Firmware (ATF) from a FIP image on QSPI flash.  ATF
performs early SoC initialization (PLLs, DDR, GIC) and hands control to
UKIEFI at EL1 with the FDT pointer in x0.

## Boot Flow

```mermaid
flowchart TD
    ATF_BL2["ATF BL2 (QSPI FIP)"]
    ATF_BL2 -->|"loads BL31 + BL33"| ATF_BL31["ATF BL31 (EL3 runtime)"]
    ATF_BL31 -->|"x0=FDT, EL1, pc=0xF8FA0000"| entry["ram64_start"]
    entry --> simd["setup_simd"]
    simd --> mmu["paging::setup (identity-map MMU, 4 GiB)"]
    mmu --> fdt_parse["Parse + relocate FDT to 0x80000000"]
    fdt_parse --> emmc_init["eMMC init (USDHC, PERIPH_DFS3, DDR52)"]
    emmc_init --> gpt["GPT partition scan"]
    gpt --> fat["Mount FAT16 filesystem (EFI SP)"]
    fat --> pe["Load PE bootloader (BOOTAA64.EFI)"]
    pe --> ukiboot["Transfer control to ukiboot"]
    ukiboot --> slot["A/B slot selection (ukibootctl)"]
    slot --> uki["Read UKI from raw ukiboot_a partition"]
    uki --> intercept["ukiefi intercepts LoadImage → detect UKI"]
    intercept --> qspi_dtb["Load board DTB from QSPI → FDT_START"]
    qspi_dtb --> gmac["GMAC0 RGMII pinctrl + SCMI clock enable"]
    gmac --> copy["Copy .initrd then .linux (black_box for overlap)"]
    copy --> patch["Patch FDT /chosen (bootargs, initrd)"]
    patch --> cache["D-cache clean, disable MMU"]
    cache --> linux["Branch to Linux kernel"]
```

## Clock Configuration

ATF configures the PERIPH_PLL VCO to 2 GHz (for UART) but skips
`enable_sdhc_clock()` when booting from QSPI.  UKIEFI configures
the eMMC clock chain:

```
PERIPH_PLL VCO (2 GHz, configured by ATF)
  → PERIPH_DFS port 2 (MFI=1, MFN=9 → 800 MHz)
    → MC_CGM0 MUX14 (source=28, PERIPH_DFS3)
      → MUX14_DC0 (÷2 → 400 MHz module clock)
        → USDHC internal divider (÷4 → 100 MHz pre-DDR)
          → DDR ÷2 → 50 MHz SD bus clock
```

The eMMC operates in DDR52 mode (52 MHz DDR, 8-bit bus), achieving
~75 MB/s throughput.

### GMAC Clocking (SCMI)

The GMAC0 Ethernet controller clocks are managed by ATF's SCMI clock
service.  Linux's `s32-dwmac` driver requests clocks via SCMI at
runtime, but the RX RGMII clock requires the external PHY's RX_CLK
signal to be routed through the SIUL2 input mux **before** ATF can
switch MC_CGM6 mux 2 to the `GMAC0_EXT_RX` source (SELCTL=38).
U-Boot handles this via its GMAC driver probe; UKIEFI replicates the
same sequence in `enable_scmi_clocks()`:

1. Configure SIUL2 MSCR/IMCR for GMAC0 RGMII pads (including IMCR
   529-535, 538 which route external RX signals to the GMAC).
2. Enable clocks via SCMI in U-Boot's order:

```
SCMI CLOCK_CONFIG_SET(24)  → GMAC0_AXI       (enable only)
SCMI CLOCK_RATE_SET(18)    → GMAC0_RX_RGMII  (125 MHz)
SCMI CLOCK_CONFIG_SET(18)  → GMAC0_RX_RGMII  (enable)
SCMI CLOCK_RATE_SET(19)    → GMAC0_TX_RGMII  (125 MHz)
SCMI CLOCK_CONFIG_SET(19)  → GMAC0_TX_RGMII  (enable)
SCMI CLOCK_RATE_SET(15)    → GMAC0_TS        (200 MHz)
SCMI CLOCK_CONFIG_SET(15)  → GMAC0_TS        (enable)
```

The SCMI client (`src/scmi.rs`) communicates with ATF BL31 via the
Shared Memory Transport (SMT) mailbox at `0xD000_0000`, using
synchronous SMC calls (function ID `0xC200_00FE`).  D-cache
clean/invalidate operations bracket each SMC to ensure coherency
between EL1 (UKIEFI) and EL3 (ATF).

## Physical Memory Map

The S32G has two 2 GiB DDR banks.  UKIEFI uses the first bank only.
The MMIO region spans the full 2 GiB peripheral space below DRAM.

```
 Physical Address Space (NXP S32G)
 ==================================

 0x0000_0000 +---------------------------+
             |   Device MMIO region      |  2 GiB (mapped as Device memory, XN)
             |                           |
 0x0138_0000 |   QSPI "DTB" partition    |  board DTB (~20 KiB, memory-mapped)
             |                           |
 0x401C_8000 |   LinFlexD0 UART          |  serial console
 0x401C_C000 |   LinFlexD1 UART          |
 0x402F_0000 |   USDHC                   |  eMMC host controller (64 KiB)
             |                           |
 0x4003_0000 |   MC_CGM0                 |  clock generation module
 0x4003_C000 |   PERIPH_PLL             |  peripheral PLL
 0x4005_8000 |   PERIPH_DFS             |  divided frequency synthesizer
 0x4009_C240 |   SIUL2_0 MSCR          |  pad mux control registers
 0x4009_CA40 |   SIUL2_0 IMCR          |  input mux control registers
 0x4033_C000 |   GMAC0 (DWMAC)         |  Ethernet MAC (8 KiB)
 0x4053_C000 |   MC_CGM6               |  clock gen (GMAC muxes, S32G3)
             |                           |
 0x8000_0000 +---------------------------+  ← DRAM start (first 2 GiB bank)
             |   FDT reserved slot       |  2 MiB (dram::FDT_START)
 0x8020_0000 +---------------------------+
             |   ACPI reserved slot      |  2 MiB (dram::ACPI_START)
 0x8040_0000 +---------------------------+  ← KERNEL_START / PAYLOAD_START
             |   PE bootloader load area |  ukiboot loaded here by PE loader
             |   (also: FDT_PATCH_ADDR)  |
             |   ...                     |
 0x8200_0000 |   KERNEL_LOAD_ADDR       |  KERNEL_START + 0x01C0_0000
             |   ...                     |
 0x8600_0000 |   INITRD_LOAD_ADDR       |  KERNEL_START + 0x05C0_0000
             |   ...                     |
             |   (free DRAM)             |
             |                           |
 0xF8FA_0000 +---------------------------+  ← ram_min / BL33_ENTRYPOINT
             |   .text.boot              |  ram64_start entry point
             |   .text                   |
             |   .data / .rodata / .bss  |
             |   .stack (128 KiB)        |
             |   ukiefi_end              |
             +---------------------------+
             |   (ATF reserved region)   |  BL31, PMEM above ukiefi
 0xFFFF_FFFF +---------------------------+  ← DRAM end (first 2 GiB bank)
```

## Key Addresses

| Symbol              | Address        | Source                         |
|---------------------|----------------|--------------------------------|
| MMIO_START          | `0x0000_0000`  | `s32g.rs`                      |
| QSPI_DTB_ADDR      | `0x0138_0000`  | `s32g.rs` (board DTB in QSPI)  |
| LinFlexD0           | `0x401C_8000`  | `s32g.rs` (UART console)       |
| USDHC               | `0x402F_0000`  | `s32g.rs` (eMMC controller)    |
| MMIO_END / DRAM_BASE| `0x8000_0000`  | `s32g.rs`                      |
| FDT_START           | `0x8000_0000`  | `layout.rs` (= dram::START)    |
| ACPI_START          | `0x8020_0000`  | `layout.rs`                    |
| KERNEL_START        | `0x8040_0000`  | `layout.rs` / linker script    |
| KERNEL_LOAD_ADDR    | `0x8200_0000`  | `boot_services.rs`             |
| INITRD_LOAD_ADDR    | `0x8600_0000`  | `boot_services.rs`             |
| SCMI_SHMEM_BASE     | `0xD000_0000`  | `s32g.rs` (SMT mailbox for ATF) |
| ram_min             | `0xF8FA_0000`  | linker script / ATF BL33_ENTRYPOINT |
| DRAM end            | `0xFFFF_FFFF`  | S32G first DDR bank (2 GiB)    |

## Peripherals

| Device      | Type         | Address        | Notes                     |
|-------------|--------------|----------------|---------------------------|
| UART        | LinFlexD     | `0x401C_8000`  | Pre-initialized by ATF    |
| eMMC        | USDHC        | `0x402F_0000`  | DDR52, 8-bit, 50 MHz bus  |
| Clock gen   | MC_CGM0      | `0x4003_0000`  | MUX14 for SDHC clock      |
| PLL         | PERIPH_PLL   | `0x4003_C000`  | 2 GHz VCO (set by ATF)    |
| DFS         | PERIPH_DFS   | `0x4005_8000`  | Port 2 → 800 MHz for SDHC |
| Ethernet    | DWMAC (GMAC0)| `0x4033_C000`  | RGMII, clocked via SCMI   |
| SIUL2       | Pad control  | `0x4009_C240`  | MSCR/IMCR for pin muxing  |
| SCMI SHM    | SMT mailbox  | `0xD000_0000`  | Shared memory for ATF SCMI|

There is no PCI bus, no virtio, and no PL031 RTC on this platform.
Block storage is eMMC only, accessed through the USDHC host controller.

## eMMC Storage

UKIEFI configures the eMMC through a multi-stage initialization:

1. **Module clock** -- PERIPH_DFS3 configured for 800 MHz, routed
   through MC_CGM0 MUX14 with ÷2 to produce 400 MHz module clock.
   Falls back to FIRC (48 MHz) if the PERIPH_PLL is not locked.
2. **Card enumeration** -- Standard MMC protocol (CMD0/CMD1/CMD2/CMD3/
   CMD7) at 400 kHz identification clock.
3. **8-bit SDR** -- CMD6 SWITCH to 8-bit bus width, clock raised to
   26 MHz (Full Speed).
4. **High Speed** -- CMD6 SWITCH to HS timing, clock raised to 52 MHz.
5. **DDR52** -- CMD6 SWITCH to DDR 8-bit bus width, `MIX_CTRL.DDR_EN`
   set in USDHC, clock re-configured for DDR divider compensation.

Data transfers use PIO for single-block reads (CMD17) and SDMA for
multi-block reads (CMD18), with 32 MiB maximum chunk size per transfer.

## GMAC Ethernet

UKIEFI does not use Ethernet itself but must pre-configure the GMAC0
peripheral so Linux's `s32-dwmac` driver can probe.  On S32G3, the
GMAC RX clocks are routed through MC_CGM6 (at `0x4053_C000`), and ATF
manages the mux switch via its SCMI clock service.  The mux switch
requires the external PHY RX_CLK signal to be physically routed to the
SoC through SIUL2 input mux registers.

The initialization in `enable_scmi_clocks()` / `setup_gmac_pinctrl()`:

1. **SIUL2 pinctrl** -- Configure MSCR registers for GMAC0 RGMII pads
   (pins 60-61 MDIO, pin 66 TX_CLK, pins 67-71 TX data, pins 72-77
   RX data) and IMCR input mux registers (527, 529-535, 538) to route
   external signals to the GMAC.
2. **SCMI clock enable** -- Send `CLOCK_RATE_SET` + `CLOCK_CONFIG_SET`
   messages to ATF for GMAC0_AXI (24), GMAC0_RX_RGMII (18),
   GMAC0_TX_RGMII (19), and GMAC0_TS (15).

## FDT Handling

ATF passes a minimal FDT pointer in x0 following the ARM64 boot
protocol.  On S32G, ATF places the FDT in the BL33 image region (near
`0xF8F9_4000`, just below the ukiefi binary).  This ATF DTB is used
for early boot (memory discovery) but is **not** suitable for Linux --
it lacks the full board description (clock parents, eMMC node, pin
muxing, etc.).

### Early boot (ATF DTB)

1. The FDT pointer is received in x0 (preserved by `ram64.s`).
2. `fdt::StartInfo::new()` relocates the FDT to `dram::FDT_START`
   (`0x8000_0000`), well below the ukiefi binary, preventing the
   FDT from being clobbered by stack or BSS growth.
3. The FDT is parsed for memory discovery and `/chosen` node.

### QSPI DTB for Linux Boot

Linux requires the full board DTB, which is stored in the "DTB"
partition of the QSPI NOR flash.  The S32G maps QSPI flash into the
CPU address space as a 512 MiB window starting at `0x0000_0000`, so
the DTB partition is accessible at `0x0138_0000`.

Because this region is mapped as **Device memory** by the MMU, normal
`memcpy`-style operations are unsafe (the ARMv8-A architecture
prohibits unaligned accesses, speculative reads, and wide NEON loads on
Device memory).  UKIEFI copies the DTB into DRAM using byte-by-byte
`core::ptr::read_volatile` reads.

The load sequence (`load_qspi_dtb()` in `boot_services.rs`):

1. Read the FDT magic (`0xD00DFEED`) and `totalsize` fields from
   `QSPI_DTB_ADDR` using volatile 32-bit reads.
2. Validate magic and size (must be 48 B .. 192 KiB).
3. Copy `totalsize` bytes from the QSPI region into `dram::FDT_START`
   (`0x8000_0000`), overwriting the ATF DTB which is no longer needed.
4. Return the DRAM pointer to the caller.

If the QSPI region does not contain a valid FDT (bad magic or out-of-
range size), the loader logs a warning and falls back to the ATF DTB.

```
QSPI NOR Flash (memory-mapped)
================================
0x0000_0000 +---------------------------+
            |  QSPI window (512 MiB)    |  Mapped as Device-nGnRnE memory
            |  ...                       |
0x0138_0000 |  "DTB" partition           |  Board DTB (~20 KiB)
            |  ...                       |
0x2000_0000 +---------------------------+
```

### FDT patching

Before booting Linux, the (board) FDT is patched and written to
`FDT_PATCH_ADDR` (`0x8040_0000`) with `bootargs`,
`linux,initrd-start`, and `linux,initrd-end`.

| Constant           | Value         | Description                      |
|--------------------|---------------|----------------------------------|
| `QSPI_DTB_ADDR`   | `0x0138_0000` | QSPI flash offset of board DTB  |
| `QSPI_DTB_MAX_SIZE`| `0x3_0000`   | Max DTB size (192 KiB)          |
| `FDT_START`        | `0x8000_0000` | DRAM slot for relocated DTB     |
| `FDT_PATCH_ADDR`   | `0x8040_0000` | Patched DTB passed to Linux     |

## ATF Dependencies

UKIEFI relies on ATF for the following (not re-initialized):

| Responsibility           | ATF configures                    |
|--------------------------|-----------------------------------|
| DDR controller           | Full DRAM init                    |
| PERIPH_PLL VCO           | 2 GHz (used by UART and SDHC)    |
| LinFlexD0 UART           | Baud rate, pin mux                |
| GICv3                    | Interrupt controller init         |
| Exception level           | Drop from EL3 → EL1              |

UKIEFI handles on its own: SDHC pin mux, USDHC clock (PERIPH_DFS3,
MUX14), USDHC host controller, eMMC card enumeration, GMAC RGMII
pin mux, and GMAC clock enable via SCMI.

## Image Copy and Overlap

The UKI source buffer (allocated by the EFI `LoadImage` path) overlaps
with the fixed kernel destination address (`0x8200_0000`).  The initrd
is copied first because the kernel copy would clobber the initrd source
data in the UKI buffer.

Both copies use `core::ptr::copy` (memmove semantics) wrapped with
`core::hint::black_box` on the source and destination pointers.  This
prevents LLVM from proving non-aliasing and replacing the memmove with
a forward memcpy, which would corrupt the kernel image in the overlap
region (~29 MB onward in release builds).

## Build and Run

```bash
# Build (debug -- all log levels)
cargo build-s32g

# Build (release -- NOTICE and ERROR only)
cargo build-s32g --release

# Binary location
target/aarch64-unknown-none/release/ukiefi-s32g
```

Release builds show only NOTICE and ERROR messages on the serial
console.  Debug builds show all levels (VERBOSE, INFO, WARNING,
NOTICE, ERROR).

The binary must be packaged into an ATF FIP image as the BL33 payload
and flashed to the QSPI NOR.  See [TESTING.md](../TESTING.md) for
flashing instructions.
