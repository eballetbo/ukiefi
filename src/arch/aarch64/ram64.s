/* SPDX-License-Identifier: Apache-2.0 */
/* Copyright (C) 2022 Akira Moroo */

.section .text.boot, "ax"
.global ram64_start
.global efi_image_size
.global efi_image_offset

ram64_start:
  /*
   * This header follows the AArch64 Linux kernel image header [1] to load
   * as a PE binary by the hypervisor.
   *
   * [1] https://docs.kernel.org/arm64/booting.html#call-the-kernel-image
   */
  add x13, x18, #0x16     /* code0: UEFI "MZ" signature magic instruction */
  b jump_to_rust          /* code1 */

  .quad efi_image_offset	/* text_offset */
  .quad efi_image_size    /* image_size */
  .quad 0                 /* flags */
  .quad 0                 /* res2 */
  .quad 0                 /* res3 */
  .quad 0                 /* res4 */

  .long 0x644d5241        /* "ARM\x64" magic number */
  .long 0                 /* res5 */
  .align 3

jump_to_rust:
  /* x0 holds the FDT pointer passed by the bootloader / hypervisor.
   * Preserve it -- do NOT overwrite with a compile-time constant.       */

  /* setup stack */
  ldr x30, =stack_end
  mov sp, x30

  /* Enable FP/SIMD at EL1 before entering Rust -- the compiler may emit
   * NEON instructions in function prologues (target has +neon,+fp-armv8). */
  mrs x12, CPACR_EL1
  orr x12, x12, #(0x3 << 20)   /* FPEN = 0b11: no trap */
  msr CPACR_EL1, x12
  isb

  /* Zero BSS -- ATF only loads the file content, BSS is beyond that. */
  ldr x12, =bss_start
  ldr x13, =bss_end
.Lzero_bss:
  cmp x12, x13
  b.ge .Lzero_done
  str xzr, [x12], #8
  b .Lzero_bss
.Lzero_done:

  /* x0: pointer to device tree (from loader) */
  b rust64_start
