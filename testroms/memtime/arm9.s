@ SPDX-License-Identifier: Apache-2.0
@ Memory-timing ROM, ARM9 side (docs/hw/memory-timing.md, "ARM9"). No libnds, no crt0. Loaded and
@ entered at 0x02000000 (docs/hw/cart-header.md). It gives VRAM bank C to the ARM7
@ (docs/hw/vram-banks.md) and then does its own timing as arm7.s does.
@
@ Timer 1 counts bus cycles (F/1), two ARM9 cycles each. The code of slots 0-4 and 9-11 is copied to the
@ ITCM and runs there; that of slots 5-8 runs where it is, in main RAM. The data cache is always off, the
@ instruction cache is on for slots 7 and 8.
@
@ Record at 0x02005100, one word per slot:
@   0  64 LDRs from the ITCM                   1  64 LDRs from main RAM
@   2  64 LDMs of 4 words from main RAM        3  64 LDMs of 12 words from main RAM
@   4  64 LDRs from an I/O register
@   5  64 instructions run from main RAM       6  128 instructions run from main RAM
@   7  as slot 5 with the instruction cache    8  as slot 6 with the instruction cache
@   9  DMA 3 copies 64 words in main RAM      10  DMA 3 copies 128 words in main RAM
@  11  as slot 9 with a loop of 100 rounds in the ITCM before the timer is read
@ Slots 9-11 read the timer over the bus, so the read waits for the end of the DMA (docs/hw/dma.md, "The
@ CPU during a transfer").
@ Slot 12: sentinel, written last.
    .equ REC, 0x02005100
    .equ MAIN, 0x02006100
    .equ COPY, 0x01FF8000       @ the ITCM, in the last mirror of its 32 MiB
    .equ ITCM_DATA, 0x01FFF000
    .equ IO_DATA, 0x04000210    @ IE
    .equ TM1, 0x04000104
    .equ DMA3SAD, 0x040000D4    @ then DMA3DAD and DMA3CNT
    .include "common/icache.inc"
    .include "memtime/timed.inc"

    .section .text, "ax"
    .arm
    .global _start
_start:
    @ Protection unit and caches off, the ITCM on over 32 MiB from address 0.
    mov r0, #0x20
    mcr p15, 0, r0, c9, c1, 1
    mrc p15, 0, r0, c1, c0, 0
    bic r0, r0, #0x1000
    bic r0, r0, #5
    orr r0, r0, #0x40000
    mcr p15, 0, r0, c1, c0, 0

    mov r0, #0x04000000
    mov r1, #0x82               @ VRAMCNT_C: enabled, MST 2, offset 0 = ARM7 06000000h
    strb r1, [r0, #0x242]

    ldr r0, =block
    ldr r1, =COPY
    ldr r2, =block_end
copy:
    ldr r3, [r0], #4
    str r3, [r1], #4
    cmp r0, r2
    blo copy

    RUNC 0, ldr1, ITCM_DATA
    RUNC 1, ldr1, MAIN
    RUNC 2, ldm4, MAIN
    RUNC 3, ldm12, MAIN
    RUNC 4, ldr1, IO_DATA
    RUNC 9, dma64, DMA3SAD
    RUNC 10, dma128, DMA3SAD
    RUNC 11, dma64loop, DMA3SAD
    RUN 5, nop64, 0
    RUN 6, nop128, 0
    ICACHE_ON
    RUN 7, nop64, 0
    RUN 8, nop128, 0
    ldr r0, =(REC + 4 * 12)
    ldr r1, =0x600DF00D
    str r1, [r0]
spin:
    b spin
    .ltorg

    @ A routine like those of TIMED: DMA 3 copies \words words within main RAM, and a loop of \rounds
    @ rounds runs beside it. In: r0 = DMA3SAD.
    .macro COPY_BY_DMA name, words, rounds
\name:
    ldr r2, =MAIN
    add r3, r2, #0x1000
    ldr r4, =(0x84000000 | \words)  @ enable, 32-bit, start at once
    mov r5, #\rounds
    ldr r13, =TM1
    mov r12, #0
    str r12, [r13]
    mov r12, #0x00800000
    str r12, [r13]
    stmia r0, {r2-r4}
    .if \rounds
1:  subs r5, r5, #1
    bne 1b
    .endif
    ldrh r1, [r13]
    bx r14
    .ltorg
    .endm

    TIMED nop64, 64, mov r2, r2
    TIMED nop128, 128, mov r2, r2

block:
    TIMED ldm4, 64, ldmia r0, {r1-r4}
    TIMED ldm12, 64, ldmia r0, {r1-r12}
    TIMED ldr1, 64, ldr r1, [r0]
    COPY_BY_DMA dma64, 64, 0
    COPY_BY_DMA dma128, 128, 0
    COPY_BY_DMA dma64loop, 64, 100
block_end:
