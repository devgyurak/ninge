@ SPDX-License-Identifier: Apache-2.0
@ Edge marking ROM, ARM9 side (docs/hw/render-effects.md, "Edge marking"). No libnds, no crt0. Loaded at
@ 0x02000000 and entered there (docs/hw/cart-header.md). The ARM7 spins (arm7.s).
@
@ Engine A shows the 3D layer as BG0 over an opaque blue rear plane of polygon ID 0 (as in gxalpha).
@ DISP3DCNT is 20h: edge marking only. EDGE_COLOR k is a distinct colour (palette_colour(40 + k) of
@ the runner tests). Auto-sort, Z-buffering. With edge marking on a quad keeps its lower edge, so it
@ covers one more line than its height, but not a vertical right edge.
@
@ Regions (the expected picture is in crates/runner/tests/gxedgemark.rs, worked out from the note):
@   R1  one quad of ID 1: its outline is marked against the rear plane (ID 0).
@   R2  two quads of ID 1 side by side: the outline of both, nothing between them.
@   R3  quads of ID 1 and 2 side by side at one depth: the outline, nothing between them (the depth is
@       not less).
@   R4  a far quad of ID 1 beside a near quad of ID 2: the near quad's left column is marked against
@       the far one; the far quad's right column is not.
@   R5  a quad of ID 9: its outline takes EDGE_COLOR[1] (ID >> 3).
@   R6  a quad of ID 0, the rear plane's ID: no edge anywhere.
@
@ TODO(hw-unverified): which pixels are edges and the screen-border rule follow the model of
@ docs/hw/render-effects.md ("Unverified"); a pass says the emulator follows the note, not that
@ hardware was measured.
    .equ POWCNT1, 0x04000304
    .equ DISPCNT_A, 0x04000000
    .equ DISP3DCNT, 0x04000060
    .equ EDGE_COLOR, 0x04000330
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

    @ Engine A on the upper screen, the 3D engine on, edge marking on.
    ldr r0, =POWCNT1
    ldr r1, =0x800F
    strh r1, [r0]
    ldr r0, =DISP3DCNT
    mov r1, #0x20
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

    @ The eight edge colours.
    ldr r0, =EDGE_COLOR
    ldr r1, =edgedata
    ldr r2, =edgedata_end
copy_edge:
    ldrh r3, [r1], #2
    strh r3, [r0], #2
    cmp r1, r2
    bne copy_edge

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
    @ R1 one quad, ID 1
    .word 0x00000029   @ POLYGON_ATTR (opaque, ID 1)
    .word 0x011F00C0
    .word 0x00000040   @ BEGIN_VTXS
    .word 0x00000001
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (16, line 24, z 0)
    .word 0x0C00F200
    .word 0x00000000
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (16, line 72, z 0)
    .word 0x0400F200
    .word 0x00000000
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (80, line 72, z 0)
    .word 0x0400FA00
    .word 0x00000000
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (80, line 24, z 0)
    .word 0x0C00FA00
    .word 0x00000000
    @ R2 two quads of ID 1, side by side
    .word 0x00000029   @ POLYGON_ATTR (opaque, ID 1)
    .word 0x011F00C0
    .word 0x00000040   @ BEGIN_VTXS
    .word 0x00000001
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (96, line 24, z 0)
    .word 0x0C00FC00
    .word 0x00000000
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (96, line 72, z 0)
    .word 0x0400FC00
    .word 0x00000000
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (128, line 72, z 0)
    .word 0x04000000
    .word 0x00000000
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (128, line 24, z 0)
    .word 0x0C000000
    .word 0x00000000
    @ 
    .word 0x00000029   @ POLYGON_ATTR (opaque, ID 1)
    .word 0x011F00C0
    .word 0x00000040   @ BEGIN_VTXS
    .word 0x00000001
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (128, line 24, z 0)
    .word 0x0C000000
    .word 0x00000000
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (128, line 72, z 0)
    .word 0x04000000
    .word 0x00000000
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (160, line 72, z 0)
    .word 0x04000400
    .word 0x00000000
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (160, line 24, z 0)
    .word 0x0C000400
    .word 0x00000000
    @ R3 quads of ID 1 and 2 at one depth
    .word 0x00000029   @ POLYGON_ATTR (opaque, ID 1)
    .word 0x011F00C0
    .word 0x00000040   @ BEGIN_VTXS
    .word 0x00000001
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (176, line 24, z 0)
    .word 0x0C000600
    .word 0x00000000
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (176, line 72, z 0)
    .word 0x04000600
    .word 0x00000000
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (208, line 72, z 0)
    .word 0x04000A00
    .word 0x00000000
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (208, line 24, z 0)
    .word 0x0C000A00
    .word 0x00000000
    @ 
    .word 0x00000029   @ POLYGON_ATTR (opaque, ID 2)
    .word 0x021F00C0
    .word 0x00000040   @ BEGIN_VTXS
    .word 0x00000001
    .word 0x00000020   @ COLOR
    .word 0x000003E0
    .word 0x00000023   @ VTX_16 (208, line 24, z 0)
    .word 0x0C000A00
    .word 0x00000000
    .word 0x00000020   @ COLOR
    .word 0x000003E0
    .word 0x00000023   @ VTX_16 (208, line 72, z 0)
    .word 0x04000A00
    .word 0x00000000
    .word 0x00000020   @ COLOR
    .word 0x000003E0
    .word 0x00000023   @ VTX_16 (240, line 72, z 0)
    .word 0x04000E00
    .word 0x00000000
    .word 0x00000020   @ COLOR
    .word 0x000003E0
    .word 0x00000023   @ VTX_16 (240, line 24, z 0)
    .word 0x0C000E00
    .word 0x00000000
    @ R4 far quad of ID 1, near quad of ID 2
    .word 0x00000029   @ POLYGON_ATTR (opaque, ID 1)
    .word 0x011F00C0
    .word 0x00000040   @ BEGIN_VTXS
    .word 0x00000001
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (16, line 96, z 500)
    .word 0x0000F200
    .word 0x000001F4
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (16, line 144, z 500)
    .word 0xF800F200
    .word 0x000001F4
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (48, line 144, z 500)
    .word 0xF800F600
    .word 0x000001F4
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (48, line 96, z 500)
    .word 0x0000F600
    .word 0x000001F4
    @ 
    .word 0x00000029   @ POLYGON_ATTR (opaque, ID 2)
    .word 0x021F00C0
    .word 0x00000040   @ BEGIN_VTXS
    .word 0x00000001
    .word 0x00000020   @ COLOR
    .word 0x000003E0
    .word 0x00000023   @ VTX_16 (48, line 96, z -500)
    .word 0x0000F600
    .word 0x0000FE0C
    .word 0x00000020   @ COLOR
    .word 0x000003E0
    .word 0x00000023   @ VTX_16 (48, line 144, z -500)
    .word 0xF800F600
    .word 0x0000FE0C
    .word 0x00000020   @ COLOR
    .word 0x000003E0
    .word 0x00000023   @ VTX_16 (80, line 144, z -500)
    .word 0xF800FA00
    .word 0x0000FE0C
    .word 0x00000020   @ COLOR
    .word 0x000003E0
    .word 0x00000023   @ VTX_16 (80, line 96, z -500)
    .word 0x0000FA00
    .word 0x0000FE0C
    @ R5 ID 9: EDGE_COLOR[1]
    .word 0x00000029   @ POLYGON_ATTR (opaque, ID 9)
    .word 0x091F00C0
    .word 0x00000040   @ BEGIN_VTXS
    .word 0x00000001
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (96, line 96, z 0)
    .word 0x0000FC00
    .word 0x00000000
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (96, line 144, z 0)
    .word 0xF800FC00
    .word 0x00000000
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (160, line 144, z 0)
    .word 0xF8000400
    .word 0x00000000
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (160, line 96, z 0)
    .word 0x00000400
    .word 0x00000000
    @ R6 ID 0, the rear plane's ID: no edge
    .word 0x00000029   @ POLYGON_ATTR (opaque, ID 0)
    .word 0x001F00C0
    .word 0x00000040   @ BEGIN_VTXS
    .word 0x00000001
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (176, line 96, z 0)
    .word 0x00000600
    .word 0x00000000
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (176, line 144, z 0)
    .word 0xF8000600
    .word 0x00000000
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (240, line 144, z 0)
    .word 0xF8000E00
    .word 0x00000000
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000023   @ VTX_16 (240, line 96, z 0)
    .word 0x00000E00
    .word 0x00000000
    .word 0x00000050   @ SWAP_BUFFERS
    .word 0x00000000   @ auto-sort, Z-buffering
commands_end:
    .balign 4
edgedata:
    .hword 0x6308
    .hword 0x7F69
    .hword 0x1BCA
    .hword 0x342B
    .hword 0x508C
    .hword 0x6CED
    .hword 0x094E
    .hword 0x25AF
edgedata_end:
