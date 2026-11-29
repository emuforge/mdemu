| What the Mega CD's sub CPU runs, at the start of its memory: our own code. boot.rs says what it
| rests on. tools/boot.sh assembles it.

        .equ    STACK, 0x5E80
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

        | How many sectors wait at most: the decoder's 16 KB has not quite seven
        .equ    MOST, 5
        .equ    ENDLESS, 0xFFFFFFFF

        .text
        .org    0
        .long   STACK, start
        .irp    n, 0x5F40, 0x5F40, 0x5F46, 0x5F4C, 0x5F52, 0x5F58, 0x5F5E, 0x5F64, 0x5F6A, 0x5F70
        .long   \n                      | Vectors 2 to 11
        .endr
        .rept   13
        .long   stop                    | 12 to 24
        .endr
        .long   0x5F76, 0x5F7C, 0x5F82, 0x5F88, 0x5F8E, 0x5F94, 0x5F9A
        .irp    n, 0x5FA0, 0x5FA6, 0x5FAC, 0x5FB2, 0x5FB8, 0x5FBE, 0x5FC4, 0x5FCA
        .long   \n                      | TRAP 0 to 7
        .endr
        .irp    n, 0x5FD0, 0x5FD6, 0x5FDC, 0x5FE2, 0x5FE8, 0x5FEE, 0x5FF4, 0x5FFA
        .long   \n                      | TRAP 8 to 15
        .endr
        .rept   16
        .long   stop                    | 48 to 63
        .endr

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
        move.l  #nothing, 0x5F0C
        move.l  #wait_for_picture, 0x5F12
        move.l  #nothing, 0x5F18
        move.l  #nothing, 0x5F1E
        move.l  #call, 0x5F24
        move.l  #nothing, 0x5F2A        | The game's four entries
        move.l  #nothing, 0x5F30
        move.l  #nothing, 0x5F36
        move.l  #nothing, 0x5F3C
        lea     0x5F42, %a0             | Errors
        moveq   #9 - 1, %d0
1:      move.l  #stop, (%a0)
        addq.l  #6, %a0
        dbra    %d0, 1b
        move.l  #picture, 0x5F7E        | Level 2
        move.l  #drive, 0x5F8A          | Level 4
        move.l  #decoder, 0x5F90        | Level 5

        lea     variables, %a0
        move.w  #(variables_end - variables) / 2 - 1, %d0
1:      clr.w   (%a0)+
        dbra    %d0, 1b

        move.w  #0x4000, FADER          | Full volume: 1024 in bits 4 to 14
        move.b  #4, DRIVE_CONTROL       | The drive's clock
        move.b  #0x34, INTERRUPTS       | Levels 2, 4 and 5
        move.w  #0x2000, %sr

        | The disc's first 16 sectors, which have both programs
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
        bcs     load                    | It is still there, so once more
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
        move.b  #0, SUB_FLAG
1:      tst.b   MAIN_FLAG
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

stop:   bra     stop

return_from_exception:
        rte

| ---- Level 2: the console's picture interrupt ----
picture:
        movem.l %d0-%d7/%a0-%a6, -(%sp)
        move.w  #1, picture_came
        tst.w   running
        beq     1f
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
        movem.l %d0/%a0-%a1, -(%sp)
        lea     DRIVE_STATUS, %a0
        lea     status, %a1
        move.l  (%a0)+, (%a1)+
        move.l  (%a0)+, (%a1)+
        move.w  (%a0)+, (%a1)+
        moveq   #0, %d0                 | What games get: 0 is stopped, 1 plays, 5 is paused
        move.b  status, %d0
        move.b  games_status(%pc, %d0.w), status_block
        lea     DRIVE_COMMAND, %a0
        lea     no_command(%pc), %a1
        tst.w   command_waits
        beq     1f
        clr.w   command_waits
        lea     command, %a1
1:      move.w  (%a1)+, (%a0)+
        move.w  (%a1)+, (%a0)+
        move.w  (%a1)+, (%a0)+
        move.w  (%a1)+, (%a0)+
        move.w  (%a1)+, (%a0)+          | The last one sends it
        movem.l (%sp)+, %d0/%a0-%a1
        rte

games_status:
        .byte   0, 1, 2, 2, 5, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2
no_command:
        .byte   0, 0, 0, 0, 0, 0, 0, 0, 0, 0xF

| Sends the command in D0, at the time in D1 (in sectors, with the disc's first two seconds).
| It changes D0 to D2 and A0
send:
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
        movem.l %d0-%d2/%a0, -(%sp)
        move.w  %sr, -(%sp)
        move.w  #0x2700, %sr
        add.l   #150, %d1
        move.l  %d1, wanted
        move.l  %d2, left
        clr.w   waiting
        clr.w   first
        bsr     find
        move.w  (%sp)+, %sr
        movem.l (%sp)+, %d0-%d2/%a0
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
        move.w  #1, reading
        moveq   #3, %d0                 | Play from there
        move.l  wanted, %d1
        bra     send

| Stops the decoder, and forgets what waits. It keeps all registers
stop_reading:
        move.l  %d0, -(%sp)
        move.w  %sr, -(%sp)
        move.w  #0x2700, %sr
        move.b  #10, CDC_ADDRESS
        move.b  #0, CDC_DATA
        clr.w   reading
        clr.w   must_find
        clr.w   waiting
        clr.w   first
        clr.l   left
        move.w  (%sp)+, %sr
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
        addq.w  #1, waiting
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
        move.b  #0, CDC_DATA
        tst.w   must_find
        bne     find_if_empty
        bsr     pause
        bra     decoder_end
find_if_empty:
        tst.w   waiting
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
        tst.w   waiting
        beq     set_carry
clear_carry:
        and.b   #0xFE, %ccr
        rts
set_carry:
        or.b    #1, %ccr
        rts

| Starts to send the first sector that waits where the game chose, and gives its time and mode in
| D0. DMA has only its 2,048 bytes, and a CPU reads its time and mode before them. Carry is set
| when there is none
start_transfer:
        tst.w   waiting
        beq     set_carry
        movem.l %d0-%d2/%a0, -(%sp)
        move.w  %sr, -(%sp)
        move.w  #0x2700, %sr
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
        move.w  (%sp)+, %sr
        movem.l (%sp)+, %d0-%d2/%a0
        bra     clear_carry

| Reads that: the sector's time and mode to A1, and its 2,048 bytes to A0. Both go on. Carry is
| set when it does not come
transfer:
        movem.l %d0-%d1/%a2, -(%sp)
        lea     CDC_HOST, %a2
        move.w  #10000, %d1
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

| The game has the sector
transfer_done:
        movem.l %d0-%d2/%a0, -(%sp)
        move.w  %sr, -(%sp)
        move.w  #0x2700, %sr
        move.b  #7, CDC_ADDRESS
        move.b  #0, CDC_DATA
        tst.w   waiting
        beq     1f
        subq.w  #1, waiting
        move.w  first, %d0
        addq.w  #1, %d0
        and.w   #7, %d0
        move.w  %d0, first
        tst.w   waiting
        bne     1f
        tst.w   must_find
        beq     1f
        bsr     find
1:      move.w  (%sp)+, %sr
        movem.l (%sp)+, %d0-%d2/%a0
        bra     clear_carry

| ---- $5F22: what games call, with a number in D0 ----
call:
        cmp.w   #0x03, %d0
        beq     call_pause
        cmp.w   #0x04, %d0
        beq     call_go_on
        cmp.w   #0x80, %d0
        beq     command_is_waiting
        cmp.w   #0x81, %d0
        beq     call_status
        cmp.w   #0x17, %d0
        beq     call_read_on
        cmp.w   #0x20, %d0
        beq     call_read
        cmp.w   #0x89, %d0
        beq     call_stop
        cmp.w   #0x8A, %d0
        beq     data_waits
        cmp.w   #0x8B, %d0
        beq     start_transfer
        cmp.w   #0x8C, %d0
        beq     transfer
        cmp.w   #0x8D, %d0
        beq     transfer_done
        cmp.w   #0x96, %d0
        beq     call_stop
nothing:
        bra     clear_carry

| The drive pauses, and goes on
call_pause:
        movem.l %d0-%d2/%a0, -(%sp)
        moveq   #6, %d0
        bra     1f
call_go_on:
        movem.l %d0-%d2/%a0, -(%sp)
        moveq   #7, %d0
1:      move.w  %sr, -(%sp)
        move.w  #0x2700, %sr
        moveq   #0, %d1
        bsr     send
        move.w  (%sp)+, %sr
        movem.l (%sp)+, %d0-%d2/%a0
        bra     clear_carry

| Carry is set while the drive has not got the last command
command_is_waiting:
        tst.w   command_waits
        bne     set_carry
        bra     clear_carry

| A0 is where the drive's state is. Only its first byte is known
call_status:
        lea     status_block, %a0
        bra     clear_carry

call_stop:
        bsr     stop_reading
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

        .balign 4
variables:
running:        .space  2               | Whether the game's first entry came back
picture_came:   .space  2
command_waits:  .space  2
command:        .space  10
status:         .space  10
status_block:   .space  32
reading:        .space  2               | Whether blocks are looked at
must_find:      .space  2               | Whether to look for the wanted one when none wait
pointer:        .space  2               | Where the last block was
waiting:        .space  2               | How many blocks wait for the game
first:          .space  2               | The first of them
wanted:         .space  4               | The sector that comes next
left:           .space  4               | How many are still to come
block:          .space  4
header_bytes:   .space  4 * 16
blocks:         .space  8 * 8           | The time and mode of each, and where it is
variables_end:
        .balign 4
