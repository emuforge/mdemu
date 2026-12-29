//! What the Mega CD runs before its game, and what its games call: our own code, in place of the
//! console's BIOS. It is in `boot/main.s` (for the console) and `boot/sub.s` (for the sub CPU).
//! `tools/boot.sh` assembles both to `boot/boot.bin`, and has to be run after each change.
//!
//! It rests on what 566 discs have outside their security code, and on what games do when they
//! run with it: Space Ace (USA) first, and then 35 others. What it uses of the hardware is as the port of the base has it:
//!
//! - A disc's header says at $30 where the console's program is and how long, and at $40 the same
//!   for the sub CPU's. What is from $200 of the disc to the end of the first goes to $FF0000, and
//!   the second to $6000. A README of another project (bgyss/snatcher-port) names both
//!   addresses, and Space Ace runs from them. Nothing else is from there. When there is something
//!   between the two programs, it goes to $FF0000's too: of 250 discs, four have that, and all four
//!   ran into empty memory without it.
//! - Our sub CPU's variables are from $5400 on, below its stack. Games can lock the start of its
//!   memory with $A12002: 3 Ninjas Kick Back up to $3E00, and The Secret of Monkey Island up to
//!   $5400. When ours were at $208C, the drive's state was never new again in 3 Ninjas.
//! - The sub CPU's program has a table of its entries, and $18 of the program says where it is. Each
//!   word counts from the table's start, and 0 ends it. The first entry comes back, and the second is
//!   the game. The third is called for level 2. What the fourth is for is not known.
//! - Both processors have tables of jumps of six bytes, and games change where they go. The places
//!   are from what the discs write, and from how many there are of each kind. Space Ace
//!   writes the ones for the console's level 6, the sub CPU's third entry and its level 5, and these
//!   were seen to work. Its console's program also runs TRAP 0 without its own handler, so that comes
//!   back. $FFFDA8 is called at each picture, and that is a guess.
//! - The console's level 6 ($FFFD06) is on when a game starts, sends level 2 to the sub CPU and
//!   calls $FFFDA8 without clearing $FFFE26 or saving all registers: watched where Sega's BIOS meets
//!   the game in After Armageddon Gaiden (left $FFFE26 = $FF untouched), Star Wars - Rebel Assault
//!   (saving all 15 registers took ~2,734 master cycles vs ~872 in Sega's BIOS, letting the sub CPU
//!   write PRG RAM before return) and Jaguar XJ220 (its $FFFDA8 callback saves its own registers).
//!   (Previously $FFFD06 cleared $FFFE26 for `$364` and saved all registers.) Space Ace
//!   does not send level 2 at first, and waits for it while it loads. The three ports' TH pins are outputs,
//!   as it reads the pad and does not set them up. SR lets interrupts in (Sonic CD waits for them), the
//!   Z80 runs (six of the games wait for its bus, and do not end its reset), and in one block,
//!   word RAM is the console's (Novastorm's and Psychic Detective's consoles wait for that). It is in
//!   1M mode, where Lunar: The Silver Star and Silpheed wait until the sub CPU gives it to the console: six games, such as Road Avenger, load to $C0000 and do not set that mode, and most
//!   of the others clear it first.
//! - The console's memory has variables that games use. From $FFFDB4 on is a copy of the VDP's 19
//!   registers, as the words that set them: 8 to 15 games write $80xx to $92xx at just those places.
//!   What $298 and $308 use is below.
//! - Games call these places of the console's. They are from what 250 games pass, read and wait for:
//!
//!   | Place | What it does |
//!   |---|---|
//!   | $294 | Sets the line (level 4) interrupt handler to A1 through the jump at $FFFD0C ($A12006 = $FD0C, $FFFD0E = A1) and turns it on in VDP register 0 and its copy ($FFFDB5 bit 4), keeping all registers: **seen in Sega's BIOS**, watched where it meets the game, in Alshark (Japan), Mighty Mighty Missile (USA) and My Paint (USA) |
//!   | $298 | Reads both controller ports ($A10003 and $A10005) while holding the Z80 bus, storing held and newly pressed buttons (Start, A, C, B, Right, Left, Down, Up from bit 7 to 0) at $FFFE20..23. Leaves D6 = pad 2 held, D7 = pad 2 pressed, A5 = $FFFFFE24, A6 = $00A10005 and Z set: **seen in Sega's BIOS**, watched where it meets the game, in Arslan Senki (Japan), Dark Wizard (USA), Keio Flying Squadron (Europe) and Winning Post (Japan) |
//!   | $29C | Identifies the peripheral on controller port A6 ($A10003 or $A10005) while holding the Z80 bus: writes $40 to CTRL (A6 + 6), runs the four TH/pin checks ($40/$0C, $40/$03, $00/$0C, $00/$03), and returns the 4-bit ID in D7 ($0D for a 3- or 6-button pad, $0F for none), preserving all other registers and CCR: **seen in Sega's BIOS**, watched where it meets the game, in Nobunaga no Yabou - Haouden (Japan), Sangokushi III (Japan), Winning Post (Japan) and WonderMega Collection (Japan). (Was previously guessed to read a pad's buttons because games kept D7's low byte) |
//!   | $2A0 | Clears VRAM word 0, all 40 words of VSRAM ($2A8), and all 64 KB of VRAM via DMA fill ($2BC with D0 = $40000000, D1 = $0000FFFF). Leaves D0 = $40000080, D1 = $0000FFFF, D2 = 0, D3 = $94FF0000 \| VDP status, and A6 = $00C00004: **seen in Sega's BIOS**, watched where it meets the game, in Arcus I, II, III (Japan), Daihoushinden (Japan), Dark Wizard (USA/Japan) and Keio Flying Squadron (Europe) |
//!   | $2A4 | Clears the first sprite entry (4 bytes) in RAM $FFF900 and VRAM $B800, then DMA-fills the default plane and window regions with 0 via $2C0: $C000 ($2000 bytes), $E000 ($2000 bytes) and the window ($A000 on NTSC, $D000 on PAL/EU; $0E00 bytes), restoring auto-increment to $8F02 (matching Sega's BIOS in Jangou World Cup when VDP_COPY + 30 held $8F01). Leaves D0 = $60000082 (NTSC) or $50000083 (PAL), D1.w = $0DFF, D2 = 0, D3 = $940D0000 \| VDP status and A6 = $00C00004: **seen in Sega's BIOS**, watched where it meets the game, in Alshark (Japan), Ishii Hisaichi no Daiseikai (Japan), Jangou World Cup (Japan), Sega Classics Arcade Collection (USA/Europe) and WonderMega Collection (Japan) |
//!   | $2AC | Sets the 15 default VDP registers via $2B0 (display off $8124, Plane A $C000, Window $A000 on NTSC or $D000/$8334 on PAL/EU, Plane B $E000, sprites $B800, H-int counter 0, H40, H-scroll $BC00, auto-increment 2, 64x64 planes, window H/V 0), updating $FFFDB4 and leaving D0 = 0, D1.w = $9200, A2 = $FFFFFDB4, and X and Z set: **seen in Sega's BIOS**, watched where it meets the game, across 25 discs (Daihoushinden, Formula One Europe, Jangou World Cup, Panic!, Sega Classics USA/Europe, Switch) |
//!   | $2B0 | Sets the VDP's registers from the words at A1, up to a 0. All 34 lists of 20 games are like this. After it, A1 is at the 0, D0 is that word (its upper half 0), D1 the last word that set a register, A2 is $FFFFFDB4, and X and Z are set (X matters to Daihoushinden, Jangou World Cup and Keio Flying Squadron): **seen in Sega's BIOS**, watched where it meets the game, in Blackhole Assault (USA), whose writes to the VDP were the same and which went on otherwise with these kept |
//!   | $2B4, $2B8 | Writes D2, or 0 ($2B8), to D1 + 1 words of the VDP's memory at D0, leaving D1.w = $FFFF (and D2 = 0 with Z set for $2B8): **seen in Sega's BIOS**, watched where it meets the game, in Nostalgia 1907 (Japan) |
//!   | $2BC, $2C0 | VDP DMA fill of D1 + 1 bytes at D0 with 0 ($2BC) or D2.b ($2C0): sets $8F01, enables DMA, triggers with a byte write to VDP_DATA, waits for DMA busy to clear, and restores register 1 and $8F02, leaving D0 \|= $80, D2 = 0 (for $2BC), D3 = (94xx << 16) \| VDP status, A6 = $00C00004 and N set: **seen in Sega's BIOS**, watched where it meets the game, in Battle Fantasy (Japan), Burai (Japan) and Nostalgia 1907 (Japan) |
//!   | $2C4 | Draws D1 + 1 by D2 + 1 tiles from A1. Row stride uses bit 0 of VDP register 16 ($0040 for 32-wide, $0080 for 64-wide or $9003 128-wide: seen on Dark Wizard (USA) at frame 3170 and Nobunaga/Aoki Ookami on $9030). After it, D0 is the command for the row after the last, A1 is after the tiles, the low words of D2 and D3 are $FFFF, and A5 is the VDP's data port: **seen in Sega's BIOS**, watched where it meets the game. Dynamic Country Club, Egawa Suguru no Super League CD and Pro Yakyuu Super League CD go on drawing from there |
//!   | $2C8 | Draws D1 + 1 by D2 + 1 tiles from a byte array at A1, putting each byte into the low byte of D3, with the same row stride as $2C4. Leaves D0 at the row after the last, A1 after the bytes, D3 with the last tile, $FFFF in the low words of D2 and D5, and A5 at the VDP's data port: **seen in Sega's BIOS**, watched where it meets the game, in Egawa Suguru no Super League CD (Japan) and Pro Yakyuu Super League CD (Japan) |
//!   | $2CC | Draws the tile in D3 at D1 + 1 by D2 + 1 places, like $2C4. Koei's games fill planes of 32 by 64 with $8000. It leaves what $2C4 leaves, with D5 for D3: **seen in Sega's BIOS**, in Sega Classics Arcade Collection and Panic! |
//!   | $2D0, $2D4 | Sends D2 words from D1 to D0's place with DMA, and $2D4 from word RAM (starting at D1 + 2 and writing the first two words at D1 directly to VDP_DATA afterwards, with auto-increment 2 before and register 15 restored). $2D0 sets D0 \|= $40000080 (ensuring the VRAM write bit for callers like Arcus I, II, III that pass $38000003), D1 = swap(D1 >> 1), D3 = (96xx << 16) \| 97xx and A6 = $00C00004; $2D4 sets D0 \|= $40000000 (ensuring the VRAM write bit for callers like Dune (USA)/(Europe) that pass $1F400000 so the direct first-two-words write targets VRAM instead of issuing a VRAM read), D1 = swap((src + 2) >> 1), D3 = (96xx << 16) \| 97xx and A6 = $00C00004: **seen in Sega's BIOS**, watched where it meets the game, in Arcus I, II, III (Japan), Arslan Senki (Japan), Dark Wizard (USA), Dune (USA)/(Europe), Panic! (USA), Shin Megami Tensei (Japan) and The Space Adventure - Cobra (USA) |
//!   | $2D8, $2DC | The picture is shown, or not. Keio Flying Squadron sends data between them |
//!   | $2E4 | Takes colours from A1 to $FFFB80 on, for $2E8: the first word has how many there are less one, and the colours come after it. Keio Flying Squadron's 64 and 32 colours and Heavy Nova's 2 fit that. Its upper byte is where the first one goes, in bytes: **seen in Sega's BIOS**, watched where it meets the game, in Alshark (Japan), whose 02 00 0EEE goes to $FFFB82. After it, A1 is just after the colours and D0 is $0000FFFF, also seen there |
//!   | $2E8 | When $FFFE29 is not 0, clears it and DMAs the 64 colours ($40 words) from $FFFB80 to CRAM $0000 while holding the Z80 bus, then writes the first colour directly to CRAM $0000, leaving D4.w = (VDP_COPY + 2) \| $10 and A4 = $00C00004: **seen in Sega's BIOS**, watched where it meets the game, in Battle Fantasy (Japan), Dark Wizard (USA), Dynamic Country Club (Japan) and Nostalgia 1907 (Japan) |
//!   | $2F0 | Unpacks tiles from A1 to A2. The format is Nemesis, from the written description on segaretro.org ("Nemesis compression", revision 1172198). **That this call is that format is from one game,** Dark Wizard (USA): its menu was black, and now has its pictures, frames and text, and its intro has pictures too. Blocks of wrong tiles that stayed on its menu were sprites from before it, which $2A0 clears. These are not on the page, and others that were tried have wrong pictures: the row before in XOR mode is as it was written, and 0 before the first one, and a run can go on in the next row. That the bits above a code do not count is a guess. Our own: all registers are kept, the codes go to a tree on the stack (up to 320 bytes are used, and at most 176 for the files in the runs of Dark Wizard that were looked at), and nothing is written when there are too many for it, when one has 0 or more than 8 bits, or when their list has more than 512 colours and codes. Our code is slow: 947 tiles of that game take 280 pictures, so about 4.7 seconds, with its interrupts |
//!   | $2F4 | Runs D0 + 1 object slots from A0 (stride D1.w) and builds their VDP sprite attribute table entries at A1: each active object (`0(%a0) != 0`) calls the routine at `($FFFE34) + (0(%a0) & $7FFC)` with A0 pointing to the object, then if `0(%a0) != 0`, bit 1 of `2(%a0)` is clear (not hidden) and `4(%a0) != 0`, emits `byte 0 + 1` sprites from the 6-byte piece list at `4(%a0) + 2` (signed Y offset added to `0x0C(%a0)`, VDP size, tile/attr added to `0x18(%a0)`, signed X offset at byte 4 or byte 5 when bit 11 of `0x18(%a0)` is set), clipping X outside `$0041..$01BF` and capping at 80 sprites. Terminates the link chain, stores end pointer at `$FFFE30` and next link at `$FFFE38`, and leaves D0.w = `$FFFF`, D2 = last Y, D3 = last X, D4 = last X - `$41`, D6 = next link, A0 past the last object, A1 past the last piece list, A2 = sprite end pointer, and Z set: **seen in Sega's BIOS**, watched where it meets the game, in WonderMega Collection (Japan) (Rev 2) (524 of 550 calls byte-identical; 0 RAM/register diffs) |
//!   | $2EC | Unpacks tiles in the same format as $2F0, from A1 to the VDP's data port, where the game set the address. Each row goes there as a long. **This is from one game,** Dark Wizard (USA), and from what it passes and does before each call: it writes a command to write VRAM to $C00004 (such as $40000000, $62E00001 and $50000003), A5 is $C00004, and A1 has data with first words such as $0194 and $8050, as for $2F0. A2 was 0 or $FFB000, so it is not where they go. What D0 to D2 mean, if anything, is not known: they changed as the game's own counters would, and are not used. This does not write the VDP's control port. Our own: all registers are kept, and it uses the code of $2F0, which only differs in where each row goes |
//!   | $330 | Unpacks a map of tiles from A1 to A2, and adds the tile in D0 to each. The format is Enigma, from the written description on segaretro.org ("Enigma compression", revision 375031). **That this call is that format is from the same game** and pictures. Without the tile in D0, its portrait and a window are wrong. They also are when the incremental word starts again in each entry, so it goes on, which the page does not say. That the flags and a value of more than 11 bits are put together with OR is a guess: adding them, or only 11 bits, gives the same menu. Our own: all registers are kept, up to 56 bytes of the stack are used, a 32-bit word-refilled bit buffer keeps speed near Sega's BIOS so Dark Wizard does not hit extra V-blank interrupts, and a map without an end stops after 64 KB, at the end of an entry |
//!   | $334 | Draws D1 + 1 by D2 + 1 sequential tiles starting at D3, down each column then across (stepping by rows = D2.w + 1 across a row), with the same row stride as $2C4. Leaves D0 at the row after the last, D2.w = $FFFF, D3.w = start + rows, D5.w = start + rows - 1 + cols * rows, D6.w = rows, and A5 at the VDP's data port: **seen in Sega's BIOS**, watched where it meets the game, in F1 Circus CD (Japan) |
//!   | $338 | No-op in Formula One World Championship - Beyond the Limit (USA/Europe) and Heavenly Symphony (Japan): watched inside `$308` V-blank across 600 frames under Sega's BIOS with zero port, RAM, VRAM, CRAM, VSRAM, VDP or register differences against `rts` |
//!   | $33C | Advances the 16-bit PRNG at $FFFE2A (`muls.w #13849; add.w #23861`) and returns the result in D0 (with the signed product's upper word in D0's upper half): **seen in Sega's BIOS**, watched where it meets the game, in Arcus I, II, III (Japan) |
//!   | $344 | Exchanges the two CPUs' 16 bytes, and sends level 2 as $360 does. Sets bit 0 ("main ready") on the game's flag ($A1200E) without clearing bit 1, and clears bit 1 of its copy ($FFFDDE), preserving D0 if no exchange happens. When the sub CPU runs and bit 0 of its flag ($A1200F) is set, it sets bit 1 of the copy, toggles its bit 0, waits for bit 1 of $A1200F to match, copies $A1200F to $FFFDDF, moves the 16 bytes at $FFFDE0 to $A12010 (clearing them) and $A12020 to $FFFDF0, leaving D0 = $0000FFFF, A4 = $00A12030, A5 = $00A12001 and A6 = $FFFFFE00 (or A4 = $00A1200F, A5 = $00A12001, A6 = $FFFFFDDE when skipped). Level 2 comes after that, also without an exchange, and then bit 1 of $A1200E is set: **seen in Sega's BIOS**, watched where it meets the game, in Lords of Thunder (USA) (which diverged when bit 0 of $A1200E stayed 0 after $340), F1 Circus CD (Japan) and all 6 Final Fight CD discs |
//!   | $308 | Waits until $FFFE26 is 0, and makes it 3 before. Bit 0 is for Wakusei Woodstock: without it, its characters are not there until its menu is opened, and then stay in the wrong places. A player saw that. Other values without it, such as 2, 6, 10 and $82, show the same wrong pictures, and 1, 3 and $FF do not. Bit 1 is for the games below. 26 games call it up to 2,125 times a picture when it does nothing, and all 28 that call it read $FFFE26, mostly to clear it. Each of its bits was tried in eight games: with bit 1, Quiz Scramble Special and Sing!! go on, and so does Formula One's title when Start is pressed, and no other bit did that. 3 is as good as 2 in 150 discs |
//!   | $30C | DMAs the 80-sprite attribute table ($0140 words) from RAM $FFF900 to VRAM $B800 while holding the Z80 bus, then writes the first word of $FFF900 to VRAM $B800, leaving D4.w = (VDP_COPY + 2) \| $10 and A4 = $00C00004: **seen in Sega's BIOS**, watched where it meets the game, in Panic! (USA), Switch (Japan) and WonderMega Collection (Japan) |
//!   | $350, $35C, $358 | Gives the sub CPU a command: D0 is its number and D1 a word for it, in the first, second and fourth of the four at $FFFDE0. $344 sends them, and then they are 0. The first is for $5F22: Final Fight gives $350 numbers of it (3, $19 with a track, and 4). The others are for the game's program, and their numbers are places in its tables. All four places were tried for $35C, and only the second starts Lords of Thunder, Formula One, Panic! and others. Only the fourth for $358 gives Panic! its sound. That the third is $354's would fit, but no game was seen to call it |
//!   | $310 | Copies D0 bytes (rounded down to 4-byte longwords) from A0 to A1, then jumps to A2, leaving D0 = ((D0 >> 2) << 16) \| $FFFF, D1.w = $FFFF, A0 and A1 advanced by D0 & ~3, and CCR = 0: **seen in Sega's BIOS**, watched where it meets the game, in F1 Circus CD (Japan, D0 = $5000), Sega Classics Arcade Collection (D0 = $40) and WonderMega Collection (Japan, D0 = $42 -> copies $40 bytes). Going on at A1 stops or does nothing |
//!   | $314 | Sets the line interrupt handler to A1 directly in $A12006 (its low word, in main RAM), writes A1 to $FFFD0E too, and turns it on in VDP register 0 and its copy, keeping all registers: **seen in Sega's BIOS**, watched where it meets the game, in all 7 discs that call it (Dune, MegaRace, The Space Adventure - Cobra) |
//!   | $318 | Turns the line interrupt off in VDP register 0 and its copy ($FFFDB5 bit 4), keeping all registers: **seen in Sega's BIOS**, watched where it meets the game, in all 7 discs that call it (Alshark, F1 Circus CD, Formula One, Heavenly Symphony, Mary Shelley's Frankenstein) |
//!   | $31C | Writes a string of ASCII bytes from A1 to the tilemap starting at VDP command D0: $00 advances D0 to the next row (stride from VDP register 16), and a negative byte ($FF) ends it. Clears D1.w (keeping its upper half), leaves D0 at the last row, D2 = terminating byte, A1 after the terminator, A5 = $00C00000 and A6 = $00C00004: **seen in Sega's BIOS**, watched where it meets the game, in Heavy Nova (Japan) (69 calls) |
//!   | $324, $328 | Loads a 96-character 8x8 1bpp ASCII font ($20..$7F, 3,072 bytes of 4bpp tiles) to VRAM: $324 writes to VDP command D0 using the 4-byte 2-pixel colour lookup table in D1 (byte 3 = 00, byte 2 = 01, byte 1 = 10, byte 0 = 11), seen in F1 Circus CD (Japan); $328 sets D0 = $44000000 (VRAM $0400) and D1 = $00011011 (colour 1 on 0) and calls $324, seen in Heavy Nova (Japan) and The Ninja Warriors (Japan). The glyphs themselves are our own original 8x8 bitmaps |
//!   | $36C | Draws D1 + 1 by D2 + 1 sequential tiles starting at D3, across each row then down, with the same row stride as $2C4. Leaves D0 at the row after the last, D3 at the tile after the last, $FFFF in the low words of D2 and D5, and A5 at the VDP's data port: **seen in Sega's BIOS**, watched where it meets the game, in Egawa Suguru no Super League CD (Japan) |
//!   | $374 | VRAM-to-VRAM DMA copy: D0 is the destination command, D1.w the VRAM source address and D2.w the byte count. Sets auto-increment 1, runs DMA copy ($97C0, D0 \|= $C0), waits for DMA busy to clear and restores VDP registers 1 and 15, leaving D0 \|= $C0, D3 = ($9600 \| hi(D1)) << 16 \| VDP status and A6 = $00C00004: **seen in Sega's BIOS**, watched where it meets the game, in Nobunaga no Yabou - Haouden (Japan) (168 calls) |
//!   | $378 | Puts a CD command in slot 0 ($FFFDE0-$FFFDE3) from a command number in D0.w and, for those that take one, a word in D1.w, leaving the command in D3 (a word for no-argument commands, or (cmd << 16) \| D1.w) and D0.w at $00FF for track commands ($16/$18/$50) or $0000 for the others (keeping D0's upper word): **seen in Sega's BIOS**, watched where it meets the game, in 18 discs ($02 -> $02 in F1 Circus CD, $04 -> $03 in Panic!/Ranma 1/2/Switch, $06 -> $04 in Quiz Scramble Special/Switch, $16 -> $12 in F1 Circus CD/Formula One, $18 -> $13 in Alshark/Panic!/Sega Classics/Sing!!/Switch/WonderMega, $30 -> $85 and $32 -> $86 in Ranma 1/2, $50 -> $19 in Ranma 1/2/Switch). Other D0.w numbers were not seen in 566 discs and do nothing |
//!   | $394 | Processes a 0-terminated list at A1 of word-RAM-to-VDP DMA transfers: each entry is length in words (2 bytes), destination VDP command (4 bytes) and word RAM source address (4 bytes). Starts DMA at src + 2 and writes the first two words at src directly to VDP_DATA afterwards, leaving A1 after the 0 word, D0 at the last destination command, D1 = swap((src + 2) >> 1), D2.w = 0, D3 = (96xx << 16) \| 97xx and A6 = $00C00004: **seen in Sega's BIOS**, watched where it meets the game, in Ishii Hisaichi no Daiseikai (Japan), Sega Classics Arcade Collection (USA) and WonderMega Collection (Japan) |
//!   | $390, $38C | A fade from black. $390 sets the first colour byte offset ($FFFE46), how many there are less one ($FFFE47), how dark they are ($FFFE48, 14 at first) and where the colours are ($FFFE4A), from A1, leaving A1 pointing at the colours (A1 + 2): **seen in Sega's BIOS**, watched where it meets the game, in Alshark (Japan), F1 Circus CD (Japan) and WonderMega Collection (Japan). $38C takes how dark they are from each part of each colour starting at byte offset $FFFE46 (matching WonderMega Collection's $20 -> $FFFBA0), not below 0, and decreases $FFFE48 by 2 down to 0 without going negative |
//!   | $388 | A step of a fade to black of those colours. Z is set when all of them are black: F1 Circus calls it until then, and goes wrong with the opposite |
//!
//!   The others from $280 on do nothing, but for these three. $368 makes A1
//!   the handler of its level 6: with it as a subroutine of ours, 14 of 15 games stop, and with it as
//!   the handler, none does. $360 (Vay) and $344 (Final Fight) send level 2 to the sub CPU, as their
//!   own handlers call one of them at each picture.
//! - The console's flag ($A1200E) is $80 when a game starts, matching Sega's US, JP and EU BIOSes at `$364` entry
//!   (watched where Sega's BIOS meets the game in Dark Wizard (USA/Japan) and Final Fight CD (Europe)). It must be
//!   non-zero at start (Psychic Detective's sub CPU waits until its console clears it), while lower bits are taken
//!   as orders by games (AX-101 stops with 2, 3, $40 and $FF; Cosmic Fantasy Stories with 4 and $C; Jurassic Park
//!   with 8; Final Fight with $10; and Dark Wizard (Japan) deadlocked during its 185-frame JP `$364` wait when bit 5
//!   was set with $20). The console's program starts after the sub CPU's, as Formula One's looks at word RAM at once.
//!   50 rounds of DBRA are not enough for that, and 100 to 20,000 are. 1,000 is our own.
//! - $1A4 has the BIOS's last address. Death Bringer adds up all words from $200 to there, and with 0 that does not end
//!   soon. $1FFFF is our own.
//! - The console's first vector, its stack, is $FFFFFD00 and not $00FFFD00. Both are the same place, but the word at $0 is
//!   then negative. All three releases of Microcosm follow a pointer that is 0, and read a list there. With $8000 or $FFFF
//!   at $0 they go on, and with $00FF, $7FFF they stop with an exception. A negative word at $6 or $C does the same in
//!   the American one, so that it is the one at $0 is our own.
//! - The sub CPU cannot write below $5400, as Pitfall reads a sector that it does not want to address 0. How
//!   much is protected is our own: it ends where our variables start.
//! - The sub CPU's $1F0 is the region's letter. Ishii Hisaichi no Daiseikai stops without its J. That the others are U
//!   and E is a guess.
//! - The sub CPU's $634 goes to the handler of level 5. Flashback's own handler goes on to that place, also
//!   when our handler is somewhere else. It also waits for a level 5 after it has read all of its sectors, so the
//!   decoder still decodes then and does not write, which is our own.
//! - A call of $5F0A sets the four jumps at A0 from the program whose header is at A1, as is done for the first one. Dark Wizard
//!   does this with its second program. With the table itself in A1, it stops. **D0 is 0 after it:** Dark Wizard (USA) calls the
//!   new program's first entry right after, without setting D0, and that entry takes D0 as a command from 0 to 4. With what
//!   was in D0 before ($4E75), it stopped with CHK when a game was started. With 0 it goes on to its story and map, and with
//!   1, 2, 3 or 4 it stays black. Whether a real one gives 0 on purpose is not known. Our own: the other registers are kept
//! - Games also call $FFFDA8 (Android Assault) and $FFFDAE as subroutines, so both end with RTS.
//!   $FFFDAE manages saves in the 128 KB backup RAM cartridge ($400001 size byte, $600001 odd-byte
//!   RAM, $700001 write enable) with the same command numbers (D0 = 0..8) and file layout as $5F16
//!   (`sub.s`), using 32-bit offsets for 2,048 blocks of 64 bytes (2,045 free when formatted, matching
//!   `backup::formatted()`). Watched where Sega's BIOS meets the game in Aoki Ookami, Dynamic Country
//!   Club, Lunar: The Silver Star, Shin Megami Tensei, Shining Force CD, Urusei Yatsura and Wing
//!   Commander: D0 = 0 copies `"SEGA_CD_ROM\0"` (12 bytes) to (A1) and returns D0 = size byte ($04)
//!   and D1 = 12 with carry clear (or D1 = 1 and carry set if unformatted, D1 = 0 if none); D0 = 1
//!   copies `"SEGA_CD_ROM\0"` to (A1), caches free blocks x4 at $FFFEDE..$FFFEE5 and returns D0.w =
//!   free blocks and D1.w = file count with X set and C clear (Sonic CD and Yumimi Mix save SR right
//!   after D0 = 1); D0 = 2..6 and 8 search, read, write, delete, format and verify;
//!   D0 = 7 lists matching entries (pattern at A0 with `*`/`?`, D1 = skip << 16 | max) into A1 and
//!   returns D0.w = 0 and D1 = (remaining << 16) | matched (or D0.w = $FFFF with carry set if full).
//!   Without a cartridge attached (watched in Lunar: The Silver Star, Lunar: Eternal Blue, Snatcher,
//!   Dynamic Country Club, Egawa Suguru, Pro Yakyuu Super League CD and Seima Densetsu 3x3 Eyes):
//!   D0 = 1 returns D0.l = $0000FFFF and D1.w = $FFFF with C = 1, Z = 0; D0 = 7 returns D0.w = 0 and
//!   D1 = (max << 16) | 0 with C = 0, Z = 0; other failing calls clear D0.w and D1.w with C = 1, Z = 0.
//!   (Previously $FFFDAE returned carry set and D1 = 0 to report no cartridge.)
//! - The drive's state is at the sub CPU's $5E80, where the stack ends, and games also read it there without asking
//!   for its place. The Ninja Warriors starts music, and then waits for the byte at $5E80: of all 256 values, only 1 lets it
//!   go on, which is what the state's first byte is while music plays. Night Striker, Illusion City and Sonic CD read it too.
//!   $5E91 is then the state's byte 17. Lunar: The Silver Star reads the disc's last track there, as a plain number. It plays
//!   no track after it, and then waits for music for ever. With 14 there, its track 15 does not play, and with 52 it
//!   does. That it is the last track is the simplest reading of that. That the first track in byte 16 is a
//!   plain number too is a guess.
//! - After our code, the ROM has $FF up to $1FFFF. The Terminator reads a long at $1C800 before it copies its first
//!   level. With 0 in both words, as we had, it stops with an exception, and with $0001 and 0 too. With 0 in the second
//!   word, the 515 other values that were tried for the first one do not stop it, and $0001 with $FFFF does not either.
//!   $FF is our own.
//! - A sector that just came can only be taken after the next level 4. Radical Rex's own level 5 handler calls
//!   ours first, and then took the one that its main program waited for. Others take sectors in theirs, so
//!   level 5 has to come. That it is level 4 is our own.
//! - The security code of Japanese discs writes to the sub CPU's memory at $528. Nothing of ours is
//!   there, and what it is for is not known.
//! - While data is read, the state is 8 until the first sector that was asked for waits, also when the drive plays
//!   before that. Starblade calls $8A when it is 1. Without a sector, it asks for the same one again, and that
//!   starts its search again, so its logo stopped for good. Saying 8 for 6, 8 or 16 of the drive's clocks at least, and not
//!   3, also let it go on, and 4, 5, 12 and 32 did not. So it is no time that counts. What a real one says until then was not measured.
//! - Each read turns level 5 on again, as SoulStar and Radical Rex have it off.
//! - Games call $5F22 with a number in D0's low byte (Dracula Unleashed and Sherlock Holmes load
//!   $81 with `moveq`, leaving $FFFFFF81), and may call it from 68000 user mode (`SR` bit 13 = 0,
//!   watched at Sega's BIOS boundary in Radical Rex (USA) calling `$85` when pausing in Stage 1), so
//!   `$5F22` handlers guard interrupt masking with a supervisor check (and lock-free `volume_busy`
//!   for `$85`/`$86`) rather than executing privileged `move to SR` in user mode. These are known,
//!   and others do nothing and clear carry:
//!
//!   | D0 | What it does |
//!   |---|---|
//!   | $00 | Initializes the drive and re-reads the table of contents like $10 (watched at Sega's BIOS boundary in Flashback - The Quest for Identity) |
//!   | $02 | What plays or is read ends, and the drive's state is 0 until something else is asked for, but for a pause. Spider-Man and Lethal Enforcers call it in each picture while the state is 5. The drive is only paused, which is our own: two versions of Lethal Enforcers II do not go on when it is stopped |
//!   | $03, $04 | Pauses and resumes CD-DA audio playback; ignored (with carry clear) when a `$17`/`$20` data read is active (`reading != 0` or `must_find != 0`) so `$03` does not pause an active read and deadlock `$8A` (watched at Sega's BIOS boundary in Final Fight CD (USA/Japan/Europe)). Music still ends as it would |
//!   | $08, $09 | The same here. Dragon's Lair calls them when a player pauses it and goes on, and waits for the drive to play. Lunar: Eternal Blue waits for a pause after $08 |
//!   | $10 | Reads the table of contents. Ours is read before the game starts, and this says for 12 of the drive's clocks that it is being read |
//!   | $11, $12, $13 | Plays the track that A0 points to. That $12 stops at its end, $13 plays it again, and $11 plays on is a guess, from which tracks games choose and how often |
//!   | $14 | Plays from the time that A0 points to: minutes, seconds and sectors as two digits each, with the disc's first two seconds. Night Striker gives the start of its second track so (1:32:35), and waits for the drive to play when a game starts. That it plays on after that track, as $11 does, is a guess |
//!   | $15 | Goes to that track, and pauses. Heart of the Alien waits for that and then plays it with $11 |
//!   | $17 | Reads on from the sector that A0 points to. While the drive plays a read of this kind, and that sector waits or comes in less than the 7 + 6 clocks that a seek takes in mdemu, the read goes on from it without a seek, and those that wait before it go. Starblade asks for the next sector at once after it took one, which can only be taken after the next level 4. It then asks for that sector again with $17, and each seek made it wait 11 pictures, about four times a second. This is our own. A paused drive is sent there, as Bouncers pauses it with $08 before such a read |
//!   | $18 | Goes to the sector that A0 points to, and pauses. 3 Ninjas Kick Back reads from a sector with $20 after it, and BC Racers calls it with many sectors. That it pauses is a guess |
//!   | $19 | Goes to a track as $15 does: all four games that were looked at then call $04. Arcus then has its music. What is different from $15 is not known |
//!   | $20 | The same as $17, for as many sectors as the next long says |
//!   | $80 | Sets carry while the drive does not have the last command |
//!   | $81 | A0 points to the drive's state: 0 is stopped, 1 plays, 5 is paused and 8 looks for a place. It is 8 as soon as a call sends the drive somewhere, and not only when the drive says it: Robo Aleste calls $04 when it is 5 after $19, and that came too early for the drive. Its upper four bits are 2 while the contents are read. Each was found with all 256 values (and others can be right too), but for 0. Byte 1 is the same for data: 8 while the drive looks for it, as soon as a call asks for that, and 1 while it plays it. It is 0 for music and when the drive is paused or stopped. The Terminator's console has its sub CPU wait for 8, and that one sets a flag for 8 and clears it for 1. Of all 256 values at all times, only 1 starts Ground Zero Texas. After $18 it is 5, also when the drive is paused, until something else is asked for: of all 256 values, only 5 starts Third World War. It, its Japanese version, Battle Fantasy and Revengers of Vengeance wait for it. 5 only when it is paused stops Earnest Evans. With 1 at all times, Snatcher and Fresh Cleaner stop. With 1 also when it is paused, Snatcher does, and with 1 only while it plays, Cadillacs and Dinosaurs and Loadstar do not start. From 8 on is the time on the disc, and from 12 on the one in the track: minutes, seconds and sectors, with two digits in each byte. Willy Beamish reads the second again and again, and went on when it was there. Lunar: The Silver Star reads bytes 7 and 14 so, and went on too. Both are 0 from when the drive is sent somewhere until they are new: Final Fight's intro takes the time in the track at once, and the one of before was too late for all of it. Byte 7 is the track for music, when the drive says it, and 0 for data. Tenkafubu waits until it is 2, the track that it went to. Lunar: The Silver Star waits until it is 0 after it has read data, and is black with the data's track (1) there, and with 12 other values. It is a plain number: the Japanese one goes to track 51, waits for 51 there, and stays at its first screen with two digits. Bytes 28 to 31 are the time and mode of the last sector that a game took, from $8D on: Pitfall and Radical Rex read them. From $8B on, Midnight Raiders (USA) is black. Which of the two times comes first is a guess. So are the first and last track at 16 and 17, the disc's end from 20 on, and the most that the volume can be at 24. The volume is at 26: Wild Woody fades to $200 again and again while that is not there. The rest is not known |
//!   | $82 | Writes the table of contents from 4-byte entries at A0 (BCD min, BCD sec, BCD frame with bit 7 = data track, track number; terminated by 0, up to 99 tracks) so subsequent $83 calls return them. Watched at Sega's BIOS boundary in Links - The Challenge of Golf (USA) and Dungeon Explorer (USA) |
//!   | $83 | Where the track in D1 starts, and whether it has data. When there is none, D0 is 0: Ecco and Mickey Mania ask for one after another until then, and stop one after their last. Carry is set too, which is a guess. **How the rest comes back, in D0 and D1, is a guess** |
//!   | $84 | Sets the drive's pause-to-standby timeout in D1.w (129 discs, e.g. AH3 - Thunderstrike passes $7080). Watched at Sega's BIOS boundary: no I/O writes, returns with carry clear; our virtual drive stays paused rather than spinning down |
//!   | $85 | D1 is the music's volume, up to $400. With its highest bit, it is the most that the volume can be, which is a guess: Batman Returns has only that one |
//!   | $86 | The volume goes to the upper half of D1, by the lower half each 75th of a second, which is a guess |
//!   | $87, $88 | Resets the CDC (`IFCTRL` $38/$3A, `RESET`, `WA`/`PT` 0), clears the waiting queue, enables level 5 and starts decoding (`CTRL0` $A4 when reading or $A0 otherwise, `CTRL1` $F8) without seeking the drive. Watched at Sega's BIOS boundary in Dracula Unleashed ($87), Bouncers ($88) and Adventures of Willy Beamish ($88) |
//!   | $89 | Stops the decoder, and forgets its sectors |
//!   | $90 | Disables the subcode interrupt (clears bit 6 of `$FF8033`), leaving D0.b = `$40` and carry clear. Watched at Sega's BIOS boundary in Starblade (USA) |
//!   | $93 | Returns P/Q subcode pointer `A1 = $5E8C` (`status_block + 12`) with carry clear. Watched at Sega's BIOS boundary in Wing Commander (USA) and Yumimi Mix (Japan) |
//!   | $95 | No-op in Sega's US and EU BIOS (watched at the boundary in Dracula Unleashed: 0 BIOS data reads, 0 I/O or memory writes, flags unchanged) |
//!   | $96 | Sets `D0.b = $58`, `D1.w = (D1.w & $0F) << 2` (keeping D1's upper word), and CCR = `$09` (N=1, C=1) with no hardware I/O writes. Watched at Sega's BIOS boundary across US, EU and JP BIOSes in 3 Ninjas Kick Back, Dracula Unleashed, Ecco the Dolphin, Iron Helix and Radical Rex (132 discs call it) |
//!   | $8A | Sets carry when no sector waits. Or D0 is 0: Dark Wizard goes on with any value without bits 3 and 7 that was tried, and not with two that have them |
//!   | $8B | Takes one, and starts to send it where the decoder's mode says. Its time and mode come back in D0. DMA does not have them, and a CPU reads them first: Keio Flying Squadron and Lunar: Eternal Blue read 1,026 words themselves. A second `$8B` before `$8D` (or two level 4 ticks) returns carry set without discarding the next buffered sector (Mighty Mighty Missile and Sonic MegaMix loop on `$8B` until carry is set); Earthworm Jim calls this again on later ticks without `$8D` until it has the one that it wants |
//!   | $8C | Reads it: those four bytes to A1, and 2,048 to A0, and both go on |
//!   | $8D | Ends that. With DMA, this waits until all of it was sent: Night Trap says so before that |
//!
//! - Games call $5F16 for saves, with a number in D0. Names have 11 characters. Others do nothing:
//!
//!   | D0 | What it does |
//!   |---|---|
//!   | 0 | Carry is set when the memory is not formatted. When it was set in an experiment, 13 of 91 games called 6, and many others did not go on with their saves. Popful Mail also wants more than 0 in D0, and goes wrong without that: 1, $7D and $2000 were all right. That it is how many KB there are is a guess, and so is what 12 bytes at A1 are for, which are left as they are |
//!   | 1 | D0 is how many blocks are free: with 99, Shining Force CD asks for 100, and with 100 it starts. That D1 is how many files there are is a guess |
//!   | 2 | Looks for the name at A0. Carry is set when there is none, and Shining Force then looks for the next one. That D0 is its blocks is a guess |
//!   | 3 | Loads the file with the name at A0 to A1 |
//!   | 4 | Saves from A1. At A0 are a name, a flag and a word with the blocks. Nothing changes when there is no room |
//!   | 5 | Deletes the file with the name at A0, which is a guess: no game was seen to do it |
//!   | 6 | Formats the memory. Five of those 13 games called 0 again right after it |
//!   | 7 | Lists matching entries (pattern at A0 with `*`/`?`, D1 = skip << 16 \| max) into A1 as 16-byte entries (name, flag, blocks, 0) and returns D0.w = 0 and D1 = (remaining << 16) \| matched, or D0.w = $FFFF with carry set if full. Seen in 20 discs (Third World War, Shin Megami Tensei, Panic!, Switch, Egawa Suguru, Make My Video, etc.); interface matches $FFFDAE D0 = 7 |
//!   | 8 | Sets carry when the file is not the same as at A1. Shining Force does this after each save |
//!
//!   A block of a file with a flag has 32 bytes: Shining Force saves 99 from $D858, and its next data is
//!   at $E4B8, which is 99 times 32 after that. That it has 64 without a flag is a guess. How files are
//!   kept is our own (`sub.s`), so **saves from other emulators and consoles cannot be used**. Only
//!   the console's own memory is, and not the cartridge.
//! - The drive reads one more sector after a new command. It can be the one that a game wants, and
//!   the next one then comes about ten pictures later. Silpheed calls that a read error. So blocks
//!   do not count until the drive has the command and has read that one more.
//! - A call of $5F10 waits for the next level 2. **That is a guess** from where 44 discs call it, and
//!   so is what waits for a sector that there is no room for: the drive goes back to it.
//! - The console's program starts at $FFFF0000, and not $00FF0000, which is the same place: The Terminator
//!   clears its memory up to an address that it compares with one of its own. With $00FF0000 that never ends, and
//!   its table of jumps is cleared. No other disc of 197 changed with it.
//! - The sub CPU's program is loaded in whole 2048-byte (`$800`) sectors from the start of its sector on.
//!   The Space Adventure Cobra's header has `$1200`, and its program (which starts with `MAIN`) is at `$1000`.
//!   Mighty Mighty Missile's header has `$44 = $61A` while its read table sits at `$6628` inside the same
//!   2048-byte sector, so the copy length is rounded up to a multiple of `$800` (clamped to the 16-sector
//!   boot buffer).
//! - **A difference between regions:** on a Japanese console, $364 takes more than 180 pictures. The sub CPU of
//!   Daihoushinden counts 180 of level 2 before it does anything, while its console's handler only
//!   returns. So they come during $364, which the security code calls. Jangou World Cup and Wakusei Woodstock go on
//!   with it too. On American and European discs, a wait stops Robo Aleste and others, so there is none. Of 181, 185, 190
//!   and more, up to 600, each is enough for Daihoushinden and Wakusei. 185 is our own. **It ends when the sub
//!   CPU calls $5F22, which is our own too:** our drive is faster than a real one, and Sengoku Denshou and Dungeon
//!   Master II, which read at once, would be ahead of the console.
//! - The game's level 2 comes about 200 cycles after ours, which is our own: Earnest Evans' sub CPU
//!   clears its answer very soon, and its console can miss that while it is still in its handler.
//!   From 100 to 800 cycles are all right. How long a real one takes is not known.
//! - $2A8 clears VSRAM: $40000010 to the VDP's control port, and 40 words of 0. D0 is that command after it, with
//!   only Z set: **seen in Sega's BIOS**, watched where it meets the game, in Shin Megami Tensei (Japan).
//! - $340 clears the console's flag and its eight words for the sub CPU ($A1200E, then $A12010 to $A1201E), and
//!   gives back D0 = 0 with Z set and A6 = $FFFFFDF0: **seen in Sega's BIOS**, watched where it meets the game,
//!   in all 14 discs that call it, such as Final Fight CD. $344, $360 and the picture interrupt set bit 0 of
//!   $A12000 on what is read there, as Sega's writes $81 where bit 7 reads as 1.
//! - **Not known:** what $2F4 and the remaining places from $280 on are for. All of them come back at once. The
//!   security code of all 36 games calls $364.
//!
//! Nothing here is from a BIOS, a disassembly of one, or its maker's manual, and nothing is from the
//! discs' security code: only its length, its calls, and where the processor is were seen. A
//! real Mega CD looks for that code, and this one does not.

/// From the console's address 0 on.
const CODE: &[u8] = include_bytes!("boot/boot.bin");

/// Where the sub CPU's code is in [`CODE`], after the console's, as `boot/main.s` has it.
const SUB_CODE: u32 = 0x4000;

/// Which code this is (its FNV-1a hash). A state has it, as a copy of the sub CPU's part is in its
/// memory, and the console's memory has places in the other part. With other code, neither is right.
pub const ID: u64 = {
    let (mut hash, mut at) = (0xCBF2_9CE4_8422_2325_u64, 0);
    while at < CODE.len() {
        hash = (hash ^ CODE[at] as u64).wrapping_mul(0x100_0000_01B3);
        at += 1;
    }
    hash
};

/// The word at this address, which is even. After the code, all bits are set, as in a ROM where nothing
/// was written.
pub fn read(address: u32) -> u16 {
    let byte = |at: usize| CODE.get(at).copied().unwrap_or(0xFF);
    u16::from_be_bytes([byte(address as usize), byte(address as usize + 1)])
}

/// Which exception a processor of a Mega CD stopped with, when it is at this place and a game has no
/// handler for it: ours is then a loop at a place of its own. The processors' tables have
/// where these are.
pub fn exception_at(pc: u32, sub_cpu: bool) -> Option<u8> {
    let table = if sub_cpu { SUB_CODE } else { 0 };
    let word = |at: u32| u32::from(read(table + at));
    // Both tables have the place of exception 12
    let first = (word(48) << 16 | word(50)) - 2 * 12;
    let number = pc.checked_sub(first)? / 2;
    (pc.is_multiple_of(2) && number < 64).then_some(number as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_exception_has_a_place_where_it_stops() {
        for (sub_cpu, code) in [(false, 0), (true, SUB_CODE)] {
            let places: Vec<u32> =
                (0..0x6000).step_by(2).filter(|&pc| exception_at(pc, sub_cpu).is_some()).collect();
            assert_eq!(places.len(), 64);
            for (number, &pc) in places.iter().enumerate() {
                assert_eq!(exception_at(pc, sub_cpu), Some(number as u8));
                assert_eq!(exception_at(pc + 1, sub_cpu), None);
                // BRA to itself
                assert_eq!(read(code + pc), 0x60FE, "{number}");
            }
        }
    }

    #[test]
    fn the_stack_vector_is_negative_and_at_the_usual_place() {
        // Microcosm reads a list at 0, and goes on with a word there that is negative
        assert!(read(0) & 0x8000 != 0);
        let stack = u32::from(read(0)) << 16 | u32::from(read(2));
        assert_eq!(stack & 0xFF_FFFF, 0xFF_FD00);
    }

    #[test]
    fn after_the_code_all_bits_are_set() {
        // The Terminator reads a long at $1C800, and stops when it is 0
        assert!(CODE.len() < 0x1_C800 && CODE.len().is_multiple_of(2));
        for address in [CODE.len() as u32, 0x1_C800, 0x1_FFFE] {
            assert_eq!(read(address), 0xFFFF);
        }
    }

    #[test]
    fn nothing_of_ours_is_where_discs_write_in_the_sub_cpus_memory() {
        // After its vectors, it has nothing up to $1000 of its memory
        let sub = &CODE[SUB_CODE as usize..];
        assert_eq!(sub[..8], [0, 0, 0x5E, 0x80, 0, 0, 0x10, 0]);
        // But for the jump to level 5's handler, which is far from $528
        let empty = |at: std::ops::Range<usize>| sub[at].iter().all(|&byte| byte == 0);
        assert!(empty(0x100..0x634) && empty(0x638..0x1000));
        let jump = [0x634, 0x636].map(|at| u16::from_be_bytes([sub[at], sub[at + 1]]));
        assert_eq!(jump[0], 0x6000);
        assert!((0x1000..0x5400).contains(&(0x636 + usize::from(jump[1]))));
        assert!(sub[0x1000..][..16].iter().any(|&byte| byte != 0));
    }
}
