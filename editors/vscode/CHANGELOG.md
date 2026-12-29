# Changelog

## 2.2.0

* The background check assembles the program too (`--check` of LZ80N 2.2.0): mistakes in `asm` blocks are
  underlined at their line. It works with older compilers as before.
* `<<` and `>>` are coloured as one operator, not as two comparisons.

## 2.1.0

* Follows LZ80N 2.1.0: `layer2_clip`, `JOY_FIRE2` and the optional argument of `kempston` in the highlighting, the
  hover help and the completion.
* The members `compose`, `attach`, `cols` and `rows` of `sprite[n]`.

## 2.0.0

* Follows LZ80N 2.0.0 (faster programs, no new words in the language): the hover help of
  `layer2_clear` and `fill_rect` tells about the zxnDDMA blitter of core 3.03.

## 1.9.0

* Follows LZ80N 1.9.0: the optional `flip` argument of `draw_image` / `draw_image_part` and the
  `FLIP_X` / `FLIP_Y` constants in highlighting, completion and hover help.

## 1.8.0

* Follows LZ80N 1.8.0: the hover help of `sprite_load` describes the number of a sprite asset
  (choosing the patterns at run time).

## 1.7.0

* Follows LZ80N 1.7.0: `layer2_copy` (copy a rectangle of the Layer 2 screen) in highlighting,
  completion and hover help.

## 1.6.0

* Follows LZ80N 1.6.0: `draw_image_part` (a part of a picture, e.g. one
  tile) in highlighting, completion and hover help.
* The `lz80n.sjasmplusPath` setting describes the built-in assembler as the
  default.

## 1.5.0

* Follows LZ80N 1.5.0 (faster compiling on the Next).
* `far noinit` arrays in highlighting, completion and the outline.

## 1.4.0

* Follows LZ80N 1.4.0 (the compiler and the LZ80N IDE on the Next, the
  built-in assembler, the file module).
* The file module in completion, hover help and highlighting: `file_open`,
  `file_close`, `file_read`, `file_write`, `file_getc`, `file_seek`,
  `file_pos`, `file_size`, `file_exists`, `file_delete`, `file_opendir`,
  `file_readdir`, `file_exec` and the `FILE_` constants.

## 1.3.0

* Follows LZ80N 1.3.0 (sprite collision detection, faster lines and
  ellipses).
* `sprite_collision()` in completion, hover help and highlighting.
* `sprite[n].` completes and explains `overlaps(other)`, and the fields
  `palette`, `mirror_y`, `rotate` and `id`; `y` is shown as `word`.

## 1.2.1

* Follows LZ80N 1.2.1 (program icon; no language changes).
* New extension icon: the neon LZ80N emblem; `.lz80n` files get the pixel
  icon of the compiler in the Explorer.
* Right-click menus, as in the Ultimate Basic extension: in the editor
  Build, Build and Run, Build without Optimisation (`-O0`), Build with Code
  Banking (`--bank-all`), Show Generated Assembly, Check File and Reveal .nex
  in File Explorer; on `.lz80n` files in the Explorer Build, Build and Run,
  Show Generated Assembly and Reveal .nex.
* The commands work on the right-clicked file, and are grouped under
  *LZ80N* in the Command Palette.

## 1.2.0

* Follows LZ80N 1.2.0 (a faster compiler; no language changes).

## 1.1.0

* Follows LZ80N 1.1.0: keywords `extends`, `super`; types `long`,
  `fixed16`; functions `layer2_mode`, `layer2_width`, `layer2_height`,
  `palette_select`, `sample_*`, `music_*`; constants `L2_256`, `L2_320`,
  `L2_640`, `PAL_*_2`. Hover, completion and signature help for all of them.

## 0.1.0

* First version: syntax highlighting (with embedded Z80N `asm` blocks),
  diagnostics on save, build / run in emulator / show assembly commands,
  build task and problem matcher, outline, hover, completion, signature
  help, go to definition, snippets.
