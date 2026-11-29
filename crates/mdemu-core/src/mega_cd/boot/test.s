| Programs for both processors of a made disc, which use our code as games do. tests.rs reads what
| they found. tools/boot.sh assembles this, from $200 of the disc on.

        .text
        .org    0
| ---- The console's, at $FF0000 ----
console:
        move.b  0xA10009, %d0           | The pads are set up
        move.w  %d0, 0xFF8000
        move.w  #0x1234, %d0
        trap    #0                      | This comes back without a handler
        move.w  %d0, 0xFF8002
        move.l  #picture, %d0           | Its own picture interrupt, with the first one after it
        add.l   #0xFF0000, %d0
        move.l  0xFFFD08, %d1
        move.l  %d1, 0xFF8010
        move.l  %d0, 0xFFFD08
        move.w  #0x2000, %sr
1:      bra     1b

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
        rts

user:
        move.w  #0x4444, 0x13006
        rts

main:
        move.w  #0x2222, 0x13002
        jsr     0x5F3A
1:      tst.w   count - sub + 0x6000
        beq     1b
        jsr     0x5F10                  | Until the next picture
        move.w  #0x3333, 0x13004

        | Sector 20, read by this CPU
        move.w  #0x96, %d0
        jsr     0x5F22
        lea     sectors(%pc), %a0
        move.w  #0x20, %d0
        jsr     0x5F22
        bsr     wait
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
        move.w  #0x03, %d0
        jsr     0x5F22
        move.w  #0x80, %d0              | It does not have the command yet
        jsr     0x5F22
        scs     0x11006
        move.w  #0x03, %d0
        moveq   #5, %d1
        bsr     drive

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
        move.w  #0x5555, 0x13008
stop:   bra     stop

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

sectors:
        .long   20, 2
first:  .long   30
count:  .word   0
        .balign 2
