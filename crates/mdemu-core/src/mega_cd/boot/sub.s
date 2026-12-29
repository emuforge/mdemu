| What the Mega CD's sub CPU runs, at the start of its memory: our own code. boot.rs says what it
| rests on. tools/boot.sh assembles it.

        .equ    STACK, 0x5E80
        | The drive's state, 32 bytes. Games also read it here without asking for its place: The Ninja
        | Warriors waits for its first byte, and Lunar plays no track after the one in byte 17
        .equ    status_block, 0x5E80
        .equ    PROGRAM, 0x6000         | Where the game's program for the sub CPU goes
        .equ    LOADED, 0x10000         | Where the disc's first sectors go, until the console took them

        | Registers
        .equ    MEMORY_MODE, 0xFF8002
        .equ    CDC_MODE, 0xFF8004
        .equ    CDC_ADDRESS, 0xFF8005
        .equ    CDC_DATA, 0xFF8007
        .equ    CDC_HOST, 0xFF8008
        .equ    MAIN_FLAG, 0xFF800E
        .equ    SUB_FLAG, 0xFF800F
        .equ    INTERRUPTS, 0xFF8033
        .equ    FADER, 0xFF8034
        .equ    DRIVE_CONTROL, 0xFF8037
        .equ    DRIVE_STATUS, 0xFF8038
        .equ    DRIVE_COMMAND, 0xFF8042

        | How many sectors wait at most. The decoder's 16 KB has not quite seven, and one more can be
        | on its way to the game, and another be written
        .equ    MOST, 4
        .equ    ENDLESS, 0xFFFFFFFF

        | Masks interrupts in supervisor mode without trapping (exception 8) when a game calls $5F22
        | from 68000 user mode (SR bit 13 = 0, as Radical Rex does during gameplay pause)
        .macro  lock_irqs
        move.w  %sr, -(%sp)
        btst    #5, (%sp)
        beq.s   .Llock_\@
        move.w  #0x2700, %sr
.Llock_\@:
        .endm

        .macro  unlock_irqs
        btst    #5, (%sp)
        beq.s   .Lunlock_u_\@
        move.w  (%sp)+, %sr
        bra.s   .Lunlock_e_\@
.Lunlock_u_\@:
        addq.l  #2, %sp
.Lunlock_e_\@:
        .endm

        .text
        .org    0
        .long   STACK, start
        .irp    n, 0x5F40, 0x5F40, 0x5F46, 0x5F4C, 0x5F52, 0x5F58, 0x5F5E, 0x5F64, 0x5F6A, 0x5F70
        .long   \n                      | Vectors 2 to 11
        .endr
        .set    n, 12
        .rept   13
        .long   stops + 2 * n           | 12 to 24
        .set    n, n + 1
        .endr
        .long   0x5F76, 0x5F7C, 0x5F82, 0x5F88, 0x5F8E, 0x5F94, 0x5F9A
        .irp    n, 0x5FA0, 0x5FA6, 0x5FAC, 0x5FB2, 0x5FB8, 0x5FBE, 0x5FC4, 0x5FCA
        .long   \n                      | TRAP 0 to 7
        .endr
        .irp    n, 0x5FD0, 0x5FD6, 0x5FDC, 0x5FE2, 0x5FE8, 0x5FEE, 0x5FF4, 0x5FFA
        .long   \n                      | TRAP 8 to 15
        .endr
        .set    n, 48
        .rept   16
        .long   stops + 2 * n           | 48 to 63
        .set    n, n + 1
        .endr

        | Flashback's own handler of level 5 goes on to this place
        .org    0x634
        bra.w   decoder

        | Discs write below this: the security code of Japanese ones does, at $528
        .org    0x1000
start:
        move.w  #0x2700, %sr
        move.b  #0, INTERRUPTS
        move.b  #0, SUB_FLAG
        | The table of jumps that games change, at $5F0A, and what is ours in it
        lea     0x5F0A, %a0
        move.w  #(0x6000 - 0x5F0A) / 6 - 1, %d0
1:      move.w  #0x4EF9, (%a0)+
        move.l  #return_from_exception, (%a0)+
        dbra    %d0, 1b
        move.l  #set_jumps, 0x5F0C
        move.l  #wait_for_picture, 0x5F12
        move.l  #saves, 0x5F18
        move.l  #nothing, 0x5F1E
        move.l  #call, 0x5F24
        move.l  #nothing, 0x5F2A        | The game's four entries
        move.l  #nothing, 0x5F30
        move.l  #nothing, 0x5F36
        move.l  #nothing, 0x5F3C
        lea     0x5F42, %a0             | Errors
        moveq   #9 - 1, %d0
        move.l  #stops + 2 * 3, %d1
1:      move.l  %d1, (%a0)
        addq.l  #2, %d1
        addq.l  #6, %a0
        dbra    %d0, 1b
        move.l  #picture, 0x5F7E        | Level 2
        move.l  #drive, 0x5F8A          | Level 4
        move.l  #decoder, 0x5F90        | Level 5

        lea     variables, %a0
        move.w  #(variables_end - variables) / 2 - 1, %d0
1:      clr.w   (%a0)+
        dbra    %d0, 1b
        lea     status_block, %a0
        moveq   #32 / 4 - 1, %d0
1:      clr.l   (%a0)+
        dbra    %d0, 1b

        move.w  #0x400, master          | Full volume, as the hardware's port takes it
        move.l  #0x4000000, volume
        move.l  #0x4000000, volume_to
        bsr     set_fader
        move.b  #4, DRIVE_CONTROL       | The drive's clock
        move.b  #0x34, INTERRUPTS       | Levels 2, 4 and 5
        move.w  #0x2000, %sr

        bsr     read_contents

        | The disc's first 16 sectors, which have both programs
load_all:
        clr.l   %d1
        moveq   #16, %d2
        bsr     read_from
        lea     LOADED, %a0
        lea     header_bytes, %a1
        moveq   #16 - 1, %d7
load:   bsr     data_waits
        bcs     load
        move.b  #3, CDC_MODE            | Read by the sub CPU
        bsr     start_transfer
        bsr     transfer
        bcs     load_all                | It was taken, so all of them once more
        bsr     transfer_done
        dbra    %d7, load
        bsr     stop_reading

        | The console copies its program, and this one's to $6000, while this CPU is stopped
        move.b  #1, SUB_FLAG
1:      cmp.b   #1, MAIN_FLAG
        bne     1b
        lea     LOADED, %a0
        move.w  #0x8000 / 4 - 1, %d0
1:      clr.l   (%a0)+
        dbra    %d0, 1b

        | The game's entries: their places count from the start of the table of them
        lea     PROGRAM, %a0
        move.l  0x18(%a0), %d0
        lea     (%a0, %d0.l), %a0
        move.l  %a0, %d1
        lea     0x5F2A, %a1
        moveq   #4 - 1, %d2
entry:  moveq   #0, %d0
        move.w  (%a0)+, %d0
        beq     entries_end
        add.l   %d1, %d0
        move.l  %d0, (%a1)
        addq.l  #6, %a1
        dbra    %d2, entry
entries_end:
        move.b  #5, MEMORY_MODE + 1     | In one block, word RAM is the console's: Novastorm's waits for it
        move.b  #4, MEMORY_MODE + 1     | Word RAM is in two banks: some games load into this CPU's, and do not say so
        move.b  #0, SUB_FLAG
1:      cmp.b   #0x80, MAIN_FLAG
        bne     1b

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
        jsr     0x5F28
        move.w  #1, running
1:      jsr     0x5F2E
        bra     1b

| Each exception that is not handled stops at its own place, which says which one it was
stops:  .rept   64
        bra.s   .
        .endr

| The four jumps at A0 get the entries of the program whose header is at A1. D0 is 0 then: Dark
| Wizard (USA) calls the first of them next, which takes D0 as a command from 0 to 4 and stops
| with CHK when it is not. Only with 0 does it go on
set_jumps:
        movem.l %d1-%d2/%a0-%a1, -(%sp)
        add.l   0x18(%a1), %a1
        move.l  %a1, %d1
        moveq   #4 - 1, %d2
1:      moveq   #0, %d0
        move.w  (%a1)+, %d0
        beq     2f
        add.l   %d1, %d0
        move.w  #0x4EF9, (%a0)+
        move.l  %d0, (%a0)+
        dbra    %d2, 1b
2:      movem.l (%sp)+, %d1-%d2/%a0-%a1
        moveq   #0, %d0
        rts

return_from_exception:
        rte

| ---- Level 2: the console's picture interrupt ----
picture:
        movem.l %d0-%d7/%a0-%a6, -(%sp)
        move.w  #1, picture_came
        tst.w   running
        beq     1f
        | The game's own comes a little later. Earnest Evans' clears its answer at once, and its
        | console can miss that while it is still in its handler. How long this takes is our own
        move.w  #20, %d0
2:      dbra    %d0, 2b
        jsr     0x5F34
1:      movem.l (%sp)+, %d0-%d7/%a0-%a6
        rte

wait_for_picture:
        clr.w   picture_came
1:      tst.w   picture_came
        beq     1b
        rts

| ---- Level 4, 75 times a second: the drive's status, and a command ----
drive:
        movem.l %d0-%d3/%a0-%a1, -(%sp)
        lea     DRIVE_STATUS, %a0
        lea     status, %a1
        move.l  (%a0)+, (%a1)+
        move.l  (%a0)+, (%a1)+
        move.w  (%a0)+, (%a1)+
        moveq   #0, %d0                 | What games get: 0 is stopped, 1 plays, 5 is paused
        move.b  status, %d0
        lea     games_status(%pc), %a0
        move.b  (%a0, %d0.w), %d0
        tst.w   contents_wait
        beq     1f
        subq.w  #1, contents_wait
        moveq   #0x20, %d0              | It reads the table of contents
1:      tst.w   seeking
        beq     4f
        subq.w  #1, seeking
        moveq   #8, %d0
4:      tst.w   sought                  | The drive can play before the sector that was asked for is there.
        beq     5f                      | Starblade looks for it as soon as this says 1, and asks again
        tst.w   reading
        beq     5f
        cmp.b   #1, %d0
        bne     5f
        moveq   #8, %d0
5:      tst.w   ended                   | After $02, games get 0 and not 5
        beq     8f
        cmp.b   #5, %d0
        bne     8f
        moveq   #0, %d0
8:      move.b  %d0, status_block
        move.b  second_byte + 1, status_block + 1
        cmp.w   #5, second_byte         | That stays, and the others only while it seeks or plays
        beq     6f
        cmp.b   #1, %d0
        beq     6f
        cmp.b   #8, %d0
        bne     7f
        cmp.w   #1, second_byte
        bne     6f
        move.b  #8, status_block + 1
        bra     6f
7:      clr.b   status_block + 1
6:
        bsr     keep_time
        bsr     fade
        clr.w   fresh
        tst.w   in_transfer
        beq     9f
        subq.w  #1, in_transfer
9:      bsr     watch_track
        lea     DRIVE_COMMAND, %a0
        tst.w   quiet                   | Once for its command, and once for the block after that
        beq     3f
        subq.w  #1, quiet
3:      lea     no_command(%pc), %a1
        tst.w   command_waits
        bne     2f
        tst.w   running
        beq     1f
        move.w  asks, %d0               | Where it is on the disc, where in the track, and which one
        addq.w  #1, %d0
        cmp.w   #3, %d0
        bne     4f
        moveq   #0, %d0
4:      move.w  %d0, asks
        mulu    #10, %d0
        lea     questions(%pc), %a1
        add.w   %d0, %a1
        bra     1f
2:      clr.w   command_waits
        lea     command, %a1
1:      move.w  (%a1)+, (%a0)+
        move.w  (%a1)+, (%a0)+
        move.w  (%a1)+, (%a0)+
        move.w  (%a1)+, (%a0)+
        move.w  (%a1)+, (%a0)+          | The last one sends it
        movem.l (%sp)+, %d0-%d3/%a0-%a1
        rte

| 8 is seeking. What the others are is not known
games_status:
        .byte   0, 1, 8, 3, 5, 2, 2, 2, 2, 2, 8, 2, 2, 2, 2, 2
questions:
        .byte   2, 0, 0, 0, 0, 0, 0, 0, 0, 0xD
        .byte   2, 0, 0, 1, 0, 0, 0, 0, 0, 0xC
        .byte   2, 0, 0, 2, 0, 0, 0, 0, 0, 0xB
no_command:
        .byte   0, 0, 0, 0, 0, 0, 0, 0, 0, 0xF

| Games get that the drive looks for a place, until it has its command and then says it itself.
| The second byte is as the first when that is for data, and 5 for $18. What was there of the
| times and the track is from before that, so they are 0 until they are new
says_seeking:
        clr.w   ended
        move.w  #3, seeking
        clr.l   status_block + 8
        clr.l   status_block + 12
        clr.b   status_block + 7
        move.b  #8, status_block
        move.b  second_byte + 1, status_block + 1
        cmp.w   #1, second_byte
        bne     1f
        move.b  #8, status_block + 1
1:      rts

| What games get of where the drive is: on the disc from 8 on, in the track from 12 on, and the
| track at 7, as a plain number. Which time is where is a guess. It changes D0, D1 and A0 to A1
keep_time:
        lea     status_block + 8, %a0
        move.b  status + 1, %d0
        beq     pack_time
        lea     status_block + 12, %a0
        cmp.b   #1, %d0
        beq     pack_time
        cmp.b   #2, %d0
        bne     1f
        tst.w   second_byte             | Only for music: Lunar wants 0 after it has read data
        bne     1f
        moveq   #0, %d0
        move.b  status + 2, %d0
        mulu    #10, %d0
        add.b   status + 3, %d0
        move.b  %d0, status_block + 7
1:      rts

| The six digits of the time in the drive's status go to A0, two in each byte
pack_time:
        lea     status + 2, %a1
        moveq   #3 - 1, %d0
1:      move.b  (%a1)+, %d1
        lsl.b   #4, %d1
        or.b    (%a1)+, %d1
        move.b  %d1, (%a0)+
        dbra    %d0, 1b
        rts

| The volume is the lower one of what the game set and its highest bit's, which is a guess. Both go
| to what games get. It changes D0 to D1
set_fader:
        move.w  volume, %d0
        move.w  master, %d1
        move.w  %d1, status_block + 24
        move.w  %d0, status_block + 26
        cmp.w   %d1, %d0
        bls     1f
        move.w  %d1, %d0
1:      move.w  %d0, FADER
        rts

| The volume goes to where the game wants it, by as much as it wants each time. It changes D0
| to D2
fade:
        tst.w   volume_busy
        bne     2f
        move.l  volume, %d0
        move.l  volume_to, %d1
        cmp.l   %d1, %d0
        beq     2f
        bcc     1f
        add.l   volume_step, %d0        | Up
        cmp.l   %d1, %d0
        bcs     3f
        move.l  %d1, %d0
        bra     3f
1:      move.l  volume_step, %d2        | Down
        sub.l   %d2, %d0
        bcs     4f
        cmp.l   %d1, %d0
        bcc     3f
4:      move.l  %d1, %d0
3:      move.l  %d0, volume
        bra     set_fader
2:      rts

| Looks for the end of the track that plays. The drive is asked for its track while there is one to
| wait for. It changes D0 to D2 and A0
watch_track:
        tst.w   track_mode
        beq     9f
        tst.w   command_waits           | A new command comes first
        bne     9f
        cmp.b   #0xC, status            | The end of the disc
        beq     1f
        cmp.b   #1, status
        bne     9f
        cmp.b   #2, status + 1          | Not its track
        bne     9f
        moveq   #0, %d0
        move.b  status + 2, %d0
        mulu    #10, %d0
        moveq   #0, %d1
        move.b  status + 3, %d1
        add.w   %d1, %d0
        cmp.w   track, %d0
        bne     2f
        move.w  #1, track_came
        rts
2:      tst.w   track_came
        beq     9f                      | It is not there yet
1:      tst.w   track_came
        beq     9f
        clr.w   track_came
        cmp.w   #2, track_mode
        bne     3f
        moveq   #3, %d0                 | Again from its start
        move.l  track_start, %d1
        bra     send
3:      clr.w   track_mode
        bra     pause
9:      rts

| Sends the command in D0, at the time in D1 (in sectors, with the disc's first two seconds).
| It changes D0 to D2 and A0
send:
        clr.w   command_waits
        lea     command, %a0
        move.b  %d0, (%a0)+
        clr.b   (%a0)+
        divu    #75, %d1                | Up to 99:59, so this fits
        swap    %d1
        moveq   #0, %d2
        move.w  %d1, %d2                | Sectors
        clr.w   %d1
        swap    %d1
        divu    #60, %d1                | Minutes, and seconds above them
        move.l  %d1, %d0
        bsr     two_digits
        swap    %d1
        move.l  %d1, %d0
        bsr     two_digits
        move.l  %d2, %d0
        bsr     two_digits
        clr.w   (%a0)
        | The last digit makes the sum of all of them 15
end_command:
        lea     command, %a0
        moveq   #0, %d0
        moveq   #9 - 1, %d1
1:      add.b   (%a0)+, %d0
        dbra    %d1, 1b
        not.b   %d0
        and.b   #0xF, %d0
        move.b  %d0, (%a0)
        move.w  #1, command_waits
        rts

two_digits:
        and.l   #0xFFFF, %d0
        divu    #10, %d0
        move.b  %d0, (%a0)+
        swap    %d0
        move.b  %d0, (%a0)+
        rts

| ---- Reading ----

| Reads D2 sectors (or ENDLESS) from sector D1 on. It keeps all registers
read_from:
        movem.l %d0-%d3/%a0, -(%sp)
        lock_irqs
        add.l   #150, %d1
        | An endless read goes on when the drive reads already, and the sector waits or comes in less
        | than the 7 + 6 clocks that a seek takes in mdemu, and the drive plays. Those that wait before
        | it go. Starblade asks again for one that just came, which it cannot take until the next level
        | 4. This is our own
        cmp.l   #ENDLESS, %d2
        bne     1f
        tst.w   reading
        beq     1f
        tst.w   must_find
        bne     1f
        tst.w   command_waits           | The drive has to play, and not have been told otherwise:
        bne     1f                      | Bouncers pauses it with $08 before such a read
        cmp.b   #1, status
        bne     1f
        move.l  %d1, %d0
        sub.l   wanted, %d0             | How far after the one that comes next
        cmp.l   #7 + 6, %d0
        bge     1f
        moveq   #0, %d3
        move.w  waiting, %d3
        add.l   %d3, %d0                | How far after the first that waits
        bmi     1f
        cmp.l   %d3, %d0
        bls     3f
        move.l  %d3, %d0                | All that wait go
        move.l  %d1, wanted
3:      sub.w   %d0, waiting
        add.w   %d0, first
        and.w   #7, first
        move.w  waiting, %d0
        cmp.w   fresh, %d0
        bcc     4f
        move.w  %d0, fresh
4:      tst.w   waiting
        bne     2f
        move.w  #1, sought
        bra     2f
1:      clr.w   track_mode
        move.w  #1, second_byte
        move.l  %d1, wanted
        move.l  %d2, left
        clr.w   waiting
        clr.w   fresh
        clr.w   in_transfer
        clr.w   first
        move.w  #1, sought
        bsr     find
2:      unlock_irqs
        movem.l (%sp)+, %d0-%d3/%a0
        rts

| Sends the drive to the sector that is wanted, with an empty decoder. Interrupts are off.
| It changes D0 to D2 and A0
find:
        move.b  #15, CDC_ADDRESS        | Reset
        move.b  #0, CDC_DATA
        clr.w   pointer
        clr.w   must_find
        move.b  #8, CDC_ADDRESS         | Where it writes, and where the block is
        move.b  #0, CDC_DATA
        move.b  #0, CDC_DATA
        move.b  #12, CDC_ADDRESS
        move.b  #0, CDC_DATA
        move.b  #0, CDC_DATA
        move.b  #1, CDC_ADDRESS
        move.b  #0x22, CDC_DATA         | Its interrupt for each block, and its output
        move.b  #10, CDC_ADDRESS
        move.b  #0xA4, CDC_DATA         | It decodes, corrects and writes
        move.b  #0xF0, CDC_DATA         | It looks for the start of blocks, and descrambles them
        bset    #5, INTERRUPTS          | Games can have turned level 5 off
        move.w  #3, quiet
        move.w  #1, reading
        bsr     says_seeking
        moveq   #3, %d0                 | Play from there
        move.l  wanted, %d1
        bra     send

| Stops the decoder, and forgets what waits. It keeps all registers
stop_reading:
        move.l  %d0, -(%sp)
        lock_irqs
        move.b  #10, CDC_ADDRESS
        move.b  #0, CDC_DATA
        clr.w   reading
        clr.w   must_find
        clr.w   waiting
        clr.w   fresh
        clr.w   in_transfer
        clr.w   first
        clr.l   left
        unlock_irqs
        move.l  (%sp)+, %d0
        rts

| Level 5, for each block: it waits for the game when it is the one that is wanted
decoder:
        movem.l %d0-%d4/%a0-%a1, -(%sp)
        move.b  CDC_ADDRESS, %d4        | This can come between another use of the decoder's registers
        lea     CDC_DATA, %a0
        lea     block, %a1
        move.b  #4, CDC_ADDRESS
        move.b  (%a0), (%a1)+           | The block's time and mode
        move.b  (%a0), (%a1)+
        move.b  (%a0), (%a1)+
        move.b  (%a0), (%a1)+
        move.b  (%a0), %d1              | Where it is
        move.b  (%a0), %d0
        lsl.w   #8, %d0
        move.b  %d1, %d0
        move.b  #15, CDC_ADDRESS
        move.b  (%a0), %d1              | This takes the decoder's interrupt back
        tst.w   reading
        beq     decoder_end
        cmp.w   pointer, %d0            | It also comes when there is no new block
        beq     decoder_end
        move.w  %d0, pointer
        tst.w   quiet                   | It is from before the drive got the command. It can be the
        bne     decoder_end             | one that is wanted, but the next would come much later
        move.w  %d0, %d3

        | The block's time, in sectors
        lea     block, %a1
        bsr     from_bcd
        mulu    #60, %d0
        move.l  %d0, %d2
        bsr     from_bcd
        add.l   %d0, %d2
        mulu    #75, %d2
        bsr     from_bcd
        add.l   %d0, %d2
        cmp.l   wanted, %d2
        bcs     decoder_end             | Before it
        bne     again                   | After it, so it was missed
        | It waits, after the ones that do already
        move.w  waiting, %d0
        cmp.w   #MOST, %d0
        bcc     again
        add.w   first, %d0
        and.w   #7, %d0
        lsl.w   #3, %d0
        lea     blocks, %a1
        add.w   %d0, %a1
        move.l  block, (%a1)+
        move.w  %d3, (%a1)
        clr.w   sought
        addq.w  #1, waiting
        addq.w  #1, fresh
        addq.l  #1, wanted
        cmp.l   #ENDLESS, left
        beq     decoder_end
        subq.l  #1, left
        bne     decoder_end
        | That was the last one
        clr.w   reading
        bra     no_more
again:
        | There was no room for it, or it was missed: it is looked for again, when none wait
        move.w  #1, must_find
        clr.w   reading
no_more:
        move.b  #10, CDC_ADDRESS
        move.b  #0xA0, CDC_DATA         | It still decodes and does not write: Flashback waits for level 5
        tst.w   must_find
        bne     find_if_empty
        bsr     pause
        bra     decoder_end
find_if_empty:
        tst.w   waiting
        bne     1f
        btst    #6, CDC_MODE            | Not while the last one is sent
        bne     1f
        bsr     find
        bra     decoder_end
1:      bsr     pause
decoder_end:
        move.b  %d4, CDC_ADDRESS
        movem.l (%sp)+, %d0-%d4/%a0-%a1
        rte

| Pauses the drive. It changes D0 to D2 and A0
pause:
        moveq   #6, %d0
        moveq   #0, %d1
        bra     send

| The number of two digits in a byte at A1, which goes on. It changes D1
from_bcd:
        moveq   #0, %d0
        move.b  (%a1)+, %d0
        move.w  %d0, %d1
        lsr.w   #4, %d1
        mulu    #6, %d1
        sub.w   %d1, %d0
        rts

| Carry is set when no sector waits
data_waits:
        bsr     find_when_empty
        bsr     offered
        beq     set_carry
        moveq   #0, %d0                 | Dark Wizard goes on when some of its bits are 0
clear_carry:
        and.b   #0xFE, %ccr
        rts
set_carry:
        or.b    #1, %ccr
        rts

| Looks for the wanted sector again when it has to and none waits. Looking empties the decoder, so
| not while it still sends a sector. It keeps all registers
find_when_empty:
        tst.w   waiting
        bne     1f
        btst    #6, CDC_MODE
        beq     find_now
1:      rts

find_now:
        movem.l %d0-%d2/%a0, -(%sp)
        lock_irqs
        tst.w   must_find
        beq     1f
        bsr     find
1:      unlock_irqs
        movem.l (%sp)+, %d0-%d2/%a0
        rts

| Z is set when the game can take no sector. One that just came can only be taken after the next
| level 4: Radical Rex's own level 5 handler calls ours first, and must not find the new one.
| Others take sectors in theirs, so level 5 has to come. That it is level 4 is our own choice. It
| keeps all registers
offered:
        tst.w   in_transfer
        beq     2f
        btst    #6, CDC_MODE            | Transfer still active (not yet drained by $8C or DMA)?
        bne     1f
        clr.w   in_transfer
2:      movem.l %d0, -(%sp)
        move.w  waiting, %d0
        sub.w   fresh, %d0
        movem.l (%sp)+, %d0
        rts
1:      move    #4, %ccr                | Z set: a sector transfer is already active
        rts

| Takes the first sector that waits, starts to send it where the game chose, and gives its time and
| mode in D0. DMA has only its 2,048 bytes, and a CPU reads its time and mode before them. Carry
| is set when there is none. A game that does not want this one calls it again for the next
start_transfer:
        bsr     offered
        bne     1f
        tst.w   waiting
        bne     set_carry
        bsr     find_now
        bra     set_carry
1:
        movem.l %d0-%d2/%a0, -(%sp)
        lock_irqs
        move.w  first, %d0
        lsl.w   #3, %d0
        lea     blocks, %a0
        move.w  4(%a0, %d0.w), %d1      | Where it is
        move.b  #2, CDC_ADDRESS
        move.w  #2048 + 4 - 1, %d2
        btst    #2, CDC_MODE            | 4, 5 and 7 are DMA
        beq     1f
        subq.w  #4, %d2
        addq.w  #4, %d1
1:      move.b  %d2, CDC_DATA
        lsr.w   #8, %d2
        move.b  %d2, CDC_DATA
        move.b  %d1, CDC_DATA
        lsr.w   #8, %d1
        move.b  %d1, CDC_DATA
        move.b  #0, CDC_DATA            | Go
        move.l  (%a0, %d0.w), 2(%sp)    | D0, which is kept above SR
        move.l  (%a0, %d0.w), taken
        subq.w  #1, waiting
        move.w  #2, in_transfer
        move.w  first, %d0
        addq.w  #1, %d0
        and.w   #7, %d0
        move.w  %d0, first
        unlock_irqs
        movem.l (%sp)+, %d0-%d2/%a0
        bra     clear_carry

| Reads that: the sector's time and mode to A1, and its 2,048 bytes to A0. Both go on. Carry is
| set when it does not come
transfer:
        movem.l %d0-%d1/%a2, -(%sp)
        lea     CDC_HOST, %a2
        move.w  #1500, %d1              | ~45,000 cycles, matching Sega's BIOS $8C timeout
1:      btst    #6, CDC_MODE            | Whether there is data
        dbne    %d1, 1b
        beq     2f
        move.w  (%a2), (%a1)+
        move.w  (%a2), (%a1)+
        move.w  #2048 / 2 - 1, %d0
1:      move.w  (%a2), (%a0)+
        dbra    %d0, 1b
        movem.l (%sp)+, %d0-%d1/%a2
        bra     clear_carry
2:      movem.l (%sp)+, %d0-%d1/%a2
        bra     set_carry

| The game has the sector. With DMA, it can say so before it was all sent
transfer_done:
        movem.l %d0-%d2/%a0, -(%sp)
        move.l  taken, status_block + 28 | Pitfall reads the sector's time and mode here
        btst    #2, CDC_MODE
        beq     2f
        move.w  #20000, %d0
1:      btst    #7, CDC_MODE
        dbne    %d0, 1b
2:
        lock_irqs
        move.b  #7, CDC_ADDRESS
        move.b  #0, CDC_DATA
        clr.w   in_transfer
        unlock_irqs
        movem.l (%sp)+, %d0-%d2/%a0
        tst.w   waiting
        bne     clear_carry
        bsr     find_now
        bra     clear_carry

| ---- The table of contents ----

| Reads it from the drive: where each track starts, and the highest bit when it has data. The end
| of the disc follows the last track. It changes D0 to D7 and A0 to A1
read_contents:
        moveq   #4, %d0                 | The last track
        moveq   #0, %d1
        bsr     ask
        moveq   #0, %d6
        move.b  status + 4, %d6
        mulu    #10, %d6
        moveq   #0, %d0
        move.b  status + 5, %d0
        add.w   %d0, %d6
        move.w  %d6, last_track
        moveq   #3, %d0                 | The end
        moveq   #0, %d1
        bsr     ask
        lea     status_block + 20, %a0  | What games get: the end, and the first and last tracks
        bsr     pack_time
        move.w  %d6, %d0                | Plain numbers, as Lunar reads the last one
        or.w    #0x100, %d0
        move.w  %d0, status_block + 16
        bsr     status_time
        lea     contents, %a1
        move.w  %d6, %d1
        addq.w  #1, %d1
        lsl.w   #2, %d1
        move.l  %d0, (%a1, %d1.w)
        moveq   #1, %d7
1:      moveq   #5, %d0
        move.w  %d7, %d1
        bsr     ask
        bsr     status_time
        btst    #3, status + 6
        beq     2f
        bset    #31, %d0
2:      lea     contents, %a1
        move.w  %d7, %d1
        lsl.w   #2, %d1
        move.l  %d0, (%a1, %d1.w)
        addq.w  #1, %d7
        cmp.w   %d6, %d7
        bls     1b
        rts

| Asks the drive for what D0 says, of the track in D1, and waits until it is there. It changes D0 to
| D4 and A0
ask:
        move.w  %d0, %d3
        move.w  %d1, %d4
        move.w  #0x2700, %sr
        lea     command, %a0
        move.l  #0x02000000, (%a0)+
        clr.l   (%a0)+
        clr.w   (%a0)
        lea     command + 3, %a0
        move.b  %d3, (%a0)+
        moveq   #0, %d0
        move.w  %d4, %d0
        bsr     two_digits
        bsr     end_command
        move.w  #0x2000, %sr
1:      tst.w   command_waits
        bne     1b
2:      move.b  status + 1, %d0
        cmp.b   %d3, %d0
        bne     2b
        cmp.b   #5, %d3
        bne     3f
        moveq   #0, %d0                 | And of this track, which its last digit says
        move.w  %d4, %d0
        divu    #10, %d0
        swap    %d0
        cmp.b   status + 8, %d0
        bne     2b
3:      rts

| The time in the drive's status, in sectors. The highest digit of the sectors can have a mark. It
| changes D0 to D1
status_time:
        moveq   #0, %d0
        move.b  status + 2, %d0
        mulu    #10, %d0
        moveq   #0, %d1
        move.b  status + 3, %d1
        add.w   %d1, %d0
        mulu    #60, %d0
        moveq   #0, %d1
        move.b  status + 4, %d1
        mulu    #10, %d1
        add.l   %d1, %d0
        moveq   #0, %d1
        move.b  status + 5, %d1
        add.l   %d1, %d0
        mulu    #75, %d0
        moveq   #0, %d1
        move.b  status + 6, %d1
        and.w   #7, %d1
        mulu    #10, %d1
        add.l   %d1, %d0
        moveq   #0, %d1
        move.b  status + 7, %d1
        add.l   %d1, %d0
        rts

| ---- $5F22: what games call, with a number in D0's low byte ----
call:
        st      called
        cmp.b   #0x00, %d0
        beq     call_contents
        cmp.b   #0x08, %d0
        beq     call_pause
        cmp.b   #0x09, %d0
        beq     call_go_on
        cmp.b   #0x02, %d0
        beq     call_end
        cmp.b   #0x10, %d0
        beq     call_contents
        cmp.b   #0x11, %d0
        beq     call_play_on
        cmp.b   #0x12, %d0
        beq     call_play_once
        cmp.b   #0x13, %d0
        beq     call_play_again
        cmp.b   #0x14, %d0
        beq     call_play_from
        cmp.b   #0x15, %d0
        beq     call_seek_track
        cmp.b   #0x82, %d0
        beq     call_toc_write
        cmp.b   #0x83, %d0
        beq     call_track
        cmp.b   #0x85, %d0
        beq     call_volume
        cmp.b   #0x86, %d0
        beq     call_fade
        cmp.b   #0x03, %d0
        beq     call_msc_pause
        cmp.b   #0x04, %d0
        beq     call_msc_go_on
        cmp.b   #0x80, %d0
        beq     command_is_waiting
        cmp.b   #0x81, %d0
        beq     call_status
        cmp.b   #0x18, %d0
        beq     call_seek_sector
        cmp.b   #0x19, %d0
        beq     call_seek_track
        cmp.b   #0x17, %d0
        beq     call_read_on
        cmp.b   #0x20, %d0
        beq     call_read
        cmp.b   #0x87, %d0
        beq     call_cdc_start
        cmp.b   #0x88, %d0
        beq     call_cdc_start
        cmp.b   #0x89, %d0
        beq     call_stop
        cmp.b   #0x8A, %d0
        beq     data_waits
        cmp.b   #0x8B, %d0
        beq     start_transfer
        cmp.b   #0x8C, %d0
        beq     transfer
        cmp.b   #0x8D, %d0
        beq     transfer_done
        cmp.b   #0x90, %d0
        beq     call_scd_stop
        cmp.b   #0x93, %d0
        beq     call_scd_pq
        cmp.b   #0x96, %d0
        beq     call_cdc_set_mode
nothing:
        bra     clear_carry

| $90 (SCDSTOP): disables the subcode interrupt (bit 6 of $FF8033), leaving D0.b = $40 and C = 0.
| Watched at Sega's BIOS boundary in Starblade (USA)
call_scd_stop:
        move.b  #0x40, %d0
        bclr    #6, 0xFF8033
        bra     clear_carry

| $93 (SCDPQ): returns A1 pointing to status_block + 12 ($5E8C) with C = 0.
| Watched at Sega's BIOS boundary in Wing Commander (USA) and Yumimi Mix (Japan)
call_scd_pq:
        lea     status_block + 12, %a1
        bra     clear_carry

| $96 (CDCSETMODE): sets D0.b = $58 and D1.w = (D1.w & $000F) << 2 with N = 1, C = 1.
| Watched at Sega's BIOS boundary in 3 Ninjas Kick Back, Dracula Unleashed, Ecco the Dolphin
| (US/EU/JP), Iron Helix and Radical Rex (0 hardware I/O writes in all 3 BIOS regions)
call_cdc_set_mode:
        move.b  #0x58, %d0
        and.w   #0x000F, %d1
        lsl.w   #2, %d1
        move.w  #9, %ccr
        rts

| The table of contents was read at the start. This shows the state in which it is read for a
| while, as games wait for it and then for its end
call_contents:
        move.w  #12, contents_wait
        move.b  #0x20, status_block
        bra     clear_carry

| A0 has a track. 0 plays on, 1 stops at its end, 2 plays it again, and 4 only goes there
call_play_on:
        movem.l %d0-%d3/%a0, -(%sp)
        moveq   #0, %d3
        bra     play
call_play_once:
        movem.l %d0-%d3/%a0, -(%sp)
        moveq   #1, %d3
        bra     play
call_play_again:
        movem.l %d0-%d3/%a0, -(%sp)
        moveq   #2, %d3
        bra     play
call_seek_track:
        movem.l %d0-%d3/%a0, -(%sp)
        moveq   #4, %d3
play:
        move.w  (%a0), %d0
        beq     8f
        cmp.w   last_track, %d0
        bhi     8f
        clr.w   second_byte
        bsr     stop_reading
        lock_irqs
        move.w  %d0, track
        clr.w   track_came
        lsl.w   #2, %d0
        lea     contents, %a0
        move.l  (%a0, %d0.w), %d1
        bclr    #31, %d1
        move.l  %d1, track_start
        moveq   #3, %d0
        cmp.w   #4, %d3
        bne     1f
        moveq   #0, %d3
        moveq   #4, %d0
1:      move.w  %d3, track_mode
        bsr     says_seeking
        bsr     send
        unlock_irqs
        movem.l (%sp)+, %d0-%d3/%a0
        bra     clear_carry
8:      movem.l (%sp)+, %d0-%d3/%a0
        bra     set_carry

| Plays from the time that A0 points to: minutes, seconds and sectors, each as two digits, with the
| disc's first two seconds. Night Striker gives the start of its second track so. That it plays on
| after that track, as $11 does, is a guess
call_play_from:
        movem.l %d0-%d3/%a0-%a1, -(%sp)
        move.l  %a0, %a1
        bsr     from_bcd
        mulu    #60, %d0
        move.l  %d0, %d2
        bsr     from_bcd
        add.l   %d0, %d2
        mulu    #75, %d2
        bsr     from_bcd
        add.l   %d0, %d2
        clr.w   second_byte
        bsr     stop_reading
        lock_irqs
        clr.w   track_mode
        moveq   #3, %d0
        move.l  %d2, %d1
        bsr     says_seeking
        bsr     send
        unlock_irqs
        movem.l (%sp)+, %d0-%d3/%a0-%a1
        bra     clear_carry

| A0 has a table of 4-byte TOC entries (BCD min, BCD sec, BCD frame with bit 7 = data track, track
| number), ending at a 0 longword or track 0 (up to 99 tracks). Stores them in `contents` so $83
| returns them. Watched at Sega's BIOS boundary in Links - The Challenge of Golf and Dungeon Explorer
call_toc_write:
        movem.l %d0-%d4/%a0-%a2, -(%sp)
        move.l  %a0, %a1
        lea     contents, %a2
        moveq   #1, %d4
1:      cmp.w   #99, %d4
        bhi     3f
        tst.l   (%a1)
        beq     3f
        tst.b   3(%a1)
        beq     3f
        bsr     from_bcd
        mulu    #60, %d0
        move.l  %d0, %d2
        bsr     from_bcd
        add.l   %d0, %d2
        mulu    #75, %d2
        moveq   #0, %d3
        move.b  (%a1)+, %d3
        move.w  %d3, %d0
        and.w   #0x7F, %d0
        move.w  %d0, %d1
        lsr.w   #4, %d1
        mulu    #6, %d1
        sub.w   %d1, %d0
        add.l   %d0, %d2
        btst    #7, %d3
        beq     2f
        bset    #31, %d2
2:      addq.l  #1, %a1                 | Skip track byte
        move.w  %d4, %d0
        lsl.w   #2, %d0
        move.l  %d2, (%a2, %d0.w)
        addq.w  #1, %d4
        bra     1b
3:      subq.w  #1, %d4
        beq     4f
        cmp.w   last_track, %d4
        bls     4f
        move.w  %d4, last_track
        move.b  %d4, status_block + 17
4:      movem.l (%sp)+, %d0-%d4/%a0-%a2
        bra     clear_carry

| D1 is a track. D0 is the time when it starts, as digits (minutes, seconds, sectors), and the
| track. D1 is $FF for data, and 0 for sound. Carry is set when there is none. That D0 and D1 are
| so is a guess
call_track:
        tst.b   %d1
        beq     9f
        movem.l %d2-%d4/%a0, -(%sp)
        moveq   #0, %d2
        move.b  %d1, %d2
        cmp.w   last_track, %d2
        bhi     8f
        move.w  %d2, %d4
        lsl.w   #2, %d2
        lea     contents, %a0
        move.l  (%a0, %d2.w), %d2
        smi     %d1
        bclr    #31, %d2
        divu    #75, %d2
        swap    %d2
        moveq   #0, %d3
        move.w  %d2, %d3                | Sectors
        clr.w   %d2
        swap    %d2
        divu    #60, %d2                | Minutes, and seconds above them
        moveq   #0, %d0
        move.w  %d2, %d0
        bsr     to_bcd
        lsl.l   #8, %d0
        swap    %d2
        move.w  %d2, -(%sp)
        move.l  %d0, %d2
        moveq   #0, %d0
        move.w  (%sp)+, %d0
        bsr     to_bcd
        or.l    %d0, %d2
        lsl.l   #8, %d2
        move.l  %d3, %d0
        bsr     to_bcd
        or.l    %d0, %d2
        lsl.l   #8, %d2
        or.b    %d4, %d2
        move.l  %d2, %d0
        movem.l (%sp)+, %d2-%d4/%a0
        bra     clear_carry
8:      movem.l (%sp)+, %d2-%d4/%a0
9:      moveq   #0, %d0
        bra     set_carry

| A number below 100 in D0, as two digits
to_bcd:
        divu    #10, %d0
        move.l  %d0, -(%sp)
        lsl.w   #4, %d0
        add.w   (%sp), %d0
        addq.l  #4, %sp
        and.l   #0xFF, %d0
        rts

| D1 is the volume, up to $400, at once. With its highest bit, it is the most that there can be,
| which is a guess
call_volume:
        movem.l %d0-%d1, -(%sp)
        move.w  %d1, %d0
        bsr     volume_in_d1
        addq.w  #1, volume_busy
        tst.w   %d0
        bmi     1f
        move.l  %d1, volume
        move.l  %d1, volume_to
        bra     2f
1:      swap    %d1
        move.w  %d1, master
2:      bsr     set_fader
        subq.w  #1, volume_busy
        movem.l (%sp)+, %d0-%d1
        bra     clear_carry

| The volume to go to is in the upper half of D1, and by how much at a time in the lower half. That
| this is for each 75th of a second is a guess
call_fade:
        movem.l %d0-%d1, -(%sp)
        moveq   #0, %d0
        move.w  %d1, %d0
        swap    %d0
        swap    %d1
        bsr     volume_in_d1
        addq.w  #1, volume_busy
        move.l  %d0, volume_step
        move.l  %d1, volume_to
        subq.w  #1, volume_busy
        movem.l (%sp)+, %d0-%d1
        bra     clear_carry

| D1's volume as it is kept, in the upper half of a long
volume_in_d1:
        and.l   #0x7FF, %d1
        cmp.w   #0x400, %d1
        bls     1f
        move.w  #0x400, %d1
1:      swap    %d1
        rts

| What plays or is read ends, and games get that the drive is stopped. It only pauses, which is our
| own: stopping it was too much for two versions of Lethal Enforcers II
call_end:
        clr.w   track_mode
        bsr     stop_reading
        move.w  #1, ended
| The drive pauses, and goes on from there ($08/$09 ROMPAUSEON/ROMPAUSEOFF)
call_pause:
        movem.l %d0-%d2/%a0, -(%sp)
        moveq   #6, %d0
        bra     1f
call_go_on:
        clr.w   ended
        movem.l %d0-%d2/%a0, -(%sp)
        moveq   #7, %d0
1:      lock_irqs
        moveq   #0, %d1
        bsr     send
        unlock_irqs
        movem.l (%sp)+, %d0-%d2/%a0
        bra     clear_carry

| $03 (MSCPAUSEON) and $04 (MSCPAUSEOFF) only apply to CD-DA audio playback; when a $17/$20 data
| read is active (reading != 0 or must_find != 0), ignore them so they do not pause an active read
| and deadlock $8A. Seen in Sega's BIOS, watched at the boundary, in Final Fight CD (USA/Japan/EU)
call_msc_pause:
        tst.w   reading
        bne     clear_carry
        tst.w   must_find
        bne     clear_carry
        bra     call_pause
call_msc_go_on:
        tst.w   reading
        bne     clear_carry
        tst.w   must_find
        bne     clear_carry
        bra     call_go_on

| Carry is set while the drive has not got the last command
command_is_waiting:
        tst.w   command_waits
        bne     set_carry
        bra     clear_carry

| A0 is where the drive's state is
call_status:
        lea     status_block, %a0
        bra     clear_carry

| $87 (CDCSTART) and $88 (CDCSTARTP): resets the CDC and starts decoding without seeking the drive.
| Watched at Sega's BIOS boundary in Dracula Unleashed ($87), Bouncers ($88) and Willy Beamish ($88)
call_cdc_start:
        lock_irqs
        bclr    #5, INTERRUPTS
        move.b  #1, CDC_ADDRESS
        move.b  #0x38, CDC_DATA         | Abort any transfer
        move.b  #1, CDC_ADDRESS
        move.b  #0x3A, CDC_DATA
        move.b  #15, CDC_ADDRESS        | Reset
        move.b  #0, CDC_DATA
        move.b  #1, CDC_ADDRESS
        move.b  #0x3A, CDC_DATA         | Enable decoder interrupt and data output
        move.b  #8, CDC_ADDRESS         | WA = 0
        move.b  #0, CDC_DATA
        move.b  #0, CDC_DATA
        move.b  #12, CDC_ADDRESS        | PT = 0
        move.b  #0, CDC_DATA
        move.b  #0, CDC_DATA
        clr.w   pointer
        clr.w   must_find
        clr.w   waiting
        clr.w   fresh
        clr.w   in_transfer
        clr.w   first
        bset    #5, INTERRUPTS
        move.b  #10, CDC_ADDRESS
        tst.w   reading
        bne.s   1f
        move.b  #0xA0, CDC_DATA         | Decode without writing when no read is active
        bra.s   2f
1:      move.b  #0xA4, CDC_DATA         | Decode, correct and write for an active $17/$20 read
2:      move.b  #0xF8, CDC_DATA
        unlock_irqs
        bra     clear_carry

call_stop:
        bsr     stop_reading
        bra     clear_carry

| A0 has a sector, and the drive goes there and is paused
call_seek_sector:
        move.w  #5, second_byte
        movem.l %d0-%d2/%a0, -(%sp)
        bsr     stop_reading
        lock_irqs
        clr.w   track_mode
        move.l  (%a0), %d1
        add.l   #150, %d1
        moveq   #4, %d0
        bsr     says_seeking
        bsr     send
        unlock_irqs
        movem.l (%sp)+, %d0-%d2/%a0
        bra     clear_carry

| A0 has the first sector
call_read_on:
        movem.l %d1-%d2, -(%sp)
        move.l  (%a0), %d1
        moveq   #-1, %d2
        bsr     read_from
        movem.l (%sp)+, %d1-%d2
        bra     clear_carry

| A0 has the first sector, and how many
call_read:
        movem.l %d1-%d2, -(%sp)
        move.l  (%a0), %d1
        move.l  4(%a0), %d2
        beq     1f
        bsr     read_from
1:      movem.l (%sp)+, %d1-%d2
        bra     clear_carry

| ---- $5F16: saves, with a number in D0 ----
|
| How files are kept is our own. The memory has 128 blocks of 64 bytes. The last one is its footer: how
| many blocks are free, four times at 16, and how many files there are, at 24. Before it, going
| down, is an entry of 16 bytes for each file: 11 for its name, a flag, its first block and how many it
| has. Files are in the same order from block 1 on, with nothing between them.
        .equ    SAVES, 0xFE0001         | Each of its bytes is at an odd address
        .equ    FOOTER, 127 * 64
        .equ    MOST_FILES, 124

| The address of the byte at this place
        .macro  place at, register
        move.w  \at, \register
        adda.l  \register, \register
        adda.l  #SAVES, \register
        .endm

saves:
        movem.l %d2-%d7/%a0-%a6, -(%sp)
        moveq   #0, %d7                 | 1 when it fails
        tst.w   %d0
        beq     saves_begin
        cmp.w   #1, %d0
        beq     saves_free
        cmp.w   #2, %d0
        beq     saves_find
        cmp.w   #3, %d0
        beq     saves_load
        cmp.w   #4, %d0
        beq     saves_save
        cmp.w   #5, %d0
        beq     saves_delete
        cmp.w   #6, %d0
        beq     saves_format
        cmp.w   #7, %d0
        beq     saves_dir
        cmp.w   #8, %d0
        beq     saves_check
saves_end:
        lsr.w   #1, %d7                 | To carry, which MOVEM leaves
        movem.l (%sp)+, %d2-%d7/%a0-%a6
        rts

| Carry is set when the memory is not formatted. Popful Mail also wants more than 0 in D0. That
| this is how many KB there are is a guess
saves_begin:
        moveq   #0, %d0
        lea     footer + 32(%pc), %a2
        place   #FOOTER + 32, %a3
        moveq   #11 - 1, %d2
1:      move.b  (%a3), %d3
        addq.l  #2, %a3
        cmp.b   (%a2)+, %d3
        bne     saves_fail
        dbra    %d2, 1b
        moveq   #8, %d0
        bra     saves_end

| Nothing is kept after this
saves_format:
        lea     SAVES, %a3
        move.w  #FOOTER - 1, %d2
1:      clr.b   (%a3)
        addq.l  #2, %a3
        dbra    %d2, 1b
        lea     footer(%pc), %a2
        moveq   #64 - 1, %d2
1:      move.b  (%a2)+, (%a3)
        addq.l  #2, %a3
        dbra    %d2, 1b
        bra     saves_end

| What `formatted` in backup.rs has for the console's memory, which a test compares
footer: .ascii  "___________"
        .byte   0, 0, 0, 0, 0x40
        .word   125, 125, 125, 125
        .long   0, 0
        .ascii  "SEGA_CD_ROM"
        .byte   0, 1, 0, 0, 0
        .ascii  "RAM_CARTRIDGE___"
        .balign 2

| D0 is how many blocks are free, and D1 how many files there are, which is a guess
saves_free:
        bsr     free_blocks
        move.w  %d2, %d1
        bra     saves_end

| A0 has a name. D0 is how many blocks it has, which is a guess. Carry is set when there is none
saves_find:
        bsr     find_file
        tst.w   %d7
        bne     saves_end
        move.w  %d4, %d0
        bra     saves_end

| The file with the name at A0 goes to A1
saves_load:
        bsr     find_file
        tst.w   %d7
        bne     saves_end
        bsr     file_bytes
1:      move.b  (%a3), (%a1)+
        addq.l  #2, %a3
        subq.w  #1, %d1
        bne     1b
        move.w  %d4, %d0
        bra     saves_end

| The same as at A1? Carry is set when it is not
saves_check:
        bsr     find_file
        tst.w   %d7
        bne     saves_end
        bsr     file_bytes
1:      move.b  (%a3), %d0
        addq.l  #2, %a3
        cmp.b   (%a1)+, %d0
        bne     2f
        subq.w  #1, %d1
        bne     1b
        bra     saves_end
2:      moveq   #1, %d7
        bra     saves_end

saves_delete:
        bsr     find_file
        tst.w   %d7
        bne     saves_end
        bsr     delete_file
        bra     saves_end

| Lists files matching the 11-byte pattern at A0 (* matches the rest, ? any byte) into A1 as
| 16-byte entries (11-byte name, 1-byte flag, 2-byte blocks, 2 zero bytes). D1 = (skip << 16) | max.
| Returns D0.w = 0 and D1 = (remaining << 16) | matched with carry clear, or D0.w = $FFFF and
| D1.w = 0 with carry set when more entries match than max.
saves_dir:
        move.l  %d1, %d3                | D3.w = max entries, D3.hi = skip
        bsr     count_files             | D2.w = file count
        move.l  %a1, %a5                | Output pointer
        moveq   #0, %d4                 | Matched count
        moveq   #0, %d6
1:      cmp.w   %d2, %d6
        bcc     5f
        move.w  %d6, %d0
        bsr     file_entry
        place   %d5, %a3
        move.l  %a0, %a4
        moveq   #11 - 1, %d1
2:      move.b  (%a4)+, %d0
        cmp.b   #'*', %d0
        beq     3f
        cmp.b   #'?', %d0
        beq     21f
        cmp.b   (%a3), %d0
        bne     4f
21:     addq.l  #2, %a3
        dbra    %d1, 2b
3:      swap    %d3                     | Skip count in low word
        tst.w   %d3
        beq     31f
        subq.w  #1, %d3
        swap    %d3
        bra     4f
31:     swap    %d3                     | Remaining slots in low word
        tst.w   %d3
        beq     6f
        subq.w  #1, %d3
        addq.w  #1, %d4
        place   %d5, %a3
        moveq   #12 - 1, %d1            | Name (11) + flag (1)
32:     move.b  (%a3), (%a5)+
        addq.l  #2, %a3
        dbra    %d1, 32b
        move.w  %d5, %d0                | Blocks (2)
        add.w   #14, %d0
        bsr     read_word
        move.w  %d0, (%a5)+
        clr.w   (%a5)+
4:      addq.w  #1, %d6
        bra     1b
5:      move.w  %d3, %d1
        swap    %d1
        move.w  %d4, %d1
        clr.w   %d0
        bra     saves_end
6:      move.w  #0xFFFF, %d0
        clr.w   %d1
        bra     saves_fail

| A0 has a name, a flag and how many blocks, and A1 has the data. Nothing changes when there is no
| room for it
saves_save:
        moveq   #0, %d3
        move.b  12(%a0), %d3
        lsl.w   #8, %d3
        move.b  13(%a0), %d3
        tst.w   %d3
        beq     saves_fail
        bsr     find_file
        tst.w   %d7
        bne     1f
        cmp.w   %d4, %d3                | It is there with this size: only its data changes
        beq     4f
        move.w  %d4, -(%sp)             | Or its blocks are free for the new one
        bsr     free_blocks
        add.w   (%sp)+, %d0
        cmp.w   %d3, %d0
        bcs     saves_fail
        bsr     find_file
        bsr     delete_file
        bra     2f
1:      bsr     free_blocks
        cmp.w   %d3, %d0
        bcs     saves_fail
2:      bsr     free_blocks             | Now D2 is how many files there are, and D6 their blocks
        cmp.w   #MOST_FILES, %d2
        bcc     saves_fail
        move.w  %d2, %d0
        bsr     file_entry
        place   %d5, %a3
        move.l  %a0, %a4
        moveq   #11 - 1, %d0
3:      move.b  (%a4)+, (%a3)
        addq.l  #2, %a3
        dbra    %d0, 3b
        move.w  %d6, %d0
        addq.w  #1, %d0
        move.w  %d5, %d1
        add.w   #12, %d1
        bsr     write_word
        move.w  %d3, %d0
        addq.w  #2, %d1
        bsr     write_word
        addq.w  #1, %d2
        move.w  %d2, %d0
        move.w  #FOOTER + 24, %d1
        bsr     write_word
        bsr     write_free
4:      bsr     find_file
        tst.w   %d7
        bne     saves_end
        move.w  %d5, %d0                | Its flag
        add.w   #11, %d0
        place   %d0, %a3
        move.b  11(%a0), (%a3)
        bsr     find_file
        bsr     file_bytes
5:      move.b  (%a1)+, (%a3)
        addq.l  #2, %a3
        subq.w  #1, %d1
        bne     5b
        moveq   #0, %d7
        move.w  %d4, %d0
        bra     saves_end
saves_fail:
        moveq   #1, %d7
        bra     saves_end

| The word at the place in D0
read_word:
        place   %d0, %a3
        moveq   #0, %d0
        move.b  (%a3), %d0
        lsl.w   #8, %d0
        move.b  2(%a3), %d0
        rts

| Writes the word in D0 to the place in D1. It changes A3
write_word:
        place   %d1, %a3
        move.b  %d0, 2(%a3)
        ror.w   #8, %d0
        move.b  %d0, (%a3)
        ror.w   #8, %d0
        rts

| D2 is how many files there are
count_files:
        move.w  #FOOTER + 24, %d0
        bsr     read_word
        cmp.w   #MOST_FILES, %d0
        bls     1f
        moveq   #MOST_FILES, %d0
1:      move.w  %d0, %d2
        rts

| D5 is the place of entry D0
file_entry:
        move.w  #FOOTER - 16, %d5
        lsl.w   #4, %d0
        sub.w   %d0, %d5
        rts

| D0 is how many blocks are free, D2 how many files there are, and D6 how many blocks they have. It
| changes D1, D5 and A3
free_blocks:
        bsr     count_files
        moveq   #0, %d6
        moveq   #0, %d1
1:      cmp.w   %d2, %d1
        bcc     2f
        move.w  %d1, %d0
        bsr     file_entry
        move.w  %d5, %d0
        add.w   #14, %d0
        bsr     read_word
        add.w   %d0, %d6
        addq.w  #1, %d1
        bra     1b
2:      move.w  %d2, %d1                | All entries with one more, four in each block
        addq.w  #4, %d1
        lsr.w   #2, %d1
        moveq   #126, %d0               | Not block 0 and the footer
        sub.w   %d1, %d0
        sub.w   %d6, %d0
        bpl     3f
        moveq   #0, %d0
3:      rts

| Writes how many blocks are free to the footer. It changes D0 to D2, D5, D6 and A3
write_free:
        bsr     free_blocks
        move.w  #FOOTER + 16, %d1
1:      bsr     write_word
        addq.w  #2, %d1
        cmp.w   #FOOTER + 24, %d1
        bne     1b
        rts

| Looks for the name at A0. D4 is how many blocks it has, D5 the place of its entry, and D6 which one
| it is. D7 is 1 when there is none. It changes D0 to D2 and A3 to A4
find_file:
        moveq   #0, %d7
        bsr     count_files
        moveq   #0, %d6
1:      cmp.w   %d2, %d6
        bcc     4f
        move.w  %d6, %d0
        bsr     file_entry
        place   %d5, %a3
        move.l  %a0, %a4
        moveq   #11 - 1, %d1
2:      move.b  (%a4)+, %d0
        cmp.b   (%a3), %d0
        bne     3f
        addq.l  #2, %a3
        dbra    %d1, 2b
        move.w  %d5, %d0
        add.w   #14, %d0
        bsr     read_word
        move.w  %d0, %d4
        rts
3:      addq.w  #1, %d6
        bra     1b
4:      moveq   #1, %d7
        rts

| For the file at entry D5 with D4 blocks, A3 is its first byte, and D1 how many it has: 64 for each
| block, which is a guess, or 32 when it has a flag. It changes D0
file_bytes:
        move.w  %d5, %d0
        add.w   #12, %d0
        bsr     read_word
        lsl.w   #6, %d0
        move.w  %d0, -(%sp)
        move.w  %d5, %d0
        add.w   #11, %d0
        place   %d0, %a3
        move.w  %d4, %d1
        lsl.w   #5, %d1
        tst.b   (%a3)
        bne     1f
        add.w   %d1, %d1
1:      move.w  (%sp)+, %d0
        place   %d0, %a3
        rts

| Deletes the file that find_file found. The files after it move down, and so do their entries,
| and nothing else does. It changes D0 to D2, D4 to D6 and A3 to A5
delete_file:
        move.w  %d5, %d0
        add.w   #12, %d0
        bsr     read_word
        move.w  %d0, -(%sp)             | 4(SP): its first block
        move.w  %d6, -(%sp)             | 2(SP): which one it is
        move.w  %d4, -(%sp)             | (SP): how many blocks it has
        bsr     free_blocks
        move.w  %d6, %d1                | Where the last file ends
        addq.w  #1, %d1
        lsl.w   #6, %d1
        move.w  4(%sp), %d0             | Where this one was, and where the next one starts
        lsl.w   #6, %d0
        move.w  (%sp), %d4
        lsl.w   #6, %d4
        add.w   %d0, %d4
        place   %d0, %a4
        place   %d4, %a5
        sub.w   %d4, %d1
        bls     2f
1:      move.b  (%a5), (%a4)
        addq.l  #2, %a5
        addq.l  #2, %a4
        subq.w  #1, %d1
        bne     1b
2:      move.w  2(%sp), %d6
3:      addq.w  #1, %d6
        cmp.w   %d2, %d6
        bcc     5f
        move.w  %d6, %d0
        bsr     file_entry
        place   %d5, %a5
        add.w   #16, %d5                | The entry before it is above it
        place   %d5, %a4
        moveq   #16 - 1, %d1
4:      move.b  (%a5), (%a4)
        addq.l  #2, %a5
        addq.l  #2, %a4
        dbra    %d1, 4b
        move.w  %d5, %d1
        add.w   #12, %d1
        move.w  %d1, %d0
        bsr     read_word
        sub.w   (%sp), %d0
        bsr     write_word
        bra     3b
5:      move.w  %d2, %d0
        subq.w  #1, %d0
        move.w  #FOOTER + 24, %d1
        bsr     write_word
        addq.l  #6, %sp
        bra     write_free

        .balign 4
        .struct 0x5400
variables:
called:         .space  2               | Whether the game called this. The console reads it
running:        .space  2               | Whether the game's first entry came back
picture_came:   .space  2
command_waits:  .space  2
command:        .space  10
status:         .space  10
taken:          .space  4
contents_wait:  .space  2               | How long to say that the contents are read
last_track:     .space  2
track:          .space  2               | The one that plays
track_mode:     .space  2               | 0 for nothing at its end, 1 to stop there, and 2 for again
track_came:     .space  2               | Whether the drive was on it
track_start:    .space  4
ended:          .space  2               | Whether $02 was the last that the drive was asked for
second_byte:    .space  2               | 1 when data was last asked for, 0 for music, and 5 for $18
sought:         .space  2               | 1 until the first sector of a read waits
seeking:        .space  2               | For how many of its clocks it says that it seeks
asks:           .space  2               | Which question was asked last
master:         .space  2
volume_busy:    .space  2               | Non-zero while call_volume/call_fade updates volume state
volume:         .space  4               | Each of these is a word, and a part of one below it
volume_to:      .space  4
volume_step:    .space  4
reading:        .space  2               | Whether blocks are looked at
quiet:          .space  2               | How many of the drive's clocks blocks are not looked at for
must_find:      .space  2               | Whether to look for the wanted one when none wait
pointer:        .space  2               | Where the last block was
waiting:        .space  2               | How many blocks wait for the game
fresh:          .space  2               | How many of them came after the last level 4
in_transfer:    .space  2               | 1 after $8B until $8D or next level 4
first:          .space  2               | The first of them
wanted:         .space  4               | The sector that comes next
left:           .space  4               | How many are still to come
block:          .space  4
header_bytes:   .space  4 * 16
blocks:         .space  8 * 8           | The time and mode of each, and where it is
contents:       .space  4 * 101         | Where each track starts, and then the disc's end
variables_end:
        .text
        .balign 4
