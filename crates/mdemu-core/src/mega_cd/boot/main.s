| What the console runs when there is a Mega CD, from address 0: our own code. boot.rs says what
| it rests on. tools/boot.sh assembles it.

        .equ    STACK, 0xFFFD00
        .equ    PROGRAM, 0xFF0000       | Where the game's program for the console goes
        .equ    JUMPS, 0xFFFD00         | The table of jumps that games change
        .equ    VDP_COPY, 0xFFFDB4      | The VDP's 19 registers, as words that set them
        .equ    PADS, 0xFFFE20          | For each of two, what is held and what was just pressed
        .equ    WAITS, 0xFFFE26         | Not 0 while a game waits for a picture
        .equ    NEW_COLOURS, 0xFFFE29   | Whether they go to the VDP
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
        move.l  #no_cartridge, JUMPS + 0xAE + 2 | Games call these two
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

| $FFFDAE, for saves in a cartridge. Carry and 0 in D1 say that there is none: with another D1, games
| find one that is not formatted, or stop
no_cartridge:
        moveq   #0, %d1
        or.b    #1, %ccr
        rts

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

| A1 has the first colour, how many there are less one, and the colours that a fade from black ends
| with. That they are as for load_colours is a guess
set_fade:
        move.l  %a1, -(%sp)
        move.b  (%a1)+, FADE_FIRST
        move.b  (%a1)+, FADE_COUNT
        move.w  #0xE, FADE_DARK
        move.l  %a1, FADE_TO
        move.l  (%sp)+, %a1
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

| D0 bytes go from A0 to A1, and then the program at A2 goes on
start_program:
        and.l   #0xFFFF, %d0
        addq.l  #1, %d0
        lsr.l   #1, %d0
1:      tst.l   %d0
        beq     2f
        move.w  (%a0)+, (%a1)+
        subq.l  #1, %d0
        bra     1b
2:      jmp     (%a2)

| Reads both pads: Start, A, C, B, right, left, down and up, from bit 7 to 0
read_pads:
        movem.l %d0-%d1/%a0-%a1, -(%sp)
        lea     PADS, %a0
        lea     0xA10003, %a1
        bsr     read_pad
        addq.l  #2, %a1
        bsr     read_pad
        movem.l (%sp)+, %d0-%d1/%a0-%a1
        rts

| What is held on the pad at A6 goes to D7's low byte, as in $298. That the others stay is a guess
one_pad:
        movem.l %d0-%d1/%a1, -(%sp)
        move.l  %a6, %a1
        bsr     held
        move.b  %d0, %d7
        movem.l (%sp)+, %d0-%d1/%a1
        rts

| What is held on the pad at A1, in D0. It changes D1
held:
        move.b  #0, (%a1)               | Start and A
        nop
        nop
        move.b  (%a1), %d0
        lsl.b   #2, %d0
        and.b   #0xC0, %d0
        move.b  #0x40, (%a1)            | The others
        nop
        nop
        move.b  (%a1), %d1
        and.b   #0x3F, %d1
        or.b    %d1, %d0
        not.b   %d0
        rts

read_pad:
        bsr     held
        move.b  (%a0), %d1              | What was held before
        eor.b   %d0, %d1
        and.b   %d0, %d1
        move.b  %d0, (%a0)+
        move.b  %d1, (%a0)+
        rts

| A1 has words that set the VDP's registers, up to a 0. The copy gets them too
set_registers:
        movem.l %d0-%d1/%a0-%a1, -(%sp)
        lea     VDP_COPY, %a0
1:      move.w  (%a1)+, %d0
        bpl     2f                      | 0, or what does not set one
        move.w  %d0, VDP_CONTROL
        move.w  %d0, %d1
        lsr.w   #8, %d1
        and.w   #0x1F, %d1
        cmp.w   #19, %d1
        bcc     1b
        add.w   %d1, %d1
        move.w  %d0, (%a0, %d1.w)
        bra     1b
2:      movem.l (%sp)+, %d0-%d1/%a0-%a1
        rts

| The game's 16 bytes go to the sub CPU and are cleared here, and its 16 bytes and its flag come
| back. The two take turns: bit 0 of the copy of the game's flag changes each time, and bit 1 of the
| sub CPU's when it has seen that. Without its answer to the last one, this waits for it. Then the
| sub CPU gets level 2, also when there was no exchange. How long this waits at most is our own
exchange:
        movem.l %d0/%a0-%a1, -(%sp)
        bclr    #1, MAIN_FLAG
        bclr    #1, TALK - 2
        move.b  CONTROL_SUB, %d0        | The sub CPU has to run, and to have its program
        and.b   #3, %d0
        subq.b  #1, %d0
        bne     5f
        btst    #0, SUB_FLAG
        beq     5f
        bset    #1, TALK - 2
        move.w  #0x7FFF, %d0            | How often to look for its answer to the last one
        bchg    #0, TALK - 2
        beq     2f
1:      btst    #1, SUB_FLAG
        dbeq    %d0, 1b
        bra     3f
2:      btst    #1, SUB_FLAG
        dbne    %d0, 2b
3:      move.b  SUB_FLAG, TALK - 1
        lea     TALK, %a0
        lea     0xA12010, %a1
        moveq   #4 - 1, %d0
4:      move.l  (%a0), (%a1)+
        clr.l   (%a0)+
        dbra    %d0, 4b
        moveq   #4 - 1, %d0             | Both go on: to $FFFDF0, from $A12020
4:      move.l  (%a1)+, (%a0)+
        dbra    %d0, 4b
5:      bsr     tell_sub
        bset    #1, MAIN_FLAG           | The game clears this at the end of its handler
        movem.l (%sp)+, %d0/%a0-%a1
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

| Draws the tile in D3 at each place of a rectangle. D0 to D2 are as for draw_tiles, and so is the
| guess about its rows
fill_tiles:
        movem.l %d0-%d5/%a0, -(%sp)
        move.w  VDP_COPY + 2 * 16, %d4
        and.w   #3, %d4
        addq.w  #1, %d4
        lsl.w   #6, %d4
        swap    %d4
        clr.w   %d4
        lea     VDP_DATA, %a0
1:      move.l  %d0, VDP_CONTROL
        move.w  %d1, %d5
2:      move.w  %d3, (%a0)
        dbra    %d5, 2b
        add.l   %d4, %d0
        dbra    %d2, 1b
        movem.l (%sp)+, %d0-%d5/%a0
        rts

| A1 has the first colour, how many there are less one, and the colours. They go to the ones for
| the VDP, which are then sent. That the first byte is the first colour is a guess
load_colours:
        movem.l %d0-%d1/%a0-%a1, -(%sp)
        moveq   #0, %d0
        move.b  (%a1)+, %d0
        moveq   #0, %d1
        move.b  (%a1)+, %d1
        and.w   #0x3F, %d0
        lea     COLOURS, %a0
        add.w   %d0, %d0
        add.w   %d0, %a0
1:      cmp.l   #COLOURS + 128, %a0     | No more than there are
        bcc     2f
        move.w  (%a1)+, (%a0)+
        dbra    %d1, 1b
2:      move.b  #1, NEW_COLOURS
        movem.l (%sp)+, %d0-%d1/%a0-%a1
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
| VDP's register for the planes' size says is a guess
draw_tiles:
        movem.l %d0-%d4/%a0-%a1, -(%sp)
        move.w  VDP_COPY + 2 * 16, %d4
        and.w   #3, %d4
        addq.w  #1, %d4                 | 1, 2 or 4 times 32 tiles of two bytes
        lsl.w   #6, %d4
        swap    %d4
        clr.w   %d4
        lea     VDP_DATA, %a0
1:      move.l  %d0, VDP_CONTROL
        move.w  %d1, %d3
2:      move.w  (%a1)+, (%a0)
        dbra    %d3, 2b
        add.l   %d4, %d0
        dbra    %d2, 1b
        movem.l (%sp)+, %d0-%d4/%a0-%a1
        rts

| DMA to the VDP: D0 is the command for where to, D1 the source, and D2 how many words
dma:
        movem.l %d0-%d3/%a0, -(%sp)
        bsr     send_dma
        movem.l (%sp)+, %d0-%d3/%a0
        rts

| The same from word RAM, whose words come one late: so from the next one, and then the first one
| by itself
dma_word_ram:
        movem.l %d0-%d3/%a0, -(%sp)
        addq.l  #2, %d1
        bsr     send_dma
        movem.l (%sp), %d0-%d3/%a0
        move.l  %d0, VDP_CONTROL
        move.l  %d1, %a0
        move.w  (%a0), VDP_DATA
        movem.l (%sp)+, %d0-%d3/%a0
        rts

send_dma:
        lea     VDP_CONTROL, %a0
        move.w  0xA11100, -(%sp)        | The Z80 must not use the bus then
        move.w  #0x100, 0xA11100
        move.w  #1000, %d3              | When it is held in reset, it never answers
1:      btst    #0, 0xA11100
        dbeq    %d3, 1b
        move.w  VDP_COPY + 2, %d3       | With DMA on
        bset    #4, %d3
        move.w  %d3, (%a0)
        move.w  #0x9300, %d3            | How many words
        move.b  %d2, %d3
        move.w  %d3, (%a0)
        lsr.w   #8, %d2
        move.w  #0x9400, %d3
        move.b  %d2, %d3
        move.w  %d3, (%a0)
        lsr.l   #1, %d1                 | From where
        move.w  #0x9500, %d3
        move.b  %d1, %d3
        move.w  %d3, (%a0)
        lsr.l   #8, %d1
        move.w  #0x9600, %d3
        move.b  %d1, %d3
        move.w  %d3, (%a0)
        lsr.l   #8, %d1
        and.w   #0x7F, %d1
        or.w    #0x9700, %d1
        move.w  %d1, (%a0)
        or.w    #0x80, %d0              | It starts with the last word, which has to come from RAM
        move.l  %d0, -(%sp)
        move.w  (%sp)+, (%a0)
        move.w  (%sp)+, (%a0)
        move.w  VDP_COPY + 2, (%a0)
        btst    #0, (%sp)               | Its bus is as it was before
        beq     2f
        move.w  #0, 0xA11100
2:      addq.l  #2, %sp
        rts

| The sub CPU gets level 2
tell_sub:
        move.b  #1, INTERRUPT_SUB
        rts

| A1 is where the picture interrupt goes
set_picture:
        move.l  %a1, JUMPS + 0x06 + 2
        rts

| On a Japanese console this takes more than 180 pictures. Three games' sub CPUs wait for as many
| before they do anything. Those that call the BIOS before do not wait: our drive is faster than a
| real one, and with the whole time they would be ahead of the console. That is our own
licence:
        move.l  %d0, -(%sp)
        btst    #7, 0xA10001
        bne     3f
        move.w  #185 - 1, %d0
1:      bsr     wait_picture
        move.b  #3, CONTROL_SUB         | Its memory can be read while it is stopped
2:      btst    #1, CONTROL_SUB
        beq     2b
        tst.b   SUB_CALLED
        bne     4f
        move.b  #1, CONTROL_SUB
        dbra    %d0, 1b
        bra     3f
4:      move.b  #1, CONTROL_SUB
3:      move.l  (%sp)+, %d0
        rts

| The picture interrupt, which the sub CPU gets too
picture:
        movem.l %d0-%d7/%a0-%a6, -(%sp)
        move.b  #1, INTERRUPT_SUB
        clr.b   WAITS
        jsr     JUMPS + 0xA8
        movem.l (%sp)+, %d0-%d7/%a0-%a6
        rte

vdp_registers:
        .byte   0x04, 0x64, 0x30, 0x2C, 0x07, 0x5C, 0x00, 0x00, 0x00, 0x00
        .byte   0xFF, 0x00, 0x81, 0x2E, 0x00, 0x02, 0x01, 0x00, 0x00
        .balign 2

        .org    0x1000
sub_code:
        .incbin "sub.bin"
        .balign 2
sub_code_end:
