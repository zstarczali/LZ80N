## Interrupts and the copper

Code that runs at a given moment of every frame, beside the main program.

### `interrupt`, `frame`, `raster`

`interrupt frame` runs in every frame. `interrupt raster(n)` runs when the display reaches the line `n`.

```lua
word ticks = 0
interrupt frame
    ticks += 1
end
interrupt raster(96)
    nextreg[0x4A] = 0x03        -- the background turns blue half way down
end
interrupt raster(191)
    nextreg[0x4A] = 0
end
pause(5)
print(ticks >= 4)               --> true
```

* Keep it short: the main program stands still meanwhile.
* Do not print or draw in it.
* A function called from a handler cannot be called from the main program too, as its variables have fixed places: the compiler reports it. Copy the function under another name.
* Lines: 0 to 191 are the display, 192 and above the bottom border, about 280 to 311 the top one. The number is a constant, and each line has one handler.
* A variable bigger than a byte may change while the main program reads it: read it twice, or keep the counter in a `byte`.

See also: `copper_begin`, `vsync`, `nextreg`

### `copper_begin()`, `copper_start()`, `copper_stop()`

The copper is a small helper processor: it writes Next registers at given lines, in every frame, without the CPU. `copper_begin()` starts a new list, `copper_start()` finishes and runs it.

```lua
copper_begin()                  -- a rainbow behind everything
for i = 0, 23 do
    copper_wait(word(i) * 8)
    copper_move(0x4A, rgb(i & 7, i / 2 & 7, 2))
end
copper_start()
wait_key()
copper_stop()
```

* Make a new list right after `vsync()`.

See also: `copper_wait`, `copper_move`, `interrupt`

### `copper_wait(line)`

In a copper list: wait until the display reaches this line.

See also: `copper_begin`

### `copper_move(reg, value)`

In a copper list: write the value into the Next register `reg` (0 to 127).

* `0x4A` is the background colour, `0x16` and `0x17` scroll Layer 2 in 256 x 192.

See also: `copper_begin`, `nextreg`
