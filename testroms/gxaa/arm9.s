@ SPDX-License-Identifier: Apache-2.0
@ Anti-aliasing ROM, ARM9 side (docs/hw/render-effects.md, "Anti-aliasing"). No libnds, no crt0. Loaded at
@ 0x02000000 and entered there (docs/hw/cart-header.md). The ARM7 spins (arm7.s).
@
@ Engine A shows the 3D layer as BG0 over an opaque blue rear plane (as in gxalpha). DISP3DCNT is 18h:
@ anti-aliasing (bit 4) and blending (bit 3). Each region is an opaque red quad of 64 x 48 pixels (with
@ anti-aliasing a quad keeps its lower edge, so it covers 49 lines, but not a vertical right edge) whose
@ left edge is a vertical line inside a pixel, so the crossing is exact. The pixel the edge is in is
@ drawn with the alpha of its covered part (in 1/32) and blends with the rear plane:
@   R1  left edge at 16.25, alpha 24      R2  16.5, alpha 16      R3  16.75, alpha 8
@   R4  16 + 1/32: 248/256 covered, alpha 31, so opaque
@   R5  16 + 2/32: alpha 30               R6  16 + 31/32: 8/256 covered, alpha 1
@ The whole of anti-aliasing is the model of docs/hw/render-effects.md; GBATEK gives no formula.
@
@ TODO(hw-unverified): the coverage, its quantization and the blend with the rear plane are the
@ model's (docs/hw/render-effects.md, "Unverified"); a pass says the emulator follows the note, not
@ that hardware was measured.
    .equ POWCNT1, 0x04000304
    .equ DISPCNT_A, 0x04000000
    .equ DISP3DCNT, 0x04000060
    .equ CLEAR_COLOR, 0x04000350
    .equ CLEAR_DEPTH, 0x04000354
    .equ GXFIFO, 0x04000400

    .section .text, "ax"
    .arm
    .global _start
_start:
    @ Protection unit and caches off, so every access reaches the bus.
    mrc p15, 0, r0, c1, c0, 0
    bic r0, r0, #0x00001000
    bic r0, r0, #0x00000005
    mcr p15, 0, r0, c1, c0, 0
    nop
    nop
    nop

    @ Engine A on the upper screen, the 3D engine on, anti-aliasing and blending on.
    ldr r0, =POWCNT1
    ldr r1, =0x800F
    strh r1, [r0]
    ldr r0, =DISP3DCNT
    mov r1, #0x18
    strh r1, [r0]
    @ The rear plane: opaque blue, polygon ID 0, at the far depth.
    ldr r0, =CLEAR_COLOR
    ldr r1, =0x001F7C00
    str r1, [r0]
    ldr r0, =CLEAR_DEPTH
    ldr r1, =0x7FFF
    strh r1, [r0]
    ldr r0, =DISPCNT_A
    ldr r1, =0x00010108
    str r1, [r0]

    @ The commands, one word at a time.
    ldr r7, =GXFIFO
    ldr r1, =commands
    ldr r2, =commands_end
send:
    ldr r0, [r1], #4
    str r0, [r7]
    cmp r1, r2
    bne send
spin:
    b spin
    .ltorg
commands:
    .word 0x00000060   @ VIEWPORT
    .word 0xBFFF0000   @ X1 0, Y1 0, X2 255, Y2 191
    @ R1 left edge at 16.25: pixel 16 is three quarters covered, alpha 24
    .word 0x00000029   @ POLYGON_ATTR (opaque, ID 1)
    .word 0x011F00C0
    .word 0x00000040   @ BEGIN_VTXS
    .word 0x00000001
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (16.25, line 24, z 0)
    .word 0x0C00F208
    .word 0x00000000
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (16.25, line 72, z 0)
    .word 0x0400F208
    .word 0x00000000
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (80.0, line 72, z 0)
    .word 0x0400FA00
    .word 0x00000000
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (80.0, line 24, z 0)
    .word 0x0C00FA00
    .word 0x00000000
    @ R2 left edge at 16.5: alpha 16
    .word 0x00000029   @ POLYGON_ATTR (opaque, ID 2)
    .word 0x021F00C0
    .word 0x00000040   @ BEGIN_VTXS
    .word 0x00000001
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (96.5, line 24, z 0)
    .word 0x0C00FC10
    .word 0x00000000
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (96.5, line 72, z 0)
    .word 0x0400FC10
    .word 0x00000000
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (160.0, line 72, z 0)
    .word 0x04000400
    .word 0x00000000
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (160.0, line 24, z 0)
    .word 0x0C000400
    .word 0x00000000
    @ R3 left edge at 16.75: alpha 8
    .word 0x00000029   @ POLYGON_ATTR (opaque, ID 3)
    .word 0x031F00C0
    .word 0x00000040   @ BEGIN_VTXS
    .word 0x00000001
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (176.75, line 24, z 0)
    .word 0x0C000618
    .word 0x00000000
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (176.75, line 72, z 0)
    .word 0x04000618
    .word 0x00000000
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (240.0, line 72, z 0)
    .word 0x04000E00
    .word 0x00000000
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (240.0, line 24, z 0)
    .word 0x0C000E00
    .word 0x00000000
    @ R4 left edge at 16 + 1/32: 248/256 covered, opaque
    .word 0x00000029   @ POLYGON_ATTR (opaque, ID 4)
    .word 0x041F00C0
    .word 0x00000040   @ BEGIN_VTXS
    .word 0x00000001
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (16.03125, line 96, z 0)
    .word 0x0000F201
    .word 0x00000000
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (16.03125, line 144, z 0)
    .word 0xF800F201
    .word 0x00000000
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (80.0, line 144, z 0)
    .word 0xF800FA00
    .word 0x00000000
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (80.0, line 96, z 0)
    .word 0x0000FA00
    .word 0x00000000
    @ R5 left edge at 16 + 2/32: 240/256 covered, alpha 30
    .word 0x00000029   @ POLYGON_ATTR (opaque, ID 5)
    .word 0x051F00C0
    .word 0x00000040   @ BEGIN_VTXS
    .word 0x00000001
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (96.0625, line 96, z 0)
    .word 0x0000FC02
    .word 0x00000000
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (96.0625, line 144, z 0)
    .word 0xF800FC02
    .word 0x00000000
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (160.0, line 144, z 0)
    .word 0xF8000400
    .word 0x00000000
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (160.0, line 96, z 0)
    .word 0x00000400
    .word 0x00000000
    @ R6 left edge at 16 + 31/32: 8/256 covered, alpha 1
    .word 0x00000029   @ POLYGON_ATTR (opaque, ID 6)
    .word 0x061F00C0
    .word 0x00000040   @ BEGIN_VTXS
    .word 0x00000001
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (176.96875, line 96, z 0)
    .word 0x0000061F
    .word 0x00000000
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (176.96875, line 144, z 0)
    .word 0xF800061F
    .word 0x00000000
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (240.0, line 144, z 0)
    .word 0xF8000E00
    .word 0x00000000
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (240.0, line 96, z 0)
    .word 0x00000E00
    .word 0x00000000
    .word 0x00000050   @ SWAP_BUFFERS
    .word 0x00000000   @ auto-sort, Z-buffering
commands_end:
