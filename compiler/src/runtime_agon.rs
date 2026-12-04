//! Startup code and runtime library for the Agon target (eZ80 ADL, MOS, VDP).
//!
//! Memory (see `asm::ez80`):
//!   $040000         jp __init, then the MOS header at $040040
//!   $04xxxx         runtime, data, then the stack (`__stack_bottom`..`__stack_top`):
//!                   the data segment, MB = $04, reached by 16-bit (`.SIS`) accesses
//!   after the stack the main program and the functions, which may grow
//!   beyond $050000 (ADL calls and jumps are 24-bit)
//!
//! MOS is called with `rst.lis $08` / `rst.lis $10` (the MOS RST handlers
//! return to the mode they were called from); MOS API calls need MB = 0 and
//! 24-bit pointers, which `rt_mos` and `rt_hl24` provide.
//!
//! The generic parts (strings, number formatting, multiplication, fixed
//! point math) are the Next runtime's own routines, taken from
//! `runtime::RUNTIME` by their labels: the assembler gives them `.SIS`, so
//! they work unchanged in the data segment.

use crate::runtime::RUNTIME;

/// Bytes reserved for the stack (in the data segment).
pub const STACK_SIZE: u32 = 4096;

/// The part of the Next runtime from the line `start` up to (not including)
/// the line `end`.
fn between(start: &str, end: &str) -> &'static str {
    let a = RUNTIME.find(start).unwrap_or_else(|| panic!("runtime: `{start}` not found"));
    let b = a + RUNTIME[a..].find(end).unwrap_or_else(|| panic!("runtime: `{end}` not found"));
    &RUNTIME[a..b]
}

/// The generic routines of the Next runtime.
fn generic() -> String {
    [
        between("; xorshift16", "; A = 1 if any key is held"),
        between("; HL = HL * DE (low 16 bits)", "; ---- AY sound chips"),
        between("; ---- strings: length byte", "; HL = string: print it"),
        between("; ---- fixed point (8.8) and math ----", "; ---- hardware sprites ----"),
        between("; HL = zero-terminated string\nrt_print_str:", "rt_s_true:"),
    ]
    .join("\n")
}

/// From `ORG $040000` to the main program: header, startup, runtime, then
/// the caller adds the data, the stack and the code.
pub const STARTUP: &str = r#"__start:
    jp __init
    ds $40 - ($ - __start)
    db "MOS",0,1            ; MOS executable header: version 0, ADL mode
__init:
    push af
    push bc
    push de
    push ix
    push iy
    ld a,mb
    push af
    ld (rt_mos_sp),sp       ; (24-bit store)
    ld a,$04                ; the data segment
    ld mb,a
    ld sp,__stack_top
    call rt_agon_init
    jp __main
"#;

pub const AGON: &str = r#"
; ==== runtime library (Agon) ====

; end of the main program: back to MOS
__main_end:
rt_exit:
    ld a,23                 ; the text cursor back on
    rst.lis $10
    ld a,1
    rst.lis $10
    ld a,1
    rst.lis $10
    ld sp,(rt_mos_sp)
    pop af
    ld mb,a
    pop iy
    pop ix
    pop de
    pop bc
    pop af
    ld hl,0                 ; no error
    ret

; MOS API call: A = function, other registers as it takes them (24-bit
; pointers, see rt_hl24). MB is 0 during the call. Returns what MOS returns.
rt_mos:
    ld (rt_mos_fn),a
    xor a
    ld mb,a
    ld.lil a,(rt_mos_fn)    ; (MB is 0 now: a 24-bit address)
    rst.lis $08
    push af
    ld a,$04
    ld mb,a
    pop af
    ret

; HL (a 16-bit address in the data segment) -> HL(U) = 24-bit address
rt_hl24:
    ld (rt_p24),hl
    ld.lil hl,(rt_p24)
    ret
; DE likewise
rt_de24:
    ld (rt_p24),de
    ld.lil de,(rt_p24)
    ret

rt_agon_init:
    ld a,$08                ; mos_sysvars -> IX(U)
    call rt_mos
    ld.lil (rt_sysvars),ix
    ld a,$1E                ; mos_getkbmap -> IX(U)
    call rt_mos
    ld.lil (rt_kbmap),ix
    call rt_nocursor
    ld a,15                 ; white ink
    call rt_set_ink
    jp rt_cls

; VDU 23,1,0: no text cursor (as on the Next)
rt_nocursor:
    ld a,23
    rst.lis $10
    ld a,1
    rst.lis $10
    xor a
    rst.lis $10
    ret

; ---- VDU output ----
rt_space:
    ld a,' '
; A = character (10 = new line); the VDU control codes are not printable
rt_putc:
    cp 10
    jr z,rt_newline
    cp 32
    jr c,.bad
    cp 127
    jr c,.ok
.bad:
    ld a,'?'
.ok:
    rst.lis $10
    ret

rt_newline:
    ld a,13
    rst.lis $10
    ld a,10
    rst.lis $10
    ret

rt_cls:
    ld a,12
    rst.lis $10
    xor a
    ld (rt_row),a
    ld (rt_col),a
    ret

; A = row (the column follows with rt_set_col)
rt_set_row:
    ld (rt_row),a
    ret

; A = column: VDU 31, column, row
rt_set_col:
    ld (rt_col),a
    ld a,31
    rst.lis $10
    ld a,(rt_col)
    rst.lis $10
    ld a,(rt_row)
    rst.lis $10
    ret

; A = ink 0..15 (ZX Spectrum colour order) -> VDU 17, colour
rt_set_ink:
    and 15
    ld e,a
    ld d,0
    ld hl,rt_ink_map
    ld a,(rt_gfx)
    or a
    jr z,.t
    ld hl,rt_ink_rgb
.t:
    add hl,de
    ld a,17
    rst.lis $10
    ld a,(hl)
    rst.lis $10
    ret
; Spectrum colours (black, blue, red, magenta, green, cyan, yellow, white)
; -> the Agon's default palette (black, red, green, yellow, blue, magenta, cyan, white)
rt_ink_map: db 0,4,1,5,2,6,3,7, 8,12,9,13,10,14,11,15
; the same in the graphics modes' RGB222 palette
rt_ink_rgb: db 0,2,32,34,8,10,40,42, 21,3,48,51,12,15,60,63

; HL = string: print it
rt_print_pstr:
    ld a,(hl)
    or a
    ret z
    ld b,a
    inc hl
; HL = text, B = length (1..255)
rt_print_n:
    ld a,(hl)
    push hl
    push bc
    call rt_emit
    pop bc
    pop hl
    inc hl
    djnz rt_print_n
    ret

; ---- frames and keys ----
; IX(U) = MOS system variables
rt_sysix:
    ld.lil ix,(rt_sysvars)
    ret

; wait for the next frame (sysvar_time grows by 2 every VBLANK)
rt_vsync:
    push ix
    call rt_sysix
    ld.lil a,(ix+0)
.w:
    cp.lil (ix+0)
    jr z,.w
    pop ix
    ld a,(rt_spr_dirty)
    or a
    ret z
    xor a
    ld (rt_spr_dirty),a
    ld a,23                 ; VDU 23,27,15: the sprites' changes on screen
    rst.lis $10
    ld a,27
    rst.lis $10
    ld a,15
    rst.lis $10
    ret

; HL = frames since the start (sysvar_time / 2, 16 bits)
rt_frames_get:
    push ix
    call rt_sysix
    ld.lil a,(ix+2)
    ld.lil h,(ix+1)
    ld.lil l,(ix+0)
    pop ix
    rra
    rr h
    rr l
    ret

; HL = number of frames
rt_pause:
    ld a,h
    or l
    ret z
    push hl
    call rt_vsync
    pop hl
    dec hl
    jr rt_pause

; A = 1 if any key is held (the MOS keyboard map has a bit per key)
rt_any_key:
    ld.lil hl,(rt_kbmap)
    xor a
    ld b,16
.l:
    or.lil (hl)
    inc.lil hl
    djnz .l
    or a
    ret z
    ld a,1
    ret

; wait until all keys are released, then for a key press
rt_wait_key:
    call rt_vsync
    call rt_any_key
    or a
    jr nz,rt_wait_key
.p:
    call rt_vsync
    call rt_any_key
    or a
    jr z,.p
    ret

; A = key code (ZX Spectrum keyboard: row*8 + bit) -> A = 1 if pressed
rt_key:
    and 63
    ld e,a
    ld d,0
    ld hl,rt_key_map
    add hl,de
    ld a,(hl)               ; key number in the MOS map, $FF = none
    cp $FF
    jr z,.no
    ld c,a
    rrca
    rrca
    rrca
    and 15
    ld e,a                  ; byte of the map
    ld.lil hl,(rt_kbmap)
    ld a,l
    add a,e
    ld l,a
    ld a,h
    adc a,0
    ld h,a
    ld.lil b,(hl)
    ld a,c
    and 7
    ld e,a
    ld d,0
    ld hl,rt_bitmask
    add hl,de
    ld a,(hl)
    and b
    ret z
    ld a,1
    ret
.no:
    xor a
    ret
rt_bitmask: db 1,2,4,8,16,32,64,128
; ZX Spectrum keys (KEY_ constants) -> MOS keyboard map bit (-INKEY - 1)
rt_key_map:
    db 0,97,66,82,99,$FF,$FF,$FF        ; CAPS(Shift) Z X C V
    db 65,81,50,67,83,$FF,$FF,$FF       ; A S D F G
    db 16,33,34,51,35,$FF,$FF,$FF       ; Q W E R T
    db 48,49,17,18,19,$FF,$FF,$FF       ; 1 2 3 4 5
    db 39,38,21,36,52,$FF,$FF,$FF       ; 0 9 8 7 6
    db 55,54,37,53,68,$FF,$FF,$FF       ; P O I U Y
    db 73,86,70,69,84,$FF,$FF,$FF       ; ENTER L K J H
    db 98,1,101,85,100,$FF,$FF,$FF      ; SPACE SYM(Ctrl) M N B
"#;

/// Graphics through the VDP (`plot`, `hline`, `point`, `layer2_*`). The
/// screen is a 64-colour mode with pixel coordinates (origin top left) and a
/// palette where colour n is RGB222 n, so the Next's RRRGGGBB colours map
/// by dropping their low bits. L2_256 draws 256x192 in the middle of the
/// 320x240 screen; with `layer2_flip` the mode is double-buffered.
pub const GFX: &str = r#"
; ---- graphics (VDP) ----
; HL = a 16-bit value to the VDP, low byte first
rt_vdu16:
    ld a,l
    rst.lis $10
    ld a,h
    rst.lis $10
    ret

; A = RRRGGGBB -> A = 00RRGGBB (TRANSPARENT $E3 -> black)
rt_rgb222:
    cp $E3
    jr nz,.c
    xor a
    ret
.c:
    push bc
    ld b,a
    and 3
    ld c,a
    ld a,b
    rrca
    and $0C
    or c
    ld c,a
    ld a,b
    rrca
    rrca
    and $30
    or c
    pop bc
    ret

; A = colour (RRRGGGBB): GCOL 0, colour (B, C, D, E, HL preserved)
rt_gcol:
    call rt_rgb222
    push af
    ld a,18
    rst.lis $10
    xor a
    rst.lis $10
    pop af
    rst.lis $10
    ret

; A = PLOT code, HL = x, DE = y: VDU 25, code, x; y; (registers preserved but A)
rt_plot_xy:
    push af
    ld a,25
    rst.lis $10
    pop af
    rst.lis $10
    call rt_vdu16
    ex de,hl
    call rt_vdu16
    ex de,hl
    ret

; HL = x, D = y, A = colour
rt_plot:
    call rt_gcol
    ld e,d
    ld d,0
    ld a,69                 ; plot a point, absolute
    jp rt_plot_xy

; HL = x, D = y, BC = length, A = colour
rt_hline:
    push af
    ld a,b
    or c
    jr nz,.go
    pop af
    ret
.go:
    pop af
    call rt_gcol
    ld e,d
    ld d,0
    ld a,4                  ; move
    call rt_plot_xy
    add hl,bc
    dec hl
    ld a,5                  ; line to
    jp rt_plot_xy

; HL = x, D = y -> A = colour (RRRGGGBB) of the pixel; 0 if the VDP does
; not answer
rt_point:
    push ix
    call rt_sysix
    ld.lil a,(ix+4)         ; sysvar_vpd_pflags: clear the "point" flag
    and $FB
    ld.lil (ix+4),a
    ld a,23
    rst.lis $10
    xor a
    rst.lis $10
    ld a,$84
    rst.lis $10
    call rt_vdu16
    ld l,d
    ld h,0
    call rt_vdu16
    ld bc,0
.w:
    ld.lil a,(ix+4)
    and 4
    jr nz,.got
    dec bc
    ld a,b
    or c
    jr nz,.w
    pop ix
    xor a
    ret
.got:
    ld.lil a,(ix+$16)       ; sysvar_scrpixelIndex: RGB222 (our palette)
    pop ix
    ; 00RRGGBB -> RRRGGGBB (the top bit of R and G repeated below them)
    ld b,a
    and 3
    ld c,a
    ld a,b
    and $0C
    add a,a
    ld e,a
    ld a,b
    and $08
    rrca
    or e
    or c
    ld c,a
    ld a,b
    and $30
    add a,a
    add a,a
    ld e,a
    ld a,b
    and $20
    or e
    or c
    ret

; A = colour: clear the graphics area (background GCOL, CLG)
rt_l2_clear:
    call rt_rgb222
    push af
    ld a,18
    rst.lis $10
    xor a
    rst.lis $10
    pop af
    or $80
    rst.lis $10
    ld a,16
    rst.lis $10
    ret

; show the buffer drawn into (double-buffered modes; else wait for VSYNC)
rt_l2_flip:
    ld a,23
    rst.lis $10
    xor a
    rst.lis $10
    ld a,$C3
    rst.lis $10
    ret

; A = L2_256 / L2_320 / L2_640: screen mode, pixel coordinates, palette
rt_l2_setmode:
    cp 3
    ret nc
    ld (rt_l2mode),a
    ld c,8                  ; 320x240, 64 colours
    cp 2
    jr nz,.m
    ld c,3                  ; 640x240, 64 colours
.m:
    ld a,RT_L2_DBL
    or a
    jr z,.s
    ld a,(rt_l2mode)
    cp 2
    jr z,.s                 ; (640x240x64 has no double-buffered mode)
    set 7,c
.s:
    ld a,22
    rst.lis $10
    ld a,c
    rst.lis $10
    ld a,23                 ; VDU 23,0,&C0,0: pixel coordinates
    rst.lis $10
    xor a
    rst.lis $10
    ld a,$C0
    rst.lis $10
    xor a
    rst.lis $10
    ld b,0                  ; VDU 19, n, n, 0, 0, 0: colour n = RGB222 n
.pal:
    ld a,19
    rst.lis $10
    ld a,b
    rst.lis $10
    ld a,b
    rst.lis $10
    xor a
    rst.lis $10
    xor a
    rst.lis $10
    xor a
    rst.lis $10
    inc b
    ld a,b
    cp 64
    jr c,.pal
    ld a,1
    ld (rt_gfx),a           ; text colours from the RGB222 palette now
    ld a,(rt_l2mode)        ; 15 bytes a mode in rt_l2_modes
    ld e,a
    add a,a
    add a,a
    add a,a
    add a,a
    sub e
    ld e,a
    ld d,0
    ld hl,rt_l2_modes
    add hl,de
    ld e,(hl)
    inc hl
    ld d,(hl)
    inc hl
    ld (rt_l2wid),de
    ld a,(hl)
    inc hl
    ld (rt_l2hmax),a
    ld a,29                 ; VDU 29, x; y;: graphics origin
    rst.lis $10
    ld b,4
.o:
    ld a,(hl)
    rst.lis $10
    inc hl
    djnz .o
    ld a,24                 ; VDU 24, left; bottom; right; top;: graphics viewport
    rst.lis $10
    ld b,8
.v:
    ld a,(hl)
    rst.lis $10
    inc hl
    djnz .v
    call rt_nocursor
    ld a,15
    call rt_set_ink
    jp rt_cls
; width, height - 1, graphics origin x, y, viewport left, bottom, right, top
; (15 bytes a mode)
rt_l2_modes:
    dw 256
    db 191
    dw 32,24                ; 256x192 in the middle of 320x240
    dw 0,191,255,0
    dw 320
    db 239
    dw 0,0
    dw 0,239,319,0
    dw 640
    db 239
    dw 0,0
    dw 0,239,639,0
"#;

/// Sprites through the VDP. A pattern is a 16x16 RGBA2222 bitmap (the
/// compiler converts the sheet); mirroring, rotation and scaling are made
/// into extra bitmaps on first use, in buffer $4000 + variant * 64 +
/// pattern (variant = scale << 3 | mirror_x << 2 | mirror_y << 1 | rotate).
/// Changes show at the next `vsync` (VDU 23,27,15).
pub const SPR: &str = r#"
; ---- sprites (VDP) ----
SPR_BLANK equ $3FFF         ; a 16x16 transparent bitmap: sprites with no pattern

; A = first pattern, HL = RGBA2222 data (256 bytes a pattern), D = count
rt_sprite_upload:
    ld b,a
.n:
    ld a,b
    and 63
    ld b,a
    push de
    push hl
    ex de,hl
    ld l,b                  ; rt_spr_pat[b] = the data
    ld h,0
    add hl,hl
    push bc
    ld bc,rt_spr_pat
    add hl,bc
    pop bc
    ld (hl),e
    inc hl
    ld (hl),d
    ld l,b                  ; no variant uploaded yet
    ld h,0
    add hl,hl
    add hl,hl
    push bc
    ld bc,rt_spr_up
    add hl,bc
    pop bc
    xor a
    ld (hl),a
    inc hl
    ld (hl),a
    inc hl
    ld (hl),a
    inc hl
    ld (hl),a
    push bc
    ld c,0
    call rt_spr_ensure      ; the plain bitmap now
    pop bc
    pop hl
    inc h                   ; next 256 bytes
    pop de
    inc b
    dec d
    jr nz,.n
    ret

; B = pattern, C = variant -> HL = buffer id of its bitmap, made if needed
rt_spr_ensure:
    ld l,c
    ld h,0
    add hl,hl
    add hl,hl
    add hl,hl
    add hl,hl
    add hl,hl
    add hl,hl
    ld a,l
    or b
    ld l,a
    ld a,h
    or $40
    ld h,a
    push hl
    ld a,c                  ; the flag: rt_spr_up + b*4 + c/8, bit c&7
    rrca
    rrca
    rrca
    and 3
    ld e,a
    ld d,0
    ld l,b
    ld h,0
    add hl,hl
    add hl,hl
    add hl,de
    ld de,rt_spr_up
    add hl,de
    ld a,c
    and 7
    ld e,a
    inc e
    ld a,$80
.sh:
    rlca
    dec e
    jr nz,.sh
    ld e,a
    and (hl)
    jr nz,.have
    ld a,(hl)
    or e
    ld (hl),a
    pop hl
    push hl
    call rt_spr_make
.have:
    pop hl
    ret

; HL = buffer id, B = pattern, C = variant: make the bitmap
rt_spr_make:
    ld (rt_spr_buf),hl
    ld a,c
    ld (rt_spr_var),a
    ld l,b
    ld h,0
    add hl,hl
    ld de,rt_spr_pat
    add hl,de
    ld e,(hl)
    inc hl
    ld d,(hl)               ; DE = the pattern's pixels
    ld hl,rt_spr_tmp
    ld b,0                  ; row
.row:
    ld c,0                  ; column
.col:
    push hl
    ld a,(rt_spr_var)
    bit 2,a
    ld a,c
    jr z,.nx
    xor 15                  ; mirror x
.nx:
    ld l,a
    ld a,(rt_spr_var)
    bit 1,a
    ld a,b
    jr z,.ny
    xor 15                  ; mirror y
.ny:
    ld h,a
    ld a,(rt_spr_var)
    rrca
    jr c,.rot
    ld a,h                  ; sy * 16 + sx
    add a,a
    add a,a
    add a,a
    add a,a
    or l
    jr .idx
.rot:
    ld a,l                  ; rotated 90 degrees clockwise: (15 - sx) * 16 + sy
    xor 15
    add a,a
    add a,a
    add a,a
    add a,a
    or h
.idx:
    push de
    add a,e
    ld e,a
    adc a,d
    sub e
    ld d,a
    ld a,(de)
    pop de
    pop hl
    ld (hl),a
    inc hl
    inc c
    bit 4,c
    jr z,.col
    inc b
    bit 4,b
    jr z,.row
    ld a,(rt_spr_var)       ; scale: each pixel 1 << scale times
    rrca
    rrca
    rrca
    and 3
    ld b,a
    ld a,1
    ld hl,16
    inc b
.s1:
    dec b
    jr z,.s2
    add a,a
    add hl,hl
    jr .s1
.s2:
    ld (rt_spr_rep),a
    ld (rt_spr_size),hl
    call rt_spr_bufcmd      ; VDU 23,0,&A0,buf;2: clear the buffer
    ld a,2
    rst.lis $10
    call rt_spr_bufcmd      ; VDU 23,0,&A0,buf;0,len;data: write a block
    xor a
    rst.lis $10
    ld a,(rt_spr_var)       ; length: 256 << (2 * scale)
    rrca
    rrca
    and 6
    ld b,a
    inc b
    ld hl,256
.len:
    dec b
    jr z,.lend
    add hl,hl
    jr .len
.lend:
    call rt_vdu16
    ld hl,rt_spr_tmp
    ld d,16
.prow:
    ld a,(rt_spr_rep)
    ld e,a
.prep:
    push hl
    ld c,16
.pcol:
    ld a,(rt_spr_rep)
    ld b,a
.pp:
    ld a,(hl)
    rst.lis $10
    djnz .pp
    inc hl
    dec c
    jr nz,.pcol
    pop hl
    dec e
    jr nz,.prep
    ld bc,16
    add hl,bc
    dec d
    jr nz,.prow
    ld hl,(rt_spr_buf)
    call rt_bmp_select
    ld hl,(rt_spr_size)
    ; VDU 23,27,&21,w;h;1: a bitmap from the buffer, RGBA2222
rt_bmp_create:
    ld a,23
    rst.lis $10
    ld a,27
    rst.lis $10
    ld a,$21
    rst.lis $10
    call rt_vdu16
    call rt_vdu16
    ld a,1
    rst.lis $10
    ret

; VDU 23,27,&20,HL;: select bitmap HL
rt_bmp_select:
    ld a,23
    rst.lis $10
    ld a,27
    rst.lis $10
    ld a,$20
    rst.lis $10
    jp rt_vdu16

; VDU 23,0,&A0,(rt_spr_buf);
rt_spr_bufcmd:
    ld a,23
    rst.lis $10
    xor a
    rst.lis $10
    ld a,$A0
    rst.lis $10
    ld hl,(rt_spr_buf)
    jp rt_vdu16

; VDU 23,27,A
rt_spr_cmd:
    push af
    ld a,23
    rst.lis $10
    ld a,27
    rst.lis $10
    pop af
    rst.lis $10
    ret

; A = sprite: VDU 23,27,4,n
rt_spr_select:
    push af
    ld a,4
    call rt_spr_cmd
    pop af
    rst.lis $10
    ret

; HL = buffer id: the sprite's only frame
rt_spr_frame:
    ld a,5                  ; clear frames
    call rt_spr_cmd
    ld a,$26                ; add bitmap HL
    call rt_spr_cmd
    call rt_vdu16
    ld a,10                 ; frame 0
    call rt_spr_cmd
    xor a
    rst.lis $10
    ret

; define the sprites rt_spr_n .. A (hidden, blank), then activate them
rt_spr_define:
    ld c,a
    ld a,(rt_spr_n)
    or a
    jr nz,.def
    push bc
    ld hl,SPR_BLANK         ; the blank bitmap
    ld (rt_spr_buf),hl
    call rt_spr_bufcmd
    ld a,2
    rst.lis $10
    call rt_spr_bufcmd
    xor a
    rst.lis $10
    ld hl,256
    call rt_vdu16
    ld b,0
.z:
    xor a
    rst.lis $10
    djnz .z
    ld hl,SPR_BLANK
    call rt_bmp_select
    ld hl,16
    call rt_bmp_create
    pop bc
.def:
    ld a,(rt_spr_n)
    ld b,a
    push bc
    call rt_spr_select
    ld hl,SPR_BLANK
    call rt_spr_frame
    ld a,12                 ; hidden
    call rt_spr_cmd
    pop bc
    ld l,b                  ; rt_spr_cur[n] = blank
    ld h,0
    add hl,hl
    ld de,rt_spr_cur
    add hl,de
    ld (hl),low(SPR_BLANK)
    inc hl
    ld (hl),high(SPR_BLANK)
    ld a,b
    inc a
    ld (rt_spr_n),a
    cp c
    jr c,.def
    jr z,.def
    ; fall into rt_spr_activate

; VDU 23,27,7,n: the first n sprites drawn (none when sprites are off)
rt_spr_activate:
    ld a,7
    call rt_spr_cmd
    ld a,(rt_spr_on)
    or a
    jr z,.a
    ld a,(rt_spr_n)
.a:
    rst.lis $10
    ld a,1
    ld (rt_spr_dirty),a
    ret

; A = 0 / 1: sprites off / on
rt_spr_show:
    ld (rt_spr_on),a
    jr rt_spr_activate

; IX = a Sprite (x 0, y 2, id 4, pattern 5, palette 6, visible 7,
; mirror_x 8, mirror_y 9, rotate 10, scale 11): show it as it is now
rt_spr_update:
    ld a,(ix+4)
    and 127
    ld (rt_spr_id),a
    ld hl,rt_spr_n
    cp (hl)                 ; defined already?
    call nc,rt_spr_define
.def:
    ld a,(ix+11)            ; the variant
    and 3
    rlca
    rlca
    rlca
    ld c,a
    ld a,(ix+8)
    and 1
    add a,a
    add a,a
    or c
    ld c,a
    ld a,(ix+9)
    and 1
    add a,a
    or c
    ld c,a
    ld a,(ix+10)
    and 1
    or c
    ld c,a
    ld a,(ix+5)
    and 63
    ld b,a
    ld l,a                  ; a loaded pattern?
    ld h,0
    add hl,hl
    ld de,rt_spr_pat
    add hl,de
    ld a,(hl)
    inc hl
    or (hl)
    ld hl,SPR_BLANK
    call nz,rt_spr_ensure
    ex de,hl
    ld a,(rt_spr_id)
    call rt_spr_select
    ld a,(rt_spr_id)
    ld l,a
    ld h,0
    add hl,hl
    ld bc,rt_spr_cur
    add hl,bc
    ld a,(hl)
    cp e
    jr nz,.chg
    inc hl
    ld a,(hl)
    cp d
    jr z,.same
    dec hl
.chg:
    ld (hl),e
    inc hl
    ld (hl),d
    ex de,hl
    call rt_spr_frame
.same:
    ld a,13                 ; move to x; y;
    call rt_spr_cmd
    ld l,(ix+0)
    ld h,(ix+1)
    call rt_spr_coord
    ld a,(rt_l2mode)
    cp 2
    jr nz,.x
    add hl,hl               ; L2_640: twice as wide
.x:
    call rt_vdu16
    ld l,(ix+2)
    ld h,(ix+3)
    call rt_spr_coord
    ld a,(rt_l2mode)
    or a
    jr nz,.y
    ld de,-8                ; L2_256: the display starts 24 pixels down, not 32
    add hl,de
.y:
    call rt_vdu16
    ld a,(ix+7)
    or a
    ld a,11                 ; show
    jr nz,.v
    ld a,12                 ; hide
.v:
    call rt_spr_cmd
    ld a,1
    ld (rt_spr_dirty),a
    ret

; HL = a 9-bit sprite coordinate: 448..511 are -64..-1 (as on the Next)
rt_spr_coord:
    ld a,h
    and 1
    ld h,a
    cp 1
    ret nz
    ld a,l
    cp 192
    ret c
    ld h,$FF
    ret

; VDU 23,27,15: show the sprites' changes
rt_spr_refresh:
    xor a
    ld (rt_spr_dirty),a
    ld a,15
    jp rt_spr_cmd
"#;

/// Variables of the runtime (in the data segment).
pub const DATA: &str = r#"
rt_s_true:  db "true",0
rt_s_false: db "false",0
rt_sdest:   dw 0
rt_rnd:     dw $ACE1
rt_row:     db 0
rt_col:     db 0
rt_mos_fn:  db 0
rt_mos_sp:  dl 0
rt_sysvars: dl 0
rt_kbmap:   dl 0
rt_p24:     dw 0
            db $04          ; the data segment: upper byte of rt_hl24's result
rt_gfx:     db 0            ; 1: a graphics mode with the RGB222 palette
rt_l2mode:  db 0
rt_l2wid:   dw 0
rt_l2hmax:  db 0
rt_spr_dirty: db 0          ; sprites changed since the last VDU 23,27,15
"#;

/// Sprite work areas (only in programs that use sprites).
pub const SPR_DATA: &str = r#"
rt_spr_n:   db 0            ; sprites defined (0 .. n-1)
rt_spr_on:  db 0
rt_spr_id:  db 0
rt_spr_var: db 0
rt_spr_rep: db 0
rt_spr_buf: dw 0
rt_spr_size: dw 0
rt_spr_pat: ds 128          ; a pointer for every pattern (0: not loaded)
rt_spr_up:  ds 256          ; uploaded variants: 32 bits a pattern
rt_spr_cur: ds 256          ; every sprite's bitmap
rt_spr_tmp: ds 256
"#;

/// Recursion too deep (Agon): a message, then back to MOS.
pub const RECURSION: &str = r#"
rt_stack_overflow:
    ld sp,__stack_top
    ld hl,.msg
.l:
    ld a,(hl)
    or a
    jp z,rt_exit
    push hl
    call rt_putc
    pop hl
    inc hl
    jr .l
.msg:
    db 10,"stack overflow (recursion too deep)",10,0
"#;

/// The runtime routines after the startup code.
pub fn runtime() -> String {
    let mut s = String::from(AGON);
    s.push_str(GFX);
    s.push_str("\n; ---- generic routines (shared with the Next runtime) ----\n");
    s.push_str(&generic());
    s
}

#[cfg(test)]
mod tests {
    #[test]
    fn generic_parts_found() {
        let g = super::generic();
        for label in ["rt_random:", "rt_mul16:", "rt_divu16:", "rt_emit:", "rt_scopy:", "rt_fmul:", "rt_print_u16:"] {
            assert!(g.contains(label), "{label}");
        }
        // nothing of the Next hardware
        for hw in ["nextreg", "rt_esx", "TEXT_MAP", "in a,($fe)", "rt_pp_addr"] {
            assert!(!g.contains(hw), "{hw}");
        }
    }
}
