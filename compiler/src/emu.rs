//! Minimal Z80N interpreter used by the test-suite to *run* generated
//! programs. Covers the unprefixed, CB and ED instruction sets plus the
//! Z80N extensions emitted by the compiler. IX/IY (DD/FD) are
//! implemented. Not cycle accurate: raster timing is approximated per
//! instruction count (see `tick`), with IM2 frame/line interrupts and copper.

const SF: u8 = 0x80;
const ZF: u8 = 0x40;
const HF: u8 = 0x10;
const PF: u8 = 0x04;
const NF: u8 = 0x02;
const CF: u8 = 0x01;

fn parity(v: u8) -> bool {
    v.count_ones() % 2 == 0
}
fn sz(v: u8) -> u8 {
    (if v == 0 { ZF } else { 0 }) | (v & SF)
}
fn szp(v: u8) -> u8 {
    sz(v) | if parity(v) { PF } else { 0 }
}

pub struct Cpu {
    pub a: u8,
    pub f: u8,
    pub b: u8,
    pub c: u8,
    pub d: u8,
    pub e: u8,
    pub h: u8,
    pub l: u8,
    pub sp: u16,
    pub pc: u16,
    pub i: u8,
    alt: [u8; 8],
    pub mem: Vec<u8>,
    pub nextreg: [u8; 256],
    nr_sel: u8,
    pub border: u8,
    /// Keyboard half-rows (index = address line A8..A15), active low.
    pub keys: [u8; 8],
    pub kempston: u8,
    /// The second joystick (port $37).
    pub kempston2: u8,
    /// Layer 2 clip window (NextReg $18: x1, x2, y1, y2) and its write index.
    pub l2_clip: [u8; 4],
    l2_clip_idx: usize,
    /// Kempston mouse: x ($FBDF), y ($FFDF), buttons and wheel ($FADF,
    /// buttons active low: bit 0 right, bit 1 left, bit 2 middle; wheel in
    /// bits 7-4).
    pub mouse: [u8; 3],
    pub halted: bool,
    /// Sprite engine state: 64 x 256-byte patterns, 128 x 5 attribute bytes.
    pub patterns: Vec<u8>,
    pattern_ptr: usize,
    pub sprite_attr: [[u8; 5]; 128],
    /// Palettes (8-bit RRRGGGBB), indexed by NextReg $43 bits 6-4.
    pub palettes: [[u8; 256]; 8],
    pal_idx: u8,
    /// 8K RAM pages that have been mapped into slot 0 (MMU, NextReg $50).
    pub pages: std::collections::HashMap<u8, Vec<u8>>,
    /// Page in slot 0, or $FF for ROM (= `mem`).
    pub slot0: u8,
    /// Page in slot 1 ($2000-$3FFF), or $FF for ROM.
    pub slot1: u8,
    /// Page in slot 2 ($4000-$5FFF); 10 (bank 5) = `mem`.
    pub slot2: u8,
    /// Last value written to the Layer 2 port $123B.
    pub l2_port: u8,
    /// The zxnDMA's registers (port $6B).
    dma: Dma,
    /// The core has the zxnDDMA (3.03): its commands on port $6B are taken.
    /// Off, as on core 3.02, the command bytes are dropped and the bytes
    /// after them are read as ordinary register writes.
    pub zxnddma: bool,
    /// zxnDDMA transfers done (physical or 2D).
    pub ddma_transfers: u32,
    /// an /INT raised during the current instruction (a long block
    /// instruction spans several lines; real hardware would interrupt it)
    int_fresh: bool,
    /// Bytes sent to the DAC (port $DF, by the CPU or the DMA).
    pub dac: Vec<u8>,
    /// A prescaled DMA transfer to the DAC: (start, length, position,
    /// prescaler, restart at the end, T-state of the next byte)
    smp: Option<(u16, u16, u16, u8, bool, u64)>,
    /// zxnDMA read-back: bytes to be read
    dma_read: std::collections::VecDeque<u8>,
    pub dma_transfers: u32,
    nr44_second: bool,
    /// AY chips: registers, selected chip and register.
    pub ay: [[u8; 16]; 3],
    ay_chip: usize,
    ay_reg: usize,
    /// T-states executed (Z80 timings, no wait states) and DMA bytes moved.
    pub t_states: u64,
    /// (value, T-states) of every write to NextReg $7F
    pub marks: Vec<(u8, u64)>,
    dma_bytes: u64,
    line_t: u64,
    /// Interrupts: IFF1, EI delay, pending /INT.
    pub iff: bool,
    ei_delay: bool,
    int_pending: bool,
    /// Raster timing: current line (0 = first display line, 312 per frame),
    /// instructions executed on it, frames started.
    pub line: u16,
    pub frame_count: u32,
    /// Copper: 2K program memory, write index, program counter.
    pub copper: Vec<u8>,
    copper_idx: usize,
    copper_pc: usize,
    /// Display state (NextRegs, palettes) at the end of each line of the
    /// last frame, for rendering raster effects.
    pub line_state: Vec<Box<([u8; 256], [[u8; 256]; 8])>>,
    /// Index registers, and the (IX+d) / (IY+d) address of the current
    /// indexed instruction (replaces (HL) as operand 6).
    pub ix: u16,
    pub iy: u16,
    mem_override: Option<u16>,
    /// esxDOS file system for `RST $08` calls (None: no SD card)
    pub esx: Option<EsxFs>,
}

/// What the next byte written to the zxnDMA port is.
#[derive(Debug, Clone, Copy)]
enum DmaF {
    AL, AH, LenL, LenH, BL, BH, ATiming, BTiming, Presc, Skip,
    ExtA, ExtB, Flags, Xy(u8), RowLen(u8), Rows(u8), StrideA(u8), StrideB(u8), Transp, Fill,
}

/// The zxnDMA's registers. Address modes: 0 = down, 1 = up, 2 = fixed.
/// `wa` / `wb`: the working addresses (24 bits), loaded by $CF.
#[derive(Debug, Clone, Default)]
struct Dma {
    pend: std::collections::VecDeque<DmaF>,
    a_addr: u16, b_addr: u16, len: u16, a_to_b: bool,
    a_mode: u8, b_mode: u8, a_io: bool, b_io: bool,
    presc: u8, restart: bool,
    wa: u32, wb: u32,
    ext_a: u8, ext_b: u8, flags: u8, xy: [u8; 3],
    row_len: u16, rows: u16, stride_a: u16, stride_b: u16, transp: u8, fill: u8,
}

/// A virtual SD card for the esxDOS API (`RST $08` + function byte).
/// Implements F_OPEN, F_CLOSE, F_READ, F_WRITE, F_SEEK, F_FGETPOS,
/// F_FSTAT and F_UNLINK on in-memory files.
#[derive(Debug, Default, Clone)]
pub struct EsxFs {
    /// Folders made with F_MKDIR.
    pub made: std::collections::BTreeSet<String>,
    pub files: std::collections::HashMap<String, Vec<u8>>,
    /// open files: handle - 1 -> (name, position, writable)
    handles: Vec<Option<(String, usize, bool)>>,
    /// number of esxDOS calls made
    pub calls: u32,
    /// MMU slots 0 / 1 were not ROM ($FF) during a call
    pub mmu_not_rom: bool,
    /// a call was made with interrupts enabled
    pub with_interrupts: bool,
    /// dot commands run with M_EXECCMD ($8F), in order
    pub exec: Vec<String>,
    /// open directories (handle $80 + index): their entries (name,
    /// attributes, size) and the next one
    dirs: Vec<Option<(Vec<(String, u8, u32)>, usize)>>,
}

/// esxDOS error codes used by the virtual SD card
pub const ESX_ENOENT: u8 = 5;
pub const ESX_EBADF: u8 = 11;
pub const ESX_EEXIST: u8 = 18;

impl EsxFs {
    pub fn with_files(files: &[(&str, &[u8])]) -> Self {
        EsxFs { files: files.iter().map(|(n, d)| (n.to_string(), d.to_vec())).collect(), ..Default::default() }
    }
    pub fn open_handles(&self) -> usize {
        self.handles.iter().filter(|h| h.is_some()).count()
    }
}

/// Instructions per raster line (~1792 T-states at 28 MHz).
pub const LINES: u16 = 312;
/// The frame starts (vertical blank, ULA interrupt, copper restart).
pub const FRAME_START_LINE: u16 = 248;

impl Cpu {
    pub fn new() -> Self {
        let mut cpu = Self::blank();
        // Layer 2 and sprite palettes start as the identity (index = RRRGGGBB)
        for i in 0..256 {
            cpu.palettes[1][i] = i as u8;
            cpu.palettes[2][i] = i as u8;
            cpu.palettes[5][i] = i as u8;
            cpu.palettes[6][i] = i as u8;
        }
        cpu
    }

    fn blank() -> Self {
        Cpu {
            a: 0xFF, f: 0xFF, b: 0, c: 0, d: 0, e: 0, h: 0, l: 0,
            sp: 0xFFFF, pc: 0, i: 0, alt: [0; 8],
            mem: vec![0; 65536],
            nextreg: {
                let mut n = [0; 256];
                n[0x12] = 8;
                n[0x13] = 11;
                // the MMU slots: ROM, ROM, then banks 5, 2, 0
                n[0x50..0x58].copy_from_slice(&[0xFF, 0xFF, 10, 11, 4, 5, 0, 1]);
                n
            }, nr_sel: 0, border: 7,
            keys: [0x1F; 8], kempston: 0, kempston2: 0, l2_clip: [0, 255, 0, 191], l2_clip_idx: 0, mouse: [0, 0, 0xFF], halted: false,
            patterns: vec![0; 16384], pattern_ptr: 0, sprite_attr: [[0; 5]; 128],
            palettes: [[0; 256]; 8], pal_idx: 0,
            pages: std::collections::HashMap::new(), slot0: 0xFF, slot1: 0xFF, slot2: 10, l2_port: 0,
            dma: Dma::default(), zxnddma: false, ddma_transfers: 0, dma_transfers: 0, nr44_second: false,
            dac: Vec::new(), smp: None, int_fresh: false, dma_read: std::collections::VecDeque::new(),
            iff: false, ei_delay: false, int_pending: false,
            ay: [[0; 16]; 3], ay_chip: 0, ay_reg: 0,
            t_states: 0, marks: Vec::new(), dma_bytes: 0, line_t: 0,
            line: 0, frame_count: 0,
            copper: vec![0; 2048], copper_idx: 0, copper_pc: 0, line_state: Vec::new(),
            ix: 0, iy: 0, mem_override: None, esx: None,
        }
    }

    /// RAM page mapped at `a` through MMU slot 0 or 1, if any.
    fn mapped(&self, a: u16) -> Option<u8> {
        match a {
            0x0000..=0x1FFF if self.slot0 != 0xFF => Some(self.slot0),
            0x2000..=0x3FFF if self.slot1 != 0xFF => Some(self.slot1),
            0x4000..=0x5FFF if self.slot2 != 10 => Some(self.slot2),
            _ => None,
        }
    }
    fn rd(&self, a: u16) -> u8 {
        if let Some(pg) = self.mapped(a) {
            return self.pages.get(&pg).map_or(0, |p| p[(a & 0x1FFF) as usize]);
        }
        self.mem[a as usize]
    }
    fn wr(&mut self, a: u16, v: u8) {
        if let Some(pg) = self.mapped(a) {
            self.pages.entry(pg).or_insert_with(|| vec![0; 8192])[(a & 0x1FFF) as usize] = v;
            return;
        }
        self.mem[a as usize] = v;
    }
    /// Read a Layer 2 pixel (256x192 mode).
    pub fn l2_pixel(&self, x: usize, y: usize) -> u8 {
        let page = self.nextreg[0x12] as usize * 2 + y / 32;
        self.pages.get(&(page as u8)).map_or(0, |p| p[(y % 32) * 256 + x])
    }
    fn rd16(&self, a: u16) -> u16 {
        self.rd(a) as u16 | (self.rd(a.wrapping_add(1)) as u16) << 8
    }
    fn wr16(&mut self, a: u16, v: u16) {
        self.wr(a, v as u8);
        self.wr(a.wrapping_add(1), (v >> 8) as u8);
    }
    fn fetch(&mut self) -> u8 {
        let v = self.rd(self.pc);
        self.pc = self.pc.wrapping_add(1);
        v
    }
    fn fetch16(&mut self) -> u16 {
        let lo = self.fetch() as u16;
        lo | (self.fetch() as u16) << 8
    }
    fn push(&mut self, v: u16) {
        self.sp = self.sp.wrapping_sub(2);
        self.wr16(self.sp, v);
    }
    fn pop(&mut self) -> u16 {
        let v = self.rd16(self.sp);
        self.sp = self.sp.wrapping_add(2);
        v
    }

    pub fn hl(&self) -> u16 {
        (self.h as u16) << 8 | self.l as u16
    }
    pub fn de(&self) -> u16 {
        (self.d as u16) << 8 | self.e as u16
    }
    fn bc(&self) -> u16 {
        (self.b as u16) << 8 | self.c as u16
    }
    fn set_hl(&mut self, v: u16) {
        self.h = (v >> 8) as u8;
        self.l = v as u8;
    }
    fn set_de(&mut self, v: u16) {
        self.d = (v >> 8) as u8;
        self.e = v as u8;
    }
    fn set_bc(&mut self, v: u16) {
        self.b = (v >> 8) as u8;
        self.c = v as u8;
    }

    fn r(&self, i: u8) -> u8 {
        match i {
            0 => self.b, 1 => self.c, 2 => self.d, 3 => self.e,
            4 => self.h, 5 => self.l, 6 => self.rd(self.mem_override.unwrap_or(self.hl())), _ => self.a,
        }
    }
    fn set_r(&mut self, i: u8, v: u8) {
        match i {
            0 => self.b = v, 1 => self.c = v, 2 => self.d = v, 3 => self.e = v,
            4 => self.h = v, 5 => self.l = v, 6 => self.wr(self.mem_override.unwrap_or(self.hl()), v), _ => self.a = v,
        }
    }
    fn rp(&self, p: u8) -> u16 {
        match p {
            0 => self.bc(), 1 => self.de(), 2 => self.hl(), _ => self.sp,
        }
    }
    fn set_rp(&mut self, p: u8, v: u16) {
        match p {
            0 => self.set_bc(v), 1 => self.set_de(v), 2 => self.set_hl(v), _ => self.sp = v,
        }
    }
    fn rp2(&self, p: u8) -> u16 {
        if p == 3 { (self.a as u16) << 8 | self.f as u16 } else { self.rp(p) }
    }
    fn set_rp2(&mut self, p: u8, v: u16) {
        if p == 3 {
            self.a = (v >> 8) as u8;
            self.f = v as u8;
        } else {
            self.set_rp(p, v)
        }
    }
    fn cond(&self, y: u8) -> bool {
        let f = self.f;
        match y {
            0 => f & ZF == 0, 1 => f & ZF != 0, 2 => f & CF == 0, 3 => f & CF != 0,
            4 => f & PF == 0, 5 => f & PF != 0, 6 => f & SF == 0, _ => f & SF != 0,
        }
    }

    fn add8(&mut self, v: u8, carry: bool) {
        let a = self.a;
        let r = a as u16 + v as u16 + carry as u16;
        let r8 = r as u8;
        self.f = sz(r8)
            | ((a ^ v ^ r8) & HF)
            | if (a ^ r8) & (v ^ r8) & 0x80 != 0 { PF } else { 0 }
            | if r > 0xFF { CF } else { 0 };
        self.a = r8;
    }
    fn sub8(&mut self, v: u8, carry: bool, store: bool) {
        let a = self.a;
        let r = a as i16 - v as i16 - carry as i16;
        let r8 = r as u8;
        self.f = sz(r8)
            | ((a ^ v ^ r8) & HF)
            | if (a ^ v) & (a ^ r8) & 0x80 != 0 { PF } else { 0 }
            | NF
            | if r < 0 { CF } else { 0 };
        if store {
            self.a = r8;
        }
    }
    fn alu(&mut self, op: u8, v: u8) {
        let c = self.f & CF != 0;
        match op {
            0 => self.add8(v, false),
            1 => self.add8(v, c),
            2 => self.sub8(v, false, true),
            3 => self.sub8(v, c, true),
            4 => {
                self.a &= v;
                self.f = szp(self.a) | HF;
            }
            5 => {
                self.a ^= v;
                self.f = szp(self.a);
            }
            6 => {
                self.a |= v;
                self.f = szp(self.a);
            }
            _ => self.sub8(v, false, false),
        }
    }
    fn adc16(&mut self, v: u16, sub: bool) {
        let hl = self.hl() as i32;
        let c = (self.f & CF) as i32;
        let v = v as i32;
        let r = if sub { hl - v - c } else { hl + v + c };
        let r16 = (r & 0xFFFF) as u16;
        let ovf = if sub {
            (hl ^ v) & (hl ^ r) & 0x8000 != 0
        } else {
            (hl ^ r) & (v ^ r) & 0x8000 != 0
        };
        self.f = (if r16 == 0 { ZF } else { 0 })
            | ((r16 >> 8) as u8 & SF)
            | if ovf { PF } else { 0 }
            | if sub { NF } else { 0 }
            | if !(0..=0xFFFF).contains(&r) { CF } else { 0 };
        self.set_hl(r16);
    }

    fn write_nextreg(&mut self, r: u8, v: u8) {
        self.nextreg[r as usize] = v;
        if r == 0x7F {
            // user register: benchmarks mark checkpoints here
            self.marks.push((v, self.t_states));
        }
        match r {
            0x18 => {
                self.l2_clip[self.l2_clip_idx] = v;
                self.l2_clip_idx = (self.l2_clip_idx + 1) & 3;
            }
            0x1C if v & 1 != 0 => self.l2_clip_idx = 0,
            0x50 => self.slot0 = v,
            0x51 => self.slot1 = v,
            0x52 => self.slot2 = v,
            0x60 => {
                self.copper[self.copper_idx] = v;
                self.copper_idx = (self.copper_idx + 1) & 2047;
            }
            0x61 => self.copper_idx = (self.copper_idx & 0x700) | v as usize,
            0x62 => {
                self.copper_idx = (self.copper_idx & 0xFF) | ((v as usize & 7) << 8);
                if v >> 6 != 0 {
                    self.copper_pc = 0;
                }
            }
            0x40 => {
                self.pal_idx = v;
                self.nr44_second = false;
            }
            0x44 => {
                // 9-bit colour: first write RRRGGGBB, second write the low blue bit
                if !self.nr44_second {
                    let sel = ((self.nextreg[0x43] >> 4) & 7) as usize;
                    self.palettes[sel][self.pal_idx as usize] = v;
                    self.nr44_second = true;
                } else {
                    self.nr44_second = false;
                    if self.nextreg[0x43] & 0x80 == 0 {
                        self.pal_idx = self.pal_idx.wrapping_add(1);
                    }
                }
            }
            0x41 => {
                let sel = ((self.nextreg[0x43] >> 4) & 7) as usize;
                self.palettes[sel][self.pal_idx as usize] = v;
                if self.nextreg[0x43] & 0x80 == 0 {
                    self.pal_idx = self.pal_idx.wrapping_add(1);
                }
            }
            0x35..=0x39 => {
                let n = (self.nextreg[0x34] & 0x7F) as usize;
                self.sprite_attr[n][(r - 0x35) as usize] = v;
            }
            0x75..=0x79 => {
                let n = (self.nextreg[0x34] & 0x7F) as usize;
                self.sprite_attr[n][(r - 0x75) as usize] = v;
                if r == 0x79 {
                    self.nextreg[0x34] = (n as u8 + 1) & 0x7F;
                }
            }
            _ => {}
        }
    }

    fn out(&mut self, port: u16, v: u8) {
        match port {
            0x243B => self.nr_sel = v,
            0x253B => self.write_nextreg(self.nr_sel, v),
            0x123B => self.l2_port = v,
            p if p & 0xFF == 0xDF => self.dac.push(v),
            0xFFFD => {
                if v & 0xFC == 0xFC {
                    if v & 3 != 0 {
                        self.ay_chip = 3 - (v & 3) as usize;
                    }
                } else {
                    self.ay_reg = v as usize & 15;
                }
            }
            0xBFFD => self.ay[self.ay_chip][self.ay_reg] = v,
            p if p & 0xFF == 0x6B => self.dma_write(v),
            0x303B => self.pattern_ptr = (v as usize & 63) * 256,
            p if p & 0xFF == 0x5B => {
                self.patterns[self.pattern_ptr & 0x3FFF] = v;
                self.pattern_ptr += 1;
            }
            p if p & 1 == 0 => self.border = v & 7,
            _ => {}
        }
    }
    /// zxnDMA, port $6B: the register groups WR0-WR6 byte by byte, and (with
    /// `zxnddma`) the zxnDDMA commands of core 3.03 (zxnddma.gde, 2.2-2.6).
    fn dma_write(&mut self, v: u8) {
        if let Some(f) = self.dma.pend.pop_front() {
            self.dma_follow(f, v);
            return;
        }
        let d = &mut self.dma;
        if v & 0x80 == 0 {
            if v & 3 != 0 {
                // WR0
                d.a_to_b = v & 4 != 0;
                for (bit, f) in [(3, DmaF::AL), (4, DmaF::AH), (5, DmaF::LenL), (6, DmaF::LenH)] {
                    if v >> bit & 1 != 0 {
                        d.pend.push_back(f);
                    }
                }
            } else {
                // WR1 (bit 2 = 1) / WR2
                let port_a = v & 4 != 0;
                let mode = match (v >> 4) & 3 { 0 => 0, 1 => 1, _ => 2 };
                if port_a {
                    d.a_mode = mode;
                    d.a_io = v & 8 != 0;
                } else {
                    d.b_mode = mode;
                    d.b_io = v & 8 != 0;
                }
                if v & 0x40 != 0 {
                    d.pend.push_back(if port_a { DmaF::ATiming } else { DmaF::BTiming });
                }
            }
            return;
        }
        match v & 3 {
            0 => {
                // WR3
                if v & 8 != 0 {
                    d.pend.push_back(DmaF::Skip);
                }
                if v & 16 != 0 {
                    d.pend.push_back(DmaF::Skip);
                }
                if v & 0x40 != 0 {
                    self.dma_enable();
                }
            }
            1 => {
                // WR4
                if v & 4 != 0 {
                    d.pend.push_back(DmaF::BL);
                }
                if v & 8 != 0 {
                    d.pend.push_back(DmaF::BH);
                }
            }
            2 => {
                if v & 0xC7 == 0x82 {
                    d.restart = v & 0x20 != 0; // WR5
                }
            }
            _ => self.dma_command(v),
        }
    }

    fn dma_command(&mut self, v: u8) {
        let dd = self.zxnddma;
        let d = &mut self.dma;
        match v {
            0xC3 => {
                self.smp = None;
                let (pend, keep) = (std::mem::take(&mut d.pend), d.clone());
                *d = Dma {
                    a_addr: keep.a_addr, b_addr: keep.b_addr, len: keep.len, a_to_b: keep.a_to_b,
                    a_mode: keep.a_mode, b_mode: keep.b_mode, a_io: keep.a_io, b_io: keep.b_io,
                    wa: keep.wa, wb: keep.wb, ..Dma::default()
                };
                d.pend = pend;
            }
            0xCF => {
                d.wa = (d.ext_a as u32) << 16 | d.a_addr as u32;
                d.wb = (d.ext_b as u32) << 16 | d.b_addr as u32;
            }
            0x87 => self.dma_enable(),
            0x83 => self.smp = None,
            0xBB => d.pend.push_back(DmaF::Skip),
            0xA7 => {
                // read sequence: the port A address (the only mask used)
                let a = self.smp.map_or(d.wa as u16, |(start, _, pos, ..)| start.wrapping_add(pos));
                self.dma_read.clear();
                self.dma_read.extend([a as u8, (a >> 8) as u8]);
            }
            0xD7 if dd => d.pend.push_back(DmaF::ExtA),
            0xDB if dd => d.pend.push_back(DmaF::ExtB),
            0xDF if dd => d.pend.push_back(DmaF::Flags),
            0xE3 if dd => d.pend.extend([DmaF::RowLen(0), DmaF::RowLen(1)]),
            0xE7 if dd => d.pend.extend([DmaF::Rows(0), DmaF::Rows(1)]),
            0xEB if dd => d.pend.extend([DmaF::StrideA(0), DmaF::StrideA(1)]),
            0xEF if dd => d.pend.extend([DmaF::StrideB(0), DmaF::StrideB(1)]),
            0xF3 if dd => d.pend.push_back(DmaF::Transp),
            0xF7 if dd => d.pend.push_back(DmaF::Fill),
            _ => {}
        }
    }

    fn dma_follow(&mut self, f: DmaF, v: u8) {
        let d = &mut self.dma;
        let lo = |w: &mut u16, i: u8| *w = if i == 0 { (*w & 0xFF00) | v as u16 } else { (*w & 0xFF) | (v as u16) << 8 };
        match f {
            DmaF::AL => lo(&mut d.a_addr, 0),
            DmaF::AH => lo(&mut d.a_addr, 1),
            DmaF::LenL => lo(&mut d.len, 0),
            DmaF::LenH => lo(&mut d.len, 1),
            DmaF::BL => lo(&mut d.b_addr, 0),
            DmaF::BH => lo(&mut d.b_addr, 1),
            DmaF::ATiming => {
                if v & 0x20 != 0 {
                    d.pend.push_front(DmaF::Skip);
                }
            }
            DmaF::BTiming => {
                if v & 0x20 != 0 {
                    d.pend.push_front(DmaF::Presc);
                }
            }
            DmaF::Presc => d.presc = v,
            DmaF::Skip => {}
            DmaF::ExtA => d.ext_a = v,
            DmaF::ExtB => d.ext_b = v,
            DmaF::Flags => {
                d.flags = v;
                if v & 0x10 != 0 {
                    d.pend.extend([DmaF::Xy(0), DmaF::Xy(1), DmaF::Xy(2)]);
                }
            }
            DmaF::Xy(i) => {
                d.xy[i as usize] = v;
                if i == 2 {
                    // Layer 2 X,Y: the port B address from the bank and the mode
                    let bank = self.nextreg[if d.flags & 0x20 != 0 { 0x13 } else { 0x12 }] as u32;
                    let base = 0x40000 + bank * 0x4000;
                    let (x, y) = (d.xy[0] as u32, d.xy[2] as u32);
                    let a = if (self.nextreg[0x70] >> 4) & 3 == 0 {
                        base + y * 256 + x
                    } else {
                        base + ((d.xy[1] as u32 & 1) << 8 | x) * 256 + y
                    };
                    d.b_addr = a as u16;
                    d.ext_b = (a >> 16) as u8;
                    d.stride_b = 256;
                }
            }
            DmaF::RowLen(i) => lo(&mut d.row_len, i),
            DmaF::Rows(i) => lo(&mut d.rows, i),
            DmaF::StrideA(i) => lo(&mut d.stride_a, i),
            DmaF::StrideB(i) => lo(&mut d.stride_b, i),
            DmaF::Transp => d.transp = v,
            DmaF::Fill => d.fill = v,
        }
    }

    /// A byte of the 2 MB SRAM (22-bit physical address, bit 21 dropped).
    fn phys_page(p: u32) -> Option<(u8, usize)> {
        let p = p & 0x1F_FFFF;
        (p >= 0x40000).then(|| (((p - 0x40000) >> 13) as u8, (p & 0x1FFF) as usize))
    }
    fn phys_rd(&self, p: u32) -> u8 {
        match Self::phys_page(p) {
            Some((pg @ (0 | 1 | 4 | 5 | 10 | 11), o)) => self.mem[Self::fixed_base(pg) + o],
            Some((pg, o)) => self.pages.get(&pg).map_or(0, |m| m[o]),
            None => 0,
        }
    }
    fn phys_wr(&mut self, p: u32, v: u8) {
        match Self::phys_page(p) {
            Some((pg @ (0 | 1 | 4 | 5 | 10 | 11), o)) => self.mem[Self::fixed_base(pg) + o] = v,
            Some((pg, o)) => self.pages.entry(pg).or_insert_with(|| vec![0; 8192])[o] = v,
            None => {}
        }
    }
    /// Where the pages of banks 5, 2 and 0 are in `mem`.
    fn fixed_base(pg: u8) -> usize {
        match pg {
            10 | 11 => 0x4000 + (pg as usize - 10) * 0x2000,
            4 | 5 => 0x8000 + (pg as usize - 4) * 0x2000,
            _ => 0xC000 + pg as usize * 0x2000,
        }
    }

    /// WR6 $87: a sample to the DAC (burst, prescaler), or a memory-to-memory
    /// transfer done at once (the CPU waits).
    fn dma_enable(&mut self) {
        let d = self.dma.clone();
        if d.b_io && !d.a_io && d.presc != 0 && d.a_to_b {
            if d.wb & 0xFF == 0xDF {
                let next = self.t_states + self.dma_byte_t(d.presc);
                self.smp = Some((d.wa as u16, d.len, 0, d.presc, d.restart, next));
            }
            return;
        }
        if d.a_io || d.b_io {
            return;
        }
        let phys = self.zxnddma && d.flags & 1 != 0;
        let two_d = self.zxnddma && d.flags & 2 != 0;
        let transp = (self.zxnddma && d.flags & 4 != 0).then_some(d.transp);
        let fill = (self.zxnddma && d.flags & 8 != 0).then_some(d.fill);
        let (mut s, mut t, sm, tm, ss, ts) = if d.a_to_b {
            (d.wa, d.wb, d.a_mode, d.b_mode, d.stride_a, d.stride_b)
        } else {
            (d.wb, d.wa, d.b_mode, d.a_mode, d.stride_b, d.stride_a)
        };
        let (rows, row_len) = if two_d { (d.rows.max(1) as u32, d.row_len.max(1) as u32) } else { (1, d.len.max(1) as u32) };
        let wrap = |a: u32| if phys { a & 0xFF_FFFF } else { (a & 0xFFFF) | (a & 0xFF_0000) };
        let step = |a: u32, m: u8| -> u32 {
            match m {
                0 if phys => a.wrapping_sub(1) & 0xFF_FFFF,
                1 if phys => (a + 1) & 0xFF_FFFF,
                0 => (a & 0xFF_0000) | (a as u16).wrapping_sub(1) as u32,
                1 => (a & 0xFF_0000) | (a as u16).wrapping_add(1) as u32,
                _ => a,
            }
        };
        for _ in 0..rows {
            let (mut a, mut b) = (s, t);
            for _ in 0..row_len {
                let v = match fill {
                    Some(f) => f,
                    None if phys => self.phys_rd(a),
                    None => self.rd(a as u16),
                };
                if transp != Some(v) {
                    if phys {
                        self.phys_wr(b, v);
                    } else {
                        self.wr(b as u16, v);
                    }
                }
                a = step(a, sm);
                b = step(b, tm);
            }
            if two_d {
                s = wrap(s.wrapping_add(ss as u32));
                t = wrap(t.wrapping_add(ts as u32));
            } else {
                (s, t) = (a, b);
            }
        }
        let (s, t) = if d.a_to_b { (s, t) } else { (t, s) };
        self.dma.wa = s;
        self.dma.wb = t;
        // a fill only writes: 2 T-states a byte, a copy 4 (as in CSpect 4.5.1)
        let bytes = (rows * row_len) as u64;
        self.dma_bytes += if fill.is_some() { bytes.div_ceil(2) } else { bytes };
        self.dma_transfers += 1;
        if phys || two_d {
            self.ddma_transfers += 1;
        }
    }

    /// T-states per byte of a prescaled DMA transfer (875 kHz / prescaler).
    fn dma_byte_t(&self, presc: u8) -> u64 {
        presc as u64 * (4u64 << (self.nextreg[0x07] & 3))
    }

    /// Advance a prescaled DMA transfer to the DAC up to the current time.
    fn run_sample_dma(&mut self) {
        while let Some((start, len, pos, presc, restart, next)) = self.smp {
            if self.t_states < next {
                break;
            }
            let v = self.rd(start.wrapping_add(pos));
            self.dac.push(v);
            let pos = pos + 1;
            let step = self.dma_byte_t(presc);
            self.smp = match (pos >= len, restart) {
                (false, _) => Some((start, len, pos, presc, restart, next + step)),
                (true, true) => Some((start, len, 0, presc, restart, next + step)),
                (true, false) => None,
            };
        }
    }

    fn inp(&mut self, port: u16) -> u8 {
        match port {
            p if p & 0xFF == 0x6B => self.dma_read.pop_front().unwrap_or(0),
            0xFFFD => self.ay[self.ay_chip][self.ay_reg],
            0x253B => self.nextreg[self.nr_sel as usize],
            p if p & 0xFF == 0x1F => self.kempston,
            p if p & 0xFF == 0x37 => self.kempston2,
            0xFBDF => self.mouse[0],
            0xFFDF => self.mouse[1],
            0xFADF => self.mouse[2],
            0x303B => self.sprite_status(),
            p if p & 1 == 0 => {
                let mut v = 0x1F;
                for row in 0..8 {
                    if (p >> 8) & (1 << row) == 0 {
                        v &= self.keys[row];
                    }
                }
                v | 0xE0
            }
            _ => 0xFF,
        }
    }

    /// Sprite status port ($303B read). Bit 0: two visible sprites have
    /// overlapping non-transparent pixels inside the clip area (the display,
    /// or the whole 320x256 screen when sprites are over the border). The
    /// hardware sets the flag while drawing and clears it on read; here it
    /// is computed from the current attributes at the time of the read.
    fn sprite_status(&self) -> u8 {
        if self.nextreg[0x15] & 1 == 0 {
            return 0;
        }
        let (x0, y0, x1, y1) = if self.nextreg[0x15] & 2 != 0 { (0, 0, 320, 256) } else { (32, 32, 288, 224) };
        let mut seen = vec![false; 320 * 256];
        let mut hit = false;
        self.sprite_pixels(|px, py, _| {
            if (x0..x1).contains(&px) && (y0..y1).contains(&py) {
                let cell = &mut seen[py * 320 + px];
                hit |= *cell;
                *cell = true;
            }
        });
        hit as u8
    }

    /// Every non-transparent pixel of the visible sprites, in sprite order:
    /// x, y (0..511) and the colour with the palette offset. Relative
    /// sprites (attribute 4, bits 7-6 = 01) follow the last anchor, as in
    /// sprites.vhd of the core (8-bit patterns only).
    pub fn sprite_pixels(&self, mut f: impl FnMut(usize, usize, u8)) {
        #[derive(Clone, Copy, Default)]
        struct Anchor { x: i32, y: i32, flags: u8, attr4: u8, pattern: u8, palette: u8, visible: bool }
        let mut anchor = Anchor::default();
        for a in &self.sprite_attr {
            let attr4 = if a[3] & 0x40 != 0 { a[4] } else { 0 };
            let mut s = Anchor {
                x: a[0] as i32 | ((a[2] as i32 & 1) << 8),
                y: a[1] as i32 | ((attr4 as i32 & 1) << 8),
                flags: a[2] & 14,
                attr4,
                pattern: a[3] & 63,
                palette: a[2] >> 4,
                visible: a[3] & 0x80 != 0,
            };
            if attr4 >> 6 == 1 {
                let (mut dx, mut dy) = (a[0] as i8 as i32, a[1] as i8 as i32);
                if anchor.attr4 & 0x20 != 0 {
                    let (rot, mx, my) = (anchor.flags & 2 != 0, anchor.flags & 8 != 0, anchor.flags & 4 != 0);
                    let mut own = a[2] & 14;
                    if rot {
                        (dx, dy) = (dy, dx);
                        let r = (own >> 1) & 1;
                        own = (((own >> 2) & 1) ^ r) << 3 | ((own >> 3) ^ r) << 2 | r << 1;
                    }
                    if rot != mx {
                        dx = -dx;
                    }
                    if my {
                        dy = -dy;
                    }
                    dx <<= (anchor.attr4 >> 3) & 3;
                    dy <<= (anchor.attr4 >> 1) & 3;
                    s.flags = anchor.flags ^ own;
                    s.attr4 = anchor.attr4;
                }
                s.x = anchor.x + dx;
                s.y = anchor.y + dy;
                if attr4 & 1 != 0 {
                    s.pattern = (s.pattern + anchor.pattern) & 63;
                }
                if a[2] & 1 != 0 {
                    s.palette = (s.palette + anchor.palette) & 15;
                }
                s.visible &= anchor.visible;
            } else {
                anchor = s;
            }
            if !s.visible {
                continue;
            }
            let (xs, ys) = (1i32 << ((s.attr4 >> 3) & 3), 1i32 << ((s.attr4 >> 1) & 3));
            for sy in 0..16 * ys {
                for sx in 0..16 * xs {
                    let (mut u, mut v) = ((sx / xs) as usize, (sy / ys) as usize);
                    if s.flags & 8 != 0 {
                        u = 15 - u;
                    }
                    if s.flags & 4 != 0 {
                        v = 15 - v;
                    }
                    if s.flags & 2 != 0 {
                        (u, v) = (v, 15 - u);
                    }
                    let c = self.patterns[s.pattern as usize * 256 + v * 16 + u];
                    if c != 0xE3 {
                        f(((s.x + sx) & 511) as usize, ((s.y + sy) & 511) as usize, c.wrapping_add(s.palette << 4));
                    }
                }
            }
        }
    }

    /// Execute one instruction (or idle while halted), advance the raster
    /// and deliver interrupts (IM 2, vector from I and $FF on the bus).
    pub fn tick(&mut self) -> Result<(), String> {
        let t0 = self.t_states;
        if self.int_pending && self.iff && !self.ei_delay {
            self.int_pending = false;
            self.halted = false;
            self.iff = false;
            self.push(self.pc);
            self.pc = self.rd16(((self.i as u16) << 8) | 0xFF);
            self.t_states += 19;
        }
        self.ei_delay = false;
        self.int_fresh = false;
        if !self.halted && self.pc == 0x0008 && self.esx.is_some() {
            self.esx_call();
        } else if !self.halted {
            self.step()?;
        } else {
            self.t_states += 4;
        }
        self.run_sample_dma();
        // a raster line is 224 T-states at 3.5 MHz, doubled per speed step
        self.line_t += self.t_states - t0;
        let per_line = 224u64 << (self.nextreg[0x07] & 3);
        while self.line_t >= per_line {
            self.line_t -= per_line;
            self.end_line();
        }
        Ok(())
    }

    /// `RST $08`: the function byte follows the RST; carry + A = error.
    fn esx_call(&mut self) {
        let ret = self.pop();
        let func = self.rd(ret);
        self.pc = ret.wrapping_add(1);
        let mut fs = self.esx.take().unwrap();
        fs.calls += 1;
        fs.mmu_not_rom |= self.slot0 != 0xFF || self.slot1 != 0xFF || self.slot2 != 10;
        fs.with_interrupts |= self.iff;
        let name_at = |cpu: &Cpu, mut a: u16| {
            let mut s = String::new();
            loop {
                let c = cpu.rd(a);
                if c == 0 || s.len() > 255 {
                    return s;
                }
                s.push(c as char);
                a = a.wrapping_add(1);
            }
        };
        let handle = |fs: &EsxFs, a: u8| -> Result<usize, u8> {
            let i = (a as usize).wrapping_sub(1);
            match fs.handles.get(i) {
                Some(Some(_)) => Ok(i),
                _ => Err(ESX_EBADF),
            }
        };
        let res: Result<(), u8> = (|| {
            match func {
                0x9A => {
                    // F_OPEN: IX = name, B = mode; A = handle
                    let name = name_at(self, self.ix);
                    let mode = self.b;
                    let exists = fs.files.contains_key(&name);
                    match mode & 0x0C {
                        0x0C => {
                            fs.files.insert(name.clone(), vec![]);
                        }
                        0x08 => {
                            fs.files.entry(name.clone()).or_default();
                        }
                        0x04 => {
                            if exists {
                                return Err(ESX_EEXIST);
                            }
                            fs.files.insert(name.clone(), vec![]);
                        }
                        _ => {
                            if !exists {
                                return Err(ESX_ENOENT);
                            }
                        }
                    }
                    let slot = (name, 0, mode & 0x02 != 0);
                    let i = match fs.handles.iter().position(|h| h.is_none()) {
                        Some(i) => {
                            fs.handles[i] = Some(slot);
                            i
                        }
                        None => {
                            fs.handles.push(Some(slot));
                            fs.handles.len() - 1
                        }
                    };
                    self.a = i as u8 + 1;
                }
                0x9B if self.a >= 0x80 => {
                    let i = (self.a - 0x80) as usize;
                    match fs.dirs.get_mut(i) {
                        Some(d @ Some(_)) => *d = None,
                        _ => return Err(ESX_EBADF),
                    }
                }
                0x9B => {
                    let i = handle(&fs, self.a)?;
                    fs.handles[i] = None;
                }
                0xAA => {
                    // F_MKDIR: IX = path (the folder above it must exist)
                    let path = name_at(self, self.ix);
                    if !fs.made.insert(path) {
                        return Err(ESX_EEXIST);
                    }
                }
                0xA3 => {
                    // F_OPENDIR: IX = path; A = handle. The entries: the files
                    // and the folders (from the files' paths) in it, sorted;
                    // `.` and `..` in a folder, as on FAT
                    let path = name_at(self, self.ix);
                    let path = path.trim_end_matches('/');
                    let path = if path == "." { "" } else { path };
                    let prefix = if path.is_empty() { String::new() } else { format!("{path}/") };
                    let mut entries: std::collections::BTreeMap<String, (u8, u32)> = Default::default();
                    let mut found = path.is_empty();
                    for (name, data) in &fs.files {
                        let Some(rest) = name.strip_prefix(&prefix) else { continue };
                        found = true;
                        match rest.split_once('/') {
                            Some((dir, _)) => {
                                entries.insert(dir.to_string(), (0x10, 0));
                            }
                            None => {
                                entries.insert(rest.to_string(), (0x20, data.len() as u32));
                            }
                        }
                    }
                    if !found {
                        return Err(ESX_ENOENT);
                    }
                    let mut list: Vec<(String, u8, u32)> = vec![];
                    if !path.is_empty() {
                        list.push((".".into(), 0x10, 0));
                        list.push(("..".into(), 0x10, 0));
                    }
                    list.extend(entries.into_iter().map(|(n, (a, s))| (n, a, s)));
                    let i = match fs.dirs.iter().position(|d| d.is_none()) {
                        Some(i) => i,
                        None => {
                            fs.dirs.push(None);
                            fs.dirs.len() - 1
                        }
                    };
                    fs.dirs[i] = Some((list, 0));
                    self.a = 0x80 + i as u8;
                }
                0xA4 => {
                    // F_READDIR: A = handle, IX = buffer; A = 1 (an entry) or 0
                    let i = self.a.wrapping_sub(0x80) as usize;
                    let Some(Some((list, next))) = fs.dirs.get_mut(i) else { return Err(ESX_EBADF) };
                    if *next >= list.len() {
                        self.a = 0;
                    } else {
                        let (name, attr, size) = list[*next].clone();
                        *next += 1;
                        let mut a = self.ix;
                        let mut put = |cpu: &mut Cpu, v: u8| {
                            cpu.wr(a, v);
                            a = a.wrapping_add(1);
                        };
                        put(self, attr);
                        for b in name.bytes() {
                            put(self, b);
                        }
                        put(self, 0);
                        for _ in 0..4 {
                            put(self, 0);
                        }
                        for b in size.to_le_bytes() {
                            put(self, b);
                        }
                        self.a = 1;
                    }
                }
                0x9D | 0x9E => {
                    // F_READ / F_WRITE: A = handle, IX = buffer, BC = count; BC = done
                    let i = handle(&fs, self.a)?;
                    let (name, pos, writable) = fs.handles[i].clone().unwrap();
                    let count = self.bc() as usize;
                    let data = fs.files.get_mut(&name).ok_or(ESX_ENOENT)?;
                    let done = if func == 0x9D {
                        let n = count.min(data.len().saturating_sub(pos));
                        for k in 0..n {
                            self.wr(self.ix.wrapping_add(k as u16), data[pos + k]);
                        }
                        n
                    } else {
                        if !writable {
                            return Err(ESX_EBADF);
                        }
                        if data.len() < pos + count {
                            data.resize(pos + count, 0);
                        }
                        for k in 0..count {
                            data[pos + k] = self.rd(self.ix.wrapping_add(k as u16));
                        }
                        count
                    };
                    fs.handles[i].as_mut().unwrap().1 = pos + done;
                    self.set_bc(done as u16);
                }
                0x9F | 0xA0 => {
                    // F_SEEK: A = handle, BCDE = offset, L = 0 set / 1 forward / 2 back
                    // F_FGETPOS: BCDE = position
                    let i = handle(&fs, self.a)?;
                    let pos = fs.handles[i].as_ref().unwrap().1 as i64;
                    let off = ((self.bc() as i64) << 16) | self.de() as i64;
                    let new = if func == 0xA0 {
                        pos
                    } else {
                        match self.l {
                            0 => off,
                            1 => pos + off,
                            _ => (pos - off).max(0),
                        }
                    };
                    fs.handles[i].as_mut().unwrap().1 = new as usize;
                    self.set_bc((new >> 16) as u16);
                    self.set_de(new as u16);
                }
                0xA1 => {
                    // F_FSTAT: IX = 11 bytes: drive, device, attributes, date+time, size
                    let i = handle(&fs, self.a)?;
                    let name = fs.handles[i].as_ref().unwrap().0.clone();
                    let size = fs.files.get(&name).map_or(0, |d| d.len()) as u32;
                    let mut st = [b'*', 0, 0x20, 0, 0, 0, 0, 0, 0, 0, 0];
                    st[7..11].copy_from_slice(&size.to_le_bytes());
                    for (k, b) in st.iter().enumerate() {
                        self.wr(self.ix.wrapping_add(k as u16), *b);
                    }
                }
                0x8F => {
                    // M_EXECCMD: IX = command line (without the dot); recorded,
                    // the test runner acts on `nexload`
                    let cmd = name_at(self, self.ix);
                    fs.exec.push(cmd);
                }
                0xAD => {
                    let name = name_at(self, self.ix);
                    if fs.files.remove(&name).is_none() {
                        return Err(ESX_ENOENT);
                    }
                }
                _ => return Err(1),
            }
            Ok(())
        })();
        match res {
            Ok(()) => self.f &= !1,
            Err(code) => {
                self.f |= 1;
                self.a = code;
            }
        }
        self.esx = Some(fs);
        self.t_states += 2000;
    }

    fn end_line(&mut self) {
        let l = self.line as usize;
        if self.line_state.len() < LINES as usize {
            self.line_state.resize_with(LINES as usize, || Box::new(([0; 256], [[0; 256]; 8])));
        }
        self.line_state[l].0 = self.nextreg;
        self.line_state[l].1 = self.palettes;
        // an /INT not taken during its line is lost
        if !self.int_fresh {
            self.int_pending = false;
        }
        self.line = (self.line + 1) % LINES;
        if self.line == FRAME_START_LINE {
            self.frame_count += 1;
            if self.nextreg[0x62] >> 6 == 3 {
                self.copper_pc = 0;
            }
            if self.nextreg[0x22] & 4 == 0 {
                self.int_pending = true;
                self.int_fresh = true;
            }
        }
        let target = (((self.nextreg[0x22] & 1) as u16) << 8) | self.nextreg[0x23] as u16;
        if self.nextreg[0x22] & 2 != 0 && self.line == target {
            self.int_pending = true;
            self.int_fresh = true;
        }
        self.run_copper();
    }

    /// Run copper instructions at the start of the current line until a
    /// WAIT for another line or HALT.
    fn run_copper(&mut self) {
        if self.nextreg[0x62] >> 6 == 0 {
            return;
        }
        for _ in 0..1024 {
            if self.copper_pc >= 1024 {
                return;
            }
            let (hi, lo) = (self.copper[self.copper_pc * 2], self.copper[self.copper_pc * 2 + 1]);
            if hi == 0xFF && lo == 0xFF {
                return;
            }
            if hi & 0x80 != 0 {
                let wait = (((hi & 1) as u16) << 8) | lo as u16;
                if wait != self.line {
                    return;
                }
            } else if hi != 0 || lo != 0 {
                self.write_nextreg(hi & 0x7F, lo);
            }
            self.copper_pc += 1;
        }
    }

    /// Execute one instruction and count its T-states.
    pub fn step(&mut self) -> Result<(), String> {
        let pc = self.pc;
        let (b0, b1) = (self.rd(pc), self.rd(pc.wrapping_add(1)));
        let (bc0, b_reg0, dma0) = (self.bc(), self.b, self.dma_bytes);
        self.step_inner()?;
        let (bc, b) = (bc0.wrapping_sub(self.bc()), b_reg0.wrapping_sub(self.b));
        let t = if matches!(b0, 0xDD | 0xFD) {
            Self::index_cycles(b1, self.rd(pc.wrapping_add(2)), self.rd(pc.wrapping_add(3)), pc, self.pc)
        } else {
            Self::cycles(b0, b1, pc, self.pc, bc, b)
        };
        self.t_states += t as u64 + (self.dma_bytes - dma0) * 4;
        Ok(())
    }

    /// T-states of an IX / IY instruction: `op` after the DD / FD prefix.
    fn index_cycles(op: u8, b2: u8, b3: u8, pc: u16, next: u16) -> u32 {
        let (x, y, z) = (op >> 6, (op >> 3) & 7, op & 7);
        match (x, y, z) {
            _ if op == 0xCB => if b3 >> 6 == 1 { 20 } else { 23 },
            (0, 6, 6) => 19,
            (0, 6, 4 | 5) => 23,
            _ if (x == 1 && (y == 6 || z == 6) && op != 0x76) || (x == 2 && z == 6) => 19,
            _ => 4 + Self::cycles(op, b2, pc.wrapping_add(1), next, 0, 0),
        }
    }

    /// T-states of the instruction at `pc` (opcode bytes b0 b1) that moved
    /// the PC to `next`; `bc_used` / `b_used`: iterations of block instructions.
    fn cycles(b0: u8, b1: u8, pc: u16, next: u16, bc_used: u16, b_used: u8) -> u32 {
        let jumped = |len: u16| next != pc.wrapping_add(len);
        let (x, y, z) = (b0 >> 6, (b0 >> 3) & 7, b0 & 7);
        let (p, q) = (y >> 1, y & 1);
        match x {
            0 => match z {
                0 => match y {
                    0 | 1 => 4,
                    2 => if jumped(2) { 13 } else { 8 },
                    3 => 12,
                    _ => if jumped(2) { 12 } else { 7 },
                },
                1 => if q == 0 { 10 } else { 11 },
                2 => match (p, q) {
                    (2, _) => 16,
                    (3, _) => 13,
                    _ => 7,
                },
                3 => 6,
                4 | 5 => if y == 6 { 11 } else { 4 },
                6 => if y == 6 { 10 } else { 7 },
                _ => 4,
            },
            1 => if (y == 6) != (z == 6) { 7 } else { 4 },
            2 => if z == 6 { 7 } else { 4 },
            _ => match z {
                0 => if jumped(1) { 11 } else { 5 },
                1 => match (q, p) {
                    (0, _) => 10,
                    (1, 0) => 10,
                    (1, 3) => 6,
                    _ => 4,
                },
                2 => 10,
                3 => match y {
                    0 => 10,
                    1 => {
                        let (bx, bz) = (b1 >> 6, b1 & 7);
                        match (bx, bz) {
                            (_, 6) if bx == 1 => 12,
                            (_, 6) => 15,
                            _ => 8,
                        }
                    }
                    2 | 3 => 11,
                    4 => 19,
                    _ => 4,
                },
                4 => if jumped(3) { 17 } else { 10 },
                5 => match (q, p) {
                    (0, _) => 11,
                    (1, 0) => 17,
                    (1, 2) => Self::ed_cycles(b1, bc_used, b_used),
                    _ => 4,
                },
                6 => 7,
                _ => 11,
            },
        }
    }

    fn ed_cycles(op: u8, bc_used: u16, b_used: u8) -> u32 {
        match op {
            // Z80N
            0x23 | 0x24 | 0x28..=0x2C | 0x30..=0x33 | 0x93 | 0x94 => 8,
            0x34..=0x36 => 16,
            0x8A => 23,
            0x90 => 16,
            0x91 => 20,
            0x92 => 17,
            0x27 => 11,
            // LDIR / LDDR, CPIR / CPDR, OTIR / OTDR: 21 per repeated iteration, 16 for the last
            0xB0 | 0xB8 | 0xB1 | 0xB9 | 0xB4 | 0xBC => {
                let n = if bc_used == 0 { 65536 } else { bc_used as u32 };
                21 * n - 5
            }
            0xB3 | 0xBB => {
                let n = if b_used == 0 { 256 } else { b_used as u32 };
                21 * n - 5
            }
            0xA0 | 0xA8 | 0xA1 | 0xA9 | 0xA3 | 0xAB | 0xA4 | 0xAC => 16,
            0x45 | 0x4D => 14,
            0x44 => 8,
            0x47 | 0x4F | 0x57 | 0x5F => 9,
            op if op & 0xC7 == 0x40 || op & 0xC7 == 0x41 => 12,
            op if op & 0xC7 == 0x42 => 15,
            op if op & 0xC7 == 0x43 => 20,
            _ => 8,
        }
    }

    /// Execute one instruction.
    fn step_inner(&mut self) -> Result<(), String> {
        let pc = self.pc;
        let op = self.fetch();
        self.exec(op, pc)
    }

    /// DD / FD prefix: the next instruction uses IX / IY instead of HL.
    fn indexed(&mut self, use_ix: bool, pc: u16) -> Result<(), String> {
        let base = if use_ix { self.ix } else { self.iy };
        let op = self.fetch();
        let (x, y, z) = (op >> 6, (op >> 3) & 7, op & 7);
        let mem = op == 0xCB
            || (x == 1 && (y == 6 || z == 6) && op != 0x76)
            || (x == 2 && z == 6)
            || (x == 0 && y == 6 && (4..=6).contains(&z));
        if mem {
            // (IX+d): the displacement follows the opcode
            let d = self.fetch() as i8;
            self.mem_override = Some(base.wrapping_add(d as u16));
            let r = if op == 0xCB { self.cb() } else { self.exec(op, pc) };
            self.mem_override = None;
            return r;
        }
        // IX / IY in place of HL (ld ix,nn / add ix,rr / push / pop / jp (ix) ...)
        let saved = self.hl();
        self.set_hl(base);
        let r = self.exec(op, pc);
        let v = self.hl();
        self.set_hl(saved);
        if use_ix {
            self.ix = v;
        } else {
            self.iy = v;
        }
        r
    }

    fn exec(&mut self, op: u8, pc: u16) -> Result<(), String> {
        let (x, y, z) = (op >> 6, (op >> 3) & 7, op & 7);
        let (p, q) = (y >> 1, y & 1);
        match x {
            0 => match z {
                0 => match y {
                    0 => {}
                    1 => {
                        std::mem::swap(&mut self.a, &mut self.alt[0]);
                        std::mem::swap(&mut self.f, &mut self.alt[1]);
                    }
                    _ => {
                        let d = self.fetch() as i8;
                        let take = match y {
                            2 => {
                                self.b = self.b.wrapping_sub(1);
                                self.b != 0
                            }
                            3 => true,
                            _ => self.cond(y - 4),
                        };
                        if take {
                            self.pc = self.pc.wrapping_add(d as u16);
                        }
                    }
                },
                1 => {
                    if q == 0 {
                        let v = self.fetch16();
                        self.set_rp(p, v);
                    } else {
                        let r = self.hl() as u32 + self.rp(p) as u32;
                        self.f = (self.f & (SF | ZF | PF)) | if r > 0xFFFF { CF } else { 0 };
                        self.set_hl(r as u16);
                    }
                }
                2 => match (q, p) {
                    (0, 0) => self.wr(self.bc(), self.a),
                    (0, 1) => self.wr(self.de(), self.a),
                    (0, 2) => {
                        let a = self.fetch16();
                        self.wr16(a, self.hl());
                    }
                    (0, _) => {
                        let a = self.fetch16();
                        self.wr(a, self.a);
                    }
                    (_, 0) => self.a = self.rd(self.bc()),
                    (_, 1) => self.a = self.rd(self.de()),
                    (_, 2) => {
                        let a = self.fetch16();
                        let v = self.rd16(a);
                        self.set_hl(v);
                    }
                    _ => {
                        let a = self.fetch16();
                        self.a = self.rd(a);
                    }
                },
                3 => {
                    let v = self.rp(p);
                    self.set_rp(p, if q == 0 { v.wrapping_add(1) } else { v.wrapping_sub(1) });
                }
                4 => {
                    let v = self.r(y).wrapping_add(1);
                    self.f = (self.f & CF) | sz(v) | if v == 0x80 { PF } else { 0 } | if v & 0xF == 0 { HF } else { 0 };
                    self.set_r(y, v);
                }
                5 => {
                    let v = self.r(y).wrapping_sub(1);
                    self.f = (self.f & CF) | sz(v) | NF | if v == 0x7F { PF } else { 0 } | if v & 0xF == 0xF { HF } else { 0 };
                    self.set_r(y, v);
                }
                6 => {
                    let n = self.fetch();
                    self.set_r(y, n);
                }
                _ => {
                    let a = self.a;
                    let c = self.f & CF;
                    let keep = self.f & (SF | ZF | PF);
                    match y {
                        0 => {
                            self.a = a.rotate_left(1);
                            self.f = keep | (a >> 7);
                        }
                        1 => {
                            self.a = a.rotate_right(1);
                            self.f = keep | (a & 1);
                        }
                        2 => {
                            self.a = (a << 1) | c;
                            self.f = keep | (a >> 7);
                        }
                        3 => {
                            self.a = (a >> 1) | (c << 7);
                            self.f = keep | (a & 1);
                        }
                        4 => return Err(format!("DAA not supported at {pc:04X}")),
                        5 => {
                            self.a = !a;
                            self.f |= HF | NF;
                        }
                        6 => self.f = keep | CF,
                        _ => self.f = keep | (c ^ 1),
                    }
                }
            },
            1 => {
                if op == 0x76 {
                    self.halted = true;
                } else {
                    let v = self.r(z);
                    self.set_r(y, v);
                }
            }
            2 => {
                let v = self.r(z);
                self.alu(y, v);
            }
            _ => match z {
                0 => {
                    if self.cond(y) {
                        self.pc = self.pop();
                    }
                }
                1 => match (q, p) {
                    (0, _) => {
                        let v = self.pop();
                        self.set_rp2(p, v);
                    }
                    (_, 0) => self.pc = self.pop(),
                    (_, 1) => {
                        for (i, r) in [self.b, self.c, self.d, self.e, self.h, self.l].into_iter().enumerate() {
                            let o = self.alt[2 + i];
                            self.alt[2 + i] = r;
                            match i {
                                0 => self.b = o, 1 => self.c = o, 2 => self.d = o,
                                3 => self.e = o, 4 => self.h = o, _ => self.l = o,
                            }
                        }
                    }
                    (_, 2) => self.pc = self.hl(),
                    _ => self.sp = self.hl(),
                },
                2 => {
                    let a = self.fetch16();
                    if self.cond(y) {
                        self.pc = a;
                    }
                }
                3 => match y {
                    0 => self.pc = self.fetch16(),
                    1 => self.cb()?,
                    2 => {
                        let n = self.fetch();
                        self.out((self.a as u16) << 8 | n as u16, self.a);
                    }
                    3 => {
                        let n = self.fetch();
                        self.a = self.inp((self.a as u16) << 8 | n as u16);
                    }
                    4 => {
                        let v = self.rd16(self.sp);
                        self.wr16(self.sp, self.hl());
                        self.set_hl(v);
                    }
                    5 => {
                        let (d, e) = (self.d, self.e);
                        self.d = self.h;
                        self.e = self.l;
                        self.h = d;
                        self.l = e;
                    }
                    6 => self.iff = false,
                    _ => {
                        self.iff = true;
                        self.ei_delay = true;
                    }
                },
                4 => {
                    let a = self.fetch16();
                    if self.cond(y) {
                        self.push(self.pc);
                        self.pc = a;
                    }
                }
                5 => match (q, p) {
                    (0, _) => self.push(self.rp2(p)),
                    (_, 0) => {
                        let a = self.fetch16();
                        self.push(self.pc);
                        self.pc = a;
                    }
                    (_, 2) => self.ed(pc)?,
                    (_, 1) => self.indexed(true, pc)?,
                    _ => self.indexed(false, pc)?,
                },
                6 => {
                    let n = self.fetch();
                    self.alu(y, n);
                }
                _ => {
                    self.push(self.pc);
                    self.pc = (y as u16) * 8;
                }
            },
        }
        Ok(())
    }

    fn cb(&mut self) -> Result<(), String> {
        let op = self.fetch();
        let (x, y, z) = (op >> 6, (op >> 3) & 7, op & 7);
        let v = self.r(z);
        match x {
            0 => {
                let c = self.f & CF;
                let (r, nc) = match y {
                    0 => (v.rotate_left(1), v >> 7),
                    1 => (v.rotate_right(1), v & 1),
                    2 => ((v << 1) | c, v >> 7),
                    3 => ((v >> 1) | (c << 7), v & 1),
                    4 => (v << 1, v >> 7),
                    5 => ((v >> 1) | (v & 0x80), v & 1),
                    6 => ((v << 1) | 1, v >> 7),
                    _ => (v >> 1, v & 1),
                };
                self.f = szp(r) | nc;
                self.set_r(z, r);
            }
            1 => {
                let bit = v & (1 << y);
                self.f = (self.f & CF) | HF | if bit == 0 { ZF | PF } else { 0 } | (bit & SF);
            }
            2 => self.set_r(z, v & !(1 << y)),
            _ => self.set_r(z, v | (1 << y)),
        }
        Ok(())
    }

    fn ed(&mut self, pc: u16) -> Result<(), String> {
        let op = self.fetch();
        // Z80N extensions
        match op {
            0x23 => {
                self.a = self.a.rotate_left(4);
                return Ok(());
            }
            0x24 => {
                self.a = self.a.reverse_bits();
                return Ok(());
            }
            0xA4 | 0xAC | 0xB4 | 0xBC => {
                // LDIX / LDDX / LDIRX / LDDRX: like LDI / LDD / LDIR / LDDR,
                // but a byte equal to A is not written and DE always goes up
                let step: u16 = if op & 8 == 0 { 1 } else { 0xFFFF };
                loop {
                    let v = self.rd(self.hl());
                    if v != self.a {
                        self.wr(self.de(), v);
                    }
                    self.set_hl(self.hl().wrapping_add(step));
                    self.set_de(self.de().wrapping_add(1));
                    self.set_bc(self.bc().wrapping_sub(1));
                    if op & 0x10 == 0 || self.bc() == 0 {
                        break;
                    }
                }
                return Ok(());
            }
            0x28..=0x2C => {
                let n = (self.b & 31) as u32;
                let de = self.de();
                let r = match op {
                    0x28 => de.checked_shl(n).unwrap_or(0),
                    0x29 => ((de as i16) >> n.min(15)) as u16,
                    0x2A => de.checked_shr(n).unwrap_or(0),
                    0x2B => !((!de).checked_shr(n).unwrap_or(0)),
                    _ => de.rotate_left(n & 15),
                };
                self.set_de(r);
                return Ok(());
            }
            0x30 => {
                let r = self.d as u16 * self.e as u16;
                self.set_de(r);
                return Ok(());
            }
            0x31 => {
                let v = self.hl().wrapping_add(self.a as u16);
                self.set_hl(v);
                return Ok(());
            }
            0x32 => {
                let v = self.de().wrapping_add(self.a as u16);
                self.set_de(v);
                return Ok(());
            }
            0x33 => {
                let v = self.bc().wrapping_add(self.a as u16);
                self.set_bc(v);
                return Ok(());
            }
            0x34..=0x36 => {
                let n = self.fetch16();
                match op {
                    0x34 => self.set_hl(self.hl().wrapping_add(n)),
                    0x35 => self.set_de(self.de().wrapping_add(n)),
                    _ => self.set_bc(self.bc().wrapping_add(n)),
                }
                return Ok(());
            }
            0x8A => {
                // PUSH nn (big endian operand)
                let hi = self.fetch() as u16;
                let lo = self.fetch() as u16;
                self.push(hi << 8 | lo);
                return Ok(());
            }
            0x91 => {
                let r = self.fetch();
                let v = self.fetch();
                self.write_nextreg(r, v);
                return Ok(());
            }
            0x92 => {
                let r = self.fetch();
                self.write_nextreg(r, self.a);
                return Ok(());
            }
            _ => {}
        }
        let (x, y, z) = (op >> 6, (op >> 3) & 7, op & 7);
        let (p, q) = (y >> 1, y & 1);
        match (x, z) {
            (1, 0) => {
                let v = self.inp(self.bc());
                self.f = (self.f & CF) | szp(v);
                if y != 6 {
                    self.set_r(y, v);
                }
            }
            (1, 1) => {
                let v = if y == 6 { 0 } else { self.r(y) };
                self.out(self.bc(), v);
            }
            (1, 2) => {
                let v = self.rp(p);
                self.adc16(v, q == 0);
            }
            (1, 3) => {
                let a = self.fetch16();
                if q == 0 {
                    self.wr16(a, self.rp(p));
                } else {
                    let v = self.rd16(a);
                    self.set_rp(p, v);
                }
            }
            (1, 4) => {
                let v = self.a;
                self.a = 0;
                self.sub8(v, false, true);
            }
            (1, 5) => self.pc = self.pop(),
            (1, 6) => {}
            (1, 7) => match y {
                0 => self.i = self.a,
                2 => {
                    // LD A,I: P/V = IFF2
                    self.a = self.i;
                    self.f = (self.f & CF) | sz(self.a) | if self.iff { PF } else { 0 };
                }
                _ => {}
            },
            (2, 0) if y >= 4 => {
                // LDI / LDD / LDIR / LDDR
                loop {
                    let v = self.rd(self.hl());
                    self.wr(self.de(), v);
                    let step: u16 = if y & 1 == 0 { 1 } else { 0xFFFF };
                    self.set_hl(self.hl().wrapping_add(step));
                    self.set_de(self.de().wrapping_add(step));
                    self.set_bc(self.bc().wrapping_sub(1));
                    if y < 6 || self.bc() == 0 {
                        break;
                    }
                }
                self.f = (self.f & (SF | ZF | CF)) | if self.bc() != 0 { PF } else { 0 };
            }
            (2, 1) if y >= 4 => {
                // CPI / CPD / CPIR / CPDR (the repeated ones stop at a match)
                loop {
                    let v = self.rd(self.hl());
                    let r = self.a.wrapping_sub(v);
                    let step: u16 = if y & 1 == 0 { 1 } else { 0xFFFF };
                    self.set_hl(self.hl().wrapping_add(step));
                    self.set_bc(self.bc().wrapping_sub(1));
                    self.f = (self.f & CF)
                        | NF
                        | (r & SF)
                        | if r == 0 { ZF } else { 0 }
                        | ((self.a ^ v ^ r) & HF)
                        | if self.bc() != 0 { PF } else { 0 };
                    if y < 6 || self.bc() == 0 || r == 0 {
                        break;
                    }
                }
            }
            (2, 3) if y >= 4 => {
                // OUTI / OUTD / OTIR / OTDR
                loop {
                    let v = self.rd(self.hl());
                    self.b = self.b.wrapping_sub(1);
                    self.out(self.bc(), v);
                    let step: u16 = if y & 1 == 0 { 1 } else { 0xFFFF };
                    self.set_hl(self.hl().wrapping_add(step));
                    if y < 6 || self.b == 0 {
                        break;
                    }
                }
                self.f = (self.f & CF) | NF | if self.b == 0 { ZF } else { 0 };
            }
            _ => return Err(format!("unsupported ED {op:02X} at {pc:04X}")),
        }
        Ok(())
    }
}

/// Load the banks of a NEX file into a fresh CPU and return it with PC/SP set.
pub fn load_nex(nex: &[u8]) -> Result<Cpu, String> {
    if nex.len() < 512 || &nex[0..4] != b"Next" {
        return Err("not a NEX file".into());
    }
    let mut cpu = Cpu::new();
    let present = &nex[18..18 + 112];
    let mut order: Vec<usize> = vec![5, 2, 0, 1, 3, 4];
    order.extend(6..112);
    let mut off = 512;
    if nex[10] != 0 {
        return Err("NEX loading screens are not supported by the test loader".into());
    }
    for bank in order {
        if present[bank] == 0 {
            continue;
        }
        let data = nex.get(off..off + 16384).ok_or("truncated NEX")?;
        off += 16384;
        let addr = match bank {
            5 => 0x4000,
            2 => 0x8000,
            0 => 0xC000,
            _ => {
                // other banks: two 8K pages, reachable through the MMU
                cpu.pages.insert(bank as u8 * 2, data[..8192].to_vec());
                cpu.pages.insert(bank as u8 * 2 + 1, data[8192..].to_vec());
                continue;
            }
        };
        cpu.mem[addr..addr + 16384].copy_from_slice(data);
    }
    // the pages the NEX does not load hold garbage, as on a real machine
    for page in 28..224u16 {
        cpu.pages.entry(page as u8).or_insert_with(|| vec![0xAA; 8192]);
    }
    cpu.sp = u16::from_le_bytes([nex[12], nex[13]]);
    cpu.pc = u16::from_le_bytes([nex[14], nex[15]]);
    Ok(cpu)
}
