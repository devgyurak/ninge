@ SPDX-License-Identifier: Apache-2.0
@ Memory-timing ROM, ARM7 side (docs/hw/memory-timing.md, "ARM7"). No libnds, no crt0. Loaded and
@ entered at 0x02380000 (docs/hw/cart-header.md).
@
@ Timer 1 counts bus cycles (F/1) around 64 instructions of one kind. The code of slots 0-5 is
@ copied to ARM7 WRAM and runs there; that of slots 6 and 7 runs where it is, in main RAM. Every count
@ includes the same few cycles of starting and reading the timer, so the test compares differences.
@
@ Record at 0x02005000, one word per slot:
@   0  64 LDMs of 4 words from main RAM        1  64 LDMs of 12 words from main RAM
@   2  64 LDMs of 4 words from VRAM            3  64 LDMs of 12 words from VRAM
@   4  64 LDRs from main RAM                   5  64 LDRs from ARM7 WRAM
@   6  64 instructions run from main RAM       7  128 instructions run from main RAM
@ Slot 8: sentinel, written last.
    .equ REC, 0x02005000
    .equ MAIN, 0x02006000
    .equ VRAM, 0x06000000
    .equ WRAM, 0x03800000
    .equ WRAM_DATA, 0x03808000
    .equ TM1, 0x04000104

    @ A routine that runs \count times \insn between a start of timer 1 and a read of it. In: r0 the
    @ data address, r14 the return address. Out: r1 the count. It uses r1-r13 and no stack.
    .macro TIMED name, count, insn:vararg
\name:
    ldr r13, =TM1
    mov r12, #0
    str r12, [r13]
    mov r12, #0x00800000        @ start, F/1, reload 0
    str r12, [r13]
    .rept \count
    \insn
    .endr
    ldrh r1, [r13]
    bx r14
    .ltorg
    .endm

    @ Runs the routine \name with r0 = \data and records its count. \moved is how far below its place in
    @ main RAM the copy to run is: 0 for the routine itself.
    .macro RUN slot, name, data, moved=0
    ldr r0, =\data
    ldr r2, =\name
    ldr r3, =\moved
    sub r2, r2, r3
    mov r14, pc
    bx r2
    ldr r2, =(REC + 4 * \slot)
    str r1, [r2]
    .endm

    @ The same with the copy in WRAM.
    .macro RUNW slot, name, data
    RUN \slot, \name, \data, (block - WRAM)
    .endm

    .section .text, "ax"
    .arm
    .global _start
_start:
    ldr r0, =block
    ldr r1, =WRAM
    ldr r2, =block_end
copy:
    ldr r3, [r0], #4
    str r3, [r1], #4
    cmp r0, r2
    blo copy

    @ VRAMSTAT bit 0: bank C is the ARM7's.
    ldr r0, =0x04000240
wait:
    ldrb r1, [r0]
    tst r1, #1
    beq wait

    RUNW 0, ldm4, MAIN
    RUNW 1, ldm12, MAIN
    RUNW 2, ldm4, VRAM
    RUNW 3, ldm12, VRAM
    RUNW 4, ldr1, MAIN
    RUNW 5, ldr1, WRAM_DATA
    RUN 6, nop64, 0
    RUN 7, nop128, 0
    ldr r0, =(REC + 4 * 8)
    ldr r1, =0x600DF00D
    str r1, [r0]
spin:
    b spin
    .ltorg

    TIMED nop64, 64, mov r2, r2
    TIMED nop128, 128, mov r2, r2

block:
    TIMED ldm4, 64, ldmia r0, {r1-r4}
    TIMED ldm12, 64, ldmia r0, {r1-r12}
    TIMED ldr1, 64, ldr r1, [r0]
block_end:
