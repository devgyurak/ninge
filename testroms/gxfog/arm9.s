@ SPDX-License-Identifier: Apache-2.0
@ Fog ROM, ARM9 side (docs/hw/render-effects.md, "Fog"). No libnds, no crt0. Loaded at 0x02000000
@ and
@ entered there (docs/hw/cart-header.md). The ARM7 spins (arm7.s).
@
@ Engine A shows the 3D layer as BG0 over an opaque blue rear plane (as in gxalpha) whose fog flag
@ is
@ clear, so only polygons are fogged. DISP3DCNT is 288h: fog (bit 7), blending (bit 3) and a fog
@ shift of
@ 2, so a step of 100h. FOG_OFFSET is 1000h, so boundary n is 1000h + 100h x (n + 1): 1100h to
@ 3000h.
@ Fog compares the 15-bit depth, the 24-bit one without its low 9 bits.
@ FOG_TABLE entry n is min(8 + 4n, 126), and 127 for entry 31. FOG_COLOR is the colour 5, 20, 12 at
@ alpha 31 (the alpha stays 31 so the 2D layer shows the colour as it is).
@ The quads are flat at z = -4096 + k, a 24-bit depth of k x FFFFFFh / 2000h (the view volume's near
@ plane is at -4096) and a 15-bit one of that >> 9, about 4k.
@
@ Regions (the expected picture is in crates/runner/tests/gxfog.rs, worked out from the note):
@   R1  k = 500, 15-bit depth 1999: before the first boundary (1100h = 4352), density 8 (entry 0).
@   R2  k = 1500, depth 5999: between boundaries 6 and 7, the density interpolated from entries 6,
@ 7.
@   R3  k = 2400, depth 9599: between boundaries 20 and 21, so its density differs from R4's.
@   R4  k = 3500, depth 13999: past the last boundary: density 127, which counts as 128.
@   R5  as R2 with POLYGON_ATTR bit 15 clear: not fogged.
@   R6  an opaque quad (k = 1500) without the fog bit and a smaller, nearer translucent green quad
@ over
@       its middle with it: the flag is ANDed, so the clear flag stays and nothing is fogged. (A
@       flag that the translucent pixel replaced would fog the middle.)
@
@ TODO(hw-unverified): the depth scale, the interpolation and the blend follow the model of
@ docs/hw/render-effects.md ("Unverified"); a pass says the emulator follows the note, not that
@ hardware was measured.
    .equ POWCNT1, 0x04000304
    .equ DISPCNT_A, 0x04000000
    .equ DISP3DCNT, 0x04000060
    .equ CLEAR_COLOR, 0x04000350
    .equ CLEAR_DEPTH, 0x04000354
    .equ FOG_COLOR, 0x04000358
    .equ FOG_OFFSET, 0x0400035C
    .equ FOG_TABLE, 0x04000360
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

    @ Engine A on the upper screen, the 3D engine on, fog and blending on.
    ldr r0, =POWCNT1
    ldr r1, =0x800F
    strh r1, [r0]
    ldr r0, =DISP3DCNT
    ldr r1, =0x288
    strh r1, [r0]
    @ The rear plane: opaque blue, polygon ID 0, fog flag clear, at the far depth.
    ldr r0, =CLEAR_COLOR
    ldr r1, =0x001F7C00
    str r1, [r0]
    ldr r0, =CLEAR_DEPTH
    ldr r1, =0x7FFF
    strh r1, [r0]
    ldr r0, =DISPCNT_A
    ldr r1, =0x00010108
    str r1, [r0]
    @ The fog colour, the offset and the 32 densities (bytes).
    ldr r0, =FOG_COLOR
    ldr r1, =0x001F3285
    str r1, [r0]
    ldr r0, =FOG_OFFSET
    ldr r1, =0x1000
    strh r1, [r0]
    ldr r0, =FOG_TABLE
    ldr r1, =fogdata
    ldr r2, =fogdata_end
copy_fog:
    ldrb r3, [r1], #1
    strb r3, [r0], #1
    cmp r1, r2
    bne copy_fog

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
    @ R1 z -3596: before the first boundary
    .word 0x00000029   @ POLYGON_ATTR (ID 1, alpha 31, fog on)
    .word 0x011F80C0
    .word 0x00000040   @ BEGIN_VTXS
    .word 0x00000001
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (16, line 24, z -3596)
    .word 0x0C00F200
    .word 0x0000F1F4
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (16, line 72, z -3596)
    .word 0x0400F200
    .word 0x0000F1F4
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (80, line 72, z -3596)
    .word 0x0400FA00
    .word 0x0000F1F4
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (80, line 24, z -3596)
    .word 0x0C00FA00
    .word 0x0000F1F4
    @ R2 z -2596: between two boundaries
    .word 0x00000029   @ POLYGON_ATTR (ID 2, alpha 31, fog on)
    .word 0x021F80C0
    .word 0x00000040   @ BEGIN_VTXS
    .word 0x00000001
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (96, line 24, z -2596)
    .word 0x0C00FC00
    .word 0x0000F5DC
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (96, line 72, z -2596)
    .word 0x0400FC00
    .word 0x0000F5DC
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (160, line 72, z -2596)
    .word 0x04000400
    .word 0x0000F5DC
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (160, line 24, z -2596)
    .word 0x0C000400
    .word 0x0000F5DC
    @ R3 z -1696: between boundaries 20 and 21
    .word 0x00000029   @ POLYGON_ATTR (ID 3, alpha 31, fog on)
    .word 0x031F80C0
    .word 0x00000040   @ BEGIN_VTXS
    .word 0x00000001
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (176, line 24, z -1696)
    .word 0x0C000600
    .word 0x0000F960
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (176, line 72, z -1696)
    .word 0x04000600
    .word 0x0000F960
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (240, line 72, z -1696)
    .word 0x04000E00
    .word 0x0000F960
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (240, line 24, z -1696)
    .word 0x0C000E00
    .word 0x0000F960
    @ R4 z -596: past the last boundary
    .word 0x00000029   @ POLYGON_ATTR (ID 4, alpha 31, fog on)
    .word 0x041F80C0
    .word 0x00000040   @ BEGIN_VTXS
    .word 0x00000001
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (16, line 96, z -596)
    .word 0x0000F200
    .word 0x0000FDAC
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (16, line 144, z -596)
    .word 0xF800F200
    .word 0x0000FDAC
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (80, line 144, z -596)
    .word 0xF800FA00
    .word 0x0000FDAC
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (80, line 96, z -596)
    .word 0x0000FA00
    .word 0x0000FDAC
    @ R5 as R2 with the fog bit clear
    .word 0x00000029   @ POLYGON_ATTR (ID 5, alpha 31, fog off)
    .word 0x051F00C0
    .word 0x00000040   @ BEGIN_VTXS
    .word 0x00000001
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (96, line 96, z -2596)
    .word 0x0000FC00
    .word 0x0000F5DC
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (96, line 144, z -2596)
    .word 0xF800FC00
    .word 0x0000F5DC
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (160, line 144, z -2596)
    .word 0xF8000400
    .word 0x0000F5DC
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (160, line 96, z -2596)
    .word 0x00000400
    .word 0x0000F5DC
    @ R6 an opaque quad without the fog bit, a nearer translucent quad with it
    .word 0x00000029   @ POLYGON_ATTR (ID 6, alpha 31, fog off)
    .word 0x061F00C0
    .word 0x00000040   @ BEGIN_VTXS
    .word 0x00000001
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (176, line 96, z -2596)
    .word 0x00000600
    .word 0x0000F5DC
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (176, line 144, z -2596)
    .word 0xF8000600
    .word 0x0000F5DC
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (240, line 144, z -2596)
    .word 0xF8000E00
    .word 0x0000F5DC
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (240, line 96, z -2596)
    .word 0x00000E00
    .word 0x0000F5DC
    @ R6 translucent green over the middle: ANDed with the clear flag it stays unfogged
    .word 0x00000029   @ POLYGON_ATTR (ID 7, alpha 15, fog on)
    .word 0x070F80C0
    .word 0x00000040   @ BEGIN_VTXS
    .word 0x00000001
    .word 0x00000020   @ COLOR
    .word 0x000003E0
    .word 0x00000023   @ VTX_16 (184, line 102, z -2597)
    .word 0xFF000700
    .word 0x0000F5DB
    .word 0x00000020   @ COLOR
    .word 0x000003E0
    .word 0x00000023   @ VTX_16 (184, line 138, z -2597)
    .word 0xF9000700
    .word 0x0000F5DB
    .word 0x00000020   @ COLOR
    .word 0x000003E0
    .word 0x00000023   @ VTX_16 (232, line 138, z -2597)
    .word 0xF9000D00
    .word 0x0000F5DB
    .word 0x00000020   @ COLOR
    .word 0x000003E0
    .word 0x00000023   @ VTX_16 (232, line 102, z -2597)
    .word 0xFF000D00
    .word 0x0000F5DB
    .word 0x00000050   @ SWAP_BUFFERS
    .word 0x00000000   @ auto-sort, Z-buffering
commands_end:
fogdata:
    .byte 8, 12, 16, 20, 24, 28, 32, 36
    .byte 40, 44, 48, 52, 56, 60, 64, 68
    .byte 72, 76, 80, 84, 88, 92, 96, 100
    .byte 104, 108, 112, 116, 120, 124, 126, 127
fogdata_end:
