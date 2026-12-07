# Features

mdemu has the
[base](https://github.com/emuforge/harness/blob/main/guides/commandments.md#the-base)
that every emuforge core has, and emulates the Mega Drive / Genesis's hardware. **State** is
*done*, *planned*, *to be surveyed*, or *not for this console* with the reason.

## The base

| Feature | State |
|---|---|
| One binary with standard wrapping: standalone, `--core`, C API and libretro | started: libretro, from forge, as a second library beside the program, with the 32X and the Mega CD ([using it](using.md#in-a-libretro-front-end)); `--core` and `--control` are forge's app's, and were not tried with a game here |
| A game from its file on the command line, and the base's options | done |
| The menu overlay, from forge: pause, savestates, controls, settings, reset and quit | done |
| Window and fullscreen, aspect ratio, VSync, frame rate on screen, screenshots | done |
| Sound and volume | done, and not listened to yet |
| Gamepads on every port, plugged in at any time, and the keyboard | started: gamepads were not tested |
| Standard button mapping, with every control able to be mapped again | started: every button in the menu, with one mapping for all |
| The console's own saves | done |
| Ten savestate slots for each game, with pictures, and starting from a state | done |
| Settings kept between runs, and changed while a game runs | done. Region, "32X with discs" and "RAM cartridge" wait for a reset, as they are which console it is; the two disc settings are shown only when a Mega CD disc is loaded |
| Rewind and fast forward, from forge | started: fast forward, in the app |
| What the base has for some consoles (3D picture options, widescreen, rumble, disc speed, CPU choice, host performance) | to be surveyed |

## The console's hardware

| Mega Drive | State |
|---|---|
| ROM files as they are, and in the formats of old copiers | done |
| NTSC (Japan and America) and PAL | done. The cartridge says which, or a setting does |
| 68000, Z80, VDP, YM2612 and PSG | done, apart from what `status.md` says |
| Battery memory and the kinds of EEPROM that games use | done |
| Bank switching for large cartridges | done |
| Lock-on cartridges | started: as one file with both games |
| The SVP chip | done. It needs no ROM of its own |
| Controllers with three and six buttons | done |
| Mouse, adapters for more players (with those in cartridges), light guns, XE-1AP and other devices | to be surveyed |

| 32X | State |
|---|---|
| Two SH-2s, the VDP and PWM sound | done, apart from what `status.md` says. The sound was not listened to |
| Our own replacement for its boot ROMs | done, as far as the games that were run need it |

| Mega CD | State |
|---|---|
| Its 68000, graphics, PCM sound, CD controller and drive, and CD audio | started: the hardware is there, and games play music from discs |
| CUE/BIN and CHD images, with a part from forge, and games on several discs | started: the app opens them, also in a `.zip`, and it cannot change discs |
| Backup memory, and the cartridge with more of it | done: the console's 8 KB backup RAM is always there and formatted, and the 128 KB backup RAM cartridge can be turned on in the menu for Mega CD discs (off by default, as on real hardware; saves work through `$FFFDAE` in our BIOS too) |
| Our own replacement for its BIOS | started: many games get into their intros, menus or the game with it, and others stop before (`docs/status.md`) |
| A cartridge and a disc together | planned |
| The 32X with the Mega CD | started: a disc that says that it needs one has it |

## Extras

Everything else is an
[extra](https://github.com/emuforge/harness/blob/main/guides/commandments.md#extras):
an optional crate that plugs in. The plug points that mdemu has are named here.
There are none yet. Playing back movies to test
the core is the lab's work, and it does not do that yet.
