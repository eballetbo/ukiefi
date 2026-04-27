# NXP S32G (Bare-Metal ATF BL33) -- Testing Guide

## Prerequisites

### Host tools

- AArch64 cross-compiler (`aarch64-linux-gnu-` toolchain).
- `dtc` (device tree compiler), usually part of the cross-toolchain or
  available as a standalone package.
- `make`, `git`, standard build utilities.
- **Serial console** connected to LinFlexD0 UART (115200 8N1).

### Hardware

- **S32G3 RDB3 board** (or compatible S32G EVB) with QSPI NOR flash
  and eMMC populated.

### External repositories

The ATF build requires two NXP vendor repositories that are **not**
part of the ukiefi tree:

| Repository | URL | Branch / Tag |
|------------|-----|--------------|
| ARM Trusted Firmware (NXP fork) | `https://github.com/nxp-auto-linux/arm-trusted-firmware.git` | `release/bsp46.0-2.10.25` |
| U-Boot (NXP fork) | `https://github.com/nxp-auto-linux/u-boot` | `release/bsp46.0-2022.04` |

U-Boot is needed even though ukiefi replaces U-Boot as BL33 -- the
ATF build uses U-Boot's `mkimage` tool and its `u-boot-s32.cfgout`
configuration file to produce the QSPI-bootable image.

## Step 1: Clone the vendor repositories

```bash
git clone https://github.com/nxp-auto-linux/arm-trusted-firmware.git \
    -b release/bsp46.0-2.10.25 atf-nxp-auto

git clone https://github.com/nxp-auto-linux/u-boot \
    -b release/bsp46.0-2022.04 u-boot-nxp
```

## Step 2: Build U-Boot (mkimage + cfgout only)

U-Boot must be configured and built to produce `tools/mkimage` and
`u-boot-s32.cfgout`.  A full U-Boot build is not required, but the
config step generates the cfgout file:

```bash
cd u-boot-nxp
make ARCH=arm CROSS_COMPILE=aarch64-linux-gnu- s32g399ardb3_qspi_defconfig
make ARCH=arm CROSS_COMPILE=aarch64-linux-gnu- -j$(nproc)
cd ..
```

After this, the two artifacts needed by ATF are:
- `u-boot-nxp/tools/mkimage`
- `u-boot-nxp/u-boot-s32.cfgout` (contains `BOOT_FROM qspi`)

## Step 3: Build ukiefi

```bash
cd <ukiefi-workspace>

# Debug build
cargo build-s32g

# Release build
cargo build-s32g --release
```

The binary is produced at:
- Debug: `target/aarch64-unknown-none/debug/ukiefi-s32g`
- Release: `target/aarch64-unknown-none/release/ukiefi-s32g`

## Step 4: Build ATF with ukiefi as BL33

The ATF build packages ukiefi into a FIP image alongside BL2, BL31,
and the DDR firmware.  The key variables are:

| Variable | Purpose |
|----------|---------|
| `PLAT` | Target platform (e.g. `s32g399ardb3`) |
| `S32_LINUX_KERNEL_AS_BL33=1` | Use the Linux kernel image header format for BL33 (required for ukiefi) |
| `S32_BL33_AT_EL2=0` | Drop to EL1 before entering BL33 (set to `1` for EL2) |
| `BL33` | Path to the ukiefi binary |
| `BL33_ENTRYPOINT` | Entry point address (must match the linker script `ram_min`) |
| `DDR_FW_BIN_PATH` | Path to the DDR PHY training firmware binary |
| `MKIMAGE` | Path to U-Boot's `mkimage` tool |
| `MKIMAGE_DIR` | Path to the U-Boot build directory (for `u-boot-s32.cfgout`) |

### Release build

```bash
cd atf-nxp-auto

make ARCH=aarch64 CROSS_COMPILE=aarch64-linux-gnu- PLAT=s32g399ardb3 \
    S32_LINUX_KERNEL_AS_BL33=1 \
    S32_BL33_AT_EL2=0 \
    BL33=<ukiefi-workspace>/target/aarch64-unknown-none/release/ukiefi-s32g \
    BL33_ENTRYPOINT=0xF8FA0000 \
    DDR_FW_BIN_PATH=contrib/s32g399ardb3/ddr_fw_ecc_off.bin \
    MKIMAGE=<u-boot-nxp>/tools/mkimage \
    MKIMAGE_DIR=<u-boot-nxp>/
```

### Debug build

```bash
make ARCH=aarch64 CROSS_COMPILE=aarch64-linux-gnu- PLAT=s32g399ardb3 \
    DEBUG=1 \
    S32_LINUX_KERNEL_AS_BL33=1 \
    S32_USE_LINFLEX_IN_BL31=1 \
    S32_BL33_AT_EL2=0 \
    BL33=<ukiefi-workspace>/target/aarch64-unknown-none/debug/ukiefi-s32g \
    BL33_ENTRYPOINT=0xF8FA0000 \
    DDR_FW_BIN_PATH=contrib/s32g399ardb3/ddr_fw_ecc_off.bin \
    MKIMAGE=<u-boot-nxp>/tools/mkimage \
    MKIMAGE_DIR=<u-boot-nxp>/
```

`S32_USE_LINFLEX_IN_BL31=1` enables ATF serial output through BL31,
useful for debugging the handoff to ukiefi.

### Build output

The ATF build produces two files that must be flashed to QSPI:

| File | Path | Description |
|------|------|-------------|
| `bl2_w_dtb.s32` | `build/s32g399ardb3/release/bl2_w_dtb.s32` | IVT + BL2 image with S32CC QSPI header (produced by `mkimage -T s32ccimage`) |
| `fip.bin` | `build/s32g399ardb3/release/fip.bin` | Firmware Image Package containing BL31, DDR FW, and ukiefi (BL33) |

## Step 5: Flash to QSPI NOR

The exact flashing method depends on the board and available tooling
(e.g. U-Boot `sf probe; sf update`, an external JTAG/SWD programmer,
or NXP's S32 Debug Probe).

## Step 6: Prepare the eMMC

The eMMC must contain a GPT-partitioned disk with:

- An **EFI System Partition** with `\EFI\BOOT\BOOTAA64.EFI` (ukiboot).
- A **`ukiboot_a`** partition (type GUID
  `DF331E4D-BE00-463F-B4A7-8B43E18FB53A`) containing the UKI.
- Optionally a **`ukibootctl`** partition for A/B slot metadata.
- Optionally a **"DTB" partition on QSPI NOR** containing the board
  DTB for Linux (memory-mapped at `0x0138_0000`).

## Running

Power on the board (or reset).  ATF loads from QSPI, initializes DDR,
and jumps to ukiefi.  Monitor the LinFlexD0 serial console.

## Expected output (successful boot)

Release builds show only NOTICE and ERROR messages:

```
NOTICE:  Booting ukiefi v0.5.0 (FDT)
NOTICE:  Found bootloader: \EFI\BOOT\BOOTAA64.EFI
...
```

Debug builds show all levels:

```
VERBOSE: SIMD, MMU initialized
NOTICE:  Booting ukiefi v0.5.0 (FDT)
VERBOSE: eMMC: DDR52, 50 MHz, 8-bit bus
VERBOSE: Found EFI partition
VERBOSE: Filesystem ready
NOTICE:  Found bootloader: \EFI\BOOT\BOOTAA64.EFI
VERBOSE: Executable loaded
...
```

## Common failures

| Symptom | Cause | Fix |
|---------|-------|-----|
| No serial output after ATF messages | BL33 entry point mismatch | Verify `BL33_ENTRYPOINT=0xF8FA0000` in ATF build matches the linker script `ram_min` |
| `eMMC init failed` | USDHC clock or pinctrl not configured | Check that PERIPH_PLL is locked (ATF responsibility); verify SDHC pad mux in `usdhc.rs` |
| `Failed to find EFI partition` | eMMC has no GPT or no ESP | Re-partition the eMMC with a valid GPT and EFI System Partition |
| `Failed to load default EFI binary` | ukiboot not on the ESP | Verify `\EFI\BOOT\BOOTAA64.EFI` exists on the EFI System Partition |
| GMAC not working in Linux | SCMI clock enable failed or pinctrl missing | Check ATF SCMI service is functional; verify SIUL2 MSCR/IMCR configuration in `boot_services.rs` |
| Linux boots with wrong DTB | QSPI DTB partition missing or corrupt | Verify the QSPI "DTB" partition contains a valid FDT at `0x0138_0000`; ukiefi falls back to the ATF DTB if QSPI DTB is invalid |
