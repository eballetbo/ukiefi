ENTRY(ram64_start)

/* Memory layout (NXP S32G, ATF BL33):
    DRAM:      [0x8000_0000 - 0xffff_ffff]  (first 2 GiB bank)
    FDT:       [0x8000_0000 - 0x801f_ffff)  (placed by ukiefi for kernel)
    ACPI:      [0x8020_0000 - 0x803f_ffff)
    payload:   [0x8040_0000 - ...]          (UKI / kernel load target)
    ...
    BL33 (ukiefi): [0xF8FA_0000 - ...]     (loaded by ATF from FIP)

   ATF default: BL33_ENTRYPOINT = 0xF8FA0000, BL33 image size = 7 MiB.
   ATF passes FDT pointer in x0 and enters at EL2.                     */
ram_min = 0xF8FA0000;

/* This value must be identical with arch::aarch64::layout::map::dram::KERNEL_START. */
PAYLOAD_START = 0x80400000;

efi_image_size = ukiefi_end - ram_min;
efi_image_offset = ram_min - PAYLOAD_START;

SECTIONS
{
  /* Mapping the program headers and note into RAM makes the file smaller. */
  . = ram_min;

  /* These sections are mapped into RAM from the file. Omitting :ram from
     later sections avoids emitting empty sections in the final binary.       */
  code_start = .;
  .text.boot  : { *(.text.boot)        }
  .text       : { *(.text .text.*)     }
  . = ALIGN(64K);
  code_end = .;

  data_start = .;
  .data       : { *(.data .data.*)     }
  .rodata     : { *(.rodata .rodata.*) }
  .got        : { *(.got .got.*)       }

  /* The BSS section isn't mapped from file data. It is just zeroed in RAM. */
  . = ALIGN(8);
  bss_start = .;
  .bss : {
    *(.bss .bss.*)
  }
  . = ALIGN(8);
  bss_end = .;
  . = ALIGN(4K);
  data_end = .;

  stack_start = .;
  .stack (NOLOAD) : ALIGN(4K) { . += 128K; }
  stack_end = .;

  /* Strip symbols from the output binary (comment out to get symbols) */
  /DISCARD/ : {
    *(.symtab)
    *(.strtab)
  }

  . = ALIGN(4K);
  ukiefi_end = .;
}
