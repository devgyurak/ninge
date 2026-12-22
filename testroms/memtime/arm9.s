@ SPDX-License-Identifier: Apache-2.0
@ Memory-timing ROM, ARM9 side: gives VRAM bank C to the ARM7 (docs/hw/vram-banks.md) and spins.
@ No libnds, no crt0. The ARM7 side does the timing (arm7.s).
    .section .text, "ax"
    .arm
    .global _start
_start:
    mov r0, #0x04000000
    mov r1, #0x82               @ VRAMCNT_C: enabled, MST 2, offset 0 = ARM7 06000000h
    strb r1, [r0, #0x242]
spin:
    b spin
