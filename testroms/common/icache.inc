@ SPDX-License-Identifier: Apache-2.0
@ ICACHE_ON: turns the ARM9's instruction cache on for main RAM, as a program's startup code does.
@ Without it every opcode comes over the bus and a loop is many times slower
@ (docs/hw/memory-timing.md, "ARM9"). The data cache stays off, so the CPU, the DMA and the ARM7 see
@ the same main RAM. Uses r0. The registers are in docs/hw/cp15.md.
    .macro ICACHE_ON
    mov r0, #0
    mcr p15, 0, r0, c7, c5, 0       @ empty the instruction cache
    mcr p15, 0, r0, c6, c2, 0       @ protection regions 2-7: off
    mcr p15, 0, r0, c6, c3, 0
    mcr p15, 0, r0, c6, c4, 0
    mcr p15, 0, r0, c6, c5, 0
    mcr p15, 0, r0, c6, c6, 0
    mcr p15, 0, r0, c6, c7, 0
    mcr p15, 0, r0, c2, c0, 0       @ no data region is cached,
    mcr p15, 0, r0, c3, c0, 0       @ and none goes through the write buffer
    mov r0, #0x3F
    mcr p15, 0, r0, c6, c0, 0       @ region 0: all 4 GiB
    mov r0, #0x02000000
    orr r0, r0, #0x2B
    mcr p15, 0, r0, c6, c1, 0       @ region 1: main RAM, 4 MiB
    mov r0, #2
    mcr p15, 0, r0, c2, c0, 1       @ opcodes from region 1 are cached
    mov r0, #0xF
    mcr p15, 0, r0, c5, c0, 0       @ both regions: full access, data
    mcr p15, 0, r0, c5, c0, 1       @ and opcodes
    mrc p15, 0, r0, c1, c0, 0
    orr r0, r0, #0x1000             @ the instruction cache
    orr r0, r0, #1                  @ and the protection unit on
    mcr p15, 0, r0, c1, c0, 0
    .endm
