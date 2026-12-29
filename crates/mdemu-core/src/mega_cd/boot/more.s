| More programs for both processors of a made disc, for what is not in test.s. tests.rs reads what
| they found. tools/boot.sh assembles this, from $200 of the disc on.

        .text
        .org    0
| ---- The console's, at $FF0000 ----
console:
        bra.w   first
asked:  .word   0                       | tests.rs changes this, and then asks for calls
first:  move.w  asked(%pc), %d0
        bne     ask

        move.b  0xA1200E, 0xFF8000      | Its flag is not 0, and the sub CPU cannot write below $5400
        move.b  0xA12002, 0xFF8001
        move.b  0xA12003, 0xFF8002      | The sub CPU's program made word RAM one block before this
        move.l  0x1A4, 0xFF8004
        move.w  0xA12020, 0xFF8008      | It ran before this

        lea     0xFFFDE0, %a0           | The four commands
        moveq   #4 - 1, %d0
1:      clr.l   (%a0)+
        dbra    %d0, 1b
        move.w  #0x11, %d0
        move.w  #0x22, %d1
        jsr     0x350
        move.w  #0x33, %d0
        move.w  #0x44, %d1
        jsr     0x35C
        move.w  #0x55, %d0
        move.w  #0x66, %d1
        jsr     0x358
        lea     0xFFFDE0, %a0
        lea     0xFF8010, %a1
        moveq   #4 - 1, %d0
1:      move.l  (%a0)+, (%a1)+
        dbra    %d0, 1b

        move.w  #0x7777, 0xFFFB84       | The colours before and after the fade's stay
        move.w  #0x7777, 0xFFFB8C
        lea     fade(%pc), %a1
        jsr     0x390
        move.l  %a1, 0xFF8020
        lea     0xFF8030, %a2
        moveq   #10 - 1, %d7            | 8 steps, and 2 that change nothing
1:      clr.b   0xFFFE29
        jsr     0x38C
        move.l  0xFFFB84, (%a2)+        | Five colours, and whether they are to be sent
        move.l  0xFFFB88, (%a2)+
        move.w  0xFFFB8C, (%a2)+
        move.b  0xFFFE29, (%a2)+
        clr.b   (%a2)+
        dbra    %d7, 1b

        lea     0xFF8100, %a2           | A fade to black, and how many steps it was
        moveq   #0, %d7
1:      addq.w  #1, %d7
        clr.b   0xFFFE29
        jsr     0x388
        seq     %d6
        move.l  0xFFFB84, (%a2)+
        move.l  0xFFFB88, (%a2)+
        move.w  0xFFFB8C, (%a2)+
        move.b  0xFFFE29, (%a2)+
        move.b  %d6, (%a2)+
        tst.b   %d6
        bne     2f
        cmp.w   #20, %d7
        bcs     1b
2:      move.w  %d7, 0xFF800A

        lea     0xFF8200, %a1           | The 128 KB cartridge for saves starts formatted
        moveq   #-1, %d1
        moveq   #0, %d0
        jsr     0xFFFDAE
        scs     0xFF800E
        move.l  %d1, 0xFF8024

        lea     moved(%pc), %a0         | A program that is copied (in longwords) and goes on after its start
        lea     0xFF9000, %a1
        lea     0xFF9002, %a2
        move.l  #moved_end - moved + 2, %d0 | +2 tests that $310 rounds down to 4-byte longwords
        jsr     0x310
        bra     .

fade:   .byte   6, 2                    | Three colours from byte offset 6 (the fourth one) on
        .word   0x0EEE, 0x0A40, 0x0208

moved:  bra.s   .
        move.w  #0x1234, 0xFF800C
1:      bra.s   1b
        .word   0x5A5A, 0x7C7C
moved_end:
        .word   0x6B6B

        | tests.rs puts the place of a call and registers in word RAM. They come back after the call,
        | and the place is 0 again. $AAAA is where the stack was not used. A6 has the place, and A7 is
        | the last of those that come back
ask:    move.w  #0x2700, %sr
1:      tst.w   0x200000
        beq     1b
        lea     0xFF7000, %a0
        move.w  #0x400 / 2 - 1, %d0
2:      move.w  #0xAAAA, (%a0)+
        dbra    %d0, 2b
        move.l  %a0, %sp
        movem.l 0x200010, %d0-%d7/%a0-%a5
        move.w  0x200000, %a6
        jsr     (%a6)
        movem.l %d0-%d7/%a0-%a7, 0x200050
        clr.w   0x200000
        bra     1b

        | The sub CPU's, at $6000
        .org    0x600
sub:
        .ascii  "MAIN MORE  "
        .byte   0
        .word   0x0100, 0
        .long   0, 0
        .long   table - sub
        .long   0
table:
        .word   init - table, main - table, level2 - table, user - table, 0

init:
        move.w  #300, %d0               | The console's flag is never 0. This also takes a while, and
        sf      0x18040                 | the console's program starts after it
1:      tst.b   0xFF800E
        bne     2f
        st      0x18040
2:      dbra    %d0, 1b
        move.b  #0, 0xFF8003            | One block of word RAM
        move.w  #0x4321, 0xFF8020
        rts

level2:
user:
        rts

main:
        lea     0x18000, %a6
        move.b  0x1F0, (%a6)+           | The region
        move.b  0x200, %d0              | Its BIOS is as it was
        move.b  #0x99, 0x200
        cmp.b   0x200, %d0
        seq     (%a6)+

        lea     other(%pc), %a1         | The jumps of another program, with two entries
        lea     0x18100, %a0
        move.l  #0x55555555, 12(%a0)
        move.l  #0x4E75, %d0            | What Dark Wizard has in it
        jsr     0x5F0A
        move.l  %a0, 0x18110
        move.l  %d0, 0x18118
        lea     other(%pc), %a1
        move.l  %a1, 0x18114

        move.l  0x5F90, old             | Its own level 5 goes on with $634, as Flashback's does
        lea     own5(%pc), %a0
        move.l  %a0, 0x5F90
        lea     two(%pc), %a0           | It reads two sectors, and takes none of them
        move.w  #0x20, %d0
        jsr     0x5F22
        move.w  #0x81, %d0
        jsr     0x5F22
        move.w  (%a0), 0x18002          | Looked for, with no time of before
        move.l  8(%a0), 0x18004
        move.l  12(%a0), 0x18008
1:      bsr     state                   | It plays
        cmp.b   #1, (%a0)
        bne     1b
        move.w  (%a0), 0x1800C
        move.w  #0x8A, %d0              | Then a sector is there at once
        jsr     0x5F22
        scs     0x1801C
1:      bsr     state                   | And is paused when both are there
        cmp.b   #5, (%a0)
        bne     1b
        move.w  (%a0), 0x1800E
        move.w  came, 0x18010           | Level 5 came for a sector after the last one
        move.b  7(%a0), 0x1801A         | There is no track for data

        move.w  #2, %d0                 | It ends. That says 0, and goes on to say so
        jsr     0x5F22
        moveq   #20 - 1, %d7
1:      jsr     0x5F10
        dbra    %d7, 1b
        bsr     state
        move.b  (%a0), 0x18012
        move.w  #8, %d0                 | A pause does not change that
        jsr     0x5F22
        moveq   #20 - 1, %d7
1:      jsr     0x5F10
        dbra    %d7, 1b
        bsr     state
        move.b  (%a0), 0x18013

        lea     second(%pc), %a0        | It goes to track 2, and then says which one that is
        move.w  #0x19, %d0
        jsr     0x5F22
        move.w  #0x81, %d0
        jsr     0x5F22
        move.l  12(%a0), 0x18014        | Not the time in the track of before
1:      jsr     0x5F10
        bsr     state
        cmp.b   #5, (%a0)               | Paused, which it can say after another command
        bne     1b
        moveq   #20 - 1, %d7
1:      jsr     0x5F10
        dbra    %d7, 1b
        bsr     state
        move.b  7(%a0), 0x18018

        move.w  #2, %d0                 | $04 ends what $02 says
        jsr     0x5F22
        move.w  #4, %d0
        jsr     0x5F22
        moveq   #30 - 1, %d7
1:      jsr     0x5F10
        dbra    %d7, 1b
        move.w  #3, %d0
        jsr     0x5F22
        moveq   #30 - 1, %d7
1:      jsr     0x5F10
        dbra    %d7, 1b
        bsr     state
        move.b  (%a0), 0x18019
        lea     two(%pc), %a0           | Data again: the track of the music is not there any more
        move.w  #0x20, %d0
        jsr     0x5F22
        bsr     state
        move.b  7(%a0), 0x1801B

        move.l  %a0, 0x18064            | Where the state is
        moveq   #-0x7F, %d0             | Sign-extended $FFFFFF81 (Dracula Unleashed, Sherlock Holmes)
        sub.l   %a0, %a0
        jsr     0x5F22
        move.l  %a0, 0x18068
        move.b  0x5E91, 0x18050         | The disc's last track
        lea     twelfth(%pc), %a0       | It goes to track 12, which is not two digits
        move.w  #0x19, %d0
        jsr     0x5F22
        moveq   #20 - 1, %d7
1:      jsr     0x5F10
        dbra    %d7, 1b
1:      jsr     0x5F10
        bsr     state
        cmp.b   #5, (%a0)
        bne     1b
        moveq   #20 - 1, %d7
1:      jsr     0x5F10
        dbra    %d7, 1b
        bsr     state
        move.b  7(%a0), 0x18051

        lea     first5(%pc), %a0        | Its level 5 calls ours first, as Radical Rex's does
        move.l  %a0, 0x5F90
        move.b  #3, 0xFF8004
        lea     two(%pc), %a0
        move.w  #0x20, %d0
        jsr     0x5F22
1:      move.w  #0x8A, %d0              | And the sector is still there for this
        jsr     0x5F22
        bcs     1b
        move.w  #0x8B, %d0
        jsr     0x5F22
        move.l  %d0, 0x18054
        bsr     state
        move.l  28(%a0), 0x18058        | Its time and mode come with $8D
        move.w  #0x8D, %d0
        jsr     0x5F22
        bsr     state
        move.l  28(%a0), 0x1805C

        lea     ends5(%pc), %a0         | A level 5 ends the read, and then another starts one again,
        move.l  %a0, 0x5F90             | when a sector waits and the next one just came
        moveq   #2 - 1, %d6
again:  sf      ended
        lea     four(%pc), %a0
        move.w  #0x20, %d0
        jsr     0x5F22
1:      tst.b   ended
        beq     1b
        dbra    %d6, again

        | $5F22 $82 writes TOC entries (BCD min, sec, frame | data<<7, track) read back by $83
        lea     toc_entries(%pc), %a0
        move.w  #0x82, %d0
        jsr     0x5F22
        scs     0x18070
        moveq   #1, %d1
        move.w  #0x83, %d0
        jsr     0x5F22
        move.l  %d0, 0x18074
        move.b  %d1, 0x18071
        moveq   #2, %d1
        move.w  #0x83, %d0
        jsr     0x5F22
        move.l  %d0, 0x18078
        move.b  %d1, 0x18072

        | $5F22 $87/$88 reset the CDC, enable level 5, and clear carry
        bclr    #5, 0xFF8033
        move.w  #0x87, %d0
        jsr     0x5F22
        scs     0x1807C
        move.b  0xFF8033, 0x1807D
        bclr    #5, 0xFF8033
        move.w  #0x88, %d0
        jsr     0x5F22
        scs     0x1807E
        move.b  0xFF8033, 0x1807F

        | $5F22 $00 (DRVINIT): shows reading-TOC state ($20) and clears carry
        move.w  #0x00, %d0
        jsr     0x5F22
        scs     0x18080
        move.b  0x5E80, 0x18081

        | $5F22 $90 (SCDSTOP): clears bit 6 of $FF8033, leaves D0.b = $40 and C = 0
        bset    #6, 0xFF8033
        move.w  #0x90, %d0
        jsr     0x5F22
        scs     0x18082
        move.b  %d0, 0x18083
        move.b  0xFF8033, 0x18084

        | $5F22 $93 (SCDPQ): returns A1 = $5E8C and C = 0
        sub.l   %a1, %a1
        move.w  #0x93, %d0
        jsr     0x5F22
        scs     0x18085
        move.l  %a1, 0x18088

        | $5F22 $96 (CDCSETMODE): sets D0.b = $58, D1.w = (D1 & $0F) << 2, CCR = $09 (N=1, C=1)
        move.l  #0xFFFF00FB, %d1
        move.l  #0x00000096, %d0
        jsr     0x5F22
        move.w  %sr, 0x1808C
        move.w  %d0, 0x1808E
        move.l  %d1, 0x18090

        | $5F22 $03 (MSCPAUSEON) during an active $20 data read does not pause the read
        move.l  old, 0x5F90
        move.b  #3, 0xFF8004
        lea     two(%pc), %a0
        move.w  #0x20, %d0
        jsr     0x5F22
        move.w  #0x03, %d0
        jsr     0x5F22
        scs     0x18094
1:      move.w  #0x8A, %d0
        jsr     0x5F22
        bcs     1b
        move.w  #0x8B, %d0
        jsr     0x5F22
        move.l  %d0, 0x18098
        | A second immediate $8B before $8D must return carry set without dropping the next sector
        move.w  #0x8B, %d0
        jsr     0x5F22
        scs     0x18095
        move.w  #0x8D, %d0
        jsr     0x5F22
1:      move.w  #0x8A, %d0
        jsr     0x5F22
        bcs     1b
        move.w  #0x8B, %d0
        jsr     0x5F22
        move.l  %d0, 0x1809C
        move.w  #0x89, %d0
        jsr     0x5F22

        | User-mode (SR bit 13 = 0) calls to $5F22 $85/$86/$03 must not trap with privilege violation
        lea     0x19000, %a0
        move.l  %a0, %usp
        andi.w  #0xDFFF, %sr
        move.w  #0x0200, %d1
        move.l  #0xFFFF0085, %d0
        jsr     0x5F22
        scs     0x180A0
        move.w  %sr, 0x180A2
        move.w  0x5E9A, 0x180A4
        move.l  #0x01000010, %d1
        move.w  #0x86, %d0
        jsr     0x5F22
        scs     0x180A1

        move.w  #0xAAAA, 0x18020
1:      bra     1b

state:  move.w  #0x81, %d0
        jmp     0x5F22

own5:   addq.w  #1, came
        jmp     0x634

first5: pea     1f(%pc)
        move.w  %sr, -(%sp)
        jmp     0x634
1:      movem.l %d0-%d1/%a0-%a1, -(%sp)
        move.w  #0x8A, %d0
        jsr     0x5F22
        bcs     2f
        st      0x18052
2:      move.w  #0x8B, %d0
        jsr     0x5F22
        bcs     2f
        st      0x18053
2:      movem.l (%sp)+, %d0-%d1/%a0-%a1
        rte

ends5:  pea     1f(%pc)
        move.w  %sr, -(%sp)
        jmp     0x634
1:      movem.l %d0-%d1/%a0-%a1, -(%sp)
        tst.b   ended
        bne     3f
        move.w  #0x8A, %d0
        jsr     0x5F22
        bcs     3f
        move.w  #0x89, %d0
        tst.w   %d6
        beq     1f
        lea     four(%pc), %a0
        move.w  #0x20, %d0
1:      jsr     0x5F22
        move.w  #0x8A, %d0              | Nothing from before that can be taken
        jsr     0x5F22
        bcs     2f
        st      0x18060
2:      addq.b  #1, 0x18061
        st      ended
3:      movem.l (%sp)+, %d0-%d1/%a0-%a1
        rte

second: .word   2
twelfth: .word  12
two:    .long   40, 2
four:   .long   40, 4
toc_entries:
        .byte   0x00, 0x02, 0xA5, 0x01  | Track 1: 00:02:25, data (bit 7 set)
        .byte   0x01, 0x30, 0x56, 0x02  | Track 2: 01:30:56, audio
        .long   0
        .balign 4
other:  .ascii  "OTHER      "
        .byte   0
        .word   0x0100, 0
        .long   0, 0
        .long   0x20
        .long   0
        .word   0x0100, 0x0200, 0
came    = 0x18030
old     = 0x18034
ended   = 0x18038
