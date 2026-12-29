| Programs for both processors of a made disc, which use our code as games do. tests.rs reads what
| they found. tools/boot.sh assembles this, from $200 of the disc on.

        .text
        .org    0
| ---- The console's, at $FF0000 ----
console:
        move.w  %sr, 0xFF8006           | Interrupts are on
        lea     console(%pc), %a0       | Where this is, with all of its 32 bits
        move.l  %a0, 0xFF87A0
        move.b  #0x2A, 0xA12002         | The sub CPU cannot write below $5400, as in two games
        move.b  0xA12003, 0xFF8008      | Word RAM is in two banks, and was not given back
        move.w  #0x100, 0xA11100        | The Z80 gives its bus
        move.w  #1000, %d0
1:      btst    #0, 0xA11100
        dbeq    %d0, 1b
        seq     0xFF8009
        move.w  #0, 0xA11100
        moveq   #0, %d0
        move.b  0xA10009, %d0           | The pads are set up
        move.w  %d0, 0xFF8000
        jsr     0xFFFDAE                | These two come back as a subroutine does
        jsr     0xFFFDA8
        move.w  #0x1234, %d0
        trap    #0                      | This comes back without a handler
        move.w  %d0, 0xFF8002
        move.l  #picture, %d0           | Its own picture interrupt, with the first one after it
        add.l   #0xFF0000, %d0
        move.l  0xFFFD08, %d1
        move.l  %d1, 0xFF8010
        move.l  %d0, 0xFFFD08
        move.w  #0x2000, %sr
1:      cmp.w   #100, 0xFF8004
        bcs     1b
        lea     own_picture(%pc), %a1   | Then one that does not go on to ours
        jsr     0x368

        | What it can do with the VDP. What is in its memory after that goes to $FF8300
        lea     0xFF8200, %a0
        move.w  #0x1001, %d0
1:      move.w  %d0, (%a0)+
        addq.w  #1, %d0
        cmp.w   #0x1011, %d0
        bne     1b
        lea     0xFF8300, %a1
        lea     0xFF8300, %a2
        move.l  #0x40000001, %d0        | 16 words at $4000, and then none in two of them
        moveq   #16 - 1, %d1
        move.w  #0x1234, %d2
        jsr     0x2B4
        move.l  #0x40040001, %d0
        moveq   #2 - 1, %d1
        jsr     0x2B8
        moveq   #1, %d3
        bsr     read_back
        move.l  #0x50000001, %d0        | 32 bytes at $5000, and then none in eight of them
        moveq   #32 - 1, %d1
        move.w  #0xAB, %d2
        jsr     0x2C0
        move.l  #0x50080001, %d0
        moveq   #8 - 1, %d1
        jsr     0x2BC
        move.l  #0x10000001, %d3
        bsr     read_back
        move.l  #0x60000001, %d0        | 16 words from RAM to $6000
        move.l  #0xFF8200, %d1
        moveq   #16, %d2
        jsr     0x2D0
        move.l  #0x20000001, %d3
        bsr     read_back
        lea     0x200100, %a0           | And from word RAM to $7000
        lea     0xFF8200, %a3
        moveq   #16 - 1, %d0
1:      move.w  (%a3)+, (%a0)+
        dbra    %d0, 1b
        move.l  #0x70000001, %d0
        move.l  #0x200100, %d1
        moveq   #16, %d2
        jsr     0x2D4
        move.l  #0x30000001, %d3
        bsr     read_back
        move.l  #0x40000003, %d0        | Two rows of three tiles at $C000
        moveq   #3 - 1, %d1
        moveq   #2 - 1, %d2
        lea     0xFF8200, %a1
        jsr     0x2C4
        moveq   #3, %d3
        bsr     read_back
        move.l  #0x00800003, %d3
        bsr     read_back
        | 64 colours are sent only when it is wanted, and once. What the VDP has then goes to $FF8400
        lea     0xFFFB80, %a0
        moveq   #0x22, %d0
        moveq   #64 - 1, %d1
1:      move.w  %d0, (%a0)+
        add.w   #0x22, %d0
        and.w   #0xEEE, %d0
        dbra    %d1, 1b
        clr.b   0xFFFE29
        jsr     0x2E8
        lea     0xFF8400, %a2
        bsr     colours
        move.b  #1, 0xFFFE29
        jsr     0x2E8
        move.b  0xFFFE29, 0xFF801E
        bsr     colours
        lea     by_four(%pc), %a1       | Auto-increment of 4 stays when not overridden
        move.l  %a2, -(%sp)             | $2B0 leaves A2 at the copy of the registers, as Sega's does
        jsr     0x2B0
        move.l  (%sp)+, %a2
        move.l  #0x78000001, 0xC00004
        move.w  #0x1111, 0xC00000
        move.w  #0x2222, 0xC00000
        lea     by_two(%pc), %a1
        move.l  %a2, -(%sp)
        jsr     0x2B0
        move.l  (%sp)+, %a2
        move.b  #1, 0xFFFE29
        jsr     0x2E8
        move.l  #0x38000001, %d3
        bsr     read_back
        bsr     colours
        lea     registers(%pc), %a1
        jsr     0x2B0
        jsr     0x2DC
        | The two CPUs' 16 bytes and the sub CPU's flag. Its own flag stays as it is
        move.w  #0x33, %d0              | A command for the sub CPU
        move.w  #0x44, %d1
        jsr     0x35C
        move.l  0xFFFDE4, 0xFF8684
        lea     0xFFFDE0, %a0
        move.w  #0x2001, %d0
        moveq   #8 - 1, %d1
1:      move.w  %d0, (%a0)+
        addq.w  #1, %d0
        dbra    %d1, 1b
        move.w  %sr, -(%sp)             | Only this uses the flags now
        move.w  #0x2700, %sr
        move.w  #0xBEEF, 0xA12010
        move.b  #0x80, 0xA1200E         | The sub CPU says that it is not ready
        jsr     0x360
        bsr     settle
        move.b  #0x12, 0xFFFDDE
        jsr     0x344
        move.w  0xA12010, 0xFF8690
        move.w  0xFFFDE0, 0xFF8692
        move.b  0xA1200E, 0xFF8694
        move.b  0xFFFDDE, 0xFF8695
        bsr     settle
        move.b  0xA1200F, 0xFF869B      | Whether the sub CPU had level 2
        move.b  #0, 0xA1200E            | It is ready again, and stopped
        jsr     0x360
        bsr     settle
        move.b  #3, 0xA12001
1:      btst    #1, 0xA12001
        beq     1b
        jsr     0x344
        move.w  0xA12010, 0xFF8696
        move.b  #1, 0xA12001
        bsr     settle
        move.b  #0x15, 0xA1200E         | The exchange
        bsr     in_turn
        jsr     0x344
        move.w  0xFFFDDE, 0xFF8680
        move.l  0xFFFDE0, 0xFF8688      | All of it is sent once
        move.w  0xFFFDEE, 0xFF868C
        move.b  0xA1200E, 0xFF8682
        lea     0xA12010, %a0
        lea     0xFF8600, %a1
        moveq   #8 - 1, %d0             | What the sub CPU can see, and then what came from it
1:      move.l  (%a0)+, (%a1)+
        dbra    %d0, 1b
        lea     0xFFFDF0, %a0
        moveq   #4 - 1, %d0
1:      move.l  (%a0)+, (%a1)+
        dbra    %d0, 1b
        lea     0xFF869C, %a3
        moveq   #2 - 1, %d5
2:      bsr     settle
        move.b  #0x42, 0xA1200E         | Its answer is late, and is waited for
        jsr     0x360
        moveq   #60, %d0
1:      dbra    %d0, 1b
        move.b  0xA1200F, (%a3)+
        bsr     in_turn
        bchg    #0, 0xFFFDDE
        jsr     0x344
        move.b  0xFFFDDF, (%a3)+
        bsr     settle
        move.b  #2, 0xA1200E            | And the same for its other answer
        jsr     0x360
        dbra    %d5, 2b
        bsr     settle
        move.b  #0, 0xA1200E
        bsr     in_turn
        move.w  (%sp)+, %sr
        move.w  0xFFFDB6, 0xFF8010 + 8
        jsr     0x2D8
        move.w  0xFFFDB6, 0xFF8010 + 10
        | Two rows of three of one tile at $C400
        lea     0xFF8700, %a2
        move.l  #0x44000003, %d0
        moveq   #3 - 1, %d1
        moveq   #2 - 1, %d2
        move.w  #0x2222, %d3
        jsr     0x2CC
        move.l  #0x04000003, %d3
        bsr     read_back
        move.l  #0x04800003, %d3
        bsr     read_back
        | Four colours from the third one on, and then more than there are
        clr.b   0xFFFE29
        lea     some_colours(%pc), %a1
        jsr     0x2E4
        move.b  0xFFFE29, 0xFF8790
        move.l  0xFFFB82, 0xFF8780
        move.l  0xFFFB86, 0xFF8784
        move.l  0xFFFB8A, 0xFF8788
        move.w  #0xBEEF, 0xFFFC00
        lea     many_colours(%pc), %a1
        jsr     0x2E4
        move.l  0xFFFBFC, 0xFF8792
        move.w  0xFFFC00, 0xFF8796
        | It waits for each picture, and reads the pads
1:      jsr     0x308
        addq.w  #1, 0xFF8010 + 12
        jsr     0x298
        lea     0xA10003, %a6
        jsr     0x29C
        move.b  %d7, 0xFF8798
        lea     0xA10005, %a6
        jsr     0x29C
        move.b  %d7, 0xFF8799
        bra     1b

| Long enough for the sub CPU's level 2
settle: move.w  #5000, %d0
1:      dbra    %d0, 1b
        rts

| $FFFDDE is as after the sub CPU's last answer
in_turn:
        move.b  #0x10, 0xFFFDDE
        btst    #1, 0xA1200F
        bne     1f
        move.b  #0x11, 0xFFFDDE
1:      rts

| 18 words of the VDP's memory, from the place that D3 says, go on at A2
read_back:
        move.l  %d3, 0xC00004
        moveq   #18 - 1, %d3
1:      move.w  0xC00000, (%a2)+
        dbra    %d3, 1b
        rts

| The VDP's 64 colours go on at A2
colours:
        move.l  #0x00000020, 0xC00004
        moveq   #64 - 1, %d0
1:      move.w  0xC00000, %d1
        and.w   #0xEEE, %d1
        move.w  %d1, (%a2)+
        dbra    %d0, 1b
        rts

some_colours:                           | The first byte is where they go, in bytes: 4 is the third
        .word   0x0403, 0x222, 0x444, 0x666, 0x888
many_colours:                           | From the 63rd
        .word   0x7C0F, 0xAAA, 0xCCC, 0xEEE, 0x00E
by_four:
        .word   0x8F04, 0
by_two: .word   0x8F02, 0
registers:
        .word   0x8A5A, 0x8D3E, 0

own_picture:
        bclr    #1, 0xA1200E            | The sub CPU answers $344, and not $360
        tst.b   0xFFFE26
        beq     2f
        move.b  0xFFFE26, 0xFF869A
2:      clr.b   0xFFFE26                | $308 waits for this
        addq.w  #1, 0xFF800A
        addq.w  #1, 0xFF8004
        btst    #7, 0xFF8005            | Each of these sends level 2, for 128 pictures in turn
        beq     1f
        jsr     0x360
        rte
1:      jsr     0x344
        rte

picture:
        addq.w  #1, 0xFF8004
        move.l  0xFF8010, -(%sp)
        rts

        | The sub CPU's, at $6000
        .org    0x600
sub:
        .ascii  "MAIN TEST  "
        .byte   0
        .word   0x0100, 0
        .long   0, 0
        .long   table - sub
        .long   0
table:
        .word   init - table, main - table, level2 - table, user - table, 0

init:
        move.w  #0x1111, 0x13000
        rts

level2:
        addq.w  #1, count - sub + 0x6000
        addq.w  #1, 0x14010
        move.b  0xFF800E, %d0
        btst    #7, %d0                 | Tests of $344: it is not ready, or late
        beq     1f
        bclr    #0, 0xFF800F
        btst    #1, %d0
        beq     4f
        bset    #2, 0xFF800F            | This was $344's, and not $360's
        rts
1:      bset    #0, 0xFF800F
        btst    #1, %d0
        beq     4f
        btst    #6, %d0
        beq     3f
        move.w  #1500, %d1
2:      dbra    %d1, 2b
        tst.b   0x1F007                 | The console's flag while it waits for the first one
        bne     3f
        st      0x1F007
        move.b  0xFF800E, 0x1F006
3:      bchg    #1, 0xFF800F            | Its answer
4:      rts

user:
        move.w  #0x4444, 0x13006
        rts

main:
        move.w  #0x2222, 0x13002
        lea     0xFF8020, %a0           | For the console
        move.w  #0x3001, %d0
1:      move.w  %d0, (%a0)+
        addq.w  #1, %d0
        cmp.w   #0x3009, %d0
        bne     1b
        move.b  #0x59, 0xFF800F
        jsr     0x5F3A
1:      tst.w   count - sub + 0x6000
        beq     1b
        jsr     0x5F10                  | Until the next picture
        move.w  #0x3333, 0x13004
        move.b  #0, 0xFF8003            | As one piece, word RAM is this CPU's
        move.b  0xFF8003, 0x14012
        move.b  #4, 0xFF8003

        | Sector 20, read by this CPU, which turned level 5 off
        move.w  #0xFFFF, 0x528          | As discs do
        move.b  #0x14, 0xFF8033
        move.w  #0x96, %d0
        jsr     0x5F22
        lea     sectors(%pc), %a0
        move.w  #0x20, %d0
        jsr     0x5F22
        bsr     wait
        move.w  #0x96, %d0              | The sector still waits after this, and the next one comes
        jsr     0x5F22
        move.b  #3, 0xFF8004
        move.w  #0x8B, %d0
        jsr     0x5F22
        bcs     stop
        move.l  %d0, 0x10000            | Its time and mode
        lea     0x10010, %a0
        lea     0x10004, %a1
        move.w  #0x8C, %d0
        jsr     0x5F22
        bcs     stop
        move.l  %a0, 0x10008            | Where they went to
        move.l  %a1, 0x1000C
        move.w  #0x8D, %d0
        jsr     0x5F22

        | Sector 21, by DMA to $20000
        bsr     wait
        move.b  #5, 0xFF8004
        move.w  #0x20000 >> 3, 0xFF800A
        move.w  #0x8B, %d0
        jsr     0x5F22
        bcs     stop
        move.l  %d0, 0x11000
1:      btst    #7, 0xFF8004
        beq     1b
        move.w  #0x8D, %d0
        jsr     0x5F22
        move.w  #0x8A, %d0              | There were only two
        jsr     0x5F22
        scs     0x11004

        | The drive is paused after that. It plays, pauses, and says so
        move.w  #0x04, %d0
        moveq   #1, %d1
        bsr     drive
        move.b  1(%a0), 0x1F000         | Data plays
        move.w  #0x03, %d0
        jsr     0x5F22
        move.w  #0x80, %d0              | It does not have the command yet
        jsr     0x5F22
        scs     0x11006
        move.w  #0x03, %d0
        moveq   #5, %d1
        bsr     drive
        move.b  1(%a0), 0x1F001         | And it is paused

        | Reading on from sector 30, more slowly than the disc plays
        lea     first(%pc), %a0
        move.w  #0x17, %d0
        jsr     0x5F22
        lea     0x12000, %a2
        moveq   #30 - 1, %d7
next:   bsr     wait
        move.b  #5, 0xFF8004
        move.w  #0x40000 >> 3, 0xFF800A
        move.w  #0x8B, %d0
        jsr     0x5F22
        bcs     stop
        move.l  %d0, (%a2)+
1:      btst    #7, 0xFF8004
        beq     1b
        move.l  0x407FC, (%a2)+         | The end of its data
        move.w  #0x8D, %d0
        jsr     0x5F22
        moveq   #3 - 1, %d6
2:      jsr     0x5F10
        dbra    %d6, 2b
        dbra    %d7, next
        move.w  #0x89, %d0
        jsr     0x5F22
        | It says that it is done before DMA sent it all, and then the next one is sent
        lea     two(%pc), %a0
        move.w  #0x20, %d0
        jsr     0x5F22
        bsr     wait
        move.b  #5, 0xFF8004
        move.w  #0x44000 >> 3, 0xFF800A
        move.w  #0x8B, %d0
        jsr     0x5F22
        move.w  #0x8D, %d0
        jsr     0x5F22
        bsr     wait
        move.b  #5, 0xFF8004
        move.w  #0x46000 >> 3, 0xFF800A
        move.w  #0x8B, %d0
        jsr     0x5F22
        move.w  #0x8D, %d0
        jsr     0x5F22

        | It does not want the first of three sectors, and takes the next one
        lea     three(%pc), %a0
        move.w  #0x20, %d0
        jsr     0x5F22
        bsr     wait
        move.l  %d0, 0x16320            | 8A gave 0
        not.w   0x16322
        move.b  #3, 0xFF8004
        move.w  #0x8B, %d0
        jsr     0x5F22
        bsr     wait
        move.b  #3, 0xFF8004
        move.w  #0x8B, %d0
        jsr     0x5F22
        move.l  %d0, 0x16324
        lea     0x48000, %a0
        lea     0x16328, %a1
        move.w  #0x8C, %d0
        jsr     0x5F22
        move.w  #0x8D, %d0
        jsr     0x5F22

        | It takes so long with each that the disc has to be stopped, also while one is sent
        lea     hundred(%pc), %a0
        move.w  #0x17, %d0
        jsr     0x5F22
        lea     0x16400, %a2
        moveq   #12 - 1, %d7
slow:   bsr     wait
        move.b  #3, 0xFF8004
        move.w  #0x8B, %d0
        jsr     0x5F22
        move.l  %d0, (%a2)+
        moveq   #12 - 1, %d6
1:      jsr     0x5F10
        dbra    %d6, 1b
        move.w  #0x8A, %d0              | It also asks for the next one while this one is sent
        jsr     0x5F22
        lea     0x4A000, %a0
        lea     0x16330, %a1
        move.w  #0x8C, %d0
        jsr     0x5F22
        move.l  0x16330, (%a2)+
        move.l  0x4A7FC, (%a2)+
        move.w  #0x8D, %d0
        jsr     0x5F22
        dbra    %d7, slow
        move.w  #0x89, %d0
        jsr     0x5F22

        | While the disc plays, it reads on from a sector near where the disc is, four times. How
        | many pictures the first one takes goes to $16300. The one that the drive reads before it
        | gets the command must not be it
        lea     0x16300, %a2
        moveq   #0, %d7
near:   lea     first(%pc), %a0
        move.w  #0x17, %d0
        jsr     0x5F22
        moveq   #4 - 1, %d6
1:      bsr     wait
        move.w  #0x8B, %d0
        jsr     0x5F22
        move.l  %d0, %d5
        move.w  #0x8D, %d0
        jsr     0x5F22
        dbra    %d6, 1b
        move.w  #0x89, %d0
        jsr     0x5F22
        lea     0x16310, %a0            | The fourth was 33
        move.l  #34, (%a0)
        add.l   %d7, (%a0)
        move.w  count - sub + 0x6000, %d5
        move.w  #0x17, %d0
        jsr     0x5F22
        bsr     wait
        sub.w   count - sub + 0x6000, %d5
        neg.w   %d5
        move.w  %d5, (%a2)+
        move.w  #0x89, %d0
        jsr     0x5F22
        addq.w  #1, %d7
        cmp.w   #4, %d7
        bne     near

        | It takes two sectors and reads on from the next one at once, while the disc plays, as
        | Starblade does. That one comes without a seek. How many pictures it takes goes to $16380,
        | its time and mode to $16384, and its data to $4B000
        lea     first(%pc), %a0
        move.w  #0x17, %d0
        jsr     0x5F22
        moveq   #2 - 1, %d6
1:      bsr     wait
        move.w  #0x8B, %d0
        jsr     0x5F22
        move.w  #0x8D, %d0
        jsr     0x5F22
        dbra    %d6, 1b
        lea     0x16388, %a0
        move.l  first(%pc), (%a0)
        addq.l  #2, (%a0)
        move.w  count - sub + 0x6000, %d5
        move.w  #0x17, %d0
        jsr     0x5F22
        bsr     wait
        sub.w   count - sub + 0x6000, %d5
        neg.w   %d5
        move.w  %d5, 0x16380
        move.b  #3, 0xFF8004
        move.w  #0x8B, %d0
        jsr     0x5F22
        lea     0x4B000, %a0
        lea     0x16384, %a1
        move.w  #0x8C, %d0
        jsr     0x5F22
        move.w  #0x8D, %d0
        jsr     0x5F22
        move.w  #0x89, %d0
        jsr     0x5F22
        move.w  #0x5555, 0x13008

        | Saves. What each call said goes to $16000, and what was loaded after it. The data is
        | a different byte at each place
        lea     0x15000, %a0
        move.w  #0x800 - 1, %d0
1:      move.w  %d0, %d1
        lsr.w   #3, %d1
        eor.b   %d0, %d1
        move.b  %d1, (%a0)+
        dbra    %d0, 1b
        | The memory has nothing that is known: 0 says so, 6 formats it, and then 0 is content
        lea     0x16640, %a2
        moveq   #0, %d0
        bsr     saves
        moveq   #6, %d0
        bsr     saves
        moveq   #0, %d0
        jsr     0x5F16
        scs     %d1
        move.w  %d0, (%a2)+
        ext.w   %d1
        move.w  %d1, (%a2)+
        lea     0xFE0001, %a0           | Nothing is in it but its last 64 bytes
        moveq   #0, %d1
        move.w  #127 * 64 - 1, %d0
1:      tst.b   (%a0)
        beq     2f
        addq.w  #1, %d1
2:      addq.l  #2, %a0
        dbra    %d0, 1b
        move.w  %d1, (%a2)+
        lea     0x16600, %a1
        moveq   #64 - 1, %d0
1:      move.b  (%a0), (%a1)+
        addq.l  #2, %a0
        dbra    %d0, 1b
        lea     0x16000, %a2
        bsr     free                    | 0
        lea     file_a(%pc), %a0
        moveq   #2, %d0                 | 1: there is none
        bsr     saves
        lea     0x15000, %a1
        moveq   #4, %d0                 | 2 to 4: three files
        bsr     saves
        lea     file_b(%pc), %a0
        lea     0x15100, %a1
        moveq   #4, %d0
        bsr     saves
        lea     file_c(%pc), %a0
        lea     0x15300, %a1
        moveq   #4, %d0
        bsr     saves
        bsr     free                    | 5
        lea     file_b(%pc), %a0
        lea     0x15100, %a1
        moveq   #8, %d0                 | 6: it has this data
        bsr     saves
        lea     0x15101, %a1
        moveq   #8, %d0                 | 7: and not this
        bsr     saves
        lea     file_a(%pc), %a0
        lea     0x17000, %a1
        moveq   #3, %d0                 | 8: three blocks of 32 bytes
        bsr     saves
        moveq   #5, %d0                 | 9: the first one is deleted
        bsr     saves
        moveq   #2, %d0                 | 10: and is not there
        bsr     saves
        bsr     free                    | 11
        lea     file_b(%pc), %a0
        lea     0x17100, %a1
        moveq   #3, %d0                 | 12: two blocks of 64 bytes
        bsr     saves
        lea     file_c(%pc), %a0
        lea     0x17300, %a1
        moveq   #3, %d0                 | 13: one of 32
        bsr     saves
        lea     file_b_huge(%pc), %a0
        lea     0x15000, %a1
        moveq   #4, %d0                 | 14: there is no room for this one
        bsr     saves
        lea     0x17400, %a1
        moveq   #3, %d0                 | 15: and the one before is as it was
        bsr     saves
        lea     file_b_more(%pc), %a0
        lea     0x15200, %a1
        moveq   #4, %d0                 | 16: a larger one takes its place
        bsr     saves
        lea     0x17500, %a1
        moveq   #3, %d0                 | 17
        bsr     saves
        lea     file_c(%pc), %a0
        lea     0x17700, %a1
        moveq   #3, %d0                 | 18: and the other is as it was
        bsr     saves
        lea     0x15400, %a1
        moveq   #4, %d0                 | 19: new data in the same size
        bsr     saves
        lea     0x17800, %a1
        moveq   #3, %d0                 | 20
        bsr     saves
        bsr     free                    | 21

        | Then ten files of a block, whose names end with 0 to 9, so that their entries are in
        | more than one block. Each call says the same again
        lea     file_b(%pc), %a0
        moveq   #5, %d0                 | 22 and 23
        bsr     saves
        lea     file_c(%pc), %a0
        moveq   #5, %d0
        bsr     saves
        lea     0x16200, %a0
        lea     file_c(%pc), %a1
        moveq   #14 - 1, %d0
1:      move.b  (%a1)+, (%a0)+
        dbra    %d0, 1b
        lea     0x16200, %a0
        lea     0x15000, %a1
        moveq   #0, %d6
1:      bsr     name
        moveq   #4, %d0                 | 24 to 33
        bsr     saves
        add.w   #32, %a1
        addq.w  #1, %d6
        cmp.w   #10, %d6
        bne     1b
        bsr     free                    | 34
        moveq   #3, %d6                 | One in the middle goes
        bsr     name
        moveq   #5, %d0                 | 35
        bsr     saves
        bsr     free                    | 36
        lea     file_b_more(%pc), %a0   | And a larger one comes, over where the last ones were
        lea     0x15600, %a1
        moveq   #4, %d0                 | 37
        bsr     saves
        lea     0x16200, %a0
        lea     0x18000, %a1
        moveq   #0, %d6
1:      bsr     name
        moveq   #3, %d0                 | 38 to 47: all but 3 are there
        bsr     saves
        add.w   #32, %a1
        addq.w  #1, %d6
        cmp.w   #10, %d6
        bne     1b

        | It can have nearly all of the memory, with the blocks that it has already
        lea     file_b_large(%pc), %a0
        lea     0x15000, %a1
        moveq   #4, %d0                 | 48
        bsr     saves
        bsr     free                    | 49
        lea     file_b_larger(%pc), %a0
        moveq   #4, %d0                 | 50
        bsr     saves
        lea     0x50000, %a1
        moveq   #3, %d0                 | 51
        bsr     saves
        lea     file_b(%pc), %a0
        moveq   #5, %d0                 | 52: the last thing is to delete it
        bsr     saves

        | $5F16 D0 = 7 (directory listing): 9 files remain (TEST_FILE_0..2, 4..9)
        lea     pat_star(%pc), %a0      | Overflow: 9 - 2 = 7 > 4
        lea     0x16740, %a1
        move.l  #0x00020004, %d1
        moveq   #7, %d0
        jsr     0x5F16
        scs     0x16700
        move.w  %d0, 0x16702
        move.l  %d1, 0x16704

        lea     pat_qmark(%pc), %a0     | Skip 7, max 4 -> TEST_FILE_8 and TEST_FILE_9
        lea     0x16740, %a1
        move.l  #0x00070004, %d1
        moveq   #7, %d0
        jsr     0x5F16
        scs     0x16710
        move.w  %d0, 0x16712
        move.l  %d1, 0x16714

        lea     pat_none(%pc), %a0      | No matches
        lea     0x16780, %a1
        moveq   #4, %d1
        moveq   #7, %d0
        jsr     0x5F16
        scs     0x16720
        move.w  %d0, 0x16722
        move.l  %d1, 0x16724

        move.w  #0xAAAA, 0x16100

        | The contents are read for a while, and then they are not
        lea     all(%pc), %a0
        move.w  #0x10, %d0
        jsr     0x5F22
1:      bsr     state
        and.b   #0xF0, %d2
        cmp.b   #0x20, %d2
        bne     1b
        jsr     0x5F10
        jsr     0x5F10
        jsr     0x5F10
        bsr     state
        and.b   #0xF0, %d2
        move.b  %d2, 0x14007            | It still is, after three pictures
1:      bsr     state
        and.b   #0xF0, %d2
        bne     1b

        | Each of these says at once that the drive looks for a place. After the first two, it is
        | paused there, and where that is goes to $140C0
        lea     0x140C0, %a1
        lea     second(%pc), %a0
        move.w  #0x19, %d0
        jsr     0x5F22
        bsr     state
        move.b  %d2, 0x1401A
        move.w  #2000 - 1, %d6          | It still does so for some of the drive's clocks
        sf      0x1401E
1:      bsr     state
        cmp.b   #8, %d2
        beq     2f
        st      0x1401E
2:      dbra    %d6, 1b
        bsr     keep_place
        move.w  #0x04, %d0              | And then it plays
        jsr     0x5F22
        moveq   #1, %d1
        bsr     until
        lea     sectors(%pc), %a0
        move.w  #0x18, %d0
        jsr     0x5F22
        bsr     state
        move.b  %d2, 0x1401B
        move.b  1(%a0), 0x1F005         | $18 is looked for, and paused
        bsr     keep_place
        bsr     state
        move.b  1(%a0), 0x1F008
        lea     sectors(%pc), %a0
        move.w  #0x20, %d0
        jsr     0x5F22
        bsr     state
        move.b  %d2, 0x1401C
        move.b  1(%a0), 0x1F002         | It is looked for, and for as long as that takes
        st      0x1F004
1:      move.w  #0x81, %d0              | Both bytes in one read: an interrupt can change them between two
        jsr     0x5F22
        move.w  (%a0), %d0
        move.w  %d0, %d2
        lsr.w   #8, %d2
        cmp.b   #8, %d2
        bne     2f
        and.b   %d0, 0x1F004
        bra     1b
2:      bsr     wait
        move.w  #0x89, %d0
        jsr     0x5F22

        | Where track 2 is, and that there is no track 4
        moveq   #2, %d1
        move.w  #0x83, %d0
        jsr     0x5F22
        bcs     stop
        move.l  %d0, 0x14000
        move.b  %d1, 0x14004
        moveq   #1, %d1
        move.w  #0x83, %d0
        jsr     0x5F22
        move.b  %d1, 0x14005
        moveq   #4, %d1
        move.w  #0x83, %d0
        jsr     0x5F22
        scs     0x14006
        tst.l   %d0
        seq     0x14016

        | Track 2 once: it plays, and then it is paused
        lea     second(%pc), %a0
        move.w  #0x12, %d0
        jsr     0x5F22
        bsr     state
        move.b  %d2, 0x1401D
        move.b  1(%a0), 0x1F003         | Music is looked for
        moveq   #1, %d1
        bsr     until
        moveq   #5, %d1
        bsr     until
        move.w  #0x6666, 0x14008

        | And again and again: after it played, it is looked for and plays, twice. A pause between
        | does not change that
        lea     second(%pc), %a0
        move.w  #0x13, %d0
        jsr     0x5F22
        moveq   #1, %d1
        bsr     until
        move.w  #0x03, %d0
        jsr     0x5F22
        moveq   #5, %d1
        bsr     until
        move.w  #0x04, %d0
        jsr     0x5F22
        moveq   #2 - 1, %d7
3:      moveq   #1, %d1
        bsr     until
        moveq   #8, %d1
        bsr     until
        dbra    %d7, 3b
        moveq   #1, %d1
        bsr     until
        moveq   #30 - 1, %d6            | It says so a little before there is sound
2:      jsr     0x5F10
        dbra    %d6, 2b
        lea     0x14020, %a1
        bsr     keep_block
        move.w  #0x7777, 0x1400A

        | Half of the volume, at once, and then slowly to an eighth
        move.l  #0x200, %d1
        move.w  #0x85, %d0
        jsr     0x5F22
        moveq   #40 - 1, %d6
2:      jsr     0x5F10
        dbra    %d6, 2b
        bsr     keep_block
        move.w  #0x8888, 0x1400C
        move.l  #0x00800010, %d1
        move.w  #0x86, %d0
        jsr     0x5F22
        moveq   #60 - 1, %d6
2:      jsr     0x5F10
        dbra    %d6, 2b
        move.w  #0x9999, 0x1400E

        | The most that there can be is a quarter, which a full volume does not change
        move.l  #0x8100, %d1
        move.w  #0x85, %d0
        jsr     0x5F22
        bsr     keep_block
        move.l  #0x400, %d1
        move.w  #0x85, %d0
        jsr     0x5F22
        moveq   #20 - 1, %d6
2:      jsr     0x5F10
        dbra    %d6, 2b
        bsr     keep_block
        move.w  #0xBBBB, 0x14018

        | From the time where track 2 starts, which $83 gave at $14000: it plays from there
        lea     0x14000, %a0
        move.w  #0x14, %d0
        jsr     0x5F22
        scs     0x14104
        moveq   #1, %d1
        bsr     until
        moveq   #10 - 1, %d6
2:      jsr     0x5F10
        dbra    %d6, 2b
        lea     0x14120, %a1
        bsr     keep_block
        move.w  #0xCCCC, 0x14100
stop:   bra     stop

| When the drive is paused, and its place had time to come, that goes on at A1
keep_place:
        moveq   #5, %d1
        bsr     until
        moveq   #10 - 1, %d6
1:      jsr     0x5F10
        dbra    %d6, 1b
        bsr     state
        move.l  8(%a0), (%a1)+
        rts

| All that $81 gives goes on at A1
keep_block:
        move.w  #0x81, %d0
        jsr     0x5F22
        moveq   #8 - 1, %d0
1:      move.l  (%a0)+, (%a1)+
        dbra    %d0, 1b
        rts

| The name at $16200 ends with the digit in D6
name:   move.b  %d6, %d0
        add.b   #0x30, %d0
        move.b  %d0, 0x1620A
        rts

| How many blocks are free, as a word
free:
        moveq   #1, %d0
        jsr     0x5F16
        move.w  %d0, (%a2)+
        rts

| A call for saves, and whether carry was set, as a word
saves:
        jsr     0x5F16
        scs     %d0
        ext.w   %d0
        move.w  %d0, (%a2)+
        rts

file_a: .ascii  "TEST_FILE_A"
        .byte   0xFF, 0, 3
file_b: .ascii  "TEST_FILE_B"
        .byte   0, 0, 2
file_b_huge:
        .ascii  "TEST_FILE_B"
        .byte   0, 0, 125
file_b_more:
        .ascii  "TEST_FILE_B"
        .byte   0, 0, 4
file_b_large:
        .ascii  "TEST_FILE_B"
        .byte   0, 0, 100
file_b_larger:
        .ascii  "TEST_FILE_B"
        .byte   0, 0, 110
file_c: .ascii  "TEST_FILE_C"
        .byte   0xFF, 0, 1
pat_star:
        .ascii  "TEST_FILE_*"
        .byte   0
pat_qmark:
        .ascii  "TEST_FILE_?"
        .byte   0
pat_none:
        .ascii  "NO_SUCH_***"
        .byte   0

| The drive's state, in D2
state:
        move.w  #0x81, %d0
        jsr     0x5F22
        move.b  (%a0), %d2
        rts

| Until it is D1
until:
        bsr     state
        cmp.b   %d1, %d2
        bne     until
        rts

| Until there is a sector
wait:
        move.w  #0x8A, %d0
        jsr     0x5F22
        bcs     wait
        rts

| Sends this command, and waits until the drive's state is D1
drive:
        jsr     0x5F22
1:      move.w  #0x80, %d0
        jsr     0x5F22
        bcs     1b
        move.w  #0x81, %d0
        jsr     0x5F22
        cmp.b   (%a0), %d1
        bne     1b
        rts

all:    .word   0x01FF
second: .word   2
        .balign 4
sectors:
        .long   20, 2
first:  .long   30
two:    .long   60, 2
three:  .long   70, 3
hundred:
        .long   100
count:  .word   0
        .balign 2
