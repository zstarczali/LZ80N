# Self-hosting: LZ80N written in LZ80N

The goal is an `lz80nc` that runs on the ZX Spectrum Next itself. The Rust
compiler stays the stage-0 compiler that builds it.

| Step | State |
|---|---|
| 1. Built-in assembler + NEX writer (`compiler/src/asm/`) | done: no SjASMPlus needed |
| 2. Files on the SD card (`file_*` module, esxDOS API) | done |
| 3a. Lexer (`lexer.lz80n`) | done: same tokens as `compiler/src/lexer.rs` |
| 3b. Parser (`parser.lz80n`) | done: same tree as `compiler/src/parser.rs` |
| 4a. Assembler (`asm.lz80n`) | done: same NEX as `compiler/src/asm/` |
| 4b. Code generation (`codegen.lz80n`) | the subset the compiler itself is written in, structs and classes, assets |
| 4c. Assets (`assets.lz80n`) | done: PNG and WAV converted like `compiler/src/assets.rs` |
| 5. The compiler compiles itself | done: `selfhost_bootstrap` reaches a fixed point |
| 6. The LZ80N IDE (`ide.lz80n`) | a full-screen editor with menus, tabs, undo, find and replace, the mouse, selections, highlighting, Build -> Compile |

## lexer.lz80n

Reads `in.lz80n`, writes the tokens to `tokens.bin` (record format at the top
of the file). `cargo test selfhost_lexer_matches_rust` runs it in the test
emulator on every example, the standard modules, itself and a set of edge
cases (including every lexer error) and compares the output byte for byte
with the Rust lexer. Speed: about 10 KB of source per second at 28 MHz.

Memory: `far` arrays (8K pages) take the place of a heap; `file_getc` buffers
the input, so the source is never held in memory whole.

## parser.lz80n

Reads `tokens.bin`, builds the syntax tree in `far` arrays (node numbers
instead of pointers; lists are chained through `nx`) and writes `ast.txt`, a
canonical text form of the tree with every position. On an error the file
holds only `error LINE:COL message`, with the message the Rust parser gives.
`cargo test selfhost_parser_matches_rust` runs lexer + parser in the emulator
on the examples, the standard modules, both self-hosted sources and 35 edge
and error cases, and compares `ast.txt` with the Rust tree printed the same
way.

Limits: 48000 tokens, 32000 tree nodes, 60000 bytes of names/strings/asm
(with number values: 4 bytes each). Per token: kind, line, column (at most
255: longer lines report 255), text offset and length; the word-sized ones
as two byte arrays, as a `far` array holds at most 64K bytes.
Speed (28 MHz): about 90 lines per second; `shooter.lz80n` (471 lines) takes
5.3 s. Most of the time goes into `far` array accesses (each one maps a page)
and the token file round trip; to be tuned once code generation exists.

## assets.lz80n

Runs between the lexer and the code generator when the program declares
assets (the lexer writes `assets.on`): finds the `asset` declarations in
`tokens.bin` and converts the files for the assembler, like
`compiler/src/assets.rs` and `pt3.rs`: PNG sheets to 16x16 patterns
(cell by cell), PNG pictures to RRRGGGBB rows (and `a_NAME.msk`: has it
transparent pixels?), WAV to unsigned 8-bit mono, resampled to 15.6 kHz
outside 4..31.25 kHz. Its own PNG decoder: zlib inflate (stored, fixed and
dynamic Huffman blocks, a 32K window in a `far` array) streamed into the row
unfilter (all five filters), every colour type and bit depth, `PLTE` and
`tRNS`; not interlaced files. PT3 / Vortex Tracker II modules are played
through once into the AY register stream of every frame (`a_NAME.bin`, and
`a_NAME.inf`: its length and loop offset, read by the code generator).
Errors: `assets.err`.

## asm.lz80n

Assembles `in.asm` into the NEX named by its `SAVENEX OPEN` (errors:
`asm.err`, `LINE: message`). The same subset as the built-in Rust assembler:
all Z80 and Z80N instructions, labels and `.local` labels, `equ`, `ORG`,
`MMU` (with `e` / `n`), `DB DW DD DS ALIGN ASSERT`, `SAVENEX OPEN CORE CFG
AUTO CLOSE`, `INCBIN "file"[, offset[, length]]` (no `SAVENEX BANK`; a
page written by `INCBIN` is stored even if it is all zeros). Symbols live in a hash table in
`far` arrays, the output image in up to 35 8K pages.

Tests:
* `selfhost_asm_matches_rust`: two examples, NEX byte for byte;
* `selfhost_asm_all_instruction_forms`: every instruction of the encoder's
  test table and the data directives / expression operators;
* `selfhost_asm_errors`: the error messages;
* `selfhost_asm_all_examples` (ignored, ~80 s): all 24 examples, NEX byte
  for byte: `cargo test --release selfhost_asm_all -- --ignored`.

Two passes (layout, then output; more only if a value changes). The runtime
comes pre-assembled (`lib/rt_core.bin`, `incbin`), and the code generator
emits only the live functions (those reachable from the main program, the
interrupt handlers and inline `asm`), so `hello` takes about 1.3 s here
(lexer 0.2 + code generator 0.7 + assembler 1.3 s in all, at first 11.7 s)
and a Layer 2 program such as `life` about 13 s (at first 34 s).

## codegen.lz80n

`include`s `parser_core.lz80n` (the parser of `parser.lz80n` without its
output), reads `tokens.bin` and writes `out.asm` for `asm.lz80n`. The runtime
comes from SD card files, the texts of `compiler/src/runtime.rs`, `font.rs`
and `prelude.rs`: `rt_start.asm`, `rt_lib.asm`, `rt_long.asm`,
`rt_banked.asm`, `rt_font.asm`, `rt_ddma.asm`, `rt_images.asm`, `rt_l2copy.asm`,
`rt_samples.asm`,
`rt_notes.asm`, `lib_*.lz80n` (the tests and `--export-selfhost` make
them).

It does not copy `compiler/src/codegen.rs` instruction for instruction: it
makes simpler code (no optimisation) with the same labels (`g_ p_ l_ f_ s_`),
calling convention and runtime, so `asm` blocks and the standard modules work
unchanged.

Supported: `bool byte sbyte word sword long string`, constants, globals,
locals, parameters, one-dimensional arrays (initialiser lists, string
arrays), `far` arrays, every integer operator with the width / signedness
rules of the spec, `..` and string comparisons, casts, `if while for break
return`, functions, recursion (a call that can come back to the caller saves
the caller's frame `fr_NAME..fr_NAME_end` on the stack), `print write len asc
chr str addr memory[] port[] nextreg[] asm`, the Layer 2 built-ins (`plot
point hline layer2_clear layer2_flip layer2_mode layer2_width
layer2_height`), `abs min max` (folded when constant), `vsync pause cls at
ink border key kempston any_key wait_key frames random seed`, the built-in
constants (`KEY_* JOY_* BLACK.. MHZ_* NOT_FOUND`, from `lib_consts.lz80n`),
structs and classes (fields with defaults, array and struct fields, `{...}`
values, constructors `Type(...)` with or without `init`, methods and `self`,
`extends`, `super.m()`, `Type.m(obj)`, struct arrays, struct and string
parameters by reference, functions and methods returning structs or strings
through `r_NAME` buffers), assets (`asset name = "file.png"` and `.spr` patterns in 8K pages, other files as they
are, `image("file.png")` pictures in 8K pages, `.wav` samples, `.pt3` music; the
header of each file is read here, `asset_info.lz80n`, the conversion is
done by `assets.nex`), `sprite_load draw_image image_width image_height
sample_play sample_loop sample_stop sample_playing music_play music_once
music_stop music_playing ay_write note_period
dma_copy dma_fill layer2_copy cpu_speed`, `include` (relative to the including file),
the standard modules `sound` (its driver runs in the interrupt), `sprites` (the
`Sprite` class and `sprite[]`), `file`, `Layer 2`, `palette` and `copper`
(pulled in by the same words as in `compiler/src/prelude.rs`), and code
banking (functions move into 8K pages at $4000 when the resident area would
overflow; code sizes are estimated per emitted instruction, the data of
locals, temporaries and literals is reserved from the whole tree first).

The self-hosted sources must not contain the words that pull in a module
(`plot`, `rect`, `sprite` ...), not even in comments, or the module is
compiled into them; where they need such a word they write it with a `|`
(`"p|lot"`) and drop the bar at run time.

Also: arrays of up to 4 dimensions (`m[y][x]`, nested or flat initializer
lists, `far` and struct fields too; `far` arrays with initializers are
stored in their pages), string constants, `sub find val upper lower clamp
sqrt`, `fixed` (8.8) and `fixed16` (16.16) with the rules of the spec
(integer constants adapt, `fixed * integer` is 16-bit arithmetic, casts
floor, `round`), `sin cos atan2` (`rt_trig.asm`), `interrupt frame` and
`interrupt raster(n)` (the same ISR as lz80nc: the line interrupt chained
through the handler lines and line 192), and main programs too large for
the resident area (their statements move into code pages, in chunks
called in order; a single statement must fit one page).

A function called both from the main program and from an interrupt
handler (or the sound driver) is an error, as with lz80nc.

Not yet: diagnostics of type errors (programs are expected to be correct:
check them with lz80nc first) and a few rare forms (a single statement of
the main program larger than an 8K page).

## ide.lz80n: the LZ80N IDE

`ide.nex`, the IDE on the Next: the 80x32 tilemap text mode (the font
moved to $7400 above the larger map), a menu bar (File, Edit, Search,
Build, Help) with the tabs of up to 4 open files, line numbers, a scroll
bar, a status line (line, column, CAPS, EXTEND, MARK, messages) and syntax
highlighting (keywords, types, calls, numbers, strings, comments, `asm`
blocks, which may span lines). The text is up to 3060 lines in all the open
files (2040 in one) of up to 255 characters, in 256-byte line slots in 12
`far` arrays shared by the files; each file has its own line map in
`lslot` (from line 2040 * its number); the line being edited is in a
resident buffer. The clipboard holds up to 32 KB.

* Changes: every change of the text is `ed_insert` or `ed_delete`, which
  record it in the file's 32K undo ring (`ul0`..`ul3`): records of the
  type, the place, the count and the text (spaces without the text), with
  their size at the end so the ring can be walked back. A key is one undo
  step (its records are joined); typing goes on in the last record up to a
  word, a run of DELETEs is joined. `u_abs` counts where the ring is and
  `u_saved` where it was saved: the modified mark is `u_abs ~= u_saved`.
* Keys: CAPS+5..8 cursor, CAPS+3 / 4 page up / down, CAPS+0 DELETE, CAPS+9
  delete forward, CAPS+1 (EDIT) the menus, CAPS+SPACE cancel, CAPS+2 caps
  lock; SYMBOL SHIFT gives the symbols (and `[ ] ^ ~ | \ { }` on Q W E A S D
  F G, the backquote on X). EXTEND (CAPS+SYMBOL) then N new, O open, S save,
  Q close, W the next file, 1-4 a file, Z undo, Y redo, B compile, R compile
  and run, F find, J find next, P find previous, E replace, G go to line, D
  the definition, U the functions, 9 / 0 a bookmark / the next one, M mark
  (the cursor keys then select), A select all, C / X / V copy, cut, paste
  (the line when nothing is selected), K delete a line, T / CAPS+T indent /
  unindent, - comment, L the build output, H the manual at the word under
  the cursor, I format the code (the blocks indented, 4 spaces a level);
  cursor left / right / up / down: start / end of the line, of the text.
  Keys repeat when held. Typing, DELETE or ENTER replaces the selection.
  ENTER indents after the first line of a block, `end` / `else` / a closing
  bracket go back by themselves.
* A file with changes asks "Save the changes?" (Y / N / BREAK) before it is
  closed or replaced. The first save of a file in a run keeps `name.bak`;
  `ide.rec` holds the 8 recent files.
* The Kempston mouse: a sprite pointer. A click moves the cursor, a drag
  selects (scrolling at the top and bottom edges), a double click selects
  a word, a click on a line number the line, on a tab its file; the menus
  open and pick with a click (and follow the pointer); the right button
  opens a menu at the pointer (Undo, Cut, Copy, Paste, Select all, Find,
  Definition, Compile); the scroll bar pages with a click and scrolls with
  its thumb; the wheel scrolls.
* Build -> Compile (EXT B) saves the files with changes and `in.lz80n`
  (the main file when the open file is one of its includes, read from the
  SD card, else the open file), writes `ide.on`, `chain.on` (and `run.on`
  for Compile & run) and the session (`ide.ses`: the open file, its cursor,
  the main file, then every open file with its cursor; a new file's text in
  `ide.t0`..`ide.t3`), the screen (`ide.scr`: the tilemap, the palette and
  the mouse arrow's pattern, shown behind the stages' window) and the mouse
  arrow's place (`ide.ptr`: each stage moves the arrow in its frame
  interrupt and writes the place again), then starts `lexer.nex`. The
  stages start `ide.nex` again when `ide.on` exists: after an error
  (`codegen.err`, `asm.err`, `assets.err`), or after `asm.nex` when
  `run.on` does not exist. The IDE reloads the file, shows the result
  in the status line, and puts the cursor on the line and column of a
  code generator error.
* Speed: the runtime and the font are assembled once by the export
  (`lib/rt_core.bin`, with their labels as EQUs in `lib/rt_core.sym`) and
  taken by INCBIN, so a small program's `out.asm` is about 600 lines instead
  of 2200. The assembler reads the source in blocks (the line scan in
  assembly), skips INCBIN data and the 8K page clearing in its first pass,
  and avoids 32-bit arithmetic for every byte; the code generator copies
  its temporary files in blocks; the lexer keeps a 16-bit count of the
  characters left.
* More speed:
  - the export lexes the standard modules too (`lib/lib_*.tok`, with the
    Rust lexer, whose records are the same): the lexer copies their
    records between two `T_FILE` (254) records, which give the file number
    of the lines between them, instead of lexing them; it looks for the
    words that pull in a module in blocks, in assembly, and reads its input
    in blocks;
  - the code generator reads `tokens.bin` in blocks (names and texts go
    into `tpool` in assembly, hashed only when they are identifiers),
    finds `f_name` in inline assembly in assembly and the function by the
    interned name, and writes names, texts and strings in assembly;
  - the assembler makes one pass: a line that uses a label defined further
    on (and every SAVENEX line) is kept with the state before it (its file
    offset, `pc`, the last write, the last global label, the MMU slots) and
    assembled again at the end. When a forward reference could change a
    size (EQU, ORG, DS, ALIGN, MMU, INCBIN), or a line fails, the classic
    passes run instead (and report the error as they always did). Lines of
    plain `db` bytes and INCBIN data go into the image in blocks; character
    classes are tables; the line scan, the hashes and `rng_is` are in
    assembly; the NEX is written 256 bytes at a time;
  - `lz80nc` places banked functions so that small ones stay resident (the
    smallest function that is enough on its own is banked last), and calls
    between functions of the same code page skip `rt_bcall`.

  In the test emulator (no wait states, files at no cost; CSpect shows about
  1.5 times as much) `hello.lz80n`: lexer 0.10 s, code generator 0.49 s, assembler 0.64 s at
  28 MHz (it was 0.40 + 0.71 + 1.74 s); `life.lz80n` (with the Layer 2
  module) 0.31 + 2.59 + 3.12 s (3.11 + 3.99 + 6.06 s). The assembler alone,
  on the full assembly of the examples (`selfhost_asm_all_examples`): 40-50%
  faster, `images` and `samples` (data) about 3.5-7 times. The big
  arrays are `far noinit`: what must start as 0 is cleared when it is first
  used (nodes in blocks of 4096, the assembler's image by the page), and the
  test emulator fills the pages a NEX does not load with garbage.
  `profile_stage` (ignored) shows where a stage spends its
  time.
* The build log: every stage writes its lines (with the time it took) to
  the screen and to `build.log`, and shows the lines of the stages before
  it first. The screen looks like the IDE (its menu bar, the program's
  first lines, the status line) with the log in a window, as if the IDE
  were still running. After a
  compile the IDE shows the log in a box (Build -> Build output, EXT L,
  shows it again).
* The Next keyboard's extra keys (cursor keys, DELETE, EDIT, BREAK,
  EXTEND, ...) are read from NextRegs $B0 / $B1 too, for machines that do
  not put them into the key matrix.
* File -> Open (EXT O) is a file browser: the folders and the program
  files (`.lz80n`, `.asm`, `.txt`, `.md`, `.bas`, `.log`) of a folder,
  folders first, sorted, with their sizes; ENTER or a double click opens
  one, a letter jumps to the names starting with it, `<type a name>` asks
  for a name. It reads folders with the file module's new `file_opendir`
  and `file_readdir` (esxDOS F_OPENDIR / F_READDIR).
* Help -> Language manual: the language help in the text area. The export
  writes it to `lib/help/` (`compiler/src/helpfiles.rs`), laid out for 80
  columns in ASCII letters, a file for each topic, and only the topic on the
  screen is in memory (at most 24 KB and 600 lines). `00.txt` is the
  contents, then come the reference (`docs/help/*.md`) and the chapters of
  `docs/manual-en.md` without the parts about the PC; `99.txt` is the index
  of all words, `words.txt` says in which topic and line a word is
  described. Left / right: the previous / next topic, ENTER opens what the
  line names, DELETE goes back, C contents, I index, F finds a text in all
  topics, N again. EXT H opens the help of the word under the cursor.
* A splash screen at the start: a box with the logo and the version
  (`lib/version.txt`, which the export writes); Help -> About shows it again.
* Menus, the help and the build output are drawn over the text row by row
  (each screen row written once), and the cursor does not blink under
  them: no flicker. Moving in a menu only recolours two rows; opening and
  closing one draws only the rows under it.
* Scrolling a few lines moves the tilemap rows (LDIR / LDDR) and draws only
  the new rows (about one frame per line; a whole screen about two).
* `project.lz80n` (included): projects, export, find in all files, the file
  that a line names. A project file (`NAME.prj`) is text: `LZ80N project`,
  `main=FILE`, then `text=FILE` and `line=N` for each open file, and `front=N`.
  FILE begins at the project's folder; with a `:` in front, at the IDE's. The
  project's name is the last line of `ide.ses`. `ide.exp` exists while a
  program is compiled for export; `ide.view` while a picture or a sound is
  shown, by a small program written into `in.lz80n`.
* `complete.lz80n` (included; the same file for the Next and the Agon): finishing
  names (EXT SPACE; TAB on the Agon) and the hint in the status line. The names
  of the library come from `lib/help/names.txt` (`compiler/src/helpfiles.rs`),
  loaded into the memory of the manual's topic; what the included files define
  is put behind them. The list uses the arrays of the file browser, so that no
  more far memory is needed.
* `IDE_VERSION` in `ide.lz80n` is the IDE's version, independent of the
  language's (`lib/version.txt`).
* `ide.key`: when it exists its bytes are the keys (`$80` + a letter =
  EXTEND + that letter) and the IDE ends at its end; the tests drive the
  IDE this way.

## Tests

* `selfhost_codegen_runs_like_rust`, `selfhost_codegen_strings_long_far_files`:
  programs compiled both ways must print the same in the emulator (includes,
  files on the virtual SD card and a banked program among them);
* `selfhost_codegen_layer2`: drawings (all the shapes of the Layer 2 module,
  the 320x256 mode), palettes, NextRegs, ports, the copper and the border must
  be the same as with lz80nc, page by page;
* `selfhost_codegen_structs`: structs, classes, inheritance and the sprite
  module: the same output and sprite attributes as with lz80nc;
* `selfhost_assets_match_rust`: `assets.lz80n` makes the same patterns,
  pictures and samples as `compiler/src/assets.rs` from 30 PNG files (every
  colour type and bit depth, every row filter, stored / fixed / dynamic
  deflate blocks, transparency) and 6 WAV files (8 / 16 bit, mono / stereo,
  resampled);
* `selfhost_codegen_assets`: programs with assets: the same output,
  patterns, sprites and Layer 2 pages as with lz80nc;
* `SELFHOST=1 cargo test --release`: every `expect(...)` program of the test
  suite is also compiled by the self-hosted compiler when it supports it
  (61 of 62 now: not the stress test of one 8K+ statement);
* `selfhost_codegen_examples` (ignored, a report): which examples the
  self-hosted compiler compiles: all 24;
* `selfhost_codegen_arrays_strings`: arrays of more dimensions, string
  constants and the string / number built-ins;
* `selfhost_codegen_music`: the PT3 stream byte for byte as `pt3.rs`, and
  the AY registers of programs playing it;
* `selfhost_codegen_fixed`, `selfhost_codegen_interrupts`,
  `selfhost_codegen_large_main`: fixed point and trigonometry, interrupt
  handlers (the raster state too), a main program in code pages;
* `selfhost_export_and_chain`: the exported SD card, every stage started by
  the one before, with and without assets (lexer, codegen, assets, asm).
* `selfhost_ide`: the exported IDE types a program from an
  `ide.key` script, saves it, compiles it through the chain and comes back
  showing the result (the tilemap: text, line numbers, highlighting, status);
  after an error with the cursor on the error's line.
  `selfhost_ide_keyboard`: the keyboard matrix, with the shifts;
  `selfhost_ide_selection`: selections, copy, cut and paste from the keys;
  `selfhost_ide_mouse`: the emulated Kempston mouse: drag, the right
  button's menu, line numbers, the menu bar;
  `selfhost_ide_splash`: the splash screen (a box over the editor), the
  menu highlight; `selfhost_ide_browser`: the file browser;
  `selfhost_ide_manual`: the language help, EXT H; `selfhost_ide_scroll`: scrolling gives the same screen
  as drawing it from scratch; `selfhost_ide_undo`: undo and redo, the
  modified mark, `.bak`; `selfhost_ide_files`: tabs, the save question, the
  session of several files, the recent files; `selfhost_ide_find`: find,
  match case, replace; `selfhost_ide_lines`: the indentation when typing,
  indent, unindent, comment; `selfhost_ide_navigate`: the definition, the
  functions, bookmarks, the pair at the cursor;
* `selfhost_compiles_lexer`, `selfhost_compiles_parser_and_assembler`: the
  self-hosted compiler compiles the lexer, the parser and the assembler; they
  give byte-identical results to their lz80nc-compiled versions;
* `selfhost_bootstrap`: the code generator compiled by lz80nc (stage 1)
  compiles its own source into stage 2; stage 2 makes the same assembly as
  stage 1 for test programs, and for its own source (stage 3 = stage 2).

## The bootstrap in numbers (emulated, 28 MHz)

Compiling `codegen.lz80n` (with `parser_core.lz80n` and the file module,
about 4600 lines): lexer 11 s, code generator 138 s, giving 39033 lines of
assembly; assembling that with `asm.lz80n` takes about 3 more minutes. The
compiled code generator uses 8K pages up to 199 (of 223), so it needs a 2 MB
Next: the token and tree arrays are the bulk and can shrink later (positions
only for errors, tokens freed after parsing). Small tables share two packed
`far` arrays (`tabw`, `tabb`), because every `far` array takes whole 8K
pages.

## Running it on the Next

```
lz80nc --export-selfhost DIR
```

writes everything into DIR: `lexer.nex`, `codegen.nex`, `assets.nex`,
`asm.nex`, `ide.nex` (built from these sources), `lib/` (the runtime and
module files, the manuals, `version.txt`), `src/` (the sources themselves),
and `chain.on`. `scripts/zxnext-package.sh` makes the release's package from
it: without `src/`, with `examples/`. Copy DIR to the SD card (a 2 MB Next), then in NextBASIC:

```
.cd /lz80n                     (the folder you copied)
COPY "myprog.lz80n" TO "in.lz80n"
.nexload lexer.nex
```

or `.nexload ide.nex` (the LZ80N IDE), and Build -> Compile from there.

`lexer.nex` writes `tokens.bin` and starts `codegen.nex` (esxDOS
`M_EXECCMD`, `nexload`), which writes `out.asm` and starts `asm.nex`, which
writes `out.nex`. When the program declares assets, the lexer starts
`assets.nex` first, which converts them (`a_NAME.bin`) and starts
`codegen.nex`. Asset paths are relative to the folder
(subfolders work: `assets/ship.png`). With a file named `run.on` in the folder `out.nex` is started
too. Errors appear on the screen (and in `codegen.err` / `asm.err`). Without
`chain.on` every stage stops after its work. `file_exec` / `file_exists` are
new in the file module for this.

`selfhost_export_and_chain` runs exactly this in the emulator (its virtual
SD card implements `M_EXECCMD` as "start that NEX") and checks `out.nex`
byte for byte and by its output. **Not yet tried on a real Next or in
CSpect**: whether `.nexload` started from a running NEX through
`M_EXECCMD` behaves there as expected is the first thing to check.
