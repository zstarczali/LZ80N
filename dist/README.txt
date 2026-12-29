===============================================================================
  LZ80N @VERSION@  --  The simplicity of Lua. The power of Z80N.
  Package: @PLATFORM@
===============================================================================

LZ80N is a statically typed, Lua-inspired programming language for the
ZX Spectrum Next. The compiler, lz80nc, turns LZ80N source code into native
Z80N machine code and packs it into a .nex file that runs on the Next or in
an emulator. No interpreter, no virtual machine, no garbage collector.

Home page and source code:  https://github.com/zstarczali/LZ80N


CONTENTS
--------
  1. What is in this package
  2. Installation (Windows, macOS, Linux; x64 and ARM64)
  3. Your first program
  4. Running a program (real Next, CSpect, ZEsarUX)
  5. Compiler command line
  6. The language in one page
  7. Examples
  8. Troubleshooting
  9. Licences


1. WHAT IS IN THIS PACKAGE
--------------------------

  lz80nc / lz80nc.exe        the LZ80N compiler (with a built-in Z80N assembler)
  sjasmplus / sjasmplus.exe  SjASMPlus @SJASM@, an optional external assembler
                             (lz80nc --sjasmplus auto finds it in this folder)
  docs/manual-en.pdf         Programmer's manual (English)
  docs/manual-hu.pdf         Programozói kézikönyv (magyar)
  docs/*.md                  the same manuals and the technical specification
                             as Markdown text
  examples/                  26 example programs, their pictures and
                             the include files of modules.lz80n (lib/)
  next/lz80n/                the compiler and the LZ80N IDE that run on the
                             Next itself: copy the folder to the SD card,
                             then .cd /lz80n and .nexload ide.nex (2 MB Next);
                             the example programs are in it too;
                             see next/lz80n/README.txt
  README.txt                 this file
  CHANGELOG.md               what is new in each version
  LICENSE                    LZ80N licence (MIT)
  licenses/                  SjASMPlus licence

The packages:

  lz80n-@VERSION@-windows-x64.zip      Windows 10/11, Intel/AMD 64-bit
  lz80n-@VERSION@-windows-arm64.zip    Windows 11 on ARM (Snapdragon etc.)
  lz80n-@VERSION@-macos-x64.tar.gz     macOS on Intel Macs
  lz80n-@VERSION@-macos-arm64.tar.gz   macOS on Apple Silicon (M1/M2/M3/M4)
  lz80n-@VERSION@-linux-x64.tar.gz     Linux, Intel/AMD 64-bit (glibc 2.35+)
  lz80n-@VERSION@-linux-arm64.tar.gz   Linux on ARM64 (Raspberry Pi 4/5 with a
                                       64-bit OS, ARM servers; glibc 2.35+)
  lz80n-@VERSION@-zxnext-sdcard.zip    only the Next's own compiler and
                                       the LZ80N IDE (next/ above)


2. INSTALLATION
---------------

Unpack the archive anywhere. Nothing else is needed: the compiler and the
assembler are in the same folder. To call lz80nc from any folder, add the
folder to your PATH (optional).

Windows (x64 and ARM64)
  1. Right-click the .zip -> Extract All..., e.g. to C:\LZ80N
  2. Open PowerShell or Command Prompt in that folder:
         cd C:\LZ80N
         .\lz80nc --version
  3. Optional, PATH: Start -> "Edit environment variables for your account"
     -> Path -> New -> C:\LZ80N
  * If SmartScreen warns about an unknown publisher: "More info" ->
    "Run anyway" (the programs are not code-signed).
  * Windows on ARM: lz80nc is a native ARM64 program; sjasmplus.exe is the
    official x64 build, which Windows 11 runs through its built-in x64
    emulation.

macOS (Intel and Apple Silicon)
  1. Unpack:
         tar xzf lz80n-@VERSION@-macos-arm64.tar.gz      (or -macos-x64)
         cd lz80n-@VERSION@-macos-arm64
  2. The programs are not notarised, so remove the download quarantine once:
         xattr -dr com.apple.quarantine .
  3. Check:
         ./lz80nc --version
  4. Optional, PATH (zsh):
         echo 'export PATH="$PATH:'"$PWD"'"' >> ~/.zshrc
  * Pick the package that matches your Mac: Apple menu -> About This Mac ->
    "Chip: Apple ..." = arm64, "Processor: Intel ..." = x64.

Linux (x64 and ARM64)
  1. Unpack:
         tar xzf lz80n-@VERSION@-linux-x64.tar.gz        (or -linux-arm64)
         cd lz80n-@VERSION@-linux-x64
  2. Check:
         ./lz80nc --version
  3. Optional, PATH (bash):
         echo 'export PATH="$PATH:'"$PWD"'"' >> ~/.bashrc
  * `uname -m` tells your platform: x86_64 = x64, aarch64 = arm64.
  * The programs need glibc 2.35 or newer (Ubuntu 22.04, Debian 12,
    Fedora 36 and later). lz80nc needs no assembler of its own; for
    --sjasmplus, if the bundled sjasmplus does not start, build it from
    source (https://github.com/z00m128/sjasmplus).


3. YOUR FIRST PROGRAM
---------------------

Save this as hello.lz80n:

    -- my first LZ80N program
    ink(BRIGHT_YELLOW)
    print("Hello, Next!")

    for i = 1, 10 do
        ink(i)
        print("line ", i, ": ", i * i)
    end

Compile it:

    lz80nc hello.lz80n          (Windows: lz80nc.exe hello.lz80n)

This writes hello.asm (the generated assembly) and hello.nex (the program).
Or try an example from the package:

    lz80nc examples/shooter.lz80n


4. RUNNING A PROGRAM
--------------------

ZX Spectrum Next (real hardware or a clone)
  Copy the .nex file to the SD card, start the Next, and choose the file in
  the Browser (or type .nexload hello.nex in NextBASIC).

CSpect emulator (Windows; macOS/Linux with Mono)  -- https://mdf200.itch.io/cspect
  Run the .nex directly:
      CSpect.exe -w3 -zxnext -mmc=./ hello.nex
  With NextZXOS installed on an SD image you can also start it from the
  Browser like on the real machine (see CSpect's readme).

ZEsarUX  -- https://github.com/chernandezba/zesarux
  Machine: ZX Spectrum Next, then Smartload the .nex file.

The program takes over the machine: it runs until you reset.


5. COMPILER COMMAND LINE
------------------------

    lz80nc <input.lz80n> [options]

    -o FILE          output .nex file (default: next to the source)
    -S               stop after writing the assembly (.asm)
    -O0              no peephole optimisation
    --bank-all       put every function into its own code page (to try
                     code banking; normally automatic)
    --debug          also write a debug file (.dbg.json) for debuggers, see
                     docs/debug.md
    --check          only report the errors, write no file
    --sjasmplus PATH assemble with this SjASMPlus instead of the built-in
                     assembler (auto: the one next to lz80nc)
    --export-selfhost DIR
                     the compiler and the LZ80N IDE for the Next (see next/)
    -V, --version    print the version
    -h, --help       short help

Errors look like  file.lz80n:12:5: error: message  and the compiler reports
as many as it can find in one run. Relative asset paths (PNG files) are
relative to the source file.

With --sjasmplus auto the SjASMPlus used is the first of: the SJASMPLUS
environment variable, sjasmplus next to lz80nc, sjasmplus on the PATH.


6. THE LANGUAGE IN ONE PAGE
---------------------------

(The manuals in docs/ explain everything in detail, with examples.)

    -- comment
    byte lives = 3                 -- 0..255
    sbyte dx = -1                  -- -128..127
    word score = 0                 -- 0..65535
    sword speed = -300             -- -32768..32767
    fixed angle = 1.5              -- 8.8 fixed point, -128..127.99
    long big = 2000000000          -- 32-bit
    fixed16 x = 1000.0001          -- 16.16 fixed point
    bool alive = true
    string name = "Ann"            -- up to 64 characters
    const MAX = 10                 -- compile-time constant

    byte map[24][32]               -- arrays, up to 4 dimensions
    byte table[] = {1, 2, 4, 8}    -- with an initialiser list
    far byte level[40000]          -- big data in the Next's memory banks
    include "lib/enemies.lz80n"    -- another source file (top level, once)

    if score > 100 and alive then ... elseif ... else ... end
    while lives > 0 do ... end
    for i = 0, 9 do ... end        -- also: for i = 10, 0, -2 do
    score += 10                    -- also -= *= /= %= &= |= <<= >>=

    function add(word a, word b) -> word
        return a + b
    end

    function fact(word n) -> word  -- recursion works
        if n <= 1 then return 1 end
        return n * fact(n - 1)
    end

    class Enemy                    -- structs and classes with methods
        word x
        word y
        function move()
            self.y += 1
        end
    end
    Enemy enemies[8]
    enemies[0].move()

    interrupt frame                -- runs 50 times a second
        ...
    end

Built-in and library functions (selection):
    text      print write at ink cls border
    input     key(KEY_SPACE) kempston() any_key() wait_key()
    time      vsync() pause(n) frames() random(n) seed(n) cpu_speed(MHZ_28)
    math      abs min max clamp sqrt sin cos atan2 round
    strings   len sub find val str asc chr upper lower  ..  (concatenation)
    Layer 2   layer2_visible layer2_clear layer2_flip plot point hline vline
              line rect fill_rect circle fill_circle ellipse fill_ellipse
              triangle fill_triangle rgb draw_image
              layer2_mode(L2_320 / L2_640) layer2_width layer2_height
              layer2_copy(sx, sy, w, h, dx, dy)  layer2_clip(x1, y1, x2, y2)
    sprites   asset sheet = "ships.png"   sprite_load(0, sheet)
              sprite_load(0, id)        (another sheet by number: 0, 1, ...)
              sprite[n].position(x, y)  sprite[n].show(pattern)
              sprite[n].compose(cols, rows)  sprite[n].attach(dx, dy, pattern)
    pictures  asset pic = image("title.png")   draw_image(pic, x, y)
    palette   palette palette9 palette_select rgb9 (PAL_..._2: second palettes)
    sound     beep tone noise volume sound_off play play_loop playing
    samples   asset s = "boom.wav"  sample_play(s) sample_loop sample_stop
              sample_playing
    music     asset m = "song.pt3"  music_play(m [, chip]) music_once music_stop
              music_playing
    hardware  memory[a] port[p] nextreg[r] dma_copy dma_fill addr  asm ... end

Programs larger than the 31 KB program area are fine: functions move into
8 KB code pages automatically, and far arrays hold big data.


7. EXAMPLES
-----------

In examples/ (compile any of them with lz80nc examples/NAME.lz80n):

    hello      numbers, functions, for loops, colours
    move       keyboard and joystick
    classes    structs, classes, methods, arrays of objects
    inherit    constructors, inheritance, functions returning structs
    text       the text layer and its 16 colours
    strings    string functions, a scrolling ticker
    math       fixed point, sin/cos/atan2/sqrt, double buffering
    layer2     Layer 2 drawing, layers
    shapes     circles and ellipses, clipping
    palette    colour cycling, DMA
    hires      Layer 2 in 320x256 and 640x256, second palettes
    raster     copper, raster interrupts
    sound      background music, sound effects
    samples    .wav samples on the DAC
    music      ProTracker 3 music
    sprites    hardware sprites from a PNG
    images     PNG pictures on Layer 2 with transparency
    scroll     a scrolling landscape with the DMA (layer2_copy)
    tables     array initialisers
    life       Game of Life on a 2-D array
    banks      far arrays: a 16 KB cave map in memory banks
    modules    a program in several files (include)
    bignum     long and fixed16: big numbers, a cannonball's path
    recursion  a fractal tree, the Towers of Hanoi
    shooter    a little space shooter (O/P/Q/A or joystick, SPACE to fire)


8. TROUBLESHOOTING
------------------

  "sjasmplus failed" / "cannot run sjasmplus" (only with --sjasmplus)
      Keep sjasmplus next to lz80nc, or give its path: --sjasmplus PATH.
  macOS: "cannot be opened because the developer cannot be verified"
      Run  xattr -dr com.apple.quarantine .  in the package folder.
  Linux: "Permission denied"
      chmod +x lz80nc sjasmplus
  "main program and data too large"
      The top-level code and the global data must fit in about 31 KB. Move
      top-level code into functions (they are banked automatically) and
      big tables into far arrays.
  The program shows nothing in the emulator
      Make sure the emulator runs as a ZX Spectrum Next (CSpect: -zxnext).


9. LICENCES
-----------

LZ80N is free software under the MIT licence (see LICENSE).
SjASMPlus is (c) its authors, BSD licence (see licenses/).
https://github.com/z00m128/sjasmplus
