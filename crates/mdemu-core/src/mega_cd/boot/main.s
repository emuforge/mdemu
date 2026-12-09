| What the console runs when there is a Mega CD, from address 0: our own code. boot.rs says what
| it rests on. tools/boot.sh assembles it.

        .equ    STACK, 0xFFFD00
        .equ    PROGRAM, 0xFF0000       | Where the game's program for the console goes
        .equ    JUMPS, 0xFFFD00         | The table of jumps that games change
        .equ    VDP_COPY, 0xFFFDB4      | The VDP's 19 registers, as words that set them
        .equ    PADS, 0xFFFE20          | For each of two, what is held and what was just pressed
        .equ    WAITS, 0xFFFE26         | Not 0 while a game waits for a picture
        .equ    NEW_COLOURS, 0xFFFE29   | Whether they go to the VDP
        .equ    RANDOM, 0xFFFE2A        | 16-bit PRNG state ($33C)
        .equ    OBJ_STRIDE, 0xFFFE2C    | Object struct stride ($2F4)
        .equ    SPRITE_END, 0xFFFE30    | End of written sprite buffer ($2F4)
        .equ    OBJ_TABLE, 0xFFFE34     | Object routine table pointer ($2F4)
        .equ    SPRITE_NEXT, 0xFFFE38   | Next sprite link index ($2F4)
        .equ    COLOURS, 0xFFFB80       | 64 of them
        .equ    FADE_FIRST, 0xFFFE46    | A fade's first colour, how many there are less one, how
        .equ    FADE_COUNT, 0xFFFE47    | dark they are yet (14 to 0), and where they are
        .equ    FADE_DARK, 0xFFFE48
        .equ    FADE_TO, 0xFFFE4A
        .equ    TALK, 0xFFFDE0          | 16 bytes for the sub CPU, and 16 from it. Just before them is its flag
        .equ    SUB_MEMORY, 0x020000    | 128 KB of the sub CPU's memory
        .equ    LOADED, SUB_MEMORY + 0x10000
        .equ    SUB_PROGRAM, SUB_MEMORY + 0x6000
        .equ    SUB_CALLED, SUB_MEMORY + 0x5400 | Its first variable: whether the game called $5F22

        .equ    VDP_DATA, 0xC00000
        .equ    VDP_CONTROL, 0xC00004
        .equ    INTERRUPT_SUB, 0xA12000
        .equ    CONTROL_SUB, 0xA12001
        .equ    MEMORY_MODE, 0xA12002
        .equ    LINE_VECTOR, 0xA12006
        .equ    MAIN_FLAG, 0xA1200E
        .equ    SUB_FLAG, 0xA1200F

        .text
        .org    0
        .long   0xFF000000 + STACK, start | The same place, but $0 is negative: Microcosm's list ends there
        .set    n, 2
        .rept   64 - 2
        .if     n == 26
        .long   0xFFFD12                | Level 2
        .elseif n == 28
        .long   0xFFFD0C                | Not read, as a register has the lower half
        .elseif n == 30
        .long   0xFFFD06                | The picture interrupt
        .elseif n >= 32 && n < 48
        .long   0xFFFD18 + 6 * (n - 32) | TRAP 0 to 15, which go back when a game does not change them
        .else
        .long   stops + 2 * n
        .endif
        .set    n, n + 1
        .endr

        .org    0x1A0
        .long   0, 0x1FFFF              | Where the ROM starts and ends: Death Bringer adds it up

        | What games call, from $280 on. boot.rs says which are known, and the others do nothing
        .org    0x280
        .set    n, 0x280
        .rept   (0x400 - 0x280) / 4
        .if     n == 0x344
        bra.w   exchange
        .elseif n == 0x364
        bra.w   licence
        .elseif n == 0x360              | Not with "or" above, as that is where a comment starts
        bra.w   tell_sub
        .elseif n == 0x368
        bra.w   set_picture
        .elseif n == 0x298
        bra.w   read_pads
        .elseif n == 0x308
        bra.w   wait_picture
        .elseif n == 0x2AC
        bra.w   default_registers
        .elseif n == 0x2B0
        bra.w   set_registers
        .elseif n == 0x2B4
        bra.w   fill_words
        .elseif n == 0x2B8
        bra.w   clear_words
        .elseif n == 0x2BC
        bra.w   clear_bytes
        .elseif n == 0x2C0
        bra.w   fill_bytes
        .elseif n == 0x2C4
        bra.w   draw_tiles
        .elseif n == 0x2C8
        bra.w   draw_byte_tiles
        .elseif n == 0x334
        bra.w   fill_col_tiles
        .elseif n == 0x33C
        bra.w   random
        .elseif n == 0x36C
        bra.w   fill_seq_tiles
        .elseif n == 0x2D8
        bra.w   display_on
        .elseif n == 0x2DC
        bra.w   display_off
        .elseif n == 0x388
        bra.w   fade_out_step
        .elseif n == 0x390
        bra.w   set_fade
        .elseif n == 0x38C
        bra.w   fade_step
        .elseif n == 0x310
        bra.w   start_program
        .elseif n == 0x350
        bra.w   command_slot_0
        .elseif n == 0x358
        bra.w   command_slot_3
        .elseif n == 0x35C
        bra.w   command_slot_1
        .elseif n == 0x2CC
        bra.w   fill_tiles
        .elseif n == 0x2E4
        bra.w   load_colours
        .elseif n == 0x29C
        bra.w   one_pad
        .elseif n == 0x2E8
        bra.w   send_colours
        .elseif n == 0x2D0
        bra.w   dma
        .elseif n == 0x2D4
        bra.w   dma_word_ram
        .elseif n == 0x2F0
        bra.w   unpack_tiles
        .elseif n == 0x2F4
        bra.w   run_objects
        .elseif n == 0x2EC
        bra.w   unpack_tiles_vdp
        .elseif n == 0x2A0
        bra.w   clear_screen
        .elseif n == 0x2A4
        bra.w   clear_planes_default
        .elseif n == 0x30C
        bra.w   dma_sprites
        .elseif n == 0x374
        bra.w   dma_vram_copy
        .elseif n == 0x394
        bra.w   dma_list_word_ram
        .elseif n == 0x330
        bra.w   unpack_map
        .elseif n == 0x340
        bra.w   clear_talk
        .elseif n == 0x2A8
        bra.w   clear_vsram
        .elseif n == 0x378
        bra.w   cd_command
        .elseif n == 0x294
        bra.w   set_hint
        .elseif n == 0x314
        bra.w   set_hint_direct
        .elseif n == 0x318
        bra.w   clear_hint
        .elseif n == 0x31C
        bra.w   print_string
        .elseif n == 0x324
        bra.w   load_font_color
        .elseif n == 0x328
        bra.w   load_font
        .else
        bra.w   nothing
        .endif
        .set    n, n + 4
        .endr

        .org    0x400
start:
        move.w  #0x2700, %sr
        move.b  0xA10001, %d0           | Later consoles want this first
        and.b   #0x0F, %d0
        beq     1f
        move.l  #0x53454741, 0xA14000   | SEGA
1:      moveq   #0x40, %d0              | TH goes out at all three ports, which games rely on
        move.b  %d0, 0xA10009
        move.b  %d0, 0xA1000B
        move.b  %d0, 0xA1000D
        tst.w   VDP_CONTROL
        lea     VDP_CONTROL, %a1
        lea     vdp_registers(%pc), %a0
        move.w  #0x8000, %d0
        moveq   #19 - 1, %d1
1:      move.b  (%a0)+, %d0
        move.w  %d0, (%a1)
        add.w   #0x100, %d0
        dbra    %d1, 1b

        lea     VDP_DATA, %a0
        moveq   #0, %d0
        move.l  #0x40000000, (%a1)      | Its memory
        move.w  #0x10000 / 4 - 1, %d1
1:      move.l  %d0, (%a0)
        dbra    %d1, 1b
        move.l  #0xC0000000, (%a1)      | Its colours
        moveq   #128 / 4 - 1, %d1
1:      move.l  %d0, (%a0)
        dbra    %d1, 1b
        move.l  #0x40000010, (%a1)      | Its vertical scrolling
        moveq   #80 / 4 - 1, %d1
1:      move.l  %d0, (%a0)
        dbra    %d1, 1b

        lea     0xFF0000, %a0
        move.w  #0x10000 / 4 - 1, %d1
1:      move.l  %d0, (%a0)+
        dbra    %d1, 1b

        | The Z80 runs a loop, as games wait for its bus, and do not let go of its reset
        move.w  #0x100, 0xA11100
        move.w  #0x100, 0xA11200
1:      btst    #0, 0xA11100
        bne     1b
        move.b  #0xF3, 0xA00000         | di
        move.b  #0x18, 0xA00001         | jr to itself
        move.b  #0xFE, 0xA00002
        move.w  #0, 0xA11200
        moveq   #30, %d1
1:      dbra    %d1, 1b
        move.w  #0x100, 0xA11200
        move.w  #0, 0xA11100
        move.b  #0x9F, 0xC00011         | No sound from the PSG
        move.b  #0xBF, 0xC00011
        move.b  #0xDF, 0xC00011
        move.b  #0xFF, 0xC00011

        lea     VDP_COPY, %a0
        lea     vdp_registers(%pc), %a1
        move.w  #0x8000, %d0
        moveq   #19 - 1, %d1
1:      move.b  (%a1)+, %d0
        move.w  %d0, (%a0)+
        add.w   #0x100, %d0
        dbra    %d1, 1b

        | The jumps: errors stop, and interrupts do what they do here
        lea     JUMPS, %a0
        moveq   #30 - 1, %d1            | The copy of the VDP's registers is after them
1:      move.w  #0x4EF9, (%a0)+
        move.l  #return_from_exception, (%a0)+
        dbra    %d1, 1b
        move.l  #picture, JUMPS + 0x06 + 2
        move.l  #nothing, JUMPS + 0xA8 + 2
        move.l  #cartridge_saves, JUMPS + 0xAE + 2 | Games call these two
        move.w  #0xFD0C, LINE_VECTOR

        | The sub CPU's code, while it is held
        move.b  #2, CONTROL_SUB
1:      btst    #1, CONTROL_SUB
        beq     1b
        move.w  #0, MEMORY_MODE         | Bank 0, with nothing protected
        lea     sub_code, %a0
        lea     SUB_MEMORY, %a1
        move.w  #(sub_code_end - sub_code) / 2 - 1, %d1
1:      move.w  (%a0)+, (%a1)+
        dbra    %d1, 1b
        move.b  0xA10001, %d0           | The console's region, where the sub CPU's BIOS has it
        moveq   #'J', %d1
        btst    #7, %d0
        beq     1f
        moveq   #'U', %d1
        btst    #6, %d0
        beq     1f
        moveq   #'E', %d1
1:      move.b  %d1, SUB_MEMORY + 0x1F0
        move.b  #0, MAIN_FLAG
        move.b  #0, CONTROL_SUB         | It starts from its vectors
        moveq   #100, %d1
1:      dbra    %d1, 1b
        move.b  #1, CONTROL_SUB

1:      cmp.b   #1, SUB_FLAG            | The disc's first sectors are there
        bne     1b
        move.b  #3, CONTROL_SUB
1:      btst    #1, CONTROL_SUB
        beq     1b

        | This program, with what is before it from $200 on
        lea     LOADED, %a0
        move.l  0x30(%a0), %d1
        add.l   0x34(%a0), %d1
        move.l  0x40(%a0), %d0          | And what is between it and the sub CPU's: four of 250 discs
        cmp.l   #0x8000, %d0            | have something there, and need it
        bhi     1f
        cmp.l   %d1, %d0
        bls     1f
        move.l  %d0, %d1
1:      sub.l   #0x200, %d1
        bls     stop
        cmp.l   #0x7E00, %d1            | No more than there is
        bls     1f
        move.l  #0x7E00, %d1
1:      addq.l  #1, %d1
        lsr.l   #1, %d1
        subq.l  #1, %d1
        lea     0x200(%a0), %a2
        lea     PROGRAM, %a1
1:      move.w  (%a2)+, (%a1)+
        dbra    %d1, 1b

        | And the sub CPU's
        move.l  0x40(%a0), %d0
        cmp.l   #0x8000, %d0
        bcc     stop
        move.l  0x44(%a0), %d1
        move.l  %d0, %d2                | From the start of its sector: Cobra's says $1200, and it is at
        and.l   #0x7FF, %d2             | $1000. Where it ends stays
        sub.l   %d2, %d0
        add.l   %d2, %d1
        move.l  #0x8000, %d2
        sub.l   %d0, %d2
        cmp.l   %d2, %d1
        bls     1f
        move.l  %d2, %d1
1:      addq.l  #1, %d1
        lsr.l   #1, %d1
        beq     stop
        subq.l  #1, %d1
        lea     (%a0, %d0.l), %a2
        lea     SUB_PROGRAM, %a1
1:      move.w  (%a2)+, (%a1)+
        dbra    %d1, 1b

        move.b  #0x5400 / 0x200, MEMORY_MODE | The sub CPU cannot change its BIOS: Pitfall reads to address 0
        move.b  #2, MEMORY_MODE + 1     | The sub CPU has word RAM, and gives it to this one in its one block
        move.b  #1, MAIN_FLAG
        move.b  #1, CONTROL_SUB
1:      tst.b   SUB_FLAG                | It has its entries
        bne     1b
        move.b  #0x20, MAIN_FLAG        | Not 0 when the game starts, or since then. Games take its bits as
                                        | orders, and no game of 419 discs was seen to take this one

        moveq   #0, %d0
        moveq   #0, %d1
        moveq   #0, %d2
        moveq   #0, %d3
        moveq   #0, %d4
        moveq   #0, %d5
        moveq   #0, %d6
        moveq   #0, %d7
        move.l  %d0, %a0
        move.l  %d0, %a1
        move.l  %d0, %a2
        move.l  %d0, %a3
        move.l  %d0, %a4
        move.l  %d0, %a5
        move.l  %d0, %a6
        move.w  #1000, %d0              | The sub CPU's program starts first. How long this takes is our own
1:      dbra    %d0, 1b
        moveq   #0, %d0
        move.w  #0x2000, %sr            | Some games wait for an interrupt and do not let them in
        jmp     0xFFFF0000              | PROGRAM, as games compare their places with others

stop:   bra     stop

| Each exception that is not handled stops at its own place, which says which one it was
stops:  .rept   64
        bra.s   .
        .endr

nothing:
        rts

return_from_exception:
        rte

| Waits until a handler of the picture interrupt clears WAITS. Games' own ones do. Some look at bit 1,
| and Wakusei Woodstock's sends its sprites only with bit 0
wait_picture:
        move.b  #3, WAITS
1:      tst.b   WAITS
        bne     1b
        rts

| A step of a fade to black: each of its colours gets darker. Z is set when all are black
fade_out_step:
        movem.l %d0-%d4/%a0, -(%sp)
        moveq   #0, %d0
        move.b  FADE_FIRST, %d0
        and.w   #0x3F, %d0
        add.w   %d0, %d0
        lea     COLOURS, %a0
        add.w   %d0, %a0
        moveq   #0, %d1
        move.b  FADE_COUNT, %d1
        moveq   #0, %d4
1:      cmp.l   #COLOURS + 128, %a0
        bcc     5f
        move.w  (%a0), %d2
        move.w  %d2, %d3
        and.w   #0xE, %d3
        beq     2f
        subq.w  #2, %d2
2:      move.w  %d2, %d3
        and.w   #0xE0, %d3
        beq     3f
        sub.w   #0x20, %d2
3:      move.w  %d2, %d3
        and.w   #0xE00, %d3
        beq     4f
        sub.w   #0x200, %d2
4:      move.w  %d2, (%a0)+
        or.w    %d2, %d4
        dbra    %d1, 1b
5:      move.b  #1, NEW_COLOURS
        tst.w   %d4
        movem.l (%sp)+, %d0-%d4/%a0
        rts

| $390: sets up a fade from black from A1 (first colour byte, count - 1 byte, then colours). Leaves
| A1 pointing at the colours (A1 + 2), matching Sega's BIOS, watched where it meets the game in
| Alshark (Japan), F1 Circus CD (Japan) and WonderMega Collection (Japan), where keeping A1 made
| Alshark and F1 Circus CD diverge within 60 frames
set_fade:
        move.b  (%a1)+, FADE_FIRST
        move.b  (%a1)+, FADE_COUNT
        move.w  #0xE, FADE_DARK
        move.l  %a1, FADE_TO
        rts

| A step of that fade: each colour without how dark it is, which gets less by 2
fade_step:
        movem.l %d0-%d5/%a0-%a1, -(%sp)
        move.w  FADE_DARK, %d5
        bmi     4f
        moveq   #0, %d0
        move.b  FADE_FIRST, %d0
        and.w   #0x3F, %d0
        add.w   %d0, %d0
        lea     COLOURS, %a0
        add.w   %d0, %a0
        moveq   #0, %d1
        move.b  FADE_COUNT, %d1
        move.l  FADE_TO, %a1
1:      cmp.l   #COLOURS + 128, %a0
        bcc     3f
        move.w  (%a1)+, %d2
        moveq   #0, %d3
        move.w  %d2, %d4                | Red
        and.w   #0xE, %d4
        sub.w   %d5, %d4
        bcs     2f
        or.w    %d4, %d3
2:      move.w  %d2, %d4                | Green
        lsr.w   #4, %d4
        and.w   #0xE, %d4
        sub.w   %d5, %d4
        bcs     2f
        lsl.w   #4, %d4
        or.w    %d4, %d3
2:      move.w  %d2, %d4                | Blue
        lsr.w   #8, %d4
        and.w   #0xE, %d4
        sub.w   %d5, %d4
        bcs     2f
        lsl.w   #8, %d4
        or.w    %d4, %d3
2:      move.w  %d3, (%a0)+
        dbra    %d1, 1b
3:      subq.w  #2, FADE_DARK
        move.b  #1, NEW_COLOURS
4:      movem.l (%sp)+, %d0-%d5/%a0-%a1
        rts

| $310: copies D0 bytes (rounded down to 4-byte longwords) from A0 to A1, then jumps to A2.
| Leaves D0 = ((D0 >> 2) << 16) | $FFFF, D1.w = $FFFF, A0/A1 advanced by D0 & ~3, and CCR = 0.
| Seen in Sega's BIOS, watched where it meets the game (docs/development.md, "Watching the original"),
| in F1 Circus CD (Japan, D0 = $5000), Sega Classics Arcade Collection (D0 = $40) and WonderMega
| Collection (Japan, D0 = $42: Sega's copied $40 bytes and left D0 = $0010FFFF, D1 = $0000FFFF,
| A0/A1 += $40, SR = $2000; copying $42 bytes made WonderMega Collection diverge in 60 frames)
start_program:
        and.b   #0xFC, %d0              | Round down to longwords; bit 1 is 0 so lsr clears X
        lsr.l   #2, %d0
        move.w  %d0, %d1
        swap    %d0
        bra.s   2f
1:      move.l  (%a0)+, (%a1)+
2:      dbra    %d1, 1b
        dbra    %d0, 1b
        jmp     (%a2)

| $298: reads both controller ports ($A10003 and $A10005) while holding the Z80 bus, storing held
| and newly pressed buttons (Start, A, C, B, Right, Left, Down, Up from bit 7 to 0) at $FFFE20..23.
| Leaves D6 = pad 2 held, D7 = pad 2 pressed, A5 = $FFFFFE24, A6 = $00A10005, and Z set. Seen in
| Sega's BIOS, watched where it meets the game, in Arslan Senki, Dark Wizard, Keio Flying Squadron
| and Shin Megami Tensei
read_pads:
        move.w  #0x0100, 0xA11100
        move.w  #1000, %d7
1:      btst    #0, 0xA11100
        dbeq    %d7, 1b
        movea.w #PADS & 0xFFFF, %a5     | All of its bits above are set, as the original gives it
        lea     0xA10003, %a6
        bsr.s   read_pad
        addq.l  #2, %a6
        bsr.s   read_pad
        move.w  #0x0000, 0xA11100
        rts

read_pad:
        moveq   #0, %d6
        moveq   #0, %d7
        move.b  #0x00, (%a6)            | Start and A
        nop
        nop
        move.b  (%a6), %d6
        lsl.b   #2, %d6
        and.b   #0xC0, %d6
        move.b  #0x40, (%a6)            | The others
        nop
        nop
        move.b  (%a6), %d7
        and.b   #0x3F, %d7
        or.b    %d7, %d6
        not.b   %d6
        move.b  (%a5), %d7              | What was held before
        eor.b   %d6, %d7
        and.b   %d6, %d7
        move.b  %d6, (%a5)+
        move.b  %d7, (%a5)+
        rts

| $29C: identifies the peripheral on controller port A6 ($A10003 or $A10005) while holding the Z80
| bus, returning its 4-bit ID in D7 (e.g. $0D for a 3-button or 6-button pad, $0F for none)
one_pad:
        move.w  %sr, -(%sp)
        movem.l %d0-%d2/%a0, -(%sp)
        move.w  #0x0100, 0xA11100
        move.w  #1000, %d0
1:      btst    #0, 0xA11100
        dbeq    %d0, 1b
        move.b  #0x40, 6(%a6)
        lea     pad_id_steps(%pc), %a0
        moveq   #0, %d7
        moveq   #4 - 1, %d0
2:      move.b  (%a0)+, (%a6)
        nop
        nop
        move.b  (%a6), %d1
        and.b   (%a0)+, %d1
        sne     %d2
        add.b   %d7, %d7
        and.b   #1, %d2
        or.b    %d2, %d7
        dbra    %d0, 2b
        move.w  #0x0000, 0xA11100
        movem.l (%sp)+, %d0-%d2/%a0
        move.w  (%sp)+, %ccr
        rts
pad_id_steps:
        .byte   0x40, 0x0C, 0x40, 0x03, 0x00, 0x0C, 0x00, 0x03

| $2AC: sets the 15 default VDP registers (display off, Plane A $C000, Window $A000, Plane B $E000,
| sprites $B800, backdrop 0, H-int counter 0, H40, H-scroll $BC00, auto-increment 2, 64x64 planes,
| window H/V 0) via set_registers ($2B0), updating VDP_COPY ($FFFDB4) and leaving D0 = 0, D1.w =
| $9200, A2 = $FFFFFDB4, and X and Z set. Seen in Sega's BIOS, watched where it meets the game
| (docs/development.md, "Watching the original"), across 25 discs (Arcus, Daihoushinden, Jangou
| World Cup, Keio, Panic!, Sega Classics, Switch, Wakusei Woodstock): all 15 VDP registers and
| VDP_COPY bytes match byte for byte; A1 points to our table's 0 word in ROM
default_registers:
        lea     default_vdp_list(%pc), %a1
        btst    #6, 0xA10001
        beq.s   set_registers
        lea     default_vdp_list_pal(%pc), %a1
        bra.s   set_registers
default_vdp_list:
        .word   0x8004, 0x8124, 0x8230, 0x8328, 0x8407, 0x855C, 0x8700
        .word   0x8A00, 0x8B00, 0x8C81, 0x8D2F, 0x8F02, 0x9011, 0x9100, 0x9200, 0x0000
default_vdp_list_pal:
        .word   0x8004, 0x8124, 0x8230, 0x8334, 0x8407, 0x855C, 0x8700
        .word   0x8A00, 0x8B00, 0x8C81, 0x8D2F, 0x8F02, 0x9011, 0x9100, 0x9200, 0x0000

| A1 has words that set the VDP's registers, up to a 0. The copy gets them too. After it, A1 is
| at the 0, D0 is that word, D1 the last word that set a register, and A2 is where the copy is,
| with Z set. Seen in Sega's BIOS, watched where it meets the game (docs/development.md, "Watching
| the original"): in Blackhole Assault (USA) its writes to the VDP were the same as ours, and only
| these registers differed, when ours kept them all; with ours, 3 bytes of RAM went on otherwise in
| 60 frames. X is set too: Daihoushinden, Jangou World Cup and Keio Flying Squadron each went on
| otherwise in a byte of RAM with only X clear, and Sega's had it set in all calls seen. That D1 and
| X stay as they were when no word set a register is a guess
set_registers:
        movem.l %d2, -(%sp)
        movea.w #VDP_COPY & 0xFFFF, %a2 | All of its bits above are set, as the original gives it
        moveq   #0, %d0                 | Its upper half is 0 after it too, as Shin Megami Tensei shows
1:      move.w  (%a1)+, %d0
        bpl     2f                      | 0, or what does not set one
        move.w  %d0, VDP_CONTROL
        move.w  %d0, %d1
        move.w  %d0, %d2
        lsr.w   #8, %d2
        and.w   #0x1F, %d2
        cmp.w   #19, %d2
        bcc     1b
        add.w   %d2, %d2
        move.w  %d0, (%a2, %d2.w)
        bra     1b
2:      subq.l  #2, %a1                 | At the 0
        movem.l (%sp)+, %d2
        tst.w   %d0                     | Z and N of that word, and X set
        ori.b   #0x10, %ccr
        rts

| $2A8: clears VSRAM, all 40 of its words, from the first. D0 is the command for that after it, with
| only Z set, and the others are kept. Seen in Sega's BIOS, watched where it meets the game
| (docs/development.md, "Watching the original"): in Shin Megami Tensei (Japan) it writes $4000 and
| $0010 to the VDP's control port and 40 words of 0 to its data port, and nothing else. They are
| written one after another, and not in a loop: with a loop, ours took longer than Sega's, and the
| game's own interrupt came during it in Heavenly Symphony
clear_vsram:
        move.l  #0x40000010, %d0
        move.l  %d0, VDP_CONTROL
        .rept   40
        move.w  #0, VDP_DATA
        .endr
        move.w  #4, %ccr                | Only Z set, as in Sega's
        rts

| $340: clears the console's flag and its eight words for the sub CPU, at $A1200E and $A12010 to
| $A1201E, in that order, a byte and then words. D0 is 0 after it, with Z set, and A6 is the
| place of the sub CPU's 16 bytes in the console's memory. Seen in Sega's BIOS, watched where it
| meets the game (docs/development.md, "Watching the original"): in all 14 discs that call it,
| such as Final Fight CD, Alshark and F1 Circus CD, it writes these nine and nothing else, and gives
| back these registers. Without the registers, three of them go on otherwise
clear_talk:
        movea.w #(TALK + 16) & 0xFFFF, %a6 | All of its bits above are set, as the original gives it
        move.b  #0, MAIN_FLAG
        move.l  %a0, -(%sp)
        lea     MAIN_FLAG + 2, %a0
        .rept   8
        move.w  #0, (%a0)+
        .endr
        move.l  (%sp)+, %a0
        moveq   #0, %d0
        rts

| $344: exchanges the two CPUs' 16 bytes, and sends level 2 to the sub CPU. Clears bit 1 and sets
| bit 0 ("main ready") on MAIN_FLAG ($A1200E) and clears bit 1 of its copy ($FFFDDE). When the sub
| CPU runs and bit 0 of SUB_FLAG ($A1200F) is set, toggles bit 0 of $FFFDDE, waits for bit 1 of
| SUB_FLAG to match, copies 16 bytes each way ($FFFDE0 -> $A12010 and $A12020 -> $FFFDF0) and
| leaves A4 = $00A12030, A5 = $00A12001, A6 = $FFFFFE00; otherwise leaves A4 = $00A1200F, A5 =
| $00A12001, A6 = $FFFFFDDE. Seen in Sega's BIOS, watched where it meets the game
| (docs/development.md, "Watching the original"), in Lords of Thunder (USA) (which diverged when
| bit 0 of $A1200E was left 0 after $340), F1 Circus CD (Japan) and Final Fight CD
exchange:
        lea     SUB_FLAG, %a4           | $00A1200F
        lea     CONTROL_SUB, %a5        | $00A12001
        movea.w #(TALK - 2) & 0xFFFF, %a6 | $FFFFFDDE
        move.w  %d0, -(%sp)
        move.b  -1(%a4), %d0            | MAIN_FLAG ($A1200E)
        bset    #0, %d0                 | Main CPU ready
        bclr    #1, %d0                 | Exchanging
        move.b  %d0, -1(%a4)
        move.w  (%sp)+, %d0
        bclr    #1, (%a6)
        btst    #0, (%a5)               | The sub CPU has to run (bit 0 = 1, bit 1 = 0)
        beq.s   5f
        btst    #1, (%a5)
        bne.s   5f
        btst    #0, (%a4)
        beq.s   5f
        bset    #1, (%a6)
        move.w  #0x7FFF, %d0            | How often to look for its answer to the last one
        bchg    #0, (%a6)
        beq.s   2f
1:      btst    #1, (%a4)
        dbeq    %d0, 1b
        bra.s   3f
2:      btst    #1, (%a4)
        dbne    %d0, 2b
3:      move.b  (%a4)+, 1(%a6)          | SUB_FLAG -> $FFFDDF; A4 now $A12010
        addq.l  #2, %a6                 | A6 now $FFFDE0
        moveq   #4 - 1, %d0
4:      move.l  (%a6), (%a4)+
        clr.l   (%a6)+
        dbra    %d0, 4b
        moveq   #4 - 1, %d0             | Both go on: to $FFFDF0..$FFFFFE00, from $A12020..$A12030
4:      move.l  (%a4)+, (%a6)+
        dbra    %d0, 4b
5:      bset    #0, -1(%a5)             | INTERRUPT_SUB ($A12000)
        bset    #1, MAIN_FLAG           | The game clears this at the end of its handler
        rts

| $31C: writes a string of ASCII tile bytes from A1 to the tilemap starting at VDP command D0.
| $00 advances D0 to the next row (using the plane width in VDP register 16) and writes D0 to
| VDP_CONTROL; any negative byte ($FF) ends the string. Clears D1.w (keeping its upper word),
| leaves D0 at the last row, D2 = terminating byte ($000000FF), A1 after the terminator,
| A5 = $00C00000, A6 = $00C00004, and N set. Seen in Sega's BIOS, watched where it meets the game
| (docs/development.md, "Watching the original"), in Heavy Nova (Japan) (69 calls)
print_string:
        movem.l %d4, -(%sp)
        move.w  VDP_COPY + 2 * 16, %d4
        and.w   #3, %d4
        addq.w  #1, %d4
        lsl.w   #6, %d4
        swap    %d4
        clr.w   %d4
        lea     VDP_DATA, %a5
        lea     VDP_CONTROL, %a6
        clr.w   %d1
        move.l  %d0, (%a6)
        moveq   #0, %d2
1:      move.b  (%a1)+, %d2
        bmi.s   3f
        beq.s   2f
        move.w  %d2, (%a5)
        bra.s   1b
2:      add.l   %d4, %d0
        move.l  %d0, (%a6)
        bra.s   1b
3:      movem.l (%sp)+, %d4
        rts

| $328: loads our own 96-character 8x8 ASCII font ($20..$7F) to VRAM $0400 (tile $20) using
| colour 1 on background 0 (D1 = $00011011). Seen in Sega's BIOS, watched where it meets the game,
| in Heavy Nova (Japan) and The Ninja Warriors (Japan).
| $324: loads the same 96-character 1bpp font to VDP command D0, expanding each 2-bit pixel pair
| (MSB first) via the 4-byte lookup table in D1 (byte 3 = 00, byte 2 = 01, byte 1 = 10, byte 0 = 11),
| seen in F1 Circus CD (Japan) (D0 = $60000002 -> VRAM $A000, D1 = $999AA9AA). The glyphs in
| ascii_font below are our own original 8x8 bitmaps, not from Sega's BIOS
load_font:
        move.l  #0x44000000, %d0
        move.l  #0x00011011, %d1
load_font_color:
        move.l  %d5, -(%sp)
        move.l  %d1, -(%sp)
        lea     VDP_DATA, %a5
        move.l  %d0, VDP_CONTROL
        lea     ascii_font(%pc), %a1
        move.w  #96 * 8 - 1, %d2
        moveq   #0, %d3
1:      move.b  (%a1)+, %d5
        rol.b   #2, %d5
        move.b  %d5, %d3
        and.w   #3, %d3
        move.b  (%sp, %d3.w), %d4
        lsl.l   #8, %d4
        rol.b   #2, %d5
        move.b  %d5, %d3
        and.w   #3, %d3
        move.b  (%sp, %d3.w), %d4
        lsl.l   #8, %d4
        rol.b   #2, %d5
        move.b  %d5, %d3
        and.w   #3, %d3
        move.b  (%sp, %d3.w), %d4
        lsl.l   #8, %d4
        rol.b   #2, %d5
        move.b  %d5, %d3
        and.w   #3, %d3
        move.b  (%sp, %d3.w), %d4
        move.l  %d4, (%a5)
        dbra    %d2, 1b
        addq.l  #4, %sp
        move.l  (%sp)+, %d5
        moveq   #0, %d3
        moveq   #0, %d4
        rts

| Original 8x8 1bpp ASCII font ($20..$7F, 96 glyphs = 768 bytes) for $324 and $328
ascii_font:
        .byte   0x00,0x00,0x00,0x00,0x00,0x00,0x00,0x00 | 0x20 ' '
        .byte   0x18,0x18,0x18,0x18,0x18,0x00,0x18,0x00 | 0x21 '!'
        .byte   0x66,0x66,0x24,0x00,0x00,0x00,0x00,0x00 | 0x22 '"'
        .byte   0x24,0x7E,0x24,0x24,0x7E,0x24,0x00,0x00 | 0x23 '#'
        .byte   0x18,0x3E,0x58,0x3C,0x1A,0x7C,0x18,0x00 | 0x24 '$'
        .byte   0x62,0x64,0x08,0x10,0x26,0x46,0x00,0x00 | 0x25 '%'
        .byte   0x30,0x48,0x30,0x5A,0x44,0x3A,0x00,0x00 | 0x26 '&'
        .byte   0x18,0x18,0x30,0x00,0x00,0x00,0x00,0x00 | 0x27 '\''
        .byte   0x0C,0x18,0x30,0x30,0x30,0x18,0x0C,0x00 | 0x28 '('
        .byte   0x30,0x18,0x0C,0x0C,0x0C,0x18,0x30,0x00 | 0x29 ')'
        .byte   0x00,0x24,0x18,0x7E,0x18,0x24,0x00,0x00 | 0x2A '*'
        .byte   0x00,0x18,0x18,0x7E,0x18,0x18,0x00,0x00 | 0x2B '+'
        .byte   0x00,0x00,0x00,0x00,0x00,0x18,0x18,0x30 | 0x2C ','
        .byte   0x00,0x00,0x00,0x7E,0x00,0x00,0x00,0x00 | 0x2D '-'
        .byte   0x00,0x00,0x00,0x00,0x00,0x18,0x18,0x00 | 0x2E '.'
        .byte   0x02,0x04,0x08,0x10,0x20,0x40,0x00,0x00 | 0x2F '/'
        .byte   0x3C,0x66,0x6E,0x76,0x66,0x66,0x3C,0x00 | 0x30 '0'
        .byte   0x18,0x38,0x18,0x18,0x18,0x18,0x7E,0x00 | 0x31 '1'
        .byte   0x3C,0x66,0x06,0x1C,0x30,0x60,0x7E,0x00 | 0x32 '2'
        .byte   0x3C,0x66,0x06,0x1C,0x06,0x66,0x3C,0x00 | 0x33 '3'
        .byte   0x0C,0x1C,0x3C,0x6C,0x7E,0x0C,0x0C,0x00 | 0x34 '4'
        .byte   0x7E,0x60,0x7C,0x06,0x06,0x66,0x3C,0x00 | 0x35 '5'
        .byte   0x3C,0x60,0x7C,0x66,0x66,0x66,0x3C,0x00 | 0x36 '6'
        .byte   0x7E,0x06,0x0C,0x18,0x30,0x30,0x30,0x00 | 0x37 '7'
        .byte   0x3C,0x66,0x66,0x3C,0x66,0x66,0x3C,0x00 | 0x38 '8'
        .byte   0x3C,0x66,0x66,0x3E,0x06,0x0C,0x38,0x00 | 0x39 '9'
        .byte   0x00,0x18,0x18,0x00,0x18,0x18,0x00,0x00 | 0x3A ':'
        .byte   0x00,0x18,0x18,0x00,0x18,0x18,0x30,0x00 | 0x3B ';'
        .byte   0x0C,0x18,0x30,0x60,0x30,0x18,0x0C,0x00 | 0x3C '<'
        .byte   0x00,0x00,0x7E,0x00,0x7E,0x00,0x00,0x00 | 0x3D '='
        .byte   0x60,0x30,0x18,0x0C,0x18,0x30,0x60,0x00 | 0x3E '>'
        .byte   0x3C,0x66,0x0C,0x18,0x18,0x00,0x18,0x00 | 0x3F '?'
        .byte   0x3C,0x66,0x6E,0x6A,0x6E,0x60,0x3C,0x00 | 0x40 '@'
        .byte   0x18,0x3C,0x66,0x66,0x7E,0x66,0x66,0x00 | 0x41 'A'
        .byte   0x7C,0x66,0x66,0x7C,0x66,0x66,0x7C,0x00 | 0x42 'B'
        .byte   0x3C,0x66,0x60,0x60,0x60,0x66,0x3C,0x00 | 0x43 'C'
        .byte   0x78,0x6C,0x66,0x66,0x66,0x6C,0x78,0x00 | 0x44 'D'
        .byte   0x7E,0x60,0x60,0x7C,0x60,0x60,0x7E,0x00 | 0x45 'E'
        .byte   0x7E,0x60,0x60,0x7C,0x60,0x60,0x60,0x00 | 0x46 'F'
        .byte   0x3C,0x66,0x60,0x6E,0x66,0x66,0x3E,0x00 | 0x47 'G'
        .byte   0x66,0x66,0x66,0x7E,0x66,0x66,0x66,0x00 | 0x48 'H'
        .byte   0x3C,0x18,0x18,0x18,0x18,0x18,0x3C,0x00 | 0x49 'I'
        .byte   0x1E,0x0C,0x0C,0x0C,0x6C,0x6C,0x38,0x00 | 0x4A 'J'
        .byte   0x66,0x6C,0x78,0x70,0x78,0x6C,0x66,0x00 | 0x4B 'K'
        .byte   0x60,0x60,0x60,0x60,0x60,0x60,0x7E,0x00 | 0x4C 'L'
        .byte   0x63,0x77,0x7F,0x6B,0x63,0x63,0x63,0x00 | 0x4D 'M'
        .byte   0x66,0x76,0x7E,0x7E,0x6E,0x66,0x66,0x00 | 0x4E 'N'
        .byte   0x3C,0x66,0x66,0x66,0x66,0x66,0x3C,0x00 | 0x4F 'O'
        .byte   0x7C,0x66,0x66,0x7C,0x60,0x60,0x60,0x00 | 0x50 'P'
        .byte   0x3C,0x66,0x66,0x66,0x6A,0x6C,0x36,0x00 | 0x51 'Q'
        .byte   0x7C,0x66,0x66,0x7C,0x6C,0x66,0x66,0x00 | 0x52 'R'
        .byte   0x3C,0x66,0x60,0x3C,0x06,0x66,0x3C,0x00 | 0x53 'S'
        .byte   0x7E,0x18,0x18,0x18,0x18,0x18,0x18,0x00 | 0x54 'T'
        .byte   0x66,0x66,0x66,0x66,0x66,0x66,0x3C,0x00 | 0x55 'U'
        .byte   0x66,0x66,0x66,0x66,0x66,0x3C,0x18,0x00 | 0x56 'V'
        .byte   0x63,0x63,0x63,0x6B,0x7F,0x77,0x63,0x00 | 0x57 'W'
        .byte   0x66,0x66,0x3C,0x18,0x3C,0x66,0x66,0x00 | 0x58 'X'
        .byte   0x66,0x66,0x66,0x3C,0x18,0x18,0x18,0x00 | 0x59 'Y'
        .byte   0x7E,0x06,0x0C,0x18,0x30,0x60,0x7E,0x00 | 0x5A 'Z'
        .byte   0x3C,0x30,0x30,0x30,0x30,0x30,0x3C,0x00 | 0x5B '['
        .byte   0x40,0x20,0x10,0x08,0x04,0x02,0x00,0x00 | 0x5C '\'
        .byte   0x3C,0x0C,0x0C,0x0C,0x0C,0x0C,0x3C,0x00 | 0x5D ']'
        .byte   0x18,0x3C,0x66,0x00,0x00,0x00,0x00,0x00 | 0x5E '^'
        .byte   0x00,0x00,0x00,0x00,0x00,0x00,0x7E,0x00 | 0x5F '_'
        .byte   0x30,0x18,0x0C,0x00,0x00,0x00,0x00,0x00 | 0x60 '`'
        .byte   0x00,0x00,0x3C,0x06,0x3E,0x66,0x3E,0x00 | 0x61 'a'
        .byte   0x60,0x60,0x7C,0x66,0x66,0x66,0x7C,0x00 | 0x62 'b'
        .byte   0x00,0x00,0x3C,0x60,0x60,0x60,0x3C,0x00 | 0x63 'c'
        .byte   0x06,0x06,0x3E,0x66,0x66,0x66,0x3E,0x00 | 0x64 'd'
        .byte   0x00,0x00,0x3C,0x66,0x7E,0x60,0x3C,0x00 | 0x65 'e'
        .byte   0x1C,0x30,0x7C,0x30,0x30,0x30,0x30,0x00 | 0x66 'f'
        .byte   0x00,0x00,0x3E,0x66,0x66,0x3E,0x06,0x3C | 0x67 'g'
        .byte   0x60,0x60,0x7C,0x66,0x66,0x66,0x66,0x00 | 0x68 'h'
        .byte   0x18,0x00,0x38,0x18,0x18,0x18,0x3C,0x00 | 0x69 'i'
        .byte   0x0C,0x00,0x1C,0x0C,0x0C,0x6C,0x38,0x00 | 0x6A 'j'
        .byte   0x60,0x60,0x66,0x6C,0x78,0x6C,0x66,0x00 | 0x6B 'k'
        .byte   0x38,0x18,0x18,0x18,0x18,0x18,0x3C,0x00 | 0x6C 'l'
        .byte   0x00,0x00,0x76,0x7F,0x6B,0x63,0x63,0x00 | 0x6D 'm'
        .byte   0x00,0x00,0x7C,0x66,0x66,0x66,0x66,0x00 | 0x6E 'n'
        .byte   0x00,0x00,0x3C,0x66,0x66,0x66,0x3C,0x00 | 0x6F 'o'
        .byte   0x00,0x00,0x7C,0x66,0x66,0x7C,0x60,0x60 | 0x70 'p'
        .byte   0x00,0x00,0x3E,0x66,0x66,0x3E,0x06,0x06 | 0x71 'q'
        .byte   0x00,0x00,0x7C,0x66,0x60,0x60,0x60,0x00 | 0x72 'r'
        .byte   0x00,0x00,0x3E,0x60,0x3C,0x06,0x7C,0x00 | 0x73 's'
        .byte   0x30,0x30,0x7C,0x30,0x30,0x30,0x1C,0x00 | 0x74 't'
        .byte   0x00,0x00,0x66,0x66,0x66,0x66,0x3E,0x00 | 0x75 'u'
        .byte   0x00,0x00,0x66,0x66,0x66,0x3C,0x18,0x00 | 0x76 'v'
        .byte   0x00,0x00,0x63,0x63,0x6B,0x7F,0x36,0x00 | 0x77 'w'
        .byte   0x00,0x00,0x66,0x3C,0x18,0x3C,0x66,0x00 | 0x78 'x'
        .byte   0x00,0x00,0x66,0x66,0x66,0x3E,0x06,0x3C | 0x79 'y'
        .byte   0x00,0x00,0x7E,0x0C,0x18,0x30,0x7E,0x00 | 0x7A 'z'
        .byte   0x1C,0x30,0x30,0x60,0x30,0x30,0x1C,0x00 | 0x7B '{'
        .byte   0x18,0x18,0x18,0x00,0x18,0x18,0x18,0x00 | 0x7C '|'
        .byte   0x70,0x18,0x18,0x0C,0x18,0x18,0x70,0x00 | 0x7D '}'
        .byte   0x00,0x32,0x4C,0x00,0x00,0x00,0x00,0x00 | 0x7E '~'
        .byte   0x7E,0x42,0x42,0x42,0x42,0x42,0x7E,0x00 | 0x7F box
        .balign 2

| $33C: advances the 16-bit PRNG state at $FFFE2A with state = (state * 13849 + 23861) mod 65536
| (signed 16x16 multiply followed by 16-bit add, keeping the product's upper word in D0's upper
| half). Seen in Sega's BIOS, watched where it meets the game (docs/development.md, "Watching the
| original"), in Arcus I, II, III (Japan) (10 consecutive input/output pairs uniquely determine
| a = $3619 and c = $5D35, matching D0, $FFFE2A and SR across all 518 calls)
random:
        move.w  RANDOM, %d0
        muls.w  #0x3619, %d0
        add.w   #0x5D35, %d0
        move.w  %d0, RANDOM
        rts

| A command for the sub CPU: D0, with D1. It has four of them: the first is for $5F22, and the
| others are for the game's program. No game was seen to send the third
command_slot_0:
        move.w  %d1, TALK + 2
        move.w  %d0, TALK
        rts
command_slot_1:
        move.w  %d1, TALK + 6
        move.w  %d0, TALK + 4
        rts
command_slot_3:
        move.w  %d1, TALK + 14
        move.w  %d0, TALK + 12
        rts

| $378: puts a CD command in slot 0 ($FFFDE0-$FFFDE3), from a command number in D0.w and, for those
| that take one, a word in D1.w. Leaves the command in D3 (as a word for no-argument commands, or
| (cmd << 16) | D1.w for commands with one), sets D0.w to $00FF for track commands ($16/$18/$50) and
| $0000 for the others (keeping D0's upper word), and keeps all other registers. Seen in Sega's
| BIOS, watched where it meets the game (docs/development.md, "Watching the original"): $02 -> $02
| (F1 Circus CD), $04 -> $03 (Panic!, Ranma 1/2, Switch), $06 -> $04 (Quiz Scramble Special,
| Switch), $16 -> $12 (F1 Circus CD, Formula One), $18 -> $13 (Alshark, Panic!, Sega Classics,
| Sing!!, Switch, WonderMega), $30 -> $85 and $32 -> $86 (Ranma 1/2), $50 -> $19 (Ranma 1/2,
| Switch); Sega Classics 4-in-1's next call ($2AC, 4 bytes after $378) showed D0 = $000000FF and
| D3 = $00130002. Without this, 7 of 18 discs went on otherwise within 60 frames; with it, all 8
| seen commands match Sega's byte for byte. Other D0.w numbers were not seen in 566 discs and do
| nothing
cd_command:
        cmp.w   #0x18, %d0
        beq.s   5f
        cmp.w   #0x16, %d0
        beq.s   4f
        cmp.w   #0x04, %d0
        beq.s   2f
        cmp.w   #0x06, %d0
        beq.s   3f
        cmp.w   #0x50, %d0
        beq.s   8f
        cmp.w   #0x30, %d0
        beq.s   6f
        cmp.w   #0x32, %d0
        beq.s   7f
        cmp.w   #0x02, %d0
        beq.s   1f
        rts
1:      moveq   #0x02, %d3
        bra.s   10f
2:      moveq   #0x03, %d3
        bra.s   10f
3:      moveq   #0x04, %d3
        bra.s   10f
4:      moveq   #0x12, %d3
        bra.s   11f
5:      moveq   #0x13, %d3
        bra.s   11f
6:      move.l  #0x00850000, %d3
        bra.s   12f
7:      move.l  #0x00860000, %d3
        bra.s   12f
8:      moveq   #0x19, %d3
11:     swap    %d3
        move.w  %d1, %d3
        move.w  #0x00FF, %d0
        move.l  %d3, TALK
        rts
12:     move.w  %d1, %d3
        clr.w   %d0
        move.l  %d3, TALK
        rts
10:     clr.w   %d0
        move.w  %d3, TALK
        rts

| $2C8: draws tiles from a byte array at A1, putting each byte into the low byte of D3. D0 to D2
| and row stride are as for draw_tiles. Leaves D0 at the row after the last, A1 after the bytes,
| D3 with the last tile, $FFFF in the low words of D2 and D5, and the VDP's data port in A5. Seen
| in Sega's BIOS, watched where it meets the game (docs/development.md, "Watching the original"),
| in Egawa Suguru no Super League CD (Japan) and Pro Yakyuu Super League CD (Japan)
draw_byte_tiles:
        movem.l %d4, -(%sp)
        move.w  VDP_COPY + 2 * 16, %d4
        and.w   #3, %d4
        addq.w  #1, %d4
        lsl.w   #6, %d4
        swap    %d4
        clr.w   %d4
        lea     VDP_DATA, %a5
1:      move.l  %d0, VDP_CONTROL
        move.w  %d1, %d5
2:      move.b  (%a1)+, %d3
        move.w  %d3, (%a5)
        dbra    %d5, 2b
        add.l   %d4, %d0
        dbra    %d2, 1b
        movem.l (%sp)+, %d4
        rts

| $36C: draws sequential tiles starting at D3, across each row then down. D0 to D2 and row stride
| are as for draw_tiles. Leaves D0 at the row after the last, D3 at the tile after the last, $FFFF
| in the low words of D2 and D5, and the VDP's data port in A5. Seen in Sega's BIOS, watched where
| it meets the game, in Egawa Suguru no Super League CD (Japan)
fill_seq_tiles:
        movem.l %d4, -(%sp)
        move.w  VDP_COPY + 2 * 16, %d4
        and.w   #3, %d4
        addq.w  #1, %d4
        lsl.w   #6, %d4
        swap    %d4
        clr.w   %d4
        lea     VDP_DATA, %a5
1:      move.l  %d0, VDP_CONTROL
        move.w  %d1, %d5
2:      move.w  %d3, (%a5)
        addq.w  #1, %d3
        dbra    %d5, 2b
        add.l   %d4, %d0
        dbra    %d2, 1b
        movem.l (%sp)+, %d4
        rts

| $334: draws sequential tiles starting at D3, down each column then across (stepping by rows =
| D2.w + 1 across a row). D0 to D2 and row stride are as for draw_tiles. Leaves D0 at the row after
| the last, D2.w = $FFFF, D3.w = start + rows, D5.w = start + rows - 1 + cols * rows, D6.w = rows,
| and the VDP's data port in A5. Seen in Sega's BIOS, watched where it meets the game, in F1 Circus
| CD (Japan)
fill_col_tiles:
        movem.l %d4/%d7, -(%sp)
        move.w  VDP_COPY + 2 * 16, %d4
        and.w   #3, %d4
        addq.w  #1, %d4
        lsl.w   #6, %d4
        swap    %d4
        clr.w   %d4
        move.w  %d2, %d6
        addq.w  #1, %d6
        lea     VDP_DATA, %a5
1:      move.l  %d0, VDP_CONTROL
        move.w  %d1, %d7
        move.w  %d3, %d5
        addq.w  #1, %d3
2:      move.w  %d5, (%a5)
        add.w   %d6, %d5
        dbra    %d7, 2b
        add.l   %d4, %d0
        dbra    %d2, 1b
        movem.l (%sp)+, %d4/%d7
        rts

| Draws the tile in D3 at each place of a rectangle. D0 to D2 are as for draw_tiles, and so is the
| guess about its rows. It leaves what draw_tiles leaves, with D5 for D3: seen in Sega's BIOS, watched
| where it meets the game, in Sega Classics Arcade Collection and Panic!
fill_tiles:
        movem.l %d4, -(%sp)
        move.w  VDP_COPY + 2 * 16, %d4
        and.w   #3, %d4
        addq.w  #1, %d4
        lsl.w   #6, %d4
        swap    %d4
        clr.w   %d4
        lea     VDP_DATA, %a5
1:      move.l  %d0, VDP_CONTROL
        move.w  %d1, %d5
2:      move.w  %d3, (%a5)
        dbra    %d5, 2b
        add.l   %d4, %d0
        dbra    %d2, 1b
        movem.l (%sp)+, %d4
        rts

| A1 has where the first colour goes, in bytes from the first of the 64, how many there are less
| one, and the colours. They go to the ones for the VDP, which are then sent. That the first byte
| counts bytes is from Alshark (Japan), whose list 02 00 0EEE gives Sega's BIOS colour 1 (at
| $FFFB82), where all games seen before had 0; whether it can be odd is not known. After it, A1
| is just after the colours and D0 is $0000FFFF, and the others are kept. Seen in Sega's BIOS,
| watched where it meets the game (docs/development.md, "Watching the original"): in 23 discs that
| call it, these two were what differed from ours, which kept them, and with ours 8 of them went on
| otherwise
load_colours:
        movem.l %d1/%a0, -(%sp)
        moveq   #0, %d1
        move.b  (%a1)+, %d1
        moveq   #0, %d0
        move.b  (%a1)+, %d0
        and.w   #0x7E, %d1
        lea     COLOURS, %a0
        add.w   %d1, %a0
1:      cmp.l   #COLOURS + 128, %a0     | No more than there are
        bcc     2f
        move.w  (%a1)+, (%a0)+
        dbra    %d0, 1b
2:      move.b  #1, NEW_COLOURS
        movem.l (%sp)+, %d1/%a0
        rts

| The 64 colours go to the VDP when the game wants that, once
send_colours:
        tst.b   NEW_COLOURS
        beq     1f
        clr.b   NEW_COLOURS
        movem.l %d0/%a0-%a1, -(%sp)
        lea     COLOURS, %a0
        lea     VDP_DATA, %a1
        move.w  #0x8F02, VDP_CONTROL
        move.l  #0xC0000000, VDP_CONTROL
        moveq   #32 - 1, %d0
2:      move.l  (%a0)+, (%a1)
        dbra    %d0, 2b
        move.w  VDP_COPY + 2 * 15, VDP_CONTROL
        movem.l (%sp)+, %d0/%a0-%a1
1:      rts

| The picture is shown, or not
display_on:
        bset    #6, VDP_COPY + 3
        bra     1f
display_off:
        bclr    #6, VDP_COPY + 3
1:      move.w  VDP_COPY + 2, VDP_CONTROL
        rts

| D0 is the command for where to, and D1 how many words less one. Each gets D2, or 0
clear_words:
        move.l  %d2, -(%sp)
        moveq   #0, %d2
        bsr     fill_words
        move.l  (%sp)+, %d2
        rts

fill_words:
        move.l  %d1, -(%sp)
        move.l  %d0, VDP_CONTROL
1:      move.w  %d2, VDP_DATA
        dbra    %d1, 1b
        move.l  (%sp)+, %d1
        rts

| The same with the VDP's fill: D1 is how many bytes less one, and each gets D2's byte, or 0
clear_bytes:
        move.l  %d2, -(%sp)
        moveq   #0, %d2
        bsr     fill_bytes
        move.l  (%sp)+, %d2
        rts

fill_bytes:
        movem.l %d0-%d3/%a0, -(%sp)
        lea     VDP_CONTROL, %a0
        move.w  VDP_COPY + 2, %d3       | With DMA on
        bset    #4, %d3
        move.w  %d3, (%a0)
        move.w  #0x8F01, (%a0)          | One byte after another
        move.w  #0x9300, %d3            | How many
        move.b  %d1, %d3
        move.w  %d3, (%a0)
        lsr.w   #8, %d1
        move.w  #0x9400, %d3
        move.b  %d1, %d3
        move.w  %d3, (%a0)
        move.w  #0x9780, (%a0)
        or.w    #0x80, %d0
        move.l  %d0, (%a0)
        move.b  %d2, %d3                | The byte twice: it starts with this
        lsl.w   #8, %d3
        move.b  %d2, %d3
        move.w  %d3, VDP_DATA
1:      move.w  (%a0), %d3              | Until it is done
        btst    #1, %d3
        bne     1b
        move.w  VDP_COPY + 2, (%a0)
        move.w  VDP_COPY + 2 * 15, (%a0)
        movem.l (%sp)+, %d0-%d3/%a0
        rts

| Draws tiles from A1. D0 is the command for where the first one is, and D1 and D2 are how many
| there are in a row and how many rows, each less one. That rows are as far from each other as the
| VDP's register for the planes' size says is a guess. It leaves D0 at the row after the last, A1
| after the tiles, $FFFF in the low words of D2 and D3, and the VDP's data port in A5. Seen in Sega's
| BIOS, watched where it meets the game: Dynamic Country Club, Egawa Suguru no Super League CD and
| Pro Yakyuu Super League CD go on drawing from there, and with ours, which kept them all, they
| drew thousands of other bytes of VRAM within 60 frames
draw_tiles:
        movem.l %d4, -(%sp)
        move.w  VDP_COPY + 2 * 16, %d4
        and.w   #3, %d4
        addq.w  #1, %d4                 | 1, 2 or 4 times 32 tiles of two bytes
        lsl.w   #6, %d4
        swap    %d4
        clr.w   %d4
        lea     VDP_DATA, %a5
1:      move.l  %d0, VDP_CONTROL
        move.w  %d1, %d3
2:      move.w  (%a1)+, (%a5)
        dbra    %d3, 2b
        add.l   %d4, %d0
        dbra    %d2, 1b
        movem.l (%sp)+, %d4
        rts

| $2D0: DMA from 68000 memory to the VDP. D0 is the destination command, D1 the source address, and
| D2.w the length in words. Sets D0 |= $80, D1 = swap(D1 >> 1), D3 = (96xx << 16) | 97xx, and
| A6 = $00C00004. Seen in Sega's BIOS, watched where it meets the game, in Dark Wizard (USA), Shin
| Megami Tensei (Japan), The Space Adventure - Cobra (USA) and WonderMega Collection (Japan)
dma:
        lea     VDP_CONTROL, %a6
        move.w  VDP_COPY + 2, %d3       | With DMA on
        bset    #4, %d3
        move.w  %d3, (%a6)
        moveq   #0, %d3
        move.w  %d2, %d3
        lsl.l   #8, %d3
        swap    %d3
        or.w    #0x9400, %d3
        swap    %d3
        move.w  #0x9300, %d3
        move.b  %d2, %d3
        move.l  %d3, (%a6)
        lsr.l   #1, %d1
        moveq   #0, %d3
        move.w  %d1, %d3
        lsl.l   #8, %d3
        swap    %d3
        or.w    #0x9600, %d3
        swap    %d3
        move.w  #0x9500, %d3
        move.b  %d1, %d3
        move.l  %d3, (%a6)
        swap    %d1
        move.w  #0x9700, %d3
        move.b  %d1, %d3
        and.w   #0x977F, %d3
        move.w  %d3, (%a6)
        or.w    #0x0080, %d0            | It starts with the last word, which has to come from RAM
        move.l  %d0, -(%sp)
        move.w  (%sp)+, (%a6)
        move.w  (%sp)+, (%a6)
        move.w  VDP_COPY + 2, (%a6)
        rts

| $374: VRAM-to-VRAM DMA copy. D0 is the VDP destination command, D1.w the VRAM source address,
| and D2.w the byte count. Sets auto-increment to 1, runs DMA copy ($97C0, D0 |= $C0), waits for
| DMA busy to clear, and restores VDP registers 1 and 15 from VDP_COPY. Leaves D0 |= $C0, D3 with
| (0x9600 | hi(D1)) in the upper word and VDP status in the lower word, and A6 = $00C00004. Seen in
| Sega's BIOS, watched where it meets the game (docs/development.md, "Watching the original"), in
| Nobunaga no Yabou - Haouden (Japan) (168 calls)
dma_vram_copy:
        lea     VDP_CONTROL, %a6
        move.w  #0x8F01, (%a6)
        move.w  VDP_COPY + 2, %d3
        bset    #4, %d3
        move.w  %d3, (%a6)
        moveq   #0, %d3
        move.w  %d2, %d3
        lsl.l   #8, %d3
        swap    %d3
        or.w    #0x9400, %d3
        swap    %d3
        move.w  #0x9300, %d3
        move.b  %d2, %d3
        move.l  %d3, (%a6)
        moveq   #0, %d3
        move.w  %d1, %d3
        lsl.l   #8, %d3
        swap    %d3
        or.w    #0x9600, %d3
        swap    %d3
        move.w  #0x9500, %d3
        move.b  %d1, %d3
        move.l  %d3, (%a6)
        move.w  #0x97C0, (%a6)
        or.w    #0x00C0, %d0
        move.l  %d0, (%a6)
1:      move.w  (%a6), %d3
        btst    #1, %d3
        bne.s   1b
        move.w  VDP_COPY + 2, (%a6)
        move.w  VDP_COPY + 2 * 15, (%a6)
        rts

| $30C: DMAs the 80-sprite attribute table ($0140 words) from RAM $FFF900 to VRAM $B800 while
| holding the Z80 bus, then writes the first word of $FFF900 to VRAM $B800. Leaves D4.w =
| (VDP_COPY + 2) | $10 and A4 = $00C00004. Seen in Sega's BIOS, watched where it meets the game,
| in Panic! (USA), Switch (Japan) and WonderMega Collection (Japan)
dma_sprites:
        lea     VDP_CONTROL, %a4
        move.w  VDP_COPY + 2, %d4
        bset    #4, %d4
        move.w  %d4, (%a4)
        move.w  %d0, -(%sp)
        move.w  #0x0100, 0xA11100
        move.w  #1000, %d0
1:      btst    #0, 0xA11100
        dbeq    %d0, 1b
        move.w  (%sp)+, %d0
        move.l  #0x94019340, (%a4)
        move.l  #0x96FC9580, (%a4)
        move.w  #0x977F, (%a4)
        move.l  #0x78000082, -(%sp)
        move.w  (%sp)+, (%a4)
        move.w  (%sp)+, (%a4)
        move.w  #0x0000, 0xA11100
        move.w  VDP_COPY + 2, (%a4)
        move.l  #0x78000002, (%a4)
        move.w  0xFFF900, VDP_DATA
        tst.w   %d4
        rts

| $394: processes a list of word-RAM-to-VDP DMA transfers at A1. Each entry is length in words (2
| bytes, 0 ends the list), VDP destination command (4 bytes), and source address in word RAM (4
| bytes). Calls $2D4 for each entry, leaving A1 after the terminating 0 word, D0 at the last
| destination command, D1 = swap((src + 2) >> 1), D2.w = 0, D3 = (96xx << 16) | 97xx, and
| A6 = $00C00004. Seen in Sega's BIOS, watched where it meets the game, in Ishii Hisaichi no
| Daiseikai (Japan), Sega Classics Arcade Collection (USA) and WonderMega Collection (Japan)
dma_list_word_ram:
        lea     VDP_CONTROL, %a6
1:      move.w  (%a1)+, %d2
        beq.s   2f
        move.l  (%a1)+, %d0
        move.l  (%a1)+, %d1
        bsr.s   dma_word_ram
        bra.s   1b
2:      rts

| $2D4: DMA from word RAM to the VDP. D0 is the destination command, D1 the source address in word
| RAM, and D2.w the length in words. Because word RAM DMA lags by one word, starts DMA at D1 + 2
| and writes the first two words at D1 directly to VDP_DATA afterwards. Sets auto-increment 2 before
| and restores register 15 afterwards, leaving D0 unchanged, D1 = swap((src + 2) >> 1), D3 =
| (96xx << 16) | 97xx, and A6 = $00C00004. Seen in Sega's BIOS, watched where it meets the game, in
| Arslan Senki (Japan), Dark Wizard (USA) and Panic! (USA)
dma_word_ram:
        move.l  %a0, -(%sp)
        lea     VDP_CONTROL, %a6
        move.w  #0x8F02, (%a6)
        move.l  %d1, %a0
        addq.l  #2, %d1
        move.l  %d0, -(%sp)
        bsr     dma
        move.l  (%sp)+, %d0
        move.l  %d0, (%a6)
        move.l  (%a0), VDP_DATA
        move.w  VDP_COPY + 2 * 15, (%a6)
        move.l  (%sp)+, %a0
        rts

| $2A4: clears the first sprite entry (4 bytes) in RAM $FFF900 and VRAM $B800, then DMA-fills the
| default plane and window regions with 0: $C000 ($2000 bytes), $E000 ($2000 bytes), and $A000
| ($0E00 bytes). Leaves D0 = $60000082, D1.w = $0DFF, D2 = 0, D3 = $940D0000 | VDP status, and
| A6 = $00C00004. Seen in Sega's BIOS, watched where it meets the game, in Alshark (Japan), Ishii
| Hisaichi no Daiseikai (Japan), Sega Classics Arcade Collection (USA) and WonderMega Collection
clear_planes_default:
        clr.l   0xFFF900
        lea     VDP_CONTROL, %a6
        move.l  #0x78000002, (%a6)
        move.l  #0, VDP_DATA
        moveq   #0, %d2
        move.l  #0x40000003, %d0
        move.w  #0x1FFF, %d1
        bsr.s   1f
        move.l  #0x60000003, %d0
        move.w  #0x1FFF, %d1
        bsr.s   1f
        move.l  #0x60000002, %d0        | Window $A000 (NTSC)
        btst    #6, 0xA10001
        beq.s   10f
        move.l  #0x50000003, %d0        | Window $D000 (PAL/EU)
10:     move.w  #0x0DFF, %d1
1:      move.w  #0x8F01, (%a6)
        move.w  VDP_COPY + 2, %d3
        bset    #4, %d3
        move.w  %d3, (%a6)
        moveq   #0, %d3
        move.w  %d1, %d3
        lsl.l   #8, %d3
        swap    %d3
        or.w    #0x9400, %d3
        swap    %d3
        move.w  #0x9300, %d3
        move.b  %d1, %d3
        move.l  %d3, (%a6)
        move.w  #0x9780, (%a6)
        or.w    #0x0080, %d0
        move.l  %d0, (%a6)
        move.b  %d2, VDP_DATA
2:      move.w  (%a6), %d3
        btst    #1, %d3
        bne.s   2b
        move.w  VDP_COPY + 2, (%a6)
        move.w  VDP_COPY + 2 * 15, (%a6)
        rts

| Both of these unpack from A1 to A2. The formats are from the descriptions on two pages of segaretro.org:
| "Nemesis compression" (revision 1172198) and "Enigma compression" (revision 375031). How this code
| works is our own, and what is called our own or a guess here is not from there. "Seen" is what Dark
| Wizard's pictures show: each other way that was tried has wrong ones. boot.rs says why the calls are
| taken for these formats. That they keep all registers is our own, so where A1 would end does not
| matter. A1 and A2 have to be even, which is a guess.

| The next bit of A1, in X and C. D7 has the rest of a byte, and D6 how many bits that is. The first
| one is the byte's highest, which the first page does not say, and both calls have right pictures with it
next_bit:
        dbra    %d6, 1f
        move.b  (%a1)+, %d7
        moveq   #8 - 1, %d6
1:      add.b   %d7, %d7
        rts

| The next D0 bits, in D1. Of more than 16, the last 16 count. It changes D0
next_bits:
        moveq   #0, %d1
        bra     2f
1:      bsr     next_bit
        addx.w  %d1, %d1
2:      dbra    %d0, 1b
        rts

| A map of tiles ("Enigma"). D0 is the tile that is added to each word. Uses a 32-bit left-aligned
| bit buffer in D7 with D6 = valid_bits - 16 (word-refilled whenever D6 < 0) so large Dark Wizard
| maps unpack at Sega's speed (~450k master cycles instead of ~1.4M). At most 56 bytes of stack are
| used, and 4 more for where this goes back to
unpack_map:
        movem.l %d0-%d7/%a0-%a3, -(%sp)
        move.w  %d0, %d2
        move.l  %a1, %a0                | How many bits a value has, which flags come with it, and two words
        move.w  2(%a0), %d3             | The incremental word. It goes on from one entry to the next, which
        addq.l  #6, %a1                 | was seen
        movea.l %a2, %a3                | Data without an end stops after 64 KB, at the end of an entry
        adda.l  #0x10000, %a3
        move.w  (%a1)+, %d7             | Fill 32-bit left-aligned bit buffer (D6 = valid_bits - 16)
        swap    %d7
        move.w  (%a1)+, %d7
        moveq   #16, %d6
1:      cmpa.l  %a3, %a2
        bcc.s   8f
        tst.w   %d6                     | Guarantee >= 16 valid bits for kind (2-3) + count (4)
        bpl.s   11f
        bsr.s   enigma_refill
11:     moveq   #0, %d5                 | The kind: 0, 1, or 4 to 7
        add.l   %d7, %d7
        addx.w  %d5, %d5
        add.l   %d7, %d7
        addx.w  %d5, %d5
        subq.w  #2, %d6
        cmp.w   #2, %d5
        bcs.s   2f
        add.l   %d7, %d7
        addx.w  %d5, %d5
        subq.w  #1, %d6
2:      move.l  %d7, %d4                | How many words, less one (4 bits)
        rol.l   #4, %d4
        and.w   #15, %d4
        lsl.l   #4, %d7
        subq.w  #4, %d6

        move.w  %d3, %d1                | From here on, D1 is the first word, and D5 what is added to it
        tst.w   %d5                     | after each one
        bne.s   3f
        add.w   %d4, %d3                | 0: the incremental word, which is then the one after the last
        addq.w  #1, %d3
        moveq   #1, %d5
        bra.s   5f
3:      subq.w  #1, %d5
        bne.s   4f
        move.w  4(%a0), %d1             | 1: the literal word, and 0 is added
        bra.s   5f
4:      subq.w  #3, %d5
        cmp.w   #3, %d5
        beq.s   6f
        bsr.s   inline_tile             | 4 and 5: 0 or 1 is added to a value
        cmp.w   #2, %d5
        bne.s   5f
        moveq   #-1, %d5                | 6: 1 is taken away
5:      move.w  %d1, %d0
        add.w   %d2, %d0
        move.w  %d0, (%a2)+
        add.w   %d5, %d1
        dbra    %d4, 5b
        bra.s   1b

6:      cmp.w   #15, %d4                | 7: values that are each written once, or the end
        beq.s   8f
7:      bsr.s   inline_tile
        add.w   %d2, %d1
        move.w  %d1, (%a2)+
        dbra    %d4, 7b
        bra.s   1b
8:      movem.l (%sp)+, %d0-%d7/%a0-%a3
        rts

| Refills D7 with the next 16 bits from (A1)+ when D6 < 0 (valid_bits = D6 + 16 in 0..15)
enigma_refill:
        moveq   #0, %d0
        move.w  (%a1)+, %d0
        neg.w   %d6                     | shift = 16 - valid_bits (1..16)
        lsl.l   %d6, %d0
        or.l    %d0, %d7
        sub.w   #16, %d6
        neg.w   %d6                     | D6 += 16 (now in 0..15 -> 16..31 valid bits)
        rts

| An inline value for unpack_map, in D1: a bit for each flag that A0's second byte has, and then
| as many bits as its first one says. Those of a value with more than 11 bits are put together with
| the flags by OR, which is a guess. It changes D0
inline_tile:
        tst.w   %d6                     | Guarantee >= 16 valid bits for up to 5 flag bits
        bpl.s   10f
        bsr.s   enigma_refill
10:     moveq   #0, %d1
        move.b  1(%a0), %d0             | Priority, two bits for the colours, and both flips
        beq.s   3f
        btst    #4, %d0
        beq.s   11f
        subq.w  #1, %d6
        add.l   %d7, %d7
        bcc.s   11f
        or.w    #0x8000, %d1
11:     btst    #3, %d0
        beq.s   12f
        subq.w  #1, %d6
        add.l   %d7, %d7
        bcc.s   12f
        or.w    #0x4000, %d1
12:     btst    #2, %d0
        beq.s   13f
        subq.w  #1, %d6
        add.l   %d7, %d7
        bcc.s   13f
        or.w    #0x2000, %d1
13:     btst    #1, %d0
        beq.s   14f
        subq.w  #1, %d6
        add.l   %d7, %d7
        bcc.s   14f
        or.w    #0x1000, %d1
14:     btst    #0, %d0
        beq.s   3f
        subq.w  #1, %d6
        add.l   %d7, %d7
        bcc.s   3f
        or.w    #0x0800, %d1
3:      tst.w   %d6                     | Guarantee >= 16 valid bits for value bits
        bpl.s   15f
        bsr.s   enigma_refill
15:     moveq   #0, %d0
        move.b  (%a0), %d0
        beq.s   17f
        sub.w   %d0, %d6
        move.w  %d1, -(%sp)
        move.l  %d7, %d1
        lsl.l   %d0, %d7
        neg.w   %d0
        add.w   #16, %d0
        swap    %d1
        lsr.w   %d0, %d1
        or.w    (%sp)+, %d1
17:     rts

| Tiles ("Nemesis"). The codes go to a tree on the stack, which is our own, as it only needs memory
| for the codes that there are. A node is two bytes, for a 0 and a 1 as the next bit:
| - 0 to 127 ends a code: the dots less one in bits 4 to 6, and their colour below.
| - -1 to -127 is the number of another node. Node -N is 2 * N bytes below A3, where node 0 is.
| - -128 is nothing. Only 111111 gets there when the codes are right, and others are taken
|   for it, which is our own.
| There can be 128 nodes, which is our own. When no code is left over, there are as many as codes
| without 111111, so that is enough for one for each colour and number of dots. With N nodes, at most
| 2 * N + 64 bytes of the stack are used, so up to 320, and 4 more for where this goes back to.
| With more nodes, a code of 0 or more than 8 bits, or a list of codes without an end, nothing is
| written, which is our own too
unpack_tiles:
        movem.l %d0-%d7/%a0-%a5, -(%sp)
        moveq   #0, %d7                 | Bit 31 is 0: the rows go to A2
        bra.s   19f

| $2EC: the same, but each row goes to the VDP's data port as a long, where the game set the address.
| That is from one game, Dark Wizard (USA): before each call it writes a command to write VRAM to
| $C00004, and the data that it passes in A1 is as for $2F0. A2 was 0 or $FFB000 then, so it is not
| where they go. What D0 to D2 mean, if anything, is not known, and they are not used. This does not
| write the VDP's control port itself. Our own: bit 31 of D7 says where the rows go, and A2 counts
| their bytes from 0
unpack_tiles_vdp:
        movem.l %d0-%d7/%a0-%a5, -(%sp)
        moveq   #-1, %d7
        sub.l   %a2, %a2
19:     move.l  %a1, %a0                | Its highest bit is the XOR mode
        moveq   #0, %d0
        move.w  (%a1)+, %d0
        and.w   #0x7FFF, %d0            | How many tiles, of 32 bytes
        lsl.l   #5, %d0
        lea     (%a2, %d0.l), %a4       | Where the last one ends
        move.w  #0x80FF, -(%sp)         | Nodes 0 to -5, for 111111: a 1 goes to the next one
        move.l  %sp, %a3
        move.l  #0x80FD80FE, -(%sp)
        move.l  #0x80FB80FC, -(%sp)
        move.w  #0x8080, -(%sp)
        moveq   #-5, %d4                | The last node
        moveq   #0, %d6
        move.w  #0x200 - 1, %d7         | How many colours and codes there can be, which is our own
        move.b  (%a1)+, %d0             | That $FF here says that there are no codes is our own
        bra     2f

1:      move.b  (%a1)+, %d0             | A colour, or a code's dots and how many bits it has
        bpl     3f
2:      cmp.b   #0xFF, %d0
        beq     9f
        moveq   #0xF, %d5
        and.b   %d0, %d5
        dbra    %d7, 1b
        bra     8f
3:      moveq   #8, %d3
        moveq   #0xF, %d2
        and.w   %d0, %d2
        beq     8f
        sub.w   %d2, %d3
        bcs     8f
        and.b   #0x70, %d0
        or.b    %d5, %d0
        move.b  (%a1)+, %d1             | The code. Its first bit comes to the top, so the bits above it
        lsl.b   %d3, %d1                | do not count, which is a guess
        moveq   #0, %d3                 | From node 0 on, to where its last bit is
4:      add.b   %d1, %d1
        addx.w  %d6, %d3                | D6 is 0
        subq.w  #1, %d2
        beq     6f
        lea     (%a3, %d3.w), %a5
        move.b  (%a5), %d3
        bpl     5f                      | A code that is the start of this one goes, which is our own
        cmp.b   #-128, %d3
        bne     7f
5:      subq.b  #1, %d4                 | A new node
        cmp.b   #-128, %d4
        beq     8f
        move.w  #0x8080, -(%sp)
        move.b  %d4, (%a5)
        move.b  %d4, %d3
7:      ext.w   %d3
        add.w   %d3, %d3
        bra     4b
6:      move.b  %d0, (%a3, %d3.w)
        dbra    %d7, 1b
8:      lea     2(%a3), %sp
        movem.l (%sp)+, %d0-%d7/%a0-%a5
        rts

| The data. A run gives its colour to all of its row that is still to come, and the next one changes
| that from its own start on. D3 is the row, D2 how many of its bits are still to come, and D4 marks
| them. D0 is how many bits a run has, and D1 its colour in each nibble. A5 is the row before in XOR
| mode: as it was written, and 0 before the first one, which were seen. Otherwise it is 0. Bit 31 of
| D7 is set for $2EC, and only its low byte has bits of the data
9:      cmp.l   %a4, %a2
        beq     8b
        sub.l   %a5, %a5
        moveq   #0, %d0
10:     moveq   #32, %d2
        moveq   #-1, %d4
        tst.w   %d0                     | What is left of a run goes on in the next row, which was seen
        bne.s   14f
11:     moveq   #0, %d0                 | From node 0 on, until it is no node
        moveq   #0, %d1
12:     dbra    %d6, 1f                 | Inline next_bit
        move.b  (%a1)+, %d7
        moveq   #8 - 1, %d6
1:      add.b   %d7, %d7
        addx.w  %d1, %d0
        move.b  (%a3, %d0.w), %d0
        bpl.s   13f                     | A short branch is faster when it is not taken
        ext.w   %d0
        add.w   %d0, %d0
        cmp.w   #-2 * 128, %d0
        bne.s   12b
        moveq   #7, %d0                 | 111111: the dots less one and the colour, as in a node
        bsr     next_bits
        move.w  %d1, %d0
13:     moveq   #0xF, %d1
        and.w   %d0, %d1
        add.w   %d1, %d1
        add.w   %d1, %d1
        move.l  nibble_fill(%pc, %d1.w), %d1
        and.w   #0x70, %d0
        lsr.w   #2, %d0
        addq.w  #4, %d0
14:     move.l  %d3, %d5
        eor.l   %d1, %d5
        and.l   %d4, %d5
        eor.l   %d5, %d3
        sub.w   %d0, %d2
        ble.s   15f
        lsr.l   %d0, %d4
        bra.s   11b
15:     move.w  %d2, %d0                | The row is done, and this much of the run is left
        neg.w   %d0
        move.l  %a5, %d4
        eor.l   %d4, %d3
        tst.l   %d7
        bmi.s   18f
        move.l  %d3, (%a2)+
17:     tst.w   (%a0)
        bpl.s   16f
        move.l  %d3, %a5
16:     cmp.l   %a4, %a2
        bne     10b
        bra     8b
18:     move.l  %d3, 0xC00000           | $2EC
        addq.l  #4, %a2
        bra.s   17b

nibble_fill:
        .long   0x00000000, 0x11111111, 0x22222222, 0x33333333
        .long   0x44444444, 0x55555555, 0x66666666, 0x77777777
        .long   0x88888888, 0x99999999, 0xAAAAAAAA, 0xBBBBBBBB
        .long   0xCCCCCCCC, 0xDDDDDDDD, 0xEEEEEEEE, 0xFFFFFFFF

| The sub CPU gets level 2. Bit 0 is set on what is read there, and the rest is written back as it
| is: Sega's BIOS writes $81 here, in $344, $360 and its picture interrupt, where bit 7 reads as 1
| as the sub CPU has level 2 on (watched where it meets the game, docs/development.md, "Watching
| the original"). That it is set on what is read, and not $81 always, is a guess: no game was seen
| to call these while the sub CPU has level 2 off
tell_sub:
        bset    #0, INTERRUPT_SUB
        rts

| A1 is where the picture interrupt goes
set_picture:
        move.l  %a1, JUMPS + 0x06 + 2
        rts

| $294: sets the line (level 4) interrupt handler to A1 through the jump at $FFFD0C, and turns it
| on in VDP register 0 and its copy. Seen in Sega's BIOS, watched where it meets the game
| (docs/development.md, "Watching the original"), in Alshark (Japan), Mighty Mighty Missile (USA)
| and My Paint (USA): writes $FD0C to $A12006, sets $FFFD0E to A1, sets bit 4 of $FFFDB5 and writes
| $FFFDB4 to $C00004, keeping all registers
set_hint:
        move.l  %a1, JUMPS + 0x0C + 2
        move.w  #0xFD0C, LINE_VECTOR
        bra.s   hint_on

| $314: sets the line interrupt handler to A1 directly in $A12006 (its low word, in main RAM), also
| writes A1 to the jump at $FFFD0C, and turns it on in VDP register 0 and its copy. Seen in Sega's
| BIOS, watched where it meets the game, in all 7 discs that call it (Dune, MegaRace, The Space
| Adventure - Cobra)
set_hint_direct:
        move.l  %a1, JUMPS + 0x0C + 2
        move.w  %a1, LINE_VECTOR
hint_on:
        bset    #4, VDP_COPY + 1
        move.w  VDP_COPY, VDP_CONTROL
        rts

| $318: turns the line interrupt off in VDP register 0 and its copy, keeping all registers. Seen in
| Sega's BIOS, watched where it meets the game, in all 7 discs that call it (Alshark, F1 Circus CD,
| Formula One, Heavenly Symphony, Mary Shelley's Frankenstein)
clear_hint:
        bclr    #4, VDP_COPY + 1
        move.w  VDP_COPY, VDP_CONTROL
        rts

| On a Japanese console this takes more than 180 pictures. Three games' sub CPUs wait for as many
| before they do anything. Those that call the BIOS before wait one more picture after $5F22 is
| first called (so games like Burai let their sub CPU finish its boot handshake before the console
| takes over V-blank), and do not wait the rest: our drive is faster than a real one, and with the
| whole time they would be ahead of the console. That is our own
licence:
        move.l  %d0, -(%sp)
        btst    #7, 0xA10001
        bne     3f
        move.w  #185 - 1, %d0
1:      stop    #0x2000
        move.b  #3, CONTROL_SUB         | Its memory can be read while it is stopped
2:      btst    #1, CONTROL_SUB
        beq     2b
        tst.b   SUB_CALLED
        bne     4f
        move.b  #1, CONTROL_SUB
        dbra    %d0, 1b
        bra     3f
4:      move.b  #1, CONTROL_SUB
        stop    #0x2000
3:      move.l  (%sp)+, %d0
        rts

| The picture interrupt ($FFFD06), which sends level 2 to the sub CPU and calls $FFFDA8.
| Does not clear WAITS ($FFFE26) or save all 15 registers: watched where Sega's BIOS meets the
| game in After Armageddon Gaiden (left $FFFE26 = $FF untouched), Star Wars - Rebel Assault
| (saving all registers took ~2,734 master cycles vs ~872 in Sega's BIOS, letting the sub CPU
| run ahead into PRG RAM) and Jaguar XJ220
picture:
        bset    #0, INTERRUPT_SUB       | As in tell_sub
        jsr     JUMPS + 0xA8
        rte

| $2A0: clears planes A and B, the window and the sprites' table in VRAM, where the copy of the VDP's
| registers says they are, and at their sizes. That is from one game, Dark Wizard (USA): it calls this
| before it draws its title and its menu, and without it what was there before stays on both, in
| the planes and in the sprites. What D0 is for (0 or $FFFF there) is not known, and it is not used.
| Our own: all registers are kept, and the sizes of the window and the table are from register 12's
| bit 0 (40 cells wide or 32)
clear_screen:
        movem.l %d0-%d3/%a0, -(%sp)
        lea     VDP_COPY + 1, %a0       | Register N's value is at 2 * N
        moveq   #0x30, %d1              | Planes of 32 by 32 have $400 words, and register 16 doubles that
        and.b   2 * 16(%a0), %d1
        lsr.b   #4, %d1
        moveq   #3, %d0
        and.b   2 * 16(%a0), %d0
        add.b   %d0, %d1
        move.w  #0x400, %d3
        lsl.w   %d1, %d3
        moveq   #0x38, %d0              | Plane A
        and.b   2 * 2(%a0), %d0
        moveq   #10, %d1
        bsr     clear_vram
        moveq   #7, %d0                 | Plane B
        and.b   2 * 4(%a0), %d0
        moveq   #13, %d1
        bsr     clear_vram
        moveq   #0x3E, %d0              | The window: 32 by 32, or 64 by 32
        and.b   2 * 3(%a0), %d0
        move.w  #0x400, %d3
        btst    #0, 2 * 12(%a0)
        beq     1f
        add.w   %d3, %d3
1:      moveq   #10, %d1
        bsr     clear_vram
        moveq   #0x7F, %d0              | The sprites: 64 of 4 words, or 80
        and.b   2 * 5(%a0), %d0
        move.w  #0x100, %d3
        btst    #0, 2 * 12(%a0)
        beq     2f
        move.w  #0x140, %d3
2:      moveq   #9, %d1
        bsr     clear_vram
        movem.l (%sp)+, %d0-%d3/%a0
        rts

| Clears D3 words of VRAM from D0 << D1 on
clear_vram:
        lsl.w   %d1, %d0
        move.w  %d0, %d2
        and.w   #0x3FFF, %d0
        or.w    #0x4000, %d0
        swap    %d0
        rol.w   #2, %d2
        and.w   #3, %d2
        move.w  %d2, %d0
        move.w  %d3, %d1
        subq.w  #1, %d1
        bra     clear_words

vdp_registers:
        .byte   0x04, 0x64, 0x30, 0x2C, 0x07, 0x5C, 0x00, 0x00, 0x00, 0x00
        .byte   0xFF, 0x00, 0x81, 0x2E, 0x00, 0x02, 0x01, 0x00, 0x00
        .balign 2

| ---- $FFFDAE: saves in the backup RAM cartridge ($400001/$600001/$700001) ----
|
| Uses the same file layout as sub.s ($5F16) with 32-bit byte offsets for up to 128 KB (2,048 blocks
| of 64 bytes, footer in the last block with 2,045 free blocks, matching backup::formatted()).
| Interface watched where Sega's BIOS meets the game in Aoki Ookami, Dynamic Country Club, Lunar:
| The Silver Star, Shin Megami Tensei, Shining Force CD, Urusei Yatsura and Wing Commander:
|   D0 = 0 (init):   copies "SEGA_CD_ROM\0" (12 bytes) to (A1); returns D0 = size byte ($400001),
|                    D1 = 12 and C = 0 if formatted (D1 = 1, C = 1 if unformatted; D1 = 0 if none)
|   D0 = 1 (stat):   copies "SEGA_CD_ROM\0" to (A1), stores free blocks x4 at $FFFEDE..$FFFEE5,
|                    returns D0 = free blocks, D1 = file count, C = 0 (or D0.l = $0000FFFF,
|                    D1.w = $FFFF, C = 1, Z = 0 when no cartridge is attached, seen in Lunar,
|                    Snatcher, Dynamic Country Club and Seima Densetsu 3x3 Eyes)
|   D0 = 2 (search): 11-byte name at A0 -> D0 = blocks, D1 = flag, C = 0 (or D0 = 0, D1 = 0, C = 1)
|   D0 = 3 (read):   11-byte name at A0 -> copies file data to A1, returns D0 = blocks, D1 = flag
|   D0 = 4 (write):  header at A0 (11-byte name, flag, blocks.w), data at A1 -> D0 = blocks, C = 0
|   D0 = 5 (delete): 11-byte name at A0 -> compacts remaining files, D0 = 0, D1 = 0, C = 0
|   D0 = 6 (format): zeroes cartridge and writes formatted footer, D0 = 0, D1 = 0, C = 0
|   D0 = 7 (dir):    11-byte pattern at A0, D1 = (skip << 16) | max, writes 16-byte entries to A1,
|                    returns D0 = 0, D1 = (remaining << 16) | matched, C = 0 (or D0 = $FFFF, C = 1
|                    if full; without a cartridge, returns D0.w = 0, D1 = (max << 16) | 0, C = 0)
|   D0 = 8 (verify): 11-byte name at A0, data at A1 -> C = 0 if identical, C = 1 otherwise
        .equ    CART_SIZE, 0x400001
        .equ    CART_RAM, 0x600001
        .equ    CART_WRITE, 0x700001
        .equ    CART_STAT_CACHE, 0xFFFEDE
        .equ    CART_MOST_FILES, 1024

        .macro  cart_place off, reg
        move.l  \off, \reg
        adda.l  \reg, \reg
        adda.l  #CART_RAM, \reg
        .endm

cartridge_saves:
        movem.l %d2-%d7/%a0-%a6, -(%sp)
        move.w  %d0, %d4                | Save command number
        moveq   #0, %d2
        move.b  CART_SIZE, %d2
        cmp.b   #7, %d2
        bhi.s   cart_none
        move.l  #128, %d3
        lsl.l   %d2, %d3                | D3.l = total blocks (2048 for 128 KB)
        subq.l  #1, %d3
        lsl.l   #6, %d3
        movea.l %d3, %a6                | A6 = footer byte offset (0x1FFC0 for 128 KB)
        tst.w   %d4
        beq.w   cart_init
        cmp.w   #6, %d4
        beq.w   cart_format
        bsr.w   cart_check_footer
        bne.s   cart_fail
        cmp.w   #1, %d4
        beq.w   cart_stat
        cmp.w   #2, %d4
        beq.w   cart_search
        cmp.w   #3, %d4
        beq.w   cart_read
        cmp.w   #4, %d4
        beq.w   cart_write
        cmp.w   #5, %d4
        beq.w   cart_delete
        cmp.w   #7, %d4
        beq.w   cart_dir
        cmp.w   #8, %d4
        beq.w   cart_verify
cart_fail:
        clr.w   %d0
        clr.w   %d1
cart_err:
        move.w  #1, %ccr
cart_ret:
        movem.l (%sp)+, %d2-%d7/%a0-%a6
        rts
cart_none:
        cmp.w   #1, %d4
        beq.w   cart_stat_none
        cmp.w   #7, %d4
        beq.s   cart_dir_none
        clr.w   %d0
        clr.w   %d1
        bra.s   cart_err
cart_stat_none:
        move.l  #0xFFFF, %d0
        move.w  #0xFFFF, %d1
        bra.s   cart_err
cart_dir_none:
        swap    %d1
        clr.w   %d1
        clr.w   %d0
        move.w  #0, %ccr
        bra.s   cart_ret

cart_init:
        bsr.w   cart_copy_id
        bsr.w   cart_check_footer
        bne.s   1f
        moveq   #0, %d0
        move.b  CART_SIZE, %d0
        moveq   #12, %d1
        and.b   #0xFE, %ccr
        bra.s   cart_ret
1:      moveq   #0, %d0
        move.b  CART_SIZE, %d0
        moveq   #1, %d1
        bra.s   cart_err

cart_stat:
        bsr.w   cart_copy_id
        bsr.w   cart_free_blocks
        move.w  %d2, %d1
        lea     CART_STAT_CACHE, %a4
        move.w  %d0, (%a4)+
        move.w  %d0, (%a4)+
        move.w  %d0, (%a4)+
        move.w  %d0, (%a4)+
        tst.w   %d1
        or.b    #0x10, %ccr             | X set, C clear, Z = (D1 == 0), as Sega's BIOS leaves SR
        bra.s   cart_ret

cart_search:
        bsr.w   cart_find_file
        bne.w   cart_fail
        move.w  %d4, %d0
        move.l  %d5, %d3
        add.l   #11, %d3
        cart_place %d3, %a3
        clr.w   %d1
        move.b  (%a3), %d1
        and.b   #0xFE, %ccr
        bra.w   cart_ret

cart_read:
        bsr.w   cart_find_file
        bne.w   cart_fail
        bsr.w   cart_file_bytes
        move.l  %a1, %a4
1:      move.b  (%a3), (%a4)+
        addq.l  #2, %a3
        subq.l  #1, %d1
        bne.s   1b
        move.w  %d4, %d0
        clr.w   %d1
        move.b  %d3, %d1
        and.b   #0xFE, %ccr
        bra.w   cart_ret

cart_verify:
        bsr.w   cart_find_file
        bne.w   cart_fail
        bsr.w   cart_file_bytes
        move.l  %a1, %a4
1:      move.b  (%a3), %d0
        addq.l  #2, %a3
        cmp.b   (%a4)+, %d0
        bne.w   cart_fail
        subq.l  #1, %d1
        bne.s   1b
        clr.w   %d0
        moveq   #0, %d1
        and.b   #0xFE, %ccr
        bra.w   cart_ret

cart_delete:
        bsr.w   cart_find_file
        bne.w   cart_fail
        move.b  #1, CART_WRITE
        bsr.w   cart_delete_file
        clr.w   %d0
        moveq   #0, %d1
        and.b   #0xFE, %ccr
        bra.w   cart_ret

cart_format:
        move.b  #1, CART_WRITE
        lea     CART_RAM, %a3
        move.l  %a6, %d2
1:      clr.b   (%a3)
        addq.l  #2, %a3
        subq.l  #1, %d2
        bne.s   1b
        lea     cart_footer_data(%pc), %a2
        moveq   #64 - 1, %d2
2:      move.b  (%a2)+, (%a3)
        addq.l  #2, %a3
        dbra    %d2, 2b
        bsr.w   cart_write_free
        clr.w   %d0
        moveq   #0, %d1
        and.b   #0xFE, %ccr
        bra.w   cart_ret

cart_write:
        move.b  #1, CART_WRITE
        moveq   #0, %d7
        move.b  12(%a0), %d7
        lsl.w   #8, %d7
        move.b  13(%a0), %d7
        tst.w   %d7
        beq.w   cart_fail
        bsr.w   cart_find_file
        bne.s   1f
        cmp.w   %d4, %d7                | Same size: overwrite in place
        beq.s   4f
        move.w  %d4, -(%sp)
        bsr.w   cart_free_blocks
        add.w   (%sp)+, %d0
        cmp.w   %d7, %d0
        bcs.w   cart_fail
        bsr.w   cart_find_file
        bsr.w   cart_delete_file
        bra.s   2f
1:      bsr.w   cart_free_blocks
        cmp.w   %d7, %d0
        bcs.w   cart_fail
2:      bsr.w   cart_free_blocks        | D2 = file count, D6 = used blocks
        cmp.w   #CART_MOST_FILES, %d2
        bcc.w   cart_fail
        move.w  %d2, %d0
        bsr.w   cart_file_entry
        cart_place %d5, %a3
        move.l  %a0, %a4
        moveq   #11 - 1, %d0
3:      move.b  (%a4)+, (%a3)
        addq.l  #2, %a3
        dbra    %d0, 3b
        move.w  %d6, %d0
        addq.w  #1, %d0
        move.l  %d5, %d1
        add.l   #12, %d1
        bsr.w   cart_write_word
        move.w  %d7, %d0
        addq.l  #2, %d1
        bsr.w   cart_write_word
        addq.w  #1, %d2
        move.w  %d2, %d0
        move.l  %a6, %d1
        add.l   #24, %d1
        bsr.w   cart_write_word
        bsr.w   cart_write_free
4:      bsr.w   cart_find_file
        bne.w   cart_fail
        move.l  %d5, %d0
        add.l   #11, %d0
        cart_place %d0, %a3
        move.b  11(%a0), (%a3)
        bsr.w   cart_file_bytes
        move.l  %a1, %a4
5:      move.b  (%a4)+, (%a3)
        addq.l  #2, %a3
        subq.l  #1, %d1
        bne.s   5b
        move.w  %d4, %d0
        moveq   #0, %d1
        and.b   #0xFE, %ccr
        bra.w   cart_ret

cart_dir:
        move.l  %d1, %d7                | D7.w = max entries, D7.hi = skip
        bsr.w   cart_count_files        | D2.w = file count
        move.l  %a1, %a5                | Output pointer
        moveq   #0, %d4                 | Matched count
        moveq   #0, %d6
1:      cmp.w   %d2, %d6
        bcc.s   5f
        move.w  %d6, %d0
        bsr.w   cart_file_entry
        cart_place %d5, %a3
        move.l  %a0, %a4
        moveq   #11 - 1, %d0
2:      move.b  (%a4)+, %d3
        cmp.b   #'*', %d3
        beq.s   3f
        cmp.b   #'?', %d3
        beq.s   21f
        cmp.b   (%a3), %d3
        bne.s   4f
21:     addq.l  #2, %a3
        dbra    %d0, 2b
3:      swap    %d7                     | Skip count in low word
        tst.w   %d7
        beq.s   31f
        subq.w  #1, %d7
        swap    %d7
        bra.s   4f
31:     swap    %d7                     | Remaining slots in low word
        tst.w   %d7
        beq.s   6f
        subq.w  #1, %d7
        addq.w  #1, %d4
        cart_place %d5, %a3
        moveq   #12 - 1, %d0            | Name (11) + flag (1)
32:     move.b  (%a3), (%a5)+
        addq.l  #2, %a3
        dbra    %d0, 32b
        move.l  %d5, %d0                | Blocks (2)
        add.l   #14, %d0
        bsr.s   cart_read_word
        move.w  %d0, (%a5)+
        clr.w   (%a5)+
4:      addq.w  #1, %d6
        bra.s   1b
5:      move.w  %d7, %d1
        swap    %d1
        move.w  %d4, %d1
        clr.w   %d0
        and.b   #0xFE, %ccr
        bra.w   cart_ret
6:      move.w  #0xFFFF, %d0
        clr.w   %d1
        bra.w   cart_err

| Copies "SEGA_CD_ROM\0" (12 bytes) to (A1), using word writes when A1 is even (for $A12010)
cart_copy_id:
        lea     cart_footer_data + 32(%pc), %a2
        move.l  %a1, %a4
        move.l  %a4, %d0
        btst    #0, %d0
        bne.s   2f
        moveq   #6 - 1, %d0
1:      move.w  (%a2)+, (%a4)+
        dbra    %d0, 1b
        rts
2:      moveq   #12 - 1, %d0
3:      move.b  (%a2)+, (%a4)+
        dbra    %d0, 3b
        rts

| Checks that footer + 32 starts with "SEGA_CD_ROM". Z = 1 if formatted. Preserves D0
cart_check_footer:
        lea     cart_footer_data + 32(%pc), %a2
        move.l  %a6, %d2
        add.l   #32, %d2
        cart_place %d2, %a3
        moveq   #11 - 1, %d2
1:      move.b  (%a3), %d3
        addq.l  #2, %a3
        cmp.b   (%a2)+, %d3
        bne.s   2f
        dbra    %d2, 1b
        moveq   #0, %d2
2:      rts

| Reads big-endian word at cartridge byte offset D0.l into D0.l (upper word 0). Clobbers A3
cart_read_word:
        cart_place %d0, %a3
        moveq   #0, %d0
        move.b  (%a3), %d0
        lsl.w   #8, %d0
        move.b  2(%a3), %d0
        rts

| Writes word D0.w to cartridge byte offset D1.l. Clobbers A3
cart_write_word:
        cart_place %d1, %a3
        move.b  %d0, 2(%a3)
        ror.w   #8, %d0
        move.b  %d0, (%a3)
        ror.w   #8, %d0
        rts

| D2.w = file count
cart_count_files:
        move.l  %a6, %d0
        add.l   #24, %d0
        bsr.s   cart_read_word
        cmp.w   #CART_MOST_FILES, %d0
        bls.s   1f
        move.w  #CART_MOST_FILES, %d0
1:      move.w  %d0, %d2
        rts

| D5.l = byte offset of directory entry D0.w
cart_file_entry:
        and.l   #0xFFFF, %d0
        lsl.l   #4, %d0
        move.l  %a6, %d5
        sub.l   #16, %d5
        sub.l   %d0, %d5
        rts

| D0.w = free blocks, D2.w = file count, D6.w = blocks used by files. Clobbers D3, D5, A3
cart_free_blocks:
        bsr.s   cart_count_files
        moveq   #0, %d6
        moveq   #0, %d3
1:      cmp.w   %d2, %d3
        bcc.s   2f
        move.w  %d3, %d0
        bsr.s   cart_file_entry
        move.l  %d5, %d0
        add.l   #14, %d0
        bsr.s   cart_read_word
        add.w   %d0, %d6
        addq.w  #1, %d3
        bra.s   1b
2:      move.w  %d2, %d3
        addq.w  #4, %d3
        lsr.w   #2, %d3
        move.l  %a6, %d0
        lsr.l   #6, %d0
        subq.w  #1, %d0                 | total_blocks - 2
        sub.w   %d3, %d0
        sub.w   %d6, %d0
        bpl.s   3f
        clr.w   %d0
3:      rts

| Updates the 4 copies of free blocks in the footer. Clobbers D0-D2, D5, D6, A3
cart_write_free:
        bsr.s   cart_free_blocks
        move.l  %a6, %d1
        add.l   #16, %d1
        moveq   #4 - 1, %d2
1:      bsr.w   cart_write_word
        addq.l  #2, %d1
        dbra    %d2, 1b
        rts

| Finds 11-byte name at A0. Z = 1 if found: D4.w = blocks, D5.l = entry offset, D6.w = index
| Preserves D0's upper word (uses D3 for scratch)
cart_find_file:
        move.l  %d0, -(%sp)
        bsr.s   cart_count_files
        moveq   #0, %d6
1:      cmp.w   %d2, %d6
        bcc.s   4f
        move.w  %d6, %d0
        bsr.s   cart_file_entry
        cart_place %d5, %a3
        move.l  %a0, %a4
        moveq   #11 - 1, %d3
2:      move.b  (%a4)+, %d4
        cmp.b   (%a3), %d4
        bne.s   3f
        addq.l  #2, %a3
        dbra    %d3, 2b
        move.l  %d5, %d0
        add.l   #14, %d0
        bsr.w   cart_read_word
        move.w  %d0, %d4
        move.l  (%sp)+, %d0
        moveq   #0, %d3
        rts
3:      addq.w  #1, %d6
        bra.s   1b
4:      move.l  (%sp)+, %d0
        moveq   #1, %d3
        rts

| For entry at D5.l with D4.w blocks: A3 = first data byte, D1.l = byte length, D3.b = flag
cart_file_bytes:
        move.l  %d5, %d0
        add.l   #12, %d0
        bsr.w   cart_read_word
        lsl.l   #6, %d0
        move.l  %d0, -(%sp)
        move.l  %d5, %d0
        add.l   #11, %d0
        cart_place %d0, %a3
        move.b  (%a3), %d3
        moveq   #0, %d1
        move.w  %d4, %d1
        lsl.l   #5, %d1
        tst.b   %d3
        bne.s   1f
        add.l   %d1, %d1
1:      move.l  (%sp)+, %d0
        cart_place %d0, %a3
        rts

| Deletes file found by cart_find_file (D4 = blocks, D5 = entry offset, D6 = index)
cart_delete_file:
        move.l  %d5, %d0
        add.l   #12, %d0
        bsr.w   cart_read_word
        move.w  %d0, -(%sp)             | 4(SP): first block
        move.w  %d6, -(%sp)             | 2(SP): index
        move.w  %d4, -(%sp)             | (SP): blocks
        bsr.w   cart_free_blocks
        moveq   #0, %d1
        move.w  %d6, %d1                | End of last file in bytes
        addq.l  #1, %d1
        lsl.l   #6, %d1
        moveq   #0, %d0
        move.w  4(%sp), %d0
        lsl.l   #6, %d0                 | Dest byte offset
        moveq   #0, %d4
        move.w  (%sp), %d4
        lsl.l   #6, %d4
        add.l   %d0, %d4                | Source byte offset
        cart_place %d0, %a4
        cart_place %d4, %a5
        sub.l   %d4, %d1
        bls.s   2f
1:      move.b  (%a5), (%a4)
        addq.l  #2, %a5
        addq.l  #2, %a4
        subq.l  #1, %d1
        bne.s   1b
2:      move.w  2(%sp), %d6
3:      addq.w  #1, %d6
        cmp.w   %d2, %d6
        bcc.s   5f
        move.w  %d6, %d0
        bsr.w   cart_file_entry
        cart_place %d5, %a5
        add.l   #16, %d5
        cart_place %d5, %a4
        moveq   #16 - 1, %d1
4:      move.b  (%a5), (%a4)
        addq.l  #2, %a5
        addq.l  #2, %a4
        dbra    %d1, 4b
        move.l  %d5, %d0
        add.l   #12, %d0
        bsr.w   cart_read_word
        sub.w   (%sp), %d0
        move.l  %d5, %d1
        add.l   #12, %d1
        bsr.w   cart_write_word
        bra.s   3b
5:      subq.w  #1, %d2
        move.w  %d2, %d0
        move.l  %a6, %d1
        add.l   #24, %d1
        bsr.w   cart_write_word
        addq.l  #6, %sp
        bra.w   cart_write_free

cart_footer_data:
        .ascii  "___________"
        .byte   0, 0, 0, 0, 0x40
        .word   0x7FD, 0x7FD, 0x7FD, 0x7FD
        .long   0, 0
        .ascii  "SEGA_CD_ROM"
        .byte   0, 1, 0, 0, 0
        .ascii  "RAM_CARTRIDGE___"
        .balign 2

| $2F4: runs D0+1 object slots from A0 (stride D1.w) and builds VDP sprite entries starting at A1.
| Each active object (0(%a0) != 0) invokes the game routine at (OBJ_TABLE + (0(%a0) & $7FFC)) with
| A0 pointing to the object, then if 0(%a0) and 4(%a0) are non-zero emits (byte 0 + 1) sprites from
| the 6-byte piece table at 4(%a0) + 2 (signed Y offset, size, tile/attr added to 0x18(%a0), signed
| X offset, signed H-flipped X offset). Terminates the sprite link chain, stores end pointer at
| $FFFE30 and next link at $FFFE38, and leaves D0.w = $FFFF, D6.w = next link, A0 past the last
| object, A1 past the last piece table, A2 = sprite end pointer, and Z set. Watched in Sega's BIOS
| in WonderMega Collection (Japan) (Rev 2)
run_objects:
        movem.l %d5/%d7/%a3, -(%sp)
        move.l  %a1, %a2
        moveq   #1, %d6                 | Next sprite link number (1..80)
        moveq   #0, %d2
        move.w  %d1, %d2
        move.l  %d2, OBJ_STRIDE
1:      move.w  (%a0), %d2
        beq.w   5f
        and.w   #0x7FFC, %d2
        beq.s   2f
        movem.l %d0-%d1/%d6/%a0/%a2, -(%sp)
        movea.l OBJ_TABLE, %a3
        movea.l (%a3, %d2.w), %a3
        jsr     (%a3)
        movem.l (%sp)+, %d0-%d1/%d6/%a0/%a2
        tst.w   (%a0)
        beq.w   5f
2:      btst    #1, 2(%a0)              | Bit 1 of flags byte = hidden
        bne.w   5f
        move.l  4(%a0), %d2
        beq.w   5f
        movea.l %d2, %a1
        moveq   #0, %d5
        move.b  (%a1)+, %d5             | Piece count - 1
        addq.l  #1, %a1                 | Skip padding byte
        moveq   #0, %d2
        move.w  0x0C(%a0), %d2          | Object Y
        moveq   #0, %d3
        move.w  0x08(%a0), %d3          | Object X
        move.w  0x18(%a0), %d7          | Base tile/attr
3:      cmp.w   #81, %d6
        bcc.s   5f
        btst    #11, %d7                | H-flip uses byte 5 for X offset
        bne.s   31f
        move.b  4(%a1), %d4
        bra.s   32f
31:     move.b  5(%a1), %d4
32:     ext.w   %d4
        add.w   %d3, %d4                | Sprite X
        and.l   #0xFFFF, %d4
        sub.w   #0x0041, %d4
        cmp.w   #0x017E, %d4            | Clip X outside $0041..$01BF
        bhi.s   33f
        add.w   #0x0041, %d4
        move.w  %d4, 6(%a2)             | Sprite X
        move.b  (%a1), %d4
        ext.w   %d4
        add.w   %d2, %d4                | Sprite Y
        move.w  %d4, (%a2)
        move.b  1(%a1), 2(%a2)          | Sprite size
        move.b  %d6, 3(%a2)             | Sprite link
        addq.w  #1, %d6
        move.w  2(%a1), %d4
        add.w   %d7, %d4
        move.w  %d4, 4(%a2)             | Sprite tile/attr
        move.w  6(%a2), %d4
        sub.w   #0x0041, %d4
        addq.l  #8, %a2
33:     addq.l  #6, %a1
        dbra    %d5, 3b
5:      adda.w  %d1, %a0
        dbra    %d0, 1b
        cmp.w   #1, %d6
        beq.s   6f
        clr.b   -5(%a2)                 | Terminate sprite link list
        bra.s   7f
6:      clr.l   (%a2)                   | Empty sprite table
7:      move.l  %a2, SPRITE_END
        move.w  %d6, SPRITE_NEXT
        movem.l (%sp)+, %d5/%d7/%a3
        move.w  #4, %ccr                | Z set
        rts

        .org    0x4000                  | The sub CPU's code, which the console copies. boot.rs has the place too
sub_code:
        .incbin "sub.bin"
        .balign 2
sub_code_end:
