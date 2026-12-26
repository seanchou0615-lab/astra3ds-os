OUTPUT_FORMAT("elf32-littlearm", "elf32-bigarm", "elf32-littlearm")
OUTPUT_ARCH(arm)
ENTRY(_start)

PHDRS
{
  code   PT_LOAD FLAGS(5) /* Read | Execute */;
  rodata PT_LOAD FLAGS(4) /* Read */;
  data   PT_LOAD FLAGS(6) /* Read | Write */;
}

SECTIONS
{
  . = 0x00100000;
  .text : ALIGN(0x1000) {
    KEEP(*(.init))
    *(.text .text.*)
    . = ALIGN(0x1000);
  } :code

  .rodata : ALIGN(0x1000) {
    *(.rodata .rodata.*)
    . = ALIGN(0x1000);
  } :rodata

  .data : ALIGN(0x1000) {
    *(.data .data.*)
    . = ALIGN(4);
  } :data

  .bss : ALIGN(4) {
    __bss_start__ = .;
    *(.bss .bss.* COMMON)
    . = ALIGN(4);
    __bss_end__ = .;
  } :data

  /DISCARD/ : { *(.ARM.exidx*) *(.ARM.extab*) *(.note*) *(.comment*) }
}
