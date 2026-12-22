@ SPDX-License-Identifier: Apache-2.0
@ Toon and highlight shading ROM, ARM9 side (docs/hw/render-effects.md, "Toon and highlight shading").
@ No libnds, no crt0. Loaded at 0x02000000 and entered there (docs/hw/cart-header.md). The ARM7 spins
@ (arm7.s).
@
@ Engine A shows the 3D layer as BG0 over an opaque blue rear plane (as in gxalpha). VRAM bank A is
@ written through its LCDC window first and then mapped as texture slot 0 (docs/hw/vram-banks.md).
@ TOON_TABLE entry k is the colour (k & 31) | ((3k & 31) << 5) | ((7k & 31) << 10), a distinct colour for
@ each k below 32.
@ DISP3DCNT is 09h at first (texture mapping and blending on, toon shading, bit 1 clear). After the
@ sixth VBlank the ROM sets bit 1 (highlight shading, 0Bh) and leaves the polygons as they are, so the
@ runner test reads the toon picture after 4 frames and the highlight picture after 10.
@
@ Regions (the expected picture is in crates/runner/tests/gxtoon.rs, worked out from the note):
@   R1  four flat opaque quads of polygon mode 2 with a vertex red of 0, 1, 16 and 31 (and a green of
@       31): each shows TOON_TABLE[red], the green and blue being unused; twice that, held at the
@       maximum, in highlight mode.
@   R2  a translucent quad (alpha 15) of mode 2, red 9: the colour R1 would give blends over the rear
@       plane.
@   R3  a mode 2 quad with a direct-colour 8x8 texture, red 31: the texel modulated by the table colour
@       (toon), or the same plus the table colour held at 63 (highlight).
@   R4  a mode 0 quad as a control: the vertex colour as it is in both modes.
@   R5  as R3 with red 8.
@
@ TODO(hw-unverified): the table index, the untextured result and the 6-bit widening of the table follow
@ the model of docs/hw/render-effects.md ("Unverified"); a pass says the emulator follows the note,
@ not that hardware was measured.
    .equ POWCNT1, 0x04000304
    .equ DISPCNT_A, 0x04000000
    .equ DISPSTAT, 0x04000004
    .equ DISP3DCNT, 0x04000060
    .equ CLEAR_COLOR, 0x04000350
    .equ CLEAR_DEPTH, 0x04000354
    .equ TOON_TABLE, 0x04000380
    .equ VRAMCNT_A, 0x04000240
    .equ LCDC_A, 0x06800000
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

    @ Engine A on the upper screen, the 3D engine on, texture mapping and blending on, toon shading.
    ldr r0, =POWCNT1
    ldr r1, =0x800F
    strh r1, [r0]
    ldr r0, =DISP3DCNT
    mov r1, #0x09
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

    @ The toon table: 32 halfwords.
    ldr r0, =TOON_TABLE
    ldr r1, =toondata
    ldr r2, =toondata_end
copy_toon:
    ldrh r3, [r1], #2
    strh r3, [r0], #2
    cmp r1, r2
    bne copy_toon

    @ Bank A as LCDC memory (MST 0): write the texture, then map it as texture slot 0 (MST 3, OFS 0).
    mov r2, #0x80
    ldr r0, =VRAMCNT_A
    strb r2, [r0]
    ldr r0, =LCDC_A
    ldr r1, =texdata
    ldr r2, =texdata_end
copy_tex:
    ldr r3, [r1], #4
    str r3, [r0], #4
    cmp r1, r2
    bne copy_tex
    mov r2, #0x83
    ldr r0, =VRAMCNT_A
    strb r2, [r0]

    @ The commands, one word at a time.
    ldr r7, =GXFIFO
    ldr r1, =commands
    ldr r2, =commands_end
send:
    ldr r0, [r1], #4
    str r0, [r7]
    cmp r1, r2
    bne send

    @ Wait for six VBlanks (DISPSTAT bit 0 rises six times), then switch to highlight shading.
    ldr r4, =DISPSTAT
    mov r5, #6
vblank:
    ldrh r0, [r4]
    tst r0, #1
    beq vblank
inside:
    ldrh r0, [r4]
    tst r0, #1
    bne inside
    subs r5, r5, #1
    bne vblank
    ldr r0, =DISP3DCNT
    mov r1, #0x0B
    strh r1, [r0]
spin:
    b spin
    .ltorg
commands:
    .word 0x00000060   @ VIEWPORT
    .word 0xBFFF0000   @ X1 0, Y1 0, X2 255, Y2 191
    .word 0x00000029   @ POLYGON_ATTR (toon, opaque, ID 1)
    .word 0x011F00E0
    @ R1 stripe 0: vertex red 0
    .word 0x00000040   @ BEGIN_VTXS
    .word 0x00000001
    .word 0x00000020   @ COLOR
    .word 0x000003E0
    .word 0x00000023   @ VTX_16 (16, line 24, z 0)
    .word 0x0C00F200
    .word 0x00000000
    .word 0x00000020   @ COLOR
    .word 0x000003E0
    .word 0x00000023   @ VTX_16 (16, line 72, z 0)
    .word 0x0400F200
    .word 0x00000000
    .word 0x00000020   @ COLOR
    .word 0x000003E0
    .word 0x00000023   @ VTX_16 (32, line 72, z 0)
    .word 0x0400F400
    .word 0x00000000
    .word 0x00000020   @ COLOR
    .word 0x000003E0
    .word 0x00000023   @ VTX_16 (32, line 24, z 0)
    .word 0x0C00F400
    .word 0x00000000
    @ R1 stripe 1: vertex red 1
    .word 0x00000040   @ BEGIN_VTXS
    .word 0x00000001
    .word 0x00000020   @ COLOR
    .word 0x000003E1
    .word 0x00000023   @ VTX_16 (32, line 24, z 0)
    .word 0x0C00F400
    .word 0x00000000
    .word 0x00000020   @ COLOR
    .word 0x000003E1
    .word 0x00000023   @ VTX_16 (32, line 72, z 0)
    .word 0x0400F400
    .word 0x00000000
    .word 0x00000020   @ COLOR
    .word 0x000003E1
    .word 0x00000023   @ VTX_16 (48, line 72, z 0)
    .word 0x0400F600
    .word 0x00000000
    .word 0x00000020   @ COLOR
    .word 0x000003E1
    .word 0x00000023   @ VTX_16 (48, line 24, z 0)
    .word 0x0C00F600
    .word 0x00000000
    @ R1 stripe 2: vertex red 16
    .word 0x00000040   @ BEGIN_VTXS
    .word 0x00000001
    .word 0x00000020   @ COLOR
    .word 0x000003F0
    .word 0x00000023   @ VTX_16 (48, line 24, z 0)
    .word 0x0C00F600
    .word 0x00000000
    .word 0x00000020   @ COLOR
    .word 0x000003F0
    .word 0x00000023   @ VTX_16 (48, line 72, z 0)
    .word 0x0400F600
    .word 0x00000000
    .word 0x00000020   @ COLOR
    .word 0x000003F0
    .word 0x00000023   @ VTX_16 (64, line 72, z 0)
    .word 0x0400F800
    .word 0x00000000
    .word 0x00000020   @ COLOR
    .word 0x000003F0
    .word 0x00000023   @ VTX_16 (64, line 24, z 0)
    .word 0x0C00F800
    .word 0x00000000
    @ R1 stripe 3: vertex red 31
    .word 0x00000040   @ BEGIN_VTXS
    .word 0x00000001
    .word 0x00000020   @ COLOR
    .word 0x000003FF
    .word 0x00000023   @ VTX_16 (64, line 24, z 0)
    .word 0x0C00F800
    .word 0x00000000
    .word 0x00000020   @ COLOR
    .word 0x000003FF
    .word 0x00000023   @ VTX_16 (64, line 72, z 0)
    .word 0x0400F800
    .word 0x00000000
    .word 0x00000020   @ COLOR
    .word 0x000003FF
    .word 0x00000023   @ VTX_16 (80, line 72, z 0)
    .word 0x0400FA00
    .word 0x00000000
    .word 0x00000020   @ COLOR
    .word 0x000003FF
    .word 0x00000023   @ VTX_16 (80, line 24, z 0)
    .word 0x0C00FA00
    .word 0x00000000
    @ R2 translucent toon, vertex red 9
    .word 0x00000029   @ POLYGON_ATTR (toon, alpha 15, ID 2)
    .word 0x020F00E0
    .word 0x00000040   @ BEGIN_VTXS
    .word 0x00000001
    .word 0x00000020   @ COLOR
    .word 0x00000009
    .word 0x00000023   @ VTX_16 (96, line 24, z 0)
    .word 0x0C00FC00
    .word 0x00000000
    .word 0x00000020   @ COLOR
    .word 0x00000009
    .word 0x00000023   @ VTX_16 (96, line 72, z 0)
    .word 0x0400FC00
    .word 0x00000000
    .word 0x00000020   @ COLOR
    .word 0x00000009
    .word 0x00000023   @ VTX_16 (160, line 72, z 0)
    .word 0x04000400
    .word 0x00000000
    .word 0x00000020   @ COLOR
    .word 0x00000009
    .word 0x00000023   @ VTX_16 (160, line 24, z 0)
    .word 0x0C000400
    .word 0x00000000
    @ R4 modulation control: the vertex colour as it is
    .word 0x00000029   @ POLYGON_ATTR (modulation, opaque, ID 3)
    .word 0x031F00C0
    .word 0x00000040   @ BEGIN_VTXS
    .word 0x00000001
    .word 0x00000020   @ COLOR
    .word 0x00002474
    .word 0x00000023   @ VTX_16 (16, line 96, z 0)
    .word 0x0000F200
    .word 0x00000000
    .word 0x00000020   @ COLOR
    .word 0x00002474
    .word 0x00000023   @ VTX_16 (16, line 144, z 0)
    .word 0xF800F200
    .word 0x00000000
    .word 0x00000020   @ COLOR
    .word 0x00002474
    .word 0x00000023   @ VTX_16 (80, line 144, z 0)
    .word 0xF800FA00
    .word 0x00000000
    .word 0x00000020   @ COLOR
    .word 0x00002474
    .word 0x00000023   @ VTX_16 (80, line 96, z 0)
    .word 0x0000FA00
    .word 0x00000000
    .word 0x0000002A   @ TEXIMAGE_PARAM (direct colour, 8x8, offset 0)
    .word 0x1C000000
    @ R3 textured toon, vertex red 31
    .word 0x00000029   @ POLYGON_ATTR (toon, opaque, ID 4)
    .word 0x041F00E0
    .word 0x00000040   @ BEGIN_VTXS
    .word 0x00000001
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000022   @ TEXCOORD (0, 0 texels)
    .word 0x00000000
    .word 0x00000023   @ VTX_16 (176, line 24, z 0)
    .word 0x0C000600
    .word 0x00000000
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000022   @ TEXCOORD (0, 8 texels)
    .word 0x00800000
    .word 0x00000023   @ VTX_16 (176, line 72, z 0)
    .word 0x04000600
    .word 0x00000000
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000022   @ TEXCOORD (8, 8 texels)
    .word 0x00800080
    .word 0x00000023   @ VTX_16 (240, line 72, z 0)
    .word 0x04000E00
    .word 0x00000000
    .word 0x00000020   @ COLOR
    .word 0x0000001F
    .word 0x00000022   @ TEXCOORD (8, 0 texels)
    .word 0x00000080
    .word 0x00000023   @ VTX_16 (240, line 24, z 0)
    .word 0x0C000E00
    .word 0x00000000
    @ R5 textured toon, vertex red 8
    .word 0x00000029   @ POLYGON_ATTR (toon, opaque, ID 5)
    .word 0x051F00E0
    .word 0x00000040   @ BEGIN_VTXS
    .word 0x00000001
    .word 0x00000020   @ COLOR
    .word 0x00000008
    .word 0x00000022   @ TEXCOORD (0, 0 texels)
    .word 0x00000000
    .word 0x00000023   @ VTX_16 (96, line 96, z 0)
    .word 0x0000FC00
    .word 0x00000000
    .word 0x00000020   @ COLOR
    .word 0x00000008
    .word 0x00000022   @ TEXCOORD (0, 8 texels)
    .word 0x00800000
    .word 0x00000023   @ VTX_16 (96, line 144, z 0)
    .word 0xF800FC00
    .word 0x00000000
    .word 0x00000020   @ COLOR
    .word 0x00000008
    .word 0x00000022   @ TEXCOORD (8, 8 texels)
    .word 0x00800080
    .word 0x00000023   @ VTX_16 (160, line 144, z 0)
    .word 0xF8000400
    .word 0x00000000
    .word 0x00000020   @ COLOR
    .word 0x00000008
    .word 0x00000022   @ TEXCOORD (8, 0 texels)
    .word 0x00000080
    .word 0x00000023   @ VTX_16 (160, line 96, z 0)
    .word 0x00000400
    .word 0x00000000
    .word 0x00000050   @ SWAP_BUFFERS
    .word 0x00000000   @ auto-sort, Z-buffering
commands_end:
    .balign 4
texdata:
    .hword 0x8000, 0x9C61, 0xB8C2, 0xD523, 0xF184, 0x8DE5, 0xAA46, 0xC6A7
    .hword 0xE308, 0xFF69, 0x9BCA, 0xB42B, 0xD08C, 0xECED, 0x894E, 0xA5AF
    .hword 0xC210, 0xDE71, 0xFAD2, 0x9733, 0xB394, 0xCFF5, 0xE856, 0x84B7
    .hword 0xA118, 0xBD79, 0xD9DA, 0xF63B, 0x929C, 0xAEFD, 0xCB5E, 0xE7BF
    .hword 0x8000, 0x9C61, 0xB8C2, 0xD523, 0xF184, 0x8DE5, 0xAA46, 0xC6A7
    .hword 0xE308, 0xFF69, 0x9BCA, 0xB42B, 0xD08C, 0xECED, 0x894E, 0xA5AF
    .hword 0xC210, 0xDE71, 0xFAD2, 0x9733, 0xB394, 0xCFF5, 0xE856, 0x84B7
    .hword 0xA118, 0xBD79, 0xD9DA, 0xF63B, 0x929C, 0xAEFD, 0xCB5E, 0xE7BF
texdata_end:
toondata:
    .hword 0x0000, 0x1C61, 0x38C2, 0x5523, 0x7184, 0x0DE5, 0x2A46, 0x46A7
    .hword 0x6308, 0x7F69, 0x1BCA, 0x342B, 0x508C, 0x6CED, 0x094E, 0x25AF
    .hword 0x4210, 0x5E71, 0x7AD2, 0x1733, 0x3394, 0x4FF5, 0x6856, 0x04B7
    .hword 0x2118, 0x3D79, 0x59DA, 0x763B, 0x129C, 0x2EFD, 0x4B5E, 0x67BF
toondata_end:
