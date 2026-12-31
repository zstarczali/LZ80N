# Changelog

## 2.2.1 — 2026-12-30

The language and the compiler are those of 2.2.0.

**IDE 2.1.0.**

* It finishes names. EXTEND, then SPACE behind the first letters writes the rest, or
  opens a list below the line: the functions of the library with what they
  want, the names of the open files and of what they include, and behind a
  point the fields and methods of the variable. Also Edit -> Finish name.
* The status line shows what the function around the cursor wants and marks the
  next argument, or names of the library that begin like the word.
* Reading a line of the text is faster: drawing, finding and formatting gain.

## 2.2.0 — 2026-12-29

**New in the compiler**

* `lz80nc game.lz80n --debug` also writes `game.dbg.json` for debuggers and IDEs:
  the address of every statement, function and variable, the types, the
  constants and the calls. The program stays byte for byte the same. The
  format is in `docs/debug.md`.
* A mistake in an `asm` block (unknown instruction, undefined symbol) is
  reported at its line and column in the source, in an included file too, and
  not at a line of the assembly.
* `--check` compiles and assembles without writing a file, for editors.

**Fixed**

* `--bank-all` with more functions than free pages: functions share a page now.

**IDE 2.0.0.** The IDE has a version of its own from now on, independent of the
language's; the splash screen and Help -> About show both.

* Projects: File -> Save project (EXTEND, then CAPS+P) keeps the main program, the
  open files and their lines in `name.prj`; open it as any other file. With a
  project open the main program is what is compiled. Build -> Main program
  (EXTEND, then CAPS+M) chooses it, File -> Close project closes them all.
* Build -> Export (EXTEND, then CAPS+E): the finished program under its own name in the
  folder `export`, with the files of the folder `data` beside the source.
* Search -> In all files (EXTEND, then CAPS+F): a text in the main program, all it
  includes and the open files, as a list to choose from.
* Search -> File in line (EXTEND, then CAPS+O): opens the file that the line names. An
  included source opens in a tab, a picture or a sprite sheet is shown, a
  sound is played.
* Fixed: the screen flickered during a compile. The stages of the compiler and the
  IDE hand the screen over now instead of drawing it again.

## 2.1.0 — 2026-12-28

**New**

* Composite sprites: `sprite[n].compose(cols, rows)` makes one big sprite of
  up to 8 x 8 patterns, which the hardware moves, mirrors, rotates, scales and
  animates as one. `sprite[n].attach(dx, dy, pattern)` adds a part at any
  place. The new `composite.lz80n` example shows both. A program with sprites
  has 256 bytes more data and a little more code.
* `kempston(1)` reads the second joystick (port $37); `kempston()` and
  `kempston(0)` read the first one.
* `JOY_FIRE2` (32): the second fire button.
* `layer2_clip(x1, y1, x2, y2)`: only this window of Layer 2 is shown. The
  corners are in pixels in every mode. The name is reserved now, as those of
  the other library functions: rename your own function if you have one.
  (All four suggested by Oscar in #45.)

**Fixed**

* A standard module is only compiled in when the program uses one of its
  names. A comment, a string, a longer name (`rnge_circle_count`) or a field
  called `volume` no longer adds one, which cost up to several kilobytes.
  By Ian Oliver (#46, #47). The compiler on the Next ignores comments,
  strings and names that only contain a library name, too.

## 2.0.0 — 2026-12-22

Faster programs, with no change in the source: `life.lz80n` runs 2.7 times as
fast as with 1.10.0.

**Speed** (frames in CSpect 4.5.1 at 28 MHz, before -> after)

* `layer2_clear` and `fill_rect` use the zxnDDMA of core 3.03: 100 clears
  44 -> 18 frames, 500 rectangles of 100 x 100 138 -> 22. In 256 x 192 and
  320 x 256; older cores keep the zxnDMA / CPU code.
* Small `fill_rect`s (under 32 pixels wide, 256 x 192) are about 3 times
  faster on every core: 10000 of 7 x 7 98 -> 32 frames.
* Array elements near each other (`cells[y - 1][x - 1]`, `cells[y][x + 1]`,
  ...) are reached through IY, with one address for all of them, where that
  is faster: the neighbour count of `life.lz80n` takes half the time (100
  generations 195 -> 97 frames; with the drawing 895 -> 333). `y - 1` counts
  when y is a `for` variable with constant bounds that the loop does not
  change. Not with `-O0`, and not in the compiler on the Next.
* `fill_triangle` is 2.3 times faster (its row loop is in assembly).
* Pictures under 32 pixels wide (tiles) without mirroring are drawn 1.9
  times faster on cores without the zxnDDMA: 3000 of 16 x 16 82 -> 44 frames.
* `for` loops do not load the loop variable again at the top of every
  round: an empty `word` loop takes 43 T-states a round, not 59.
* `x > 0` with an unsigned word is a test for zero, without a subtraction.
* `layer2_clear` and the zxnDDMA code are only in programs that use them.

**Fixed**

* The test emulator counted the IX / IY instructions as 4 T-states, so the
  timings of code that uses them were too good.

**For inline assembly**

* Compiled functions may change IY now, so an `asm` block must not expect it
  to survive a call of one. Interrupts save it. An `asm` block may still use
  every register but SP.

**Compiler on the Next**

* The modules' inline assembly is stored without comments and indentation:
  more of the 60000 bytes for names and texts is left for the program.

## 1.10.0 — 2026-12-20

* Fixed: in the IDE the right button over the manual, the file list or the
  build output opened the edit menu, whose commands (and those of the menu
  bar over the manual) then changed the text behind it.
* A detailed language help in the IDE (Help -> Language manual, EXT H): 23
  pages of reference with the description, the parameters and a small program
  for every function, keyword and constant, explained error messages and
  recipes, then the manual. Links between the words, a way back, an index
  from A to Z, and a search through all topics. It is in files of one topic
  each (`lib/help/`, in place of `lib/help.txt`), so only the topic on the
  screen takes memory. A bar with Back, Contents, Index and Find for the
  mouse; the right button goes back. Its source is `docs/help/*.md`; the tests compile
  every program in it, and run those that say what they print.

## 1.9.0 — 2026-12-19

**Library**

* `draw_image` and `draw_image_part` use the **zxnDDMA**, the blitter of
  core 3.03 (System/Next 26.11), by themselves: in 256 × 192 every 8K page of
  the picture is one 2D transfer with physical addresses, transparent pixels
  are left out by the DMA, and mirrored pictures are drawn by it too (upside
  down: a transfer per row). The first call finds out whether the core has
  it, in the safe way of the zxnDDMA guide; older cores (and JNext 1.5, which
  emulates 3.02) keep the `LDIRX` / zxnDMA code. While a sample is playing,
  the CPU draws, as before. In CSpect 4.5.1 a test scene of opaque, transparent
  and mirrored pictures took 15 frames in place of 25, with the same pixels.
* `draw_image(img, x, y, flip)` and `draw_image_part(img, x, y, sx, sy, w, h, flip)`:
  an optional last argument mirrors the picture, `FLIP_X` left-right,
  `FLIP_Y` upside down, `FLIP_X | FLIP_Y` both (new built-in constants).
  Clipped and transparent as before, in every Layer 2 mode; in the compiler
  on the Next too. Idea and first version (with an extended DMA): a user's
  `blit_image` routine.
* Pictures with transparent pixels are drawn with the Z80N `LDIRX`
  instruction instead of a byte-by-byte loop: about 3 times faster (in a
  test scene with two layers of transparent mountains, 5 -> 13 frames a
  second).
* New example: `flip.lz80n`.

**Tests**

* The test emulator decodes the zxnDMA register by register, and knows the
  zxnDDMA (physical addresses, 2D, transparent colour, fill, Layer 2 X,Y);
  a new test draws the same pictures with and without it and compares every
  pixel.

## 1.8.0 — 2026-12-16

**Library**

* Sprite assets (`.png` sheets and `.spr`) are stored in their own 8K memory
  pages, like pictures and samples, not in the 31 KB program area (2 bytes
  each stay there). Two full sets of 64 patterns used to stop the build
  with `address $10000 outside the 64K address space`.
* The name of a sprite asset is a number (0, 1, 2 ... in the order of the
  declarations), and `sprite_load(first, id)` takes a variable or an array
  element too, e.g. to change the patterns between game levels. In the
  compiler on the Next too.
* A `.spr` file of more than 64 patterns is a compile error.
* Programs that use memory above 16K bank 47 (e.g. more than 11 full-screen
  pictures) ask for a 2 MB Next in the `.nex` file: `SAVENEX CFG 0,0,0,1`.
  SjASMPlus refused them with `2MB bank (48..111) stored without 2MbRamReq`,
  and with the built-in assembler the request was missing when only `far`
  arrays without initial values were there. `lz80nc` prints a note about it.
* The manuals gave a wrong size for the memory of assets and `far` arrays:
  it is about 1.5 MB on a 2 MB Next and 540 KB on a 1 MB one (not 780 KB).
* For inline assembly: the label `a_NAME` of a sprite asset is now a
  descriptor (first 8K page, number of patterns), not the patterns.

## 1.7.0 — 2026-12-15

**Library**

* `layer2_copy(sx, sy, w, h, dx, dy)`: copies a rectangle of the Layer 2
  screen to another place of it with the zxnDMA, e.g. for scrolling; clipped,
  the rectangles may overlap, in every Layer 2 mode. In the compiler on the
  Next too.
* New example: `scroll.lz80n`, a landscape scrolling smoothly in both
  directions.

**Speed**

* `draw_image` and `draw_image_part` in 256x192: the zxnDMA copies the rows
  of 32 pixels or more of a picture without transparent pixels. A full
  screen is 2.9x as fast (1.12 -> 0.39 million T-states in the test
  emulator), a 64x64 part 1.4x.

## 1.6.1 — 2026-12-07

**Release packages**

* The macOS packages unpack again: the Finder icon of `lz80nc` is at most
  256 pixels. The full icon made a tar header that the macOS `tar` and
  Archive Utility refused, so they stopped before the compiler, the
  examples and the Next SD card files. The release now unpacks the macOS
  archive with the macOS `tar` before uploading it.
* The PDF manuals (English and Hungarian) are uploaded to the download
  site with the other release files.

## 1.6.0 — 2026-12-03

**Library**

* `draw_image_part(img, x, y, sx, sy, w, h)`: draws the `w` x `h` part of a
  picture whose top left corner is at (`sx`, `sy`), e.g. one tile of a tile
  sheet; clipped to the picture and to the screen, transparent pixels
  skipped, in every Layer 2 mode. In the compiler on the Next too.
* New example: `tiles.lz80n`, a map with a flowing river drawn from the
  16x16 tiles of one picture.

**LZ80N IDE**

* Several files: up to four open at once, in tabs on the right of the menu
  bar (the main program in brackets, `*` after a changed file). File -> New
  and Open open a new tab; EXTEND W goes to the next tab, EXTEND 1-4 to a
  tab, a click on a tab too; File -> Close (EXTEND Q), File -> Save all. A
  compile keeps the open files (and the text of a new file).
* Undo and redo (EXTEND Z / EXTEND Y, Edit menu): 32 KB of changes for each
  file; typing is undone a word at a time, a run of DELETEs at once. The `*`
  goes when the changes are undone to the saved text.
* "Save the changes?" (Y / N / BREAK) before a file with changes is closed
  or replaced, instead of repeating the command.
* A new Search menu. Find selects the match and finds letters in any case
  (Search -> Match case to change it); find next (EXTEND J) and previous
  (EXTEND P); Replace (EXTEND E): one at a time (Y / N) or all (A).
* ENTER indents one level more after the first line of a block; `end`,
  `else` and a closing bracket go back by themselves.
* Edit -> Indent / Unindent (EXTEND T, EXTEND CAPS+T) and Comment (EXTEND -)
  for the lines of the selection.
* Search -> Definition (EXTEND D): the definition of the word under the
  cursor, in the open files and in the included files. Search -> Functions
  (EXTEND U): the functions of the file. Bookmarks: EXTEND 9 sets one,
  EXTEND 0 goes to the next.
* The bracket at the cursor and its pair, and a block word and its `end`,
  are highlighted.
* File -> Recent files (the last 8, in `ide.rec`); the first save of a file
  keeps the old one as `name.bak`.
* The text can be 3060 lines in all the open files (2040 in one file).
* While compiling, the stages show the IDE's screen as it was (`ide.scr`)
  behind their window.
* CAPS LOCK and EDIT held down do not repeat (CAPS LOCK blinked).
* The mouse arrow moves during a compile too (the stages move it in their
  frame interrupt) and on the splash screen (Help -> About).

**Compiler**

* With SjASMPlus (`--sjasmplus`), long data lines (strings, array
  initialisers) are split into several `db` / `dw` / `dd` lines: SjASMPlus
  takes at most 128 bytes in one. The built-in assembler, the default, was
  not affected.

## 1.5.0 — 2026-11-23

**Faster compiling on the Next**

* A small program (`hello`) compiles in 1.8 seconds instead of 4.1, one with
  the Layer 2 module (`life`) in about 9 seconds instead of 20 (in CSpect at
  28 MHz, without loading the stages).
* The export lexes the standard modules (`lib/*.tok`), so the Next only
  copies their tokens. The stages read and write in blocks.
* The assembler makes one pass: the lines with forward references are
  assembled again at the end; data lines and INCBIN go in blocks.
* The large work arrays of the compiler are not cleared at startup.

**Language**

* `far noinit` arrays: not cleared when the program starts, for large
  arrays that are filled before they are read.

**Compiler**

* Banked code: small functions stay resident (the last function moved to a
  code page is the smallest one that is enough), and calls between
  functions of the same code page go straight, without `rt_bcall`.

**LZ80N IDE**

* Edit -> Format code (EXTEND I): the lines are indented by their blocks;
  `asm` blocks stay as they are.
* The compiler's window no longer shows the program in the background.
* `noinit` is highlighted.

## 1.4.0 — 2026-11-22

**LZ80N on the Next: the compiler and the LZ80N IDE**

* The compiler is now also written in LZ80N (`selfhost/`): lexer, asset
  converter (PNG, WAV, ProTracker 3), code generator and Z80N assembler, as
  `.nex` programs that start one another on the Next (2 MB). It compiles the
  same language as `lz80nc`, compiles itself (the bootstrap reaches a fixed
  point), and its stages are tested against the Rust compiler.
* `lz80nc --export-selfhost DIR` writes it for the SD card: the `.nex`
  files; `lib/` with the runtime and module texts, the manual (laid out
  for the 80-column screen) and `version.txt`; `src/` with its sources. The
  release's Next package adds `examples/`. A program's includes and assets
  are relative to its own folder.
* The **LZ80N IDE** (`ide.nex`): a full-screen editor in the 80-column text
  mode with menus, syntax highlighting, a scroll bar, the Kempston mouse
  (click, drag to select, double click, a right-button menu, the wheel),
  selections, a clipboard, find and go to line, a file browser, the
  language manual without the parts about the PC (EXTEND H: at the word
  under the cursor), and Build -> Compile / Compile & run: the compiler's
  messages appear in a window on a screen that looks like the IDE, and in
  the IDE afterwards; an error puts the cursor on its line, in included
  files too. The Next keyboard's extra keys
  (NextRegs `$B0` / `$B1`) work as well.
* Compiling on the Next: the runtime is assembled once by the export
  (`lib/rt_core.bin` and its labels) instead of with every program; the
  assembler reads blocks and skips the work its first pass does not need;
  the code generator compiles only the functions the program can call;
  a small program compiles about 6 times faster than at first (about 2
  seconds of work at 28 MHz), one with the Layer 2 module about 2.5 times
  (about 13 seconds).
* The release packages contain it in `next/lz80n`; it is also a separate
  archive, `lz80n-1.4.0-zxnext-sdcard.zip`.

**Language and library**

* File module: files on the SD card through the esxDOS API (`file_open`,
  `file_close`, `file_read`, `file_write`, `file_getc`, `file_seek`,
  `file_pos`, `file_size`, `file_exists`, `file_delete`, `file_status`),
  folders (`file_opendir`, `file_readdir`) and dot commands (`file_exec`).
  esxDOS is called with the system variables mapped, so it works from
  banked code too.

**Tools**

* A built-in Z80N assembler and NEX writer: `lz80nc` no longer needs
  SjASMPlus (`--sjasmplus` still uses it; the NEX files are the same).
* Errors in included files name the file.
* `lz80nc.exe` carries its version information on Windows (Properties ->
  Details): version, product, description, author, copyright and licence,
  taken from `Cargo.toml`.
* The built-in emulator: the Kempston mouse, the MMU registers' start
  values, folders on the virtual SD card.

## 1.3.0 — 2026-11-21

**Language**

* Sprite collision detection: `sprite[a].overlaps(sprite[b])` compares the
  two sprites' squares, `sprite_collision()` reads the pixel-exact hardware
  flag (port `$303B`). The built-in emulator models the flag.

**Speed**

* `line` 3.7x for lines on the 256x192 screen (a register loop that steps
  the pixel address directly); lines that cross the edge or are drawn in
  320x256 / 640x256 are about 8% faster.
* `circle` / `ellipse` 2.3-3x, `fill_circle` / `fill_ellipse` 1.4-2.1x: the
  half width of each row is stepped with additions (no square root,
  multiplication or division per row), and shapes on the screen skip the
  clipping. Same pixels as before.
* No measured case is slower (32 cases from 1-pixel lines to clipped
  circles in all three modes).

**Tools**

* `PROFILE=shooter cargo test --release profile -- --ignored --nocapture`
  shows where a program spends its time, per function.

**Fixes**

* Circles and ellipses (`circle`, `fill_circle`, `ellipse`, `fill_ellipse`)
  no longer have single-pixel spikes at the top, bottom and sides: the
  half widths use the radius r + 1/2.
* Examples: `banks` and `samples` clear Layer 2 (garbage on real hardware),
  the moon in `shapes` goes behind the planet, and the planet's ring is
  drawn in one piece.

## 1.2.1 — 2026-11-20

**Tools**

* Program icon: `lz80nc.exe` carries the LZ80N icon on Windows, and the
  macOS packages set it as the Finder icon of `lz80nc`.
* VS Code extension 1.2.1: right-click menus in the editor and the Explorer
  (Build, Build and Run, Build without optimisation `-O0`, Build with code
  banking `--bank-all`, Show Generated Assembly, Check File, Reveal .nex).
* Release archives are published to the c64va.pro download area by the
  `publish` workflow.

No language or compiler changes.

## 1.2.0 — 2026-11-20

**Speed** (measurements: `docs/performance-review.md`, section 6)

* In assembly: `Sprite.update`, the sound driver, `line`, `vline`.
* `vline` 7.8x, `hline` 3x (DMA from 32 pixels), 640x256 `hline` 29x,
  circles and triangles 1.6-2x, number output 2.7x, `sqrt(word)` 2.3x,
  string appending 6.4x, `long`/`fixed16` += constant inline.
* Shorter branches: `and`/`or`/`not` jump directly, comparisons with
  constants, rotated `while` loops; `x op= y` on elements and fields works
  in memory.

**Fixes**

* `fill_triangle`: big triangles in 320x256 / 640x256 were drawn wrong
  (a 16-bit overflow).
* Calling `sound_tick()` from the main program is reported as an error.

**Benchmarks**: LZ80N vs NextBASIC measured in CSpect: LZ80N is 20-435x
faster (`benchmarks/README.md`).

## 1.1.0 — 2026-11-19

**Language**

* `long` (32-bit) and `fixed16` (16.16 fixed point).
* Struct values: `{...}` lists (also for arrays of structs), constructors
  `Type(args)` with an optional `init` method, functions returning structs,
  `class B extends A` with `super`.
* Layer 2 320x256 and 640x256 (`layer2_mode`, `layer2_width`,
  `layer2_height`); second palettes (`PAL_LAYER2_2` ..., `palette_select`).
* Main programs larger than the 31 KB area: big statements of the
  top-level code move into hidden, banked functions automatically.
* Recursion, direct and mutual (the caller's frame is saved on the stack
  only around calls that can come back; stack overflow is caught).
* `include "file.lz80n"`: programs in several source files (paths relative
  to the including file, every file included once).

**Sound**

* Samples: `.wav` assets played on the DAC in the background by the zxnDMA
  (`sample_play`, `sample_loop`, `sample_stop`, `sample_playing`).
* ProTracker 3 music: `.pt3` assets rendered into AY register frames when
  compiling, played by the frame interrupt (`music_play`, `music_once`,
  `music_stop`, `music_playing`).

**Tools**

* VS Code extension 1.1.0: the new keywords, types, functions and
  constants.
* The test emulator plays zxnDMA transfers to the DAC and reads AY
  registers back.

**Examples**: 24 programs (new: `modules`, `recursion`, `bignum`,
`inherit`, `hires`, `samples`, `music`).

## 1.0.0 — 2026-11-19

The first release of LZ80N, a statically typed, Lua-inspired language that
compiles to native Z80N code for the ZX Spectrum Next (`.nex` files).

**Language**

* Types `bool`, `byte`, `sbyte`, `word`, `sword`, `fixed` (8.8), `string`
  (up to 64 characters); constants, casts, character literals.
* Arrays with up to 4 dimensions, initialiser lists (`byte t[] = {1, 2, 3}`,
  nested lists for rows), `far` arrays in memory banks (up to 64 KB each).
* Operators including `/= %= <<= >>=` and the other compound assignments.
* `if / elseif / else`, `while`, `for` with step, `break`; functions with
  return values (also strings); structs and classes with methods.
* `interrupt frame` and `interrupt raster(n)` handlers; inline `asm`.
* Reserved words and standard library names are reserved in every program.

**Libraries**

* Text on the tilemap (`print`, `write`, `at`, `ink`, 16 colours).
* Keyboard and Kempston joystick; `vsync`, `frames`, `random`, `cpu_speed`.
* Math: `abs min max clamp sqrt sin cos atan2 round`; string functions.
* Layer 2: pixels, lines, rectangles, circles, ellipses, triangles (filled
  and clipped), double buffering, PNG pictures (`asset x = image(...)`,
  `draw_image`).
* Hardware sprites from PNG sprite sheets; palettes; copper; zxnDMA.
* AY sound on all three chips: tones, noise, `beep`, background music.

**Compiler**

* `lz80nc` (Rust) → SjASMPlus → `.nex`; peephole optimiser, constant
  multiplication and division by multiplication, a fast text path.
* Programs larger than the 31 KB program area: functions move into 8 KB
  code pages automatically; big data goes into `far` arrays.
* Test suite running the compiled programs in a built-in Z80N emulator.

**Examples**: 17 programs in `examples/`, from `hello.lz80n` to the
`shooter.lz80n` space shooter.
