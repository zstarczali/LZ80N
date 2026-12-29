# Debug information

`lz80nc game.lz80n --debug` writes `game.dbg.json` next to `game.nex` (with `-o
build/game.nex` it is `build/game.dbg.json`). A debugger or an IDE can show the
source line where the program stands, set breakpoints on lines, and show the
variables with it. The `.nex` is byte for byte the same with and without
`--debug`.

* `--debug` cannot be used with `--sjasmplus`: the addresses come from the
  built-in assembler.
* For step by step debugging compile with `-O0 --debug`. With the optimiser the
  file is right too, but a statement can be shorter than expected or have no
  code of its own, and then it is not in the list.
* The self-hosted compiler on the Next does not write this file.

`lz80nc game.lz80n --check` is for editors: it compiles and assembles, writes no
file, and only reports the errors.

## The file

JSON, UTF-8. All numbers are decimal. New versions may add keys; `version` goes
up only when something that is here changes its meaning. Ignore what you do not
know.

| Key | |
|---|---|
| `format`, `version` | `"lz80n-debug"`, `1` |
| `compiler` | the version of `lz80nc` |
| `optimized` | `false` with `-O0` |
| `nexSize`, `nexFnv1a` | size of the `.nex` and its 32-bit FNV-1a hash: to see whether the file belongs to that program |
| `files`, `statements`, `functions`, `variables`, `constants`, `structs`, `calls` | lists, below |

Lines and columns begin at 1, columns count characters. `file` is an index into
`files`.

**Addresses and pages.** `start`, `end`, `address` and `return` are addresses of
the CPU (0..65535). `page` is the number of the 8K page that holds the byte,
as in the MMU registers `$50`-`$57`. From `$8000` up the pages are fixed, there
the address is enough. Banked functions run at `$4000`-`$5FFF`: there compare
NextReg `$52` with `page`, too.

### files

`{ "path": "/home/me/game.lz80n" }`, the absolute path. The first one is the main
program, the others are the included files. `{ "library": "sprites" }` is a module of
the standard library: it has no file on the disk, step over it.

### statements

```json
{ "file": 0, "line": 14, "col": 5, "start": 32840, "end": 32849, "page": 4, "asm": false }
```

The code from `start` up to, but not including, `end`. The ranges do not overlap. One
statement can have several ranges: the head of a `for` is at the start of the loop (first
value) and at its end (step and test). A `while` has its test where the loop
begins, `elseif` a range of its own. In an `asm` block every line with an
instruction is one entry with `"asm": true`. The entry on the line of a
function's `end` is its return.

Code between the ranges belongs to no statement: the start of the program and the
runtime library. Step out of it.

### functions

```json
{ "name": "Ship.move", "file": 0, "line": 20, "endLine": 31, "address": 16384, "page": 30,
  "banked": true, "mainPart": false, "interrupt": false, "returns": "word" }
```

* `banked`: runs at `$4000` in its own `page`. It is called through a short piece of code in
  the resident area and `rt_bcall`, which map the page. The function returns into `rt_bcall`;
  above that address stand on the stack the previous page (`push af`, so in the high byte) and
  then the return address of the caller.
* `mainPart`: a part of the main program that was moved into a page because the program is
  large. For the user it is not a function.
* `interrupt`: an `interrupt` handler.
* `returns`: the type of the result, or `null`. An 8-bit result and `bool` is in `A`, a 16-bit
  one in `HL`, a 32-bit one in `DE:HL`. Strings and structs are in a buffer of
  the function.

The program itself is not in the list.

### variables

```json
{ "name": "things", "kind": "global", "function": null, "type": "Thing", "dims": [4],
  "byRef": false, "file": 0, "line": 12, "address": 36429 }
```

* `kind`: `global`, `local`, `parameter` or `far`. `function` is `null` in the main program. A
  local of the main program belongs to the block where it stands; the name can be there
  more than once.
* `type`: the name of a type of the language or of a struct. `dims`: the dimensions of an
  array, `[]` when it is none. The elements stand row after row, the last index changes the fastest.
* `byRef`: at `address` stands a 16-bit pointer to the value (structs and strings as
  parameters, `self` in a method).
* A `far` array has no `address` but a `page`: its first 8K page, where it begins at the first byte. It
  goes on in the next pages.

**All variables have a fixed address**, locals and parameters too. Before a call that
can come back to the same function (recursion) the caller's variables are saved on the
stack, and restored after it. So at the address stand the values of the
innermost call.

| Type | Bytes | |
|---|---|---|
| `byte`, `bool`, `sbyte` | 1 | |
| `word`, `sword` | 2 | low byte first |
| `fixed` | 2 | signed, 8 bits of fraction |
| `long` | 4 | signed, low byte first |
| `fixed16` | 4 | signed, 16 bits of fraction |
| `string` | 65 | the length, then the characters |

### constants

`{ "name": "LIMIT", "function": null, "value": 7, "file": 0, "line": 2 }`. Constants are
not in memory; the value stands here.

### structs

```json
{ "name": "Thing", "extends": null, "size": 5, "fields": [
  { "name": "id", "type": "byte", "dims": [], "offset": 0 },
  { "name": "pos", "type": "Point", "dims": [], "offset": 1 }] }
```

Classes are here too. `fields` has the inherited fields as well.

### calls

`{ "return": 32892, "page": 4, "to": "touch" }`: the address behind each `call` of a function
of the program. "Step over" can stop there, and a word on the stack that is in this list is most
likely a return address: that makes a call stack.
