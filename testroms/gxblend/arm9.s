@ SPDX-License-Identifier: Apache-2.0
@ 3D-over-2D blend ROM, ARM9 side (docs/hw/blending.md, "The 3D layer"). No libnds, no crt0. Loaded at
@ 0x02000000 and entered there (docs/hw/cart-header.md). The ARM7 spins (arm7.s).
@
@ Engine A shows the 3D layer as BG0 (priority 0) over the text layer BG1 (priority 1) and the
@ backdrop. The rear plane is transparent (alpha 0) and DISP3DCNT is 0, so the 3D engine itself blends
@ nothing: each quad reaches the 2D engine with its own colour and its polygon's alpha.
@
@ BG1 covers lines 0-95 with 8-pixel columns of two colours in turn (palette entries 1 and 2); below
@ line 96 it is transparent and the backdrop (entry 0) shows.
@
@ BLDCNT is 0x0241: BG0 the first target, alpha blending, BG1 the second target and the backdrop not.
@ BLDALPHA is EVA 3, EVB 5: a pair the blend must not use, since the 3D layer brings its own alpha.
@
@ Five quads of one colour, lines 24-143, 32 pixels wide, of alpha 31, 24, 16, 8 and 1. Above line 96
@ each blends with BG1 by its alpha; below, over the backdrop, each shows its plain colour. The
@ expected picture is in crates/runner/tests/gxblend.rs, worked out from the note.
@
@ TODO(hw-unverified): the weights of the blend, and that it needs a second target below, follow the
@ model of docs/hw/blending.md ("Unverified"); a pass says the emulator follows the note, not that
@ hardware was measured.
    .equ POWCNT1, 0x04000304
    .equ DISPCNT_A, 0x04000000
    .equ BG0CNT, 0x04000008
    .equ BLDCNT, 0x04000050
    .equ DISP3DCNT, 0x04000060
    .equ VRAMCNT_A, 0x04000240
    .equ CLEAR_COLOR, 0x04000350
    .equ CLEAR_DEPTH, 0x04000354
    .equ GXFIFO, 0x04000400
    .equ PAL_A, 0x05000000
    .equ VRAM_BG_A, 0x06000000

    @ VTX_16 at pixel column \px and line \line (a multiple of 3, so the position is exact), z 0, with the
    @ identity matrices: x = px * 32 - 4096 and y = 4096 - line * 128 / 3 in 4.12.
    .macro vtx px, line
    .word 0x00000023
    .word (((4096 - ((\line) * 128 / 3)) & 0xFFFF) << 16) | ((((\px) * 32) - 4096) & 0xFFFF)
    .word 0x00000000
    .endm

    @ A quad of polygon ID \id and alpha \alpha, both faces shown, columns \left to \left + 31, lines 24-143.
    .macro quad id, alpha, left
    .word 0x00000029   @ POLYGON_ATTR
    .word ((\id) << 24) | ((\alpha) << 16) | 0xC0
    .word 0x00000040   @ BEGIN_VTXS (quads)
    .word 0x00000001
    .word 0x00000020   @ COLOR 31, 20, 3
    .word 0x00000E9F
    vtx \left, 24
    vtx \left, 144
    vtx (\left + 32), 144
    vtx (\left + 32), 24
    .endm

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

    @ Engine A on the upper screen, the 3D engine on (bits 2 and 3).
    ldr r0, =POWCNT1
    ldr r1, =0x800F
    strh r1, [r0]
    @ Bank A as engine A's BG VRAM at 0x06000000 (MST 1, docs/hw/vram-banks.md).
    ldr r0, =VRAMCNT_A
    mov r1, #0x81
    strb r1, [r0]

    @ The palette: the backdrop, then BG1's two colours.
    ldr r0, =PAL_A
    ldr r1, =0x7922294A           @ entry 0: 10, 10, 10; entry 1: 2, 9, 30
    str r1, [r0]
    ldr r1, =0x000003FC           @ entry 2: 28, 31, 0
    str r1, [r0, #4]

    @ Tiles 0 (transparent), 1 (solid entry 1) and 2 (solid entry 2), 4 bits a pixel, at offset 0.
    ldr r0, =VRAM_BG_A
    mov r1, #0
    bl fill_tile
    ldr r1, =0x11111111
    bl fill_tile
    ldr r1, =0x22222222
    bl fill_tile

    @ The map at offset 0x800: tile 1 and 2 in turn on rows 0-11, tile 0 on rows 12-31.
    ldr r0, =VRAM_BG_A + 0x800
    ldr r1, =0x00020001
    mov r2, #(12 * 16)
    bl fill_words
    mov r1, #0
    mov r2, #(20 * 16)
    bl fill_words

    @ BG0CNT 0 (priority 0) and BG1CNT: priority 1, tiles at 0, map block 1.
    ldr r0, =BG0CNT
    ldr r1, =0x01010000
    str r1, [r0]
    @ BLDCNT 0x0241, BLDALPHA EVA 3 and EVB 5.
    ldr r0, =BLDCNT
    ldr r1, =0x05030241
    str r1, [r0]

    ldr r0, =DISP3DCNT
    mov r1, #0
    strh r1, [r0]
    @ The rear plane: transparent, polygon ID 0, at the far depth.
    ldr r0, =CLEAR_COLOR
    mov r1, #0
    str r1, [r0]
    ldr r0, =CLEAR_DEPTH
    ldr r1, =0x7FFF
    strh r1, [r0]
    @ Display mode 1, BG0 and BG1 on, BG0 the 3D layer.
    ldr r0, =DISPCNT_A
    ldr r1, =0x00010308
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

    @ Stores the word r1 in one tile (8 words) at r0, or r2 times; r0 moves past them.
fill_tile:
    mov r2, #8
fill_words:
    str r1, [r0], #4
    subs r2, r2, #1
    bne fill_words
    bx lr
    .ltorg
commands:
    .word 0x00000060   @ VIEWPORT
    .word 0xBFFF0000   @ X1 0, Y1 0, X2 255, Y2 191
    quad 1, 31, 16
    quad 2, 24, 64
    quad 3, 16, 112
    quad 4, 8, 160
    quad 5, 1, 208
    .word 0x00000050   @ SWAP_BUFFERS
    .word 0x00000000   @ auto-sort, Z-buffering
commands_end:
