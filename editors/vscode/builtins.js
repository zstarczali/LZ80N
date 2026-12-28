// Reference data for hovers, completion and signature help.
// Source: docs/manual-en.md (chapters 9-19, 24). Keep in sync with the manual.
'use strict';

/** name -> [signature, description, chapter] */
const FUNCTIONS = {
  // 11 text output
  print: ['print(a, b, …)', 'Print values separated by spaces, then a new line.', 11],
  write: ['write(a, b, …)', 'Print values without separators and without a new line.', 11],
  at: ['at(row, col)', 'Set the print position (row 0–31, column 0–39).', 11],
  ink: ['ink(c)', 'Text colour 0–15.', 11],
  cls: ['cls()', 'Clear the text layer, cursor to 0,0.', 11],
  border: ['border(c)', 'Set the background colour behind every layer (Next register $4A).', 11],
  // 12 input
  key: ['key(KEY_x) -> bool', 'Is the key held down.', 12],
  kempston: ['kempston([n]) -> byte', 'Kempston joystick bits (`JOY_RIGHT`, `JOY_LEFT`, `JOY_DOWN`, `JOY_UP`, `JOY_FIRE`, `JOY_FIRE2`); `n`: 0 = first joystick (default), 1 = second.', 12],
  any_key: ['any_key() -> bool', 'Is any key held down.', 12],
  wait_key: ['wait_key()', 'Wait until all keys are released, then wait for a key press.', 12],
  // 13 time, random, cpu
  vsync: ['vsync()', 'Wait for the next frame (50 per second).', 13],
  pause: ['pause(n)', 'Wait `n` frames.', 13],
  frames: ['frames() -> word', 'Frame counter since the program started.', 13],
  random: ['random(n) -> word', 'Random number 0 … n-1; `random(0)` gives a full 16-bit value.', 13],
  seed: ['seed(w)', 'Start the random sequence from `w` (same seed → same sequence).', 13],
  cpu_speed: ['cpu_speed(s)', '`MHZ_3`, `MHZ_7`, `MHZ_14`, `MHZ_28` (the program starts at 28 MHz).', 13],
  // 14 layer 2
  layer2_visible: ['layer2_visible(on)', 'Show / hide Layer 2.', 14],
  layer2_clip: ['layer2_clip(x1, y1, x2, y2)', 'Show only this window of Layer 2 (corners in pixels, included); `layer2_mode` resets it.', 14],
  layer2_clear: ['layer2_clear(c)', 'Fill the screen with colour `c` (zxnDMA, on core 3.03 the zxnDDMA blitter; very fast).', 14],
  layer2_flip: ['layer2_flip()', 'Double buffering: show the image drawn so far, draw into the other buffer.', 14],
  layer2_mode: ['layer2_mode(m)', '`L2_256` (256x192, default), `L2_320` (320x256) or `L2_640` (640x256, 16 colours).', 14],
  layer2_width: ['layer2_width() -> word', 'Width of the current Layer 2 mode: 256, 320 or 640.', 14],
  layer2_height: ['layer2_height() -> word', 'Height of the current Layer 2 mode: 192 or 256.', 14],
  plot: ['plot(x, y, c)', 'Draw a pixel.', 14],
  point: ['point(x, y) -> byte', 'Read a pixel.', 14],
  hline: ['hline(x, y, len, c)', 'Horizontal line.', 14],
  vline: ['vline(x, y, len, c)', 'Vertical line.', 14],
  line: ['line(x0, y0, x1, y1, c)', 'Line between two points.', 14],
  rect: ['rect(x, y, w, h, c)', 'Rectangle outline.', 14],
  fill_rect: ['fill_rect(x, y, w, h, c)', 'Filled rectangle. On core 3.03 the zxnDDMA blitter fills it (256 × 192 and 320 × 256).', 14],
  rgb: ['rgb(r, g, b) -> byte', 'Build a colour: r, g 0–7, b 0–3.', 14],
  circle: ['circle(x, y, r, c)', 'Circle outline.', 14],
  fill_circle: ['fill_circle(x, y, r, c)', 'Filled circle.', 14],
  ellipse: ['ellipse(x, y, rx, ry, c)', 'Ellipse outline, radii `rx` and `ry`.', 14],
  fill_ellipse: ['fill_ellipse(x, y, rx, ry, c)', 'Filled ellipse.', 14],
  triangle: ['triangle(x0, y0, x1, y1, x2, y2, c)', 'Triangle outline.', 14],
  fill_triangle: ['fill_triangle(x0, y0, x1, y1, x2, y2, c)', 'Filled triangle (corners in any order).', 14],
  layer2_copy: ['layer2_copy(sx, sy, w, h, dx, dy)', 'Copy the `w` × `h` rectangle of the Layer 2 screen at (`sx`, `sy`) to (`dx`, `dy`) with the zxnDMA, e.g. for scrolling. Clipped; the rectangles may overlap. In 640 × 256 use even `sx`, `dx` and `w`.', 14],
  draw_image: ['draw_image(img, x, y [, flip])', 'Draw a picture declared with `asset img = image("file.png")`. `flip`: `FLIP_X` (left-right), `FLIP_Y` (upside down) or both. On core 3.03 the zxnDDMA blitter draws it.', 16],
  draw_image_part: ['draw_image_part(img, x, y, sx, sy, w, h [, flip])', 'Draw the `w` × `h` part of a picture whose top left corner is at (`sx`, `sy`) in the picture, e.g. one tile of a tile sheet. Clipped to the picture and to the screen. `flip`: `FLIP_X`, `FLIP_Y` or both.', 16],
  image_width: ['image_width(img)', 'Width of a picture asset (a compile-time constant).', 16],
  image_height: ['image_height(img)', 'Height of a picture asset (a compile-time constant).', 16],
  image: ['image("file.png")', 'In an `asset` declaration: convert a PNG into a Layer 2 picture at compile time.', 16],
  // 15 palette
  palette: ['palette(layer, index, colour)', '8-bit `RRRGGGBB` colour. `layer`: `PAL_ULA`, `PAL_LAYER2`, `PAL_SPRITES`, `PAL_TEXT`.', 15],
  palette9: ['palette9(layer, index, colour)', '9-bit `RRRGGGBBB` colour.', 15],
  palette_select: ['palette_select(layer, second)', 'Show the first (`false`) or the second (`true`) palette of a layer.', 15],
  rgb9: ['rgb9(r, g, b) -> word', '9-bit colour: r, g, b 0–7.', 15],
  // 16 sprites
  sprite_load: ['sprite_load(first, asset)', 'Upload the sprite patterns of a PNG or .spr asset, starting at pattern slot `first`. `asset` is its name or its number (a byte: 0, 1, ... in the order of the declarations).', 16],
  sprites_visible: ['sprites_visible(on, over_border)', 'Turn the sprite layer on/off, optionally over the border.', 16],
  sprite_collision: ['sprite_collision() -> bool', 'Hardware collision flag: the non-transparent pixels of two sprites overlapped since the last call (port `$303B`, cleared by the read). Find the pair with `sprite[a].overlaps(sprite[b])`.', 16],
  // 17 sound
  beep: ['beep(ch, note, frames)', 'Play a note for a number of frames, in the background.', 17],
  tone: ['tone(ch, period)', 'Square wave; frequency = 109375 / period Hz (period 1–4095).', 17],
  noise: ['noise(ch, period)', 'Noise, period 0–31 (one noise generator per chip).', 17],
  volume: ['volume(ch, v)', 'Volume 0–15.', 17],
  sound_off: ['sound_off(ch)', 'Silence a channel and stop its tune.', 17],
  sound_reset: ['sound_reset()', 'Silence everything.', 17],
  sound_mix: ['sound_mix(ch, tone_on, noise_on)', 'Turn the tone and noise of a channel on or off in the AY mixer.', 17],
  sound_tick: ['sound_tick()', 'Advance the music driver by one frame (called from the frame interrupt).', 17],
  sample_play: ['sample_play(s)', 'Play a `.wav` sample asset once, in the background (zxnDMA to the DAC).', 17],
  sample_loop: ['sample_loop(s)', 'Play a `.wav` sample asset over and over until `sample_stop()`.', 17],
  sample_stop: ['sample_stop()', 'Stop the sample that is playing.', 17],
  sample_playing: ['sample_playing() -> bool', 'Is a sample sounding?', 17],
  music_play: ['music_play(m, chip = 0)', 'Play a `.pt3` music asset on an AY chip (0–2), looping from the module\'s loop position.', 17],
  music_once: ['music_once(m, chip = 0)', 'Play a `.pt3` music asset once, then silence the chip.', 17],
  music_stop: ['music_stop()', 'Stop the music and silence its chip.', 17],
  music_playing: ['music_playing() -> bool', 'Is music playing?', 17],
  play: ['play(ch, "music")', 'Play a PLAY-style tune once, in the background (e.g. `"o4 l8 c e g >c"`).', 17],
  play_loop: ['play_loop(ch, "music")', 'Play a PLAY-style tune in a loop, in the background.', 17],
  playing: ['playing(ch) -> bool', 'Is a beep or tune still playing.', 17],
  note_period: ['note_period(n) -> word', 'AY period of note `n`.', 17],
  ay_write: ['ay_write(chip, reg, value)', 'Write an AY register directly.', 17],
  // 18 copper
  copper_begin: ['copper_begin()', 'Stop the copper and start writing a new list.', 18],
  copper_wait: ['copper_wait(line)', 'Wait until the raster reaches `line`.', 18],
  copper_move: ['copper_move(reg, value)', 'Write Next register `reg` (0–127).', 18],
  copper_start: ['copper_start()', 'Finish the list and run it every frame.', 18],
  copper_stop: ['copper_stop()', 'Stop the copper.', 18],
  // 19 memory
  addr: ['addr(x) -> word', 'Address of a variable, array, element or field.', 19],
  dma_copy: ['dma_copy(src, dst, len)', 'Copy memory with the zxnDMA.', 19],
  dma_fill: ['dma_fill(dst, len, value)', 'Fill memory with the zxnDMA.', 19],
  // 19.2 files
  file_open: ['file_open(name, mode) -> byte', 'Open a file on the SD card: `FILE_READ`, `FILE_WRITE` (create or empty) or `FILE_APPEND`; a handle or `FILE_ERROR`.', 19],
  file_close: ['file_close(h)', 'Close a file or a folder.', 19],
  file_read: ['file_read(h, address, count) -> word', 'Read up to `count` bytes to `address` (`$4000` or above); the number read, 0 at the end.', 19],
  file_write: ['file_write(h, address, count) -> word', 'Write `count` bytes from `address`; the number written.', 19],
  file_getc: ['file_getc(h) -> word', 'The next byte of a file (buffered), or `FILE_EOF` at the end.', 19],
  file_seek: ['file_seek(h, pos)', 'Move to byte `pos` from the start of the file.', 19],
  file_pos: ['file_pos(h) -> long', 'The current position in the file.', 19],
  file_size: ['file_size(h) -> long', 'The size of an open file.', 19],
  file_exists: ['file_exists(name) -> bool', 'Does the file exist?', 19],
  file_delete: ['file_delete(name) -> bool', 'Delete a file.', 19],
  file_opendir: ['file_opendir(path) -> byte', 'Open a folder (`"."`: the current one) for `file_readdir`; a handle or `FILE_ERROR`.', 19],
  file_readdir: ['file_readdir(h, address) -> bool', 'The next folder entry into a 280-byte buffer: attributes (bit 4: a folder), the name ending with 0, time, date, size; false at the end.', 19],
  file_exec: ['file_exec(command) -> bool', 'Run a dot command, e.g. `file_exec("nexload game.nex")` (does not come back when it starts another program).', 19],
  // 9 strings
  len: ['len(s) -> byte', 'Length of a string.', 9],
  sub: ['sub(s, from, count) -> string', 'Part of a string.', 9],
  find: ['find(s, t) -> byte', 'Position of `t` in `s`, or `NOT_FOUND`.', 9],
  val: ['val(s) -> sword', 'Number from a string.', 9],
  str: ['str(x) -> string', 'Number as a string.', 9],
  asc: ['asc(s, i) -> byte', 'Character code at position `i`.', 9],
  chr: ['chr(c) -> string', 'One-character string.', 9],
  upper: ['upper(s) -> string', 'Upper-case copy.', 9],
  lower: ['lower(s) -> string', 'Lower-case copy.', 9],
  // 10 math
  abs: ['abs(x)', 'Absolute value (any number type).', 10],
  min: ['min(a, b)', 'Smaller of two numbers.', 10],
  max: ['max(a, b)', 'Larger of two numbers.', 10],
  clamp: ['clamp(x, lo, hi)', 'Limit `x` to `lo … hi`.', 10],
  sqrt: ['sqrt(x)', 'Square root: integer → `byte`, `fixed` → `fixed`.', 10],
  sin: ['sin(a) -> fixed', 'Sine of a `byte` angle (256 = full circle).', 10],
  cos: ['cos(a) -> fixed', 'Cosine of a `byte` angle (256 = full circle).', 10],
  atan2: ['atan2(y, x) -> byte', 'Angle of a vector (`sword` or `fixed` arguments) as a `byte` angle.', 10],
  round: ['round(f) -> sword', 'Round a `fixed` value to an integer.', 10],
};

/** hardware arrays / objects */
const ARRAYS = {
  memory: ['memory[address]', 'Read or write a byte of memory.', 19],
  nextreg: ['nextreg[reg]', 'Read or write a Next register.', 19],
  port: ['port[port]', 'Read or write an I/O port.', 19],
  sprite: ['sprite[n]', 'Hardware sprite 0–127 (`Sprite` object): `x y pattern mirror_x scale visible`, `position(x, y)`, `show(pattern)`, `hide()`, `update()`, `compose(cols, rows)`, `attach(dx, dy, pattern)`, `overlaps(other)`.', 16],
};

const TYPES = {
  bool: 'Boolean, 1 byte: `true` / `false`.',
  byte: 'Unsigned 8-bit integer, 0 … 255.',
  sbyte: 'Signed 8-bit integer, -128 … 127.',
  word: 'Unsigned 16-bit integer, 0 … 65535.',
  sword: 'Signed 16-bit integer, -32768 … 32767.',
  fixed: '8.8 fixed point number, -128 … 127.996 (literals like `1.25`).',
  long: 'Signed 32-bit integer, -2147483648 … 2147483647.',
  fixed16: '16.16 fixed point number, -32768 … 32767.99998.',
  string: 'String value, up to 64 characters (65 bytes; literals and constants up to 255). By-value copy, `..` concatenates.',
  Sprite: 'Standard library class of a hardware sprite (`sprite[n]`).',
};

const KEYWORDS = [
  'and', 'or', 'not', 'if', 'then', 'elseif', 'else', 'end', 'while', 'do', 'for',
  'function', 'return', 'break', 'const', 'var', 'true', 'false', 'asm', 'struct',
  'class', 'asset', 'interrupt', 'far', 'noinit', 'include', 'self', 'raster', 'frame',
  'extends', 'super',
];

const COLOURS = ['BLACK', 'BLUE', 'RED', 'MAGENTA', 'GREEN', 'CYAN', 'YELLOW', 'WHITE'];
const CONSTANTS = {};
COLOURS.forEach((c, i) => {
  CONSTANTS[c] = `Colour ${i}.`;
  CONSTANTS['BRIGHT_' + c] = `Colour ${i + 8}.`;
});
for (const c of 'ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789') CONSTANTS['KEY_' + c] = 'Key code for `key()`.';
for (const k of ['SPACE', 'ENTER', 'CAPS', 'SYM']) CONSTANTS['KEY_' + k] = 'Key code for `key()`.';
for (const j of ['RIGHT', 'LEFT', 'DOWN', 'UP', 'FIRE', 'FIRE2']) CONSTANTS['JOY_' + j] = 'Kempston bit, test with `kempston() & JOY_' + j + '`.';
[3, 7, 14, 28].forEach((m, i) => (CONSTANTS['MHZ_' + m] = `CPU speed ${m} MHz (= ${i}) for \`cpu_speed()\`.`));
CONSTANTS.NOT_FOUND = '255, returned by `find()`.';
CONSTANTS.FLIP_X = '1: `draw_image` / `draw_image_part` mirror the picture left-right.';
CONSTANTS.FLIP_Y = '2: `draw_image` / `draw_image_part` draw the picture upside down.';
CONSTANTS.TRANSPARENT = '`$E3`, the transparent colour of Layer 2 and sprites.';
for (const p of ['ULA', 'LAYER2', 'SPRITES', 'TEXT']) {
  CONSTANTS['PAL_' + p] = 'Palette selector for `palette()` / `palette9()`.';
  CONSTANTS['PAL_' + p + '_2'] = 'The second palette of the layer, for `palette()` / `palette9()`; shown with `palette_select()`.';
}
CONSTANTS.L2_256 = 'Layer 2 256x192, 256 colours, for `layer2_mode()`.';
CONSTANTS.L2_320 = 'Layer 2 320x256, 256 colours, for `layer2_mode()`.';
CONSTANTS.L2_640 = 'Layer 2 640x256, 16 colours, for `layer2_mode()`.';
CONSTANTS.FILE_READ = '`file_open()` mode: read an existing file.';
CONSTANTS.FILE_WRITE = '`file_open()` mode: create or empty a file for writing.';
CONSTANTS.FILE_APPEND = '`file_open()` mode: open or create a file, write at its end.';
CONSTANTS.FILE_ERROR = '255: `file_open()` / `file_opendir()` failed; see `file_status`.';
CONSTANTS.FILE_EOF = '`$FFFF`: `file_getc()` at the end of the file.';
CONSTANTS.file_status = 'The esxDOS error code of the last file call (0: no error).';

module.exports = { FUNCTIONS, ARRAYS, TYPES, KEYWORDS, CONSTANTS };
