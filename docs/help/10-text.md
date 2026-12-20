## Text on the screen

Printing, the print position and the 16 text colours.

The text layer has 32 rows of 40 characters over the whole display, border included. The 256 x 192 area in the middle is rows 4 to 27, columns 4 to 35.

### `print(a, b, ...)`

Prints values with a space between them, then goes to a new line.

```lua
byte lives = 3
print("Lives:", lives)          --> Lives: 3
print(1.5, -7, true, "ok")      --> 1.5 -7 true ok
```

* It takes numbers, `bool` values and texts, any number of them. `print("")` prints an empty line.
* Each value is calculated in its own type: with `byte m = 20`, `print(m * 13)` shows 4. Write `word(m) * 13` for 260.
* A long line goes on in the next row. At the bottom the text scrolls up.
* It shows the characters 32 to 126; there are no accented letters.

See also: `write`, `at`, `ink`, `str`

### `write(a, b, ...)`

Prints values without spaces between them, and stays in the line.

```lua
write("Score ")
write(120, "/", 500)
print("!")                      --> Score 120/500!
```

* A shorter number leaves the end of a longer one on the screen. Write a space after it: `write(hp, " ")`.

See also: `print`, `at`

### `at(row, col)`

Sets where the next `print` or `write` starts.

| Parameter | Meaning |
|-----------|---------|
| `row` | 0 to 31, from the top |
| `col` | 0 to 39, from the left |

```lua
cls()
at(10, 12)
ink(BRIGHT_YELLOW)
write("GAME OVER")
```

* The **row comes first**, unlike the `x, y` of the drawing functions.
* A character is 8 x 8 pixels. Column 4, row 4 is the pixel 0, 0 of the 256 x 192 picture.

See also: `write`, `cls`

### `ink(c)`

Sets the colour of the text printed from now on, 0 to 15.

```lua
for c = 1, 15 do
    ink(c)
    write("colour ", c, " ")
end
ink(WHITE)
```

* Text already on the screen keeps its colour.
* The numbers have names: see the table of colours below.
* To change a colour itself: `palette(PAL_TEXT, 2 * c + 1, ...)`.

See also: `print`, `border`, `BLACK`

### `cls()`

Clears the text and puts the print position to the top left corner.

```lua
cls()
print("a clean screen")
```

* It clears the text layer only; `layer2_clear` clears the picture.

See also: `at`, `layer2_clear`

### `border(c)`

Sets the background colour behind every layer, 0 to 15: the border, and everywhere else where nothing is drawn.

```lua
border(BLUE)
print("hello")
```

* For any of the 256 colours write the register: `nextreg[0x4A] = rgb(1, 0, 2)`.

See also: `ink`, `BLACK`

### Text colours

| Name | Value |
|------|-------|
| `BLACK` | 0 |
| `BLUE` | 1 |
| `RED` | 2 |
| `MAGENTA` | 3 |
| `GREEN` | 4 |
| `CYAN` | 5 |
| `YELLOW` | 6 |
| `WHITE` | 7 |
| `BRIGHT_BLACK` | 8, dark grey |
| `BRIGHT_BLUE` | 9 |
| `BRIGHT_RED` | 10 |
| `BRIGHT_MAGENTA` | 11 |
| `BRIGHT_GREEN` | 12 |
| `BRIGHT_CYAN` | 13 |
| `BRIGHT_YELLOW` | 14 |
| `BRIGHT_WHITE` | 15 |

* These are for `ink`. The drawing functions take an 8-bit colour from `rgb` instead.

See also: `ink`, `rgb`
