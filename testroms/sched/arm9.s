@ SPDX-License-Identifier: Apache-2.0
@ Scheduler ROM, ARM9 side: counts forever, storing the counter at 0x02001000 after every
@ increment. Loaded and entered at 0x02000000 (docs/hw/cart-header.md). No libnds.
@
@ Time per frame (docs/hw/memory-timing.md, "ARM9", in master cycles; code and counter are in main
@ RAM and no cache is on): the prologue is 3 opcodes of 18. The loop is `add` 18, `str` 18 + 20 and
@ `b` 18 + 2 * 18, so 110. The counters this gives are in crates/runner/tests/scheduler.rs.
    .section .text, "ax"
    .arm
    .global _start
_start:
    mov r1, #0x02000000
    orr r1, r1, #0x1000
    mov r0, #0
loop:
    add r0, r0, #1
    str r0, [r1]
    b loop
    @ ndstool failed with "Failed to seek footer" on a 4-byte binary; this padding fixed it.
    .space 28, 0
