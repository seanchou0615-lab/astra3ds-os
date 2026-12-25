/* 3DS ARM9 & ARM11 Bare-Metal Startup Stubs */

.section .text.boot, "ax"
.arm
.global _start_arm9
_start_arm9:
    /* 關閉 ARM9 IRQ 與 FIQ 中斷並切入 Supervisor 模式 (0x13) */
    msr cpsr_c, #0xD3

    /* 保留 B9S / Chainloader 傳入的 r0 (argc) 與 r1 (argv) */
    mov r4, r0
    mov r5, r1

    /* 設定堆疊指標 */
    ldr sp, =__stack_top

    /* 清空 .bss 區段 */
    ldr r0, =__bss_start
    ldr r1, =__bss_end
    mov r2, #0
1:
    cmp r0, r1
    strlt r2, [r0], #4
    blt 1b

    /* 呼叫 Rust 核心進入點 kmain_arm9(argc, argv) */
    mov r0, r4
    mov r1, r5
    bl kmain_arm9

.Lhalt9:
    /* 等待中斷 (ARMv5TE CP15 Wait-For-Interrupt) */
    mov r0, #0
    mcr p15, 0, r0, c7, c0, 4
    b .Lhalt9
