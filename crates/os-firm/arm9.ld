/* ARM946E-S Bare-Metal Linker Script for 3DS .firm (loaded by boot9strap / Luma chainloader) */
OUTPUT_FORMAT("elf32-littlearm", "elf32-littlearm", "elf32-littlearm")
OUTPUT_ARCH(arm)
ENTRY(_start_arm9)

MEMORY
{
    /* ARM9 Internal RAM safe payload region (0x08006000 .. 0x080F0000) */
    ARM9_RAM (rwx) : ORIGIN = 0x08006000, LENGTH = 936K
}

SECTIONS
{
    .text : ALIGN(4)
    {
        KEEP(*(.text.boot))
        *(.text .text.*)
    } > ARM9_RAM

    .rodata : ALIGN(4)
    {
        *(.rodata .rodata.*)
    } > ARM9_RAM

    .data : ALIGN(4)
    {
        *(.data .data.*)
    } > ARM9_RAM

    .bss (NOLOAD) : ALIGN(16)
    {
        __bss_start = .;
        *(.bss .bss.* COMMON)
        __bss_end = .;
    } > ARM9_RAM

    . = ALIGN(16);
    __stack_bottom = .;
    . += 0x8000; /* 32 KB ARM9 Supervisor Stack */
    __stack_top = .;
}
