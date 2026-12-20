## Palettes

Changing colours without drawing anything again.

### `palette(layer, index, colour)`

Gives the colour number `index` another colour, made by `rgb`.

| Parameter | Meaning |
|-----------|---------|
| `layer` | `PAL_LAYER2`, `PAL_SPRITES`, `PAL_TEXT` or `PAL_ULA` |
| `index` | 0 to 255: at the start every number shows itself as a colour |
| `colour` | the new colour, from `rgb` |

```lua
layer2_visible(true)
fill_rect(50, 50, 100, 60, 16)
byte phase = 0
while not key(KEY_SPACE) do
    vsync()
    palette(PAL_LAYER2, 16, rgb(phase / 8, 0, 3))   -- the box changes colour
    phase = (phase + 1) & 63
end
```

* Everything drawn with that number changes at once: for flashes, fades, flowing water.
* The text colour `c` of `ink` is the entry `2 * c + 1` of `PAL_TEXT`.

See also: `palette9`, `rgb`, `PAL_LAYER2`

### `palette9(layer, index, colour)`

The same with a 9-bit colour from `rgb9`, which has 8 steps of blue too.

```lua
palette9(PAL_LAYER2, 20, rgb9(1, 2, 5))
```

See also: `rgb9`, `palette`

### `rgb9(r, g, b) -> word`

A 9-bit colour for `palette9`: red, green and blue from 0 to 7.

```lua
print(rgb9(7, 7, 7), rgb9(0, 0, 1))     --> 511 1
```

See also: `palette9`, `rgb`

### `palette_select(layer, second)`

Every layer has two palettes. This shows the first (`false`) or the second one (`true`): a whole set of colours changes at once.

```lua
for i = 0, 255 do
    palette(PAL_LAYER2_2, i, i & 0b10010010 >> 1)   -- prepare a darker one
end
palette_select(PAL_LAYER2, true)                    -- night
```

See also: `palette`

### Palette names

| Name | Meaning |
|------|---------|
| `PAL_LAYER2` | the picture |
| `PAL_SPRITES` | the sprites |
| `PAL_TEXT` | the text |
| `PAL_ULA` | the ULA screen |
| `PAL_LAYER2_2` | the second palette of the picture |
| `PAL_SPRITES_2` | the second palette of the sprites |
| `PAL_TEXT_2` | the second palette of the text |
| `PAL_ULA_2` | the second palette of the ULA screen |

See also: `palette`, `palette_select`
