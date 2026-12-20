## Memory, registers and ports

Reading and writing addresses, and copying blocks.

### `memory[address]`

One byte of the memory.

```lua
byte t[] = {10, 20, 30}
word a = addr(t)
memory[a + 1] = 99
print(memory[a], t[1])          --> 10 99
```

* The address is the one the CPU sees. Below `0x4000` other memory may be mapped: Layer 2 and `far` arrays use it.
* Writing to a wrong address can stop the program.

See also: `addr`, `dma_copy`, `far`

### `addr(x) -> word`

Where a variable, an array, an element or a field is in the memory.

```lua
word scores[4]
print(addr(scores[2]) - addr(scores[0]))    --> 4
```

* A string starts with its length: the characters are from `addr(s) + 1` on.
* Not for `far` arrays and constants.

See also: `memory`, `file_write`

### `dma_copy(src, dst, len)`

Copies `len` bytes from the address `src` to `dst`, much faster than a loop.

```lua
byte level[] = {1, 2, 3, 4}
byte backup[4]
dma_copy(addr(level), addr(backup), 4)
print(backup[3])                --> 4
```

* For an array of words `len` is twice the number of elements.

See also: `dma_fill`, `addr`

### `dma_fill(dst, len, value)`

Fills `len` bytes from the address `dst` on with one value.

```lua
byte map[768]
dma_fill(addr(map), 768, 7)
print(map[0], map[767])         --> 7 7
```

See also: `dma_copy`

### `nextreg[n]`

A register of the Next, 0 to 255.

```lua
nextreg[0x4A] = 0x03            -- the background: blue
byte machine = nextreg[0x00]
```

| Register | Meaning |
|----------|---------|
| `0x07` | the CPU speed |
| `0x12` | the first bank of Layer 2 |
| `0x14` | the transparent colour |
| `0x15` | sprites on, the order of the layers |
| `0x16`, `0x17` | scroll Layer 2 across and down (256 x 192) |
| `0x4A` | the background colour |

* Scrolling with `0x16` moves the whole picture without copying anything.

See also: `port`, `copper_move`, `interrupt`

### `port[n]`

An input / output port, a 16-bit number.

```lua
byte row = port[0x7FFE]         -- the keys SPACE to B
port[0x243B] = 0x4A
```

See also: `nextreg`, `key`
