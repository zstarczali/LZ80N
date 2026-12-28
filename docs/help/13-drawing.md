## Drawing

Pixels, lines and shapes on Layer 2, the picture behind the text and the sprites.

A colour is a `byte` made by `rgb`. The picture is 256 x 192 pixels, or 320 x 256 and 640 x 256 after `layer2_mode`. Pixel 0, 0 is the top left corner. Call `layer2_visible(true)` first, or nothing is seen.

### `rgb(r, g, b) -> byte`

Makes a colour from red, green and blue.

| Parameter | Meaning |
|-----------|---------|
| `r`, `g` | 0 to 7 |
| `b` | 0 to 3 |

```lua
const ORANGE = 0xF0
byte sky = rgb(1, 3, 3)
print(sky, rgb(7, 7, 3), rgb(7, 4, 0) == ORANGE)    --> 47 255 true
```

* The bits are `RRRGGGBB`, so a colour can be written as a number too.
* `0xE3` (bright pink) is `TRANSPARENT`.

See also: `palette`, `rgb9`, `TRANSPARENT`

### `plot(x, y, c)`

Draws one pixel.

```lua
layer2_visible(true)
layer2_clear(0)
for i = 1, 200 do
    plot(random(256), byte(random(192)), byte(random(255)) + 1)
end
```

* Pixels below the picture are ignored.

See also: `point`, `hline`, `fill_rect`

### `point(x, y) -> byte`

The colour of a pixel.

```lua
layer2_visible(true)
layer2_clear(0)
plot(10, 20, 0xFF)
print(point(10, 20), point(11, 20))     --> 255 0
```

See also: `plot`

### `hline(x, y, len, c)`, `vline(x, y, len, c)`

A horizontal line to the right, and a vertical line downwards, `len` pixels long.

```lua
layer2_visible(true)
hline(0, 96, 256, rgb(7, 0, 0))
vline(128, 0, 192, rgb(0, 7, 0))
```

* Both are faster than `line`.

See also: `line`, `rect`

### `line(x0, y0, x1, y1, c)`

A line from (`x0`, `y0`) to (`x1`, `y1`), both ends included.

```lua
layer2_visible(true)
for i = 0, 15 do
    line(0, 0, word(i) * 17, 191, rgb(i / 2, 7, 1))
end
```

See also: `hline`, `triangle`

### `rect(x, y, w, h, c)`, `fill_rect(x, y, w, h, c)`

The outline of a rectangle, and a filled one. (`x`, `y`) is its top left corner, `w` and `h` its size.

```lua
layer2_visible(true)
byte hp = 70
rect(20, 10, 104, 12, 0xFF)                     -- a bar for the energy
fill_rect(22, 12, hp, 8, rgb(7, 1, 0))
fill_rect(22 + word(hp), 12, 100 - hp, 8, 0)
```

* The coordinates have no sign: a rectangle cannot start left of the screen or above it.
* On core 3.03 the zxnDDMA blitter fills it, in the 256 and 320 pixel modes.

See also: `layer2_clear`, `hline`

### `circle(x, y, r, c)`, `fill_circle(x, y, r, c)`

A circle with its middle at (`x`, `y`) and the radius `r` (0 to 255): the outline, and filled.

```lua
layer2_visible(true)
fill_circle(128, 96, 40, rgb(7, 6, 0))
circle(128, 96, 44, 0xFF)
circle(-10, 96, 30, rgb(0, 7, 3))       -- partly off the screen
```

* It may hang off any edge of the screen: `x` and `y` are `sword`.
* In the 640 pixel mode a pixel is half as wide: use `ellipse` with twice the radius across.

See also: `ellipse`, `triangle`

### `ellipse(x, y, rx, ry, c)`, `fill_ellipse(x, y, rx, ry, c)`

An ellipse with the radius `rx` across and `ry` down: the outline, and filled.

```lua
layer2_visible(true)
fill_ellipse(128, 150, 60, 12, rgb(1, 1, 1))    -- a shadow
```

See also: `circle`

### `triangle(x0, y0, x1, y1, x2, y2, c)`

The outline of a triangle.

```lua
layer2_visible(true)
triangle(128, 20, 60, 160, 196, 160, 0xFF)
```

See also: `fill_triangle`, `line`

### `fill_triangle(x0, y0, x1, y1, x2, y2, c)`

A filled triangle, the corners in any order. They may be off the screen.

```lua
layer2_visible(true)
fill_triangle(128, 20, 60, 160, 196, 160, rgb(0, 5, 2))
```

See also: `triangle`

### `layer2_clear(c)`

Fills the picture with one colour.

```lua
layer2_visible(true)
layer2_clear(rgb(0, 1, 2))
```

* It uses the DMA (on core 3.03 the faster zxnDDMA): a full 256 x 192 picture takes less than a frame. `TRANSPARENT` shows the background colour behind it.

See also: `cls`, `layer2_visible`, `fill_rect`

### `layer2_flip()`

Shows the picture drawn so far, and goes on drawing into a second, hidden one. So nobody sees the drawing itself, and nothing flickers.

```lua
layer2_visible(true)
byte x = 0
while not key(KEY_SPACE) do
    layer2_clear(0)
    fill_circle(x, 96, 12, rgb(7, 3, 0))
    x += 2
    layer2_flip()
end
```

* The hidden picture is the one before the last: draw everything in every round, or clear first.

See also: `vsync`, `layer2_clear`

### `layer2_mode(m)`

Changes the size of the picture.

| Mode | Size |
|------|------|
| `L2_256` | 256 x 192, 256 colours (the default) |
| `L2_320` | 320 x 256, 256 colours, over the border too |
| `L2_640` | 640 x 256, 16 colours: 0 to 15 of the palette |

```lua
layer2_mode(L2_320)
layer2_visible(true)
fill_rect(0, 0, layer2_width(), 20, rgb(0, 0, 2))
print(layer2_width())           --> 320
```

* Every drawing function works in every mode; shapes are clipped to the size.
* Changing the mode of a picture on the screen: draw everything again afterwards.
* In `L2_640` the colour is a palette number. Load the 16 colours with `palette(PAL_LAYER2, i, colour)`.

See also: `layer2_width`, `palette`

### `layer2_width() -> word`, `layer2_height() -> word`

The size of the picture in the mode of now: 256, 320 or 640, and 192 or 256.

```lua
word middle = layer2_width() / 2
print(middle, layer2_height())      --> 128 192
```

See also: `layer2_mode`

### `layer2_clip(x1, y1, x2, y2)`

Shows only a window of the picture, from the corner (`x1`, `y1`) to (`x2`, `y2`), both included.

```lua
layer2_visible(true)
layer2_clear(rgb(0, 0, 2))
layer2_clip(16, 16, 239, 175)      -- a frame 16 pixels wide is hidden
```

* Drawing outside the window still works, it is only not seen.
* The corners are pixels in every mode, but X moves in steps of 2 pixels in `L2_320` and 4 in `L2_640`.
* `layer2_mode` shows the whole picture again.

See also: `layer2_visible`, `layer2_mode`

### `layer2_visible(on)`

Shows or hides the picture. It is hidden when a program starts.

```lua
layer2_visible(true)
```

See also: `layer2_clear`

### `layer2_copy(sx, sy, w, h, dx, dy)`

Copies a rectangle of the picture to another place of it, with the DMA. The quick way to scroll.

| Parameter | Meaning |
|-----------|---------|
| `sx`, `sy` | the top left corner of what is copied |
| `w`, `h` | its size |
| `dx`, `dy` | where it goes |

```lua
layer2_visible(true)
while not key(KEY_SPACE) do
    vsync()
    layer2_copy(2, 0, 254, 192, 0, 0)               -- 2 pixels to the left
    vline(254, 0, 192, byte(random(256)))           -- what comes in
    vline(255, 0, 192, byte(random(256)))
end
```

* The two rectangles may overlap. What is off the screen is left out.
* In `L2_640` use even `sx`, `dx` and `w`: with odd ones it is much slower.
* It works inside the picture being drawn, not between the two of `layer2_flip`.

See also: `draw_image_part`, `layer2_flip`

### Drawing constants

| Name | Meaning |
|------|---------|
| `TRANSPARENT` | `0xE3`, the colour through which the background is seen |
| `L2_256` | 256 x 192 for `layer2_mode` |
| `L2_320` | 320 x 256 |
| `L2_640` | 640 x 256 |

See also: `layer2_mode`, `rgb`
