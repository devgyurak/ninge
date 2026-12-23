@ SPDX-License-Identifier: Apache-2.0
@ Timing loops shared by both sides of the memory-timing ROM. The file that includes this defines REC
@ (its record), TM1 (timer 1's registers), COPY (where the routines between `block` and `block_end` are
@ copied to) and those two labels.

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

    @ The same with the copy at COPY.
    .macro RUNC slot, name, data
    RUN \slot, \name, \data, (block - COPY)
    .endm
