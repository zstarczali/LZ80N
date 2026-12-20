## Time and random numbers

Frames, waiting, measuring, chance.

### `vsync()`

Waits for the next frame, 50 in a second. A game loop calls it once in every round.

```lua
byte t = 0
while not key(KEY_SPACE) do
    vsync()
    t += 1
    at(0, 0)
    write(t, "  ")
end
```

* With `interrupt raster` handlers it returns at the bottom of the display: the best moment to move sprites and change the picture.

See also: `pause`, `frames`, `layer2_flip`

### `pause(n)`

Waits `n` frames; 50 is a second.

```lua
print("ready...")
pause(50)
print("go!")
```

* Tunes go on while it waits.

See also: `vsync`, `frames`, `wait_key`

### `frames() -> word`

The number of frames since the program started. It starts again from 0 after about 21 minutes.

```lua
word start = frames()
word n = 0
for i = 1, 5000 do n += i end
print((frames() - start) * 20, "ms")
```

* The difference of two values is right even when the counter passed 65535 in between.

See also: `vsync`, `pause`

### `random(n) -> word`

A random number from 0 to `n` - 1.

```lua
byte dice = byte(random(6)) + 1
if dice >= 1 and dice <= 6 then print("ok") end     --> ok
byte x = byte(random(240))
if random(100) < 25 then x = 0 end      -- in 25 of 100 cases
```

* `random(0)` gives any 16-bit number.
* The result is a `word`: write `byte(random(6))` for a `byte`.
* For another sequence in every game call `seed(frames())` after the player's first key press.

See also: `seed`

### `seed(w)`

Starts the random numbers from `w`. The same number gives the same sequence.

```lua
seed(1234)
word a = random(1000)
seed(1234)
print(a == random(1000))        --> true
```

* Useful for levels made by chance that must look the same every time.

See also: `random`, `frames`

### `cpu_speed(s)`

Sets the speed of the processor. A program starts at 28 MHz, the fastest.

```lua
cpu_speed(MHZ_28)
```

See also: `vsync`

### Speeds

| Name | Value |
|------|-------|
| `MHZ_3` | 0: 3.5 MHz |
| `MHZ_7` | 1: 7 MHz |
| `MHZ_14` | 2: 14 MHz |
| `MHZ_28` | 3: 28 MHz |
