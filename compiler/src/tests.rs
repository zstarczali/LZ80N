use super::compile_source;
use crate::emu::{load_nex, Cpu};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::process::Command;

fn ok(src: &str) -> String {
    match compile_source(src, "t.nex") {
        Ok(a) => a,
        Err(e) => panic!("unexpected errors: {:?}", e.iter().map(|d| d.to_string()).collect::<Vec<_>>()),
    }
}

fn err(src: &str) -> String {
    match compile_source(src, "t.nex") {
        Ok(_) => panic!("expected an error"),
        Err(e) => e.iter().map(|d| d.to_string()).collect::<Vec<_>>().join("\n"),
    }
}

fn sjasmplus() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("SJASMPLUS") {
        return Some(p.into());
    }
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../tools/sjasmplus/sjasmplus-1.24.0.win/sjasmplus.exe");
    p.exists().then_some(p)
}

/// SjASMPlus refuses more than 128 bytes in one db / dw / dd.
#[test]
fn long_data_lines() {
    let text = "r".repeat(200);
    let nums: Vec<String> = (0..150).map(|i| (i * 400).to_string()).collect();
    let longs: Vec<String> = (0..70).map(|i| (i * 100_000).to_string()).collect();
    let src = format!(
        "const T = \"{text}\"\nword w[] = {{{}}}\nlong q[] = {{{}}}\nprint(w[0], w[32], w[149], q[69])\nprint(T)\nplay(0, T)",
        nums.join(", "),
        longs.join(", ")
    );
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let asm = crate::compile_opts(&src, "t.nex", true, &dir, false).unwrap_or_else(|e| panic!("{}", e[0]));
    for line in asm.lines().filter(|l| !l.trim_start().starts_with(';')) {
        for (d, size) in [("db ", 1), ("dw ", 2), ("dd ", 4)] {
            let values = line.trim_start().strip_prefix(d).or_else(|| line.split_once(&format!(": {d}")).map(|x| x.1));
            if let Some(v) = values {
                assert!(v.split(',').count() * size <= 128, "{line}");
            }
        }
    }
    let (out, _) = run_with("long_data", &src, |_| {}).unwrap();
    let first: Vec<&str> = out.split_whitespace().take(4).collect();
    assert_eq!(first, ["0", "12800", "59600", "6900000"]);
    assert_eq!(out.matches('r').count(), 200);
    // SjASMPlus agrees with the built-in assembler
    let Some(sj) = sjasmplus() else { return };
    let mine = crate::asm::assemble(&asm, &dir).unwrap_or_else(|e| panic!("{}", e[0])).nex.unwrap().1;
    let tmp = std::env::temp_dir().join("lz80nc_long_data");
    std::fs::create_dir_all(&tmp).unwrap();
    std::fs::write(tmp.join("t.asm"), &asm).unwrap();
    assert!(Command::new(&sj).current_dir(&tmp).args(["--nologo", "t.asm"]).status().unwrap().success());
    assert!(mine == std::fs::read(tmp.join("t.nex")).unwrap());
}

/// Compile and assemble; checks the assembler accepts the generated code.
fn assembles(name: &str, src: &str) {
    build(name, src);
}

/// Compile + assemble, returning (nex bytes, symbols). Panics on failure.
fn build(name: &str, src: &str) -> Option<(Vec<u8>, HashMap<String, u16>)> {
    build_opts(name, src, false)
}

/// A self-hosted stage (its `include`s are in selfhost/).
fn build_sh(src: &str) -> (Vec<u8>, HashMap<String, u16>) {
    build_in(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../selfhost"), src)
}

/// Compile + assemble a program whose `include`s are relative to `dir`.
fn build_in(dir: &std::path::Path, src: &str) -> (Vec<u8>, HashMap<String, u16>) {
    let asm = match crate::compile_opts(src, "t.nex", true, dir, false) {
        Ok(a) => a,
        Err(e) => panic!("unexpected errors: {:?}", e.iter().map(|d| d.to_string()).collect::<Vec<_>>()),
    };
    let out = crate::asm::assemble(&asm, dir).unwrap_or_else(|e| panic!("assembler: {}", e[0]));
    let syms = out.symbols16();
    (out.nex.unwrap().1, syms)
}

/// `bank_all`: every function in its own code page.
fn build_opts(name: &str, src: &str, bank_all: bool) -> Option<(Vec<u8>, HashMap<String, u16>)> {
    // relative asset paths resolve against examples/
    let base = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../examples");
    let asm = match crate::compile_opts(src, "t.nex", true, &base, bank_all) {
        Ok(a) => a,
        Err(e) => panic!("unexpected errors: {:?}", e.iter().map(|d| d.to_string()).collect::<Vec<_>>()),
    };
    let _ = name;
    let out = match crate::asm::assemble(&asm, &base) {
        Ok(o) => o,
        Err(e) => panic!(
            "assembler failed:\n{}\n--- asm ---\n{asm}",
            e.iter().map(|e| e.to_string()).collect::<Vec<_>>().join("\n")
        ),
    };
    let syms = out.symbols16();
    let (_, nex) = out.nex.expect("no SAVENEX in the generated code");
    Some((nex, syms))
}

/// Run a program in the test emulator and return everything it printed.
fn run_with(name: &str, src: &str, setup: impl FnOnce(&mut Cpu)) -> Option<(String, Cpu)> {
    run_opts(name, src, false, setup)
}

fn run_opts(name: &str, src: &str, bank_all: bool, setup: impl FnOnce(&mut Cpu)) -> Option<(String, Cpu)> {
    let (nex, syms) = build_opts(name, src, bank_all)?;
    let mut cpu = load_nex(&nex).unwrap();
    setup(&mut cpu);
    let putc = syms["rt_putc"];
    let pchr = syms.get("rt_pp_chr").copied().unwrap_or(0xFFFF);
    let newline = syms["rt_newline"];
    let end = syms["__main_end"];
    // an interrupt returning to rt_putc / rt_newline is not a new call
    let (isr, mut prev) = (syms.get("__isr").copied().unwrap_or(0xFFFF), 0u16);
    let mut out = String::new();
    for _ in 0..50_000_000u64 {
        if cpu.pc == end {
            return Some((out, cpu));
        }
        let from_isr = prev >= isr && prev < isr.saturating_add(512);
        if !from_isr && (cpu.pc == putc || cpu.pc == pchr) && cpu.a != 10 {
            out.push(cpu.a as char);
        } else if !from_isr && cpu.pc == newline {
            out.push('\n');
        }
        prev = cpu.pc;
        if let Err(e) = cpu.tick() {
            panic!("emulator: {e}\noutput so far:\n{out}");
        }
    }
    panic!("program did not terminate; output so far:\n{out}");
}

fn run(name: &str, src: &str) -> Option<String> {
    run_with(name, src, |_| {}).map(|r| r.0)
}

/// Assert the printed output. With SELFHOST=1 the program is also compiled
/// by the self-hosted compiler (selfhost/codegen.lz80n) when it supports it,
/// and must print the same.
fn expect(name: &str, src: &str, want: &str) {
    if let Some(out) = run(name, src) {
        assert_eq!(out, want, "program:\n{src}");
    }
    if std::env::var("SELFHOST").is_ok() {
        static SH: std::sync::OnceLock<SelfHost> = std::sync::OnceLock::new();
        let sh = SH.get_or_init(SelfHost::new);
        match sh.compile(src) {
            Ok(asm) => {
                assert_eq!(run_asm(&asm), want, "self-hosted compiler, program:\n{src}");
                eprintln!("SELFHOST ok {name}");
            }
            Err(e) if e.contains("not supported by the self-hosted compiler") => eprintln!("SELFHOST skip {name}: {e}"),
            Err(e) => panic!("self-hosted compiler: {e}\nprogram:\n{src}"),
        }
    }
}

/// The programs of the language help (docs/help): all of them compile, and
/// those with `-->` comments print what these say.
#[test]
fn help_examples() {
    let mut bad = vec![];
    for (page, n, src) in crate::helpfiles::examples() {
        let name = format!("{page}, program {n}");
        let want = crate::helpfiles::example_output(&src);
        let r = std::panic::catch_unwind(|| match &want {
            Some(_) => run_with("help", &src, |c| c.esx = Some(crate::emu::EsxFs::with_files(&[]))).unwrap().0,
            None => {
                build_opts("help", &src, false);
                String::new()
            }
        });
        match (r, want) {
            (Err(e), _) => {
                let m = e.downcast_ref::<String>().map(|s| s.chars().take(300).collect::<String>()).unwrap_or_default();
                bad.push(format!("{name}: {m}"));
            }
            (Ok(got), Some(want)) => {
                let got: Vec<&str> = got.lines().map(|l| l.trim()).filter(|l| !l.is_empty()).collect();
                if got.join("\n") != want {
                    bad.push(format!("{name}: printed {got:?}, not {want:?}"));
                }
            }
            _ => {}
        }
    }
    assert!(bad.is_empty(), "{} bad examples:\n{}", bad.len(), bad.join("\n"));
}

#[test]
fn spec_variables_and_loops() {
    assembles(
        "spec_vars",
        r#"
byte lives = 3
word score = 0
const speed = 2

if score > 100 then
    lives += 1
end

for i = 0, 9 do
    print(i)
end

while lives > 0 do
    lives -= 1
end
"#,
    );
}

#[test]
fn spec_function_widening() {
    let asm = ok(r#"
function add(byte a, byte b) -> word
    return a + b
end
word r = add(200, 100)
print(r)
"#);
    // operands must be widened to 16 bits before the addition
    assert!(asm.contains("add hl,de"), "{asm}");
    assembles("widen", "function add(byte a, byte b) -> word\n return a + b\nend\nprint(add(200,100))\n");
}

#[test]
fn hardware_access_and_asm() {
    let asm = ok(r#"
asm
    ld d, 10
    ld e, 20
    mul d,e
end
nextreg[0x07] = 3
memory[0x4000] = 255
byte r = 7
nextreg[r] = 1
byte v = nextreg[0x07]
"#);
    assert!(asm.contains("nextreg 7,3"));
    assert!(asm.contains("    mul d,e"));
    assert!(asm.contains("ld (16384),a"));
    assembles("hw", "nextreg[7] = 3\nmemory[$4000] = 255\nasm\n  nop\nend\n");
}

#[test]
fn all_operators_assemble() {
    assembles(
        "ops",
        r#"
byte a = 10
byte b = 3
sbyte sa = -5
word w = 1000
sword sw = -1000
bool f = a > b and not (b == 0) or false
byte buf[16]
word wb[8]

a = a + b - 1
a = a * b
a = a / b
a = a % b
a = a & b | 1 ~ 2
a = a << 2
a = a >> b
sa = sa >> 1
sa = -sa
w = w * 3 + word(a) * 7
w = w / 10
w = w % 7
w = w << b
w = w >> 5
w = a * b
sw = sw / -3
sw = sw >> b
buf[a] = 5
buf[3] = buf[a] + 1
wb[a] = w
wb[2] = wb[a]
memory[w] = a
a = byte(w)
if sa < -2 then print("neg", sa) elseif sw >= 0 then print(sw) else print(f, w) end
while true do
    if a == 0 then break end
    a -= 1
end
for i = 10, 0, -2 do print(i) end
for j = 0, 1000, 100 do print(j) end
vsync()
border(2)
"#,
    );
}

#[test]
fn local_and_nested_calls() {
    assembles(
        "calls",
        r#"
function sq(byte x) -> word
    word r = x * x
    return r
end
function sum(word a, word b) -> word
    return a + b
end
print(sum(sq(3), sq(4)))
"#,
    );
}

#[test]
fn errors() {
    assert!(err("byte x = 300").contains("does not fit"));
    assert!(err("word w = 5\nbyte b = w").contains("narrow"));
    assert!(err("print(y)").contains("undefined variable"));
    assert!(err("if 1 then end").contains("bool"));
    assert!(err("break").contains("outside"));
    assert!(err("byte a[4]\na[4] = 1").contains("out of bounds"));
    assert!(err("byte x = 1\nbyte x = 2").contains("already declared"));
    assert!(err("function f(byte a)\nend\nf()").contains("expects 1"));
    assert!(err("byte x = 1 / 0").is_empty() == false);
}

// ------------------------------------------------------------------
// Execution tests: programs run in the Z80N test emulator.

#[test]
fn run_hello_and_numbers() {
    expect("r_hello", r#"print("Hi", 42, true, -7)"#, "Hi 42 true -7\n");
}

#[test]
fn run_widening_add() {
    expect(
        "r_widen",
        "function add(byte a, byte b) -> word\n return a + b\nend\nprint(add(200, 100))\nbyte c = 200 + 100 - 256\nprint(c)",
        "300\n44\n",
    );
}

#[test]
fn run_byte_arithmetic_wraps() {
    expect(
        "r_wrap",
        r#"
byte a = 250
a += 10
print(a)
sbyte s = 127
s += 1
print(s)
byte m = 20
print(m * 13)
"#,
        "4\n-128\n4\n",
    );
}

#[test]
fn run_mul_div_mod() {
    expect(
        "r_muldiv",
        r#"
word w = 1234
word v = 56
print(w * v, w / v, w % v)
sword s = -1000
sword t = 7
print(s / t, s % t, s * t)
byte a = 200
byte b = 7
print(a / b, a % b)
sbyte x = -100
sbyte y = 9
print(x / y, x % y)
word q = 60000
word zero = 0
print(q / 3, q / zero)
byte i = 15
byte j = 17
word big = i * j
print(big)
"#,
        "3568 22 2\n-142 -6 -7000\n28 4\n-11 -1\n20000 65535\n255\n",
    );
}

#[test]
fn run_shifts_and_bits() {
    expect(
        "r_shift",
        r#"
byte a = 0b1011
byte n = 3
print(a << 2, a << n, a >> 1, a >> n)
sbyte s = -64
print(s >> 2, s >> n)
word w = 0x1234
print(w << 4, w >> 4, w << n, w >> 12)
sword sw = -4096
print(sw >> 4, sw >> n)
print(a & 6, a | 0x30, a ~ 0xFF, ~a)
word m = 0xF0F0
print(m & 0x0FF0, m | 0x000F, m ~ 0xFFFF)
"#,
        "44 88 5 1\n-16 -8\n9024 291 37280 1\n-256 -512\n2 59 244 244\n240 61695 3855\n",
    );
}

#[test]
fn run_comparisons() {
    expect(
        "r_cmp",
        r#"
byte a = 5
byte b = 200
sbyte sa = -3
sbyte sb = 4
word w = 1000
sword sw = -1000
print(a < b, a > b, a <= 5, a >= 6, a == 5)
print(sa < sb, sa > sb, sa < -2, sa >= -3, sb <= -4)
print(w > 999, w < 999, sw < 0, sw > -1001, sw >= w)
print(not (a < b) or a == 5 and b == 200)
"#,
        "true false true false true\ntrue false true true false\ntrue false true true false\ntrue\n",
    );
}

#[test]
fn run_control_flow() {
    expect(
        "r_flow",
        r#"
for i = 1, 3 do print(i) end
for j = 10, 0, -4 do print(j) end
word count = 0
for k = 0, 255 do count += 1 end
print(count)
for e = 5, 1 do print("never") end
byte n = 0
while true do
    n += 1
    if n == 2 then
        print("two")
    elseif n == 3 then
        print("three")
    else
        print("other")
    end
    if n >= 4 then break end
end
"#,
        "1\n2\n3\n10\n6\n2\n256\nother\ntwo\nthree\nother\n",
    );
}

#[test]
fn run_functions_and_arrays() {
    expect(
        "r_fn",
        r#"
word fib[20]
fib[0] = 0
fib[1] = 1
for i = 2, 19 do
    fib[i] = fib[i - 1] + fib[i - 2]
end
print(fib[10], fib[19])

function sq(byte x) -> word
    return x * x
end
function sum(word a, word b) -> word
    return a + b
end
print(sum(sq(3), sq(4)))

function fact(byte n) -> word
    word r = 1
    for i = 2, n do r = r * i end
    return r
end
print(fact(8))

byte buf[4]
byte idx = 2
buf[idx] = 77
buf[idx] += 3
print(buf[2], memory[0x4000 + 0])
"#,
        "55 4181\n25\n40320\n80 0\n",
    );
}

#[test]
fn run_nextreg_and_asm() {
    if let Some((out, cpu)) = run_with(
        "r_hw",
        r#"
nextreg[0x07] = 3
byte r = 0x14
nextreg[r] = 0xE3
print(nextreg[0x14])
border(5)
byte result = 0
asm
    ld d,6
    ld e,7
    mul d,e
    ld a,e
    ld (g_result),a
end
print(result)
"#,
        |_| {},
    ) {
        assert_eq!(out, "227\n42\n");
        assert_eq!(cpu.nextreg[7], 3);
        assert_eq!(cpu.nextreg[0x4A], 0x16, "border(5) = cyan fallback colour");
    }
}

#[test]
fn run_keyboard_and_joystick() {
    let src = r#"
print(key(KEY_Q), key(KEY_SPACE), key(KEY_A))
byte k = KEY_SPACE
print(key(k))
byte j = kempston()
if j & JOY_FIRE ~= 0 then print("fire") end
"#;
    if let Some((out, _)) = run_with("r_keys", src, |cpu| {
        cpu.keys[2] &= !1; // Q pressed  (row $FB, bit 0)
        cpu.keys[7] &= !1; // SPACE pressed (row $7F, bit 0)
        cpu.kempston = 16;
    }) {
        assert_eq!(out, "true true false\ntrue\nfire\n");
    }
}

#[test]
fn run_scroll_and_at() {
    let mut src = String::from("for i = 1, 30 do print(i) end\nat(0, 5)\nprint(\"x\")\ncls()\nprint(RED, frames())\n");
    src.push_str("");
    if let Some(out) = run("r_scroll", &src) {
        let expect: String = (1..=30).map(|i| format!("{i}\n")).collect::<String>() + "x\n2 0\n";
        assert_eq!(out, expect);
    }
}

#[test]
fn run_text_layer() {
    let src = "for i = 1, 40 do print(i) end
at(0, 5)
write(\"x\")
ink(BRIGHT_RED)
at(2, 38)
write(\"abc\")";
    if let Some((_, cpu)) = run_with("r_text", src, |_| {}) {
        // 40 lines on a 32-line screen: the last newline scrolled 9 times
        assert_eq!(screen_line(&cpu, 0), "10   x");
        assert_eq!(screen_line(&cpu, 30), "40");
        assert_eq!(screen_line(&cpu, 31), "");
        // "abc" at column 38 wraps after two characters
        assert_eq!(&screen_text(&cpu).lines().nth(2).unwrap()[38..], "ab");
        assert_eq!(screen_line(&cpu, 3), "c3"); // overwrote the "1" of "13"
        assert_eq!(screen_attr(&cpu, 2, 38), 10 * 2);
        assert_eq!(screen_attr(&cpu, 0, 0), 7 * 2);
        // tilemap configuration and font
        assert_eq!(cpu.nextreg[0x6B], 0b1000_1001);
        assert_eq!(cpu.nextreg[0x6E], 0x20);
        assert_eq!(cpu.nextreg[0x6F], 0x2C);
        assert_eq!(cpu.mem[0x6C00 + 65 * 8], 0x38, "'A' glyph row 0");
    }
}

#[test]
fn run_structs() {
    expect(
        "r_struct",
        r#"
struct Point
    sword x
    sword y
end

struct PlayerState
    word x
    word y
    byte health = 100
    byte lives = 3
    Point vel
    byte inv[4]
end

PlayerState player
player.x = 100
player.vel.x = -2
player.inv[2] = 9
player.x += 5
print(player.x, player.y, player.health, player.lives)
print(player.vel.x, player.vel.y, player.inv[2])

Point pts[5]
for i = 0, 4 do
    pts[i].x = i * 10
    pts[i].y = -i
end
byte k = 3
print(pts[k].x, pts[k].y, pts[4].x)

PlayerState copy
copy = player
copy.lives -= 1
print(copy.x, copy.lives, player.lives, copy.vel.x)
"#,
        "105 0 100 3\n-2 0 9\n30 -3 40\n105 2 3 -2\n",
    );
}

#[test]
fn run_struct_params_by_reference() {
    expect(
        "r_struct_ref",
        r#"
struct Enemy
    byte hp = 10
    word score
end

function hit(Enemy e, byte dmg)
    if e.hp > dmg then
        e.hp -= dmg
    else
        e.hp = 0
        e.score += 50
    end
end

Enemy enemies[3]
hit(enemies[1], 4)
hit(enemies[1], 4)
hit(enemies[1], 4)
byte i = 2
hit(enemies[i], 1)
print(enemies[0].hp, enemies[1].hp, enemies[1].score, enemies[2].hp)
"#,
        "10 0 50 9\n",
    );
}

#[test]
fn run_classes() {
    expect(
        "r_class",
        r#"
class Player
    word x = 128
    word y = 96
    byte health = 100

    function move(sword dx, sword dy)
        self.x += dx
        self.y += dy
    end

    function hurt(byte n) -> bool
        if self.health <= n then
            self.health = 0
            return true
        end
        self.health -= n
        return false
    end

    function report()
        print(self.x, self.y, self.health)
    end
end

Player player
player.move(2, 0)
player.move(-10, 4)
player.report()
print(player.hurt(30), player.hurt(80))

Player team[2]
team[1].move(1, 1)
byte i = 1
team[i].move(1, 1)
team[i].report()
team[0].report()
"#,
        "120 100 100\nfalse true\n130 98 100\n128 96 100\n",
    );
}

#[test]
fn struct_errors() {
    assert!(err("struct P\n byte x\nend\nP p\nprint(p.z)").contains("no field"));
    assert!(err("struct P\n byte x\nend\nP p\nbyte b = p").contains("whole"));
    assert!(err("struct P\n P inner\nend").contains("itself"));
    assert!(err("Foo f").contains("unknown type"));
    assert!(err("class C\n function f()\n end\nend\nC c\nc.g()").contains("no method"));
    assert!(err("struct A\n byte x\nend\nstruct B\n byte x\nend\nA a\nB b\na = b").contains("not a `A`"));
}

/// Every example must compile, assemble and run (they loop forever, so we
/// only execute a few million instructions and check nothing faults).
#[test]
fn examples_smoke() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../examples");
    let mut n = 0;
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().and_then(|e| e.to_str()) != Some("lz80n") {
            continue;
        }
        n += 1;
        let src = std::fs::read_to_string(&path).unwrap();
        let name = format!("ex_{}", path.file_stem().unwrap().to_string_lossy());
        let Some((nex, _)) = build(&name, &src) else { return };
        let mut cpu = load_nex(&nex).unwrap();
        for _ in 0..3_000_000 {
            cpu.halted = false;
            if let Err(e) = cpu.step() {
                panic!("{}: {e}", path.display());
            }
            assert!(cpu.sp > 0xF000 && cpu.sp <= 0xFDFD, "{}: stack out of range (sp={:04X})", path.display(), cpu.sp);
        }
    }
    assert!(n >= 3);
}

#[test]
fn const_sized_arrays() {
    expect(
        "r_constarr",
        "const N = 4\nstruct S\n byte a[N * 2]\nend\nS s\nword w[N]\ns.a[7] = 5\nw[N - 1] = 1000\nprint(s.a[7], w[3])",
        "5 1000\n",
    );
}

/// The tilemap text screen (40x32) as text.
fn screen_text(cpu: &Cpu) -> String {
    let mut s = String::new();
    for row in 0..32usize {
        for col in 0..40usize {
            let c = cpu.mem[0x6000 + (row * 40 + col) * 2];
            s.push(if (32..127).contains(&c) { c as char } else { '?' });
        }
        s.push('\n');
    }
    s
}

fn screen_line(cpu: &Cpu, row: usize) -> String {
    screen_text(cpu).lines().nth(row).unwrap().trim_end().to_string()
}

fn screen_attr(cpu: &Cpu, row: usize, col: usize) -> u8 {
    cpu.mem[0x6000 + (row * 40 + col) * 2 + 1]
}


#[test]
fn run_write() {
    expect("r_write", "write(\"a\", 1, true)\nwrite(-2)\nprint()\nprint(\"b\")", "a1true-2\nb\n");
}

// ------------------------------------------------------------------
// Hardware sprites

fn write_test_png(name: &str) -> PathBuf {
    // 32x16 sheet = 2 patterns: left red square with transparent corner,
    // right solid colour that maps to $E3 (must be nudged to $E2)
    let (w, h) = (32u32, 16u32);
    let mut rgba = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let px = if x < 16 {
                if x == 0 && y == 0 { [0, 0, 0, 0] } else { [255, 0, 0, 255] }
            } else {
                [0xE0, 0x00, 0xC0, 255]
            };
            rgba.extend_from_slice(&px);
        }
    }
    let dir = std::env::temp_dir().join("lz80nc_assets");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, crate::assets::encode_png(w, h, &rgba)).unwrap();
    path
}

#[test]
fn png_conversion() {
    let path = write_test_png("conv.png");
    let a = crate::assets::load(&path).unwrap();
    assert_eq!(a.patterns, Some(2));
    assert_eq!(a.bytes[0], 0xE3); // transparent pixel
    assert_eq!(a.bytes[1], 0xE0); // red = 111 000 00
    assert_eq!(a.bytes[256], 0xE2); // would be $E3: nudged
}

/// Memory above bank 47: the .nex asks for a 2 MB Next, also when the pages
/// there are only cleared (not stored), and all of it can be used.
#[test]
fn two_megabytes() {
    let arrays = |n: usize| {
        let decls: String = (0..n).map(|i| format!("far byte a{i}[65535]\n")).collect();
        let last = n - 1;
        decls + &format!("a0[65534] = 5\na{last}[65534] += 7\nprint(a0[65534], a{last}[65534], a{last}[0])\n")
    };
    let sh = SelfHost::new();
    // 8 arrays: pages 28..91; 9: 28..99; 24: 28..219
    for (n, two_mb) in [(8, false), (9, true), (24, true)] {
        let src = arrays(n);
        let asm = compile_source(&src, "t.nex").unwrap_or_else(|e| panic!("{}", e[0]));
        assert_eq!(asm.contains("SAVENEX CFG 0,0,0,1"), two_mb, "{n} arrays");
        let nex = crate::asm::assemble(&asm, std::path::Path::new(".")).unwrap().nex.unwrap().1;
        assert_eq!(nex[8], two_mb as u8, "{n} arrays: RAM required");
        assert_eq!(run(&format!("r_2mb_{n}"), &src).unwrap(), "5 7 0\n");
        let asm = sh.compile(&src).unwrap();
        assert_eq!(asm.contains("SAVENEX CFG 0,0,0,1"), two_mb, "self-hosted, {n} arrays");
    }
    assert!(err(&arrays(25)).contains("2 MB Next"));
    assert!(sh.compile(&arrays(25)).is_err());
}

/// Banks above 47 that are stored: SjASMPlus refuses them without the 2 MB
/// flag; it must accept the output and make the same NEX.
#[test]
fn two_megabytes_stored() {
    let dir = std::env::temp_dir().join("lz80nc_2mb");
    std::fs::create_dir_all(&dir).unwrap();
    let mut src = String::new();
    for k in 0..32u32 {
        let px: Vec<u8> = (0..256 * 192u32).flat_map(|i| [(i + k) as u8, (i >> 8) as u8, (k * 8) as u8, 255]).collect();
        std::fs::write(dir.join(format!("s{k}.png")), crate::assets::encode_png(256, 192, &px)).unwrap();
        src += &format!("asset s{k} = image(\"s{k}.png\")\n");
    }
    src += "draw_image(s31, 0, 0)\nprint(point(77, 100))\n";
    let asm = crate::compile_with(&src, "t.nex", true, &dir).unwrap_or_else(|e| panic!("{}", e[0]));
    let out = crate::asm::assemble(&asm, &dir).unwrap_or_else(|e| panic!("{}", e[0]));
    let (end, nex) = (out.symbols16()["__main_end"], out.nex.unwrap().1);
    assert_eq!((nex[8], nex[18 + 109]), (1, 1), "2 MB, bank 109 stored");
    let mut cpu = load_nex(&nex).unwrap();
    while cpu.pc != end {
        cpu.tick().unwrap();
    }
    // the last picture (pages 214..219) is on the screen: row 100 is in the
    // fourth page of the Layer 2 buffer (bank 8)
    let want = crate::assets::rgb_to_332((100 * 256 + 77 + 31) as u8, 100, 31 * 8);
    assert_eq!(cpu.pages[&(16 + 3)][4 * 256 + 77], want);
    let Some(sj) = sjasmplus() else { return };
    std::fs::write(dir.join("t.asm"), &asm).unwrap();
    assert!(Command::new(&sj).current_dir(&dir).args(["--nologo", "t.asm"]).status().unwrap().success());
    assert!(nex == std::fs::read(dir.join("t.nex")).unwrap());
}

/// Sprite assets live in 8K pages, not in the 31K program area, and
/// `sprite_load` takes their number at run time: four full sets (64K).
const SPRITE_SETS: &str = r#"
asset forest = "assets/set0_tmp.spr"
asset cave = "assets/set1_tmp.spr"
asset castle = "assets/set2_tmp.spr"
asset space = "assets/set3_tmp.spr"
asset few = "assets/set4_tmp.spr"
const LAST = space
byte levels[] = {castle, forest, LAST}
far byte big[10]
interrupt frame
    big[1] += 1
end
function use(byte first, byte id)
    sprite_load(first, id)
end
big[0] = 77
sprite_load(0, SET)
byte n = 2
if MODE == 1 then sprite_load(0, levels[n]) end
if MODE == 2 then use(0, cave) end
if MODE == 3 then use(62, few) end          -- only 2 of its 3 patterns fit
if MODE == 4 then use(0, 5) end             -- no such set
if MODE == 5 then use(64, few) end          -- no such slot
print(forest, cave, castle, space, few, big[0])
"#;

fn sprite_set(k: usize) -> Vec<u8> {
    let patterns = if k == 4 { 3 } else { 64 };
    (0..patterns * 256).map(|i| (i / 256 * 5 + i * 3 + k * 41 + 1) as u8).collect()
}

/// The program and the pattern memory it must leave behind.
fn sprite_set_cases() -> Vec<(String, Vec<u8>)> {
    let src = |set: &str, mode: u8| SPRITE_SETS.replace("SET)", &format!("{set})")).replace("MODE", &mode.to_string());
    let mut tail = sprite_set(0);
    tail[62 * 256..].copy_from_slice(&sprite_set(4)[..512]);
    vec![
        (src("castle", 0), sprite_set(2)),
        (src("1", 0), sprite_set(1)),
        (src("forest", 1), sprite_set(3)),
        (src("forest", 2), sprite_set(1)),
        (src("forest", 3), tail),
        (src("forest", 4), sprite_set(0)),
        (src("forest", 5), sprite_set(0)),
    ]
}

#[test]
fn sprite_sets_by_number() {
    let dir = std::env::temp_dir().join("lz80n_sprite_sets").display().to_string().replace(std::path::MAIN_SEPARATOR, "/");
    std::fs::create_dir_all(&dir).unwrap();
    for k in 0..5 {
        std::fs::write(format!("{dir}/set{k}_tmp.spr"), sprite_set(k)).unwrap();
    }
    for (i, (src, want)) in sprite_set_cases().iter().enumerate() {
        let src = src.replace("assets/", &format!("{dir}/"));
        if let Some((out, cpu)) = run_with(&format!("r_sprite_sets_{i}"), &src, |_| {}) {
            assert_eq!(out, "0 1 2 3 4 77\n", "case {i}");
            assert!(cpu.patterns[..] == want[..], "case {i}: patterns");
        }
    }
    let asset = format!("asset s = \"{dir}/set4_tmp.spr\"\n");
    assert!(err(&format!("{asset}sprite_load(0, 1)")).contains("no sprite asset 1"));
    assert!(err(&format!("{asset}byte b = 0\nsprite_load(64, b)")).contains("no pattern slot"));
    std::fs::write(format!("{dir}/big_tmp.spr"), vec![1u8; 65 * 256]).unwrap();
    assert!(err(&format!("asset s = \"{dir}/big_tmp.spr\"")).contains("at most 64"));
}

#[test]
fn run_sprites() {
    let png = write_test_png("run.png");
    let src = format!(
        r#"
asset ship = "{}"
sprite_load(10, ship)
sprites_visible(true, false)
sprite[3].mirror_x = true
sprite[3].scale = 1
sprite[3].position(300, 260)
sprite[3].show(11)
sprite[5].palette = 2
sprite[5].mirror_y = true
sprite[5].rotate = true
sprite[5].scale = 2
sprite[5].position(40, 50)
sprite[5].hide()
print(sprite[3].x, sprite[3].id)
"#,
        png.display().to_string().replace(std::path::MAIN_SEPARATOR, "/")
    );
    if let Some((out, cpu)) = run_with("r_sprites", &src, |_| {}) {
        assert_eq!(out, "300 3\n");
        assert_eq!(cpu.nextreg[0x07], 3, "28 MHz at startup");
        assert_eq!(cpu.nextreg[0x15] & 3, 1, "sprites visible, not over border");
        assert_eq!(cpu.patterns[10 * 256], 0xE3);
        assert_eq!(cpu.patterns[10 * 256 + 1], 0xE0);
        assert_eq!(cpu.patterns[11 * 256], 0xE2);
        // x = 300 = $12C, y = 260 = $104
        assert_eq!(cpu.sprite_attr[3], [0x2C, 0x04, 0x08 | 0x01, 0x80 | 0x40 | 11, 0x20 | (1 << 3) | (1 << 1) | 1]);
        assert_eq!(cpu.sprite_attr[5], [40, 50, 0x20 | 4 | 2, 0x40, 0x20 | (2 << 3) | (2 << 1)]);
    }
}

/// `overlaps` compares the sprites' squares; `sprite_collision` reads the
/// pixel-exact hardware flag (pattern 0 has a transparent top-left pixel).
#[test]
fn sprite_collisions() {
    let png = write_test_png("coll.png");
    let src = format!(
        r#"
asset s = "{}"
sprite_load(0, s)
sprites_visible(true, false)
sprite[0].position(100, 100)
sprite[0].show(0)
sprite[1].position(85, 85)
sprite[1].show(0)
-- only B's bottom-right pixel touches A's transparent corner
print(sprite[0].overlaps(sprite[1]), sprite_collision())
sprite[1].position(86, 85)
print(sprite[0].overlaps(sprite[1]), sprite_collision())
sprite[1].position(84, 100)
print(sprite[1].overlaps(sprite[0]), sprite_collision())
sprite[1].scale = 1
sprite[1].update()
print(sprite[1].overlaps(sprite[0]), sprite_collision())
sprite[1].hide()
print(sprite[0].overlaps(sprite[1]), sprite_collision())
sprite[1].position(300, 200)
sprite[1].show(0)
sprite[2].position(300, 200)
sprite[2].show(1)
-- off the display: the squares overlap, the hardware clips them
print(sprite[1].overlaps(sprite[2]), sprite_collision())
sprites_visible(true, true)
print(sprite_collision())
"#,
        png.display().to_string().replace(std::path::MAIN_SEPARATOR, "/")
    );
    if let Some(out) = run("r_sprite_coll", &src) {
        assert_eq!(
            out,
            "true false\ntrue true\nfalse false\ntrue true\nfalse false\ntrue false\ntrue\n"
        );
    }
}

#[test]
fn sprite_errors() {
    let png = write_test_png("err.png");
    let p = png.display().to_string().replace(std::path::MAIN_SEPARATOR, "/");
    assert!(err(&format!("asset s = \"{p}\"\nsprite_load(63, s)")).contains("do not fit"));
    assert!(err("asset s = \"does_not_exist.png\"").contains("cannot read"));
    assert!(err("byte b = 1\nsprite_load(0, b)").contains("sprite asset"));
}

/// Run the sprites example for a number of frames and check the sprite
/// engine state: ship + 8 balls visible, balls stay inside the display.
#[test]
fn example_sprites_behaviour() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../examples/sprites.lz80n");
    let src = std::fs::read_to_string(&path).unwrap();
    let asm = crate::compile_with(&src, "t.nex", true, path.parent().unwrap()).unwrap();
    let nex = crate::asm::assemble(&asm, path.parent().unwrap()).unwrap().nex.unwrap().1;
    let mut cpu = load_nex(&nex).unwrap();
    let pos = |a: &[u8; 5]| ((a[0] as u16) | ((a[2] as u16 & 1) << 8), (a[1] as u16) | ((a[4] as u16 & 1) << 8));
    let mut frames = 0;
    let mut first = None;
    let mut moved = false;
    for _ in 0..30_000_000 {
        cpu.tick().unwrap();
        if cpu.frame_count != frames {
            frames = cpu.frame_count;
            if frames > 2 {
                for n in 1..=8 {
                    let (x, y) = pos(&cpu.sprite_attr[n]);
                    assert!((32..=272 + 3).contains(&x) && (32..=208 + 4).contains(&y), "ball {n} at {x},{y}");
                }
                let p1 = pos(&cpu.sprite_attr[1]);
                match first {
                    None => first = Some(p1),
                    Some(f) if f != p1 => moved = true,
                    _ => {}
                }
            }
        }
    }
    assert!(frames > 100, "only {frames} frames");
    assert!(moved, "balls do not move");
    assert_eq!(cpu.sprite_attr[0][3], 0x80 | 0x40, "ship: visible, pattern 0");
    for n in 1..=8 {
        assert_eq!(cpu.sprite_attr[n][3], 0x80 | 0x40 | 1, "ball {n}: visible, pattern 1");
    }
    assert_eq!(cpu.patterns[256 + 5], 0xE3, "ball: transparent corner");
    assert_eq!(cpu.patterns[256 + 16 + 5], 0xB6, "ball: grey outline (160,160,160) -> RRRGGGBB");
}

/// Render the Next display (320x256): black background, tilemap text
/// layer (palette 0 of the tilemap, $E3 = transparent), sprites on top
/// (8-bit patterns, default palette = identity, X mirror and scale x1/x2).
fn render(cpu: &Cpu) -> Vec<u8> {
    let (w, h) = (320usize, 256usize);
    let mut img = vec![0u8; w * h * 4];
    let rgb = |c: u8| -> [u8; 3] {
        let r = ((c >> 5) & 7) as u16;
        let g = ((c >> 2) & 7) as u16;
        let b = (c & 3) as u16;
        [(r * 255 / 7) as u8, (g * 255 / 7) as u8, (b * 255 / 3) as u8]
    };
    let put = |img: &mut Vec<u8>, x: usize, y: usize, c: u8| {
        if x < w && y < h {
            let o = (y * w + x) * 4;
            img[o..o + 3].copy_from_slice(&rgb(c));
            img[o + 3] = 255;
        }
    };
    // display state per image row (raster effects); row 32 = line 0
    let state = |row: usize| -> (&[u8; 256], &[[u8; 256]; 8]) {
        let line = (row + crate::emu::LINES as usize - 32) % crate::emu::LINES as usize;
        match cpu.line_state.get(line) {
            Some(s) => (&s.0, &s.1),
            None => (&cpu.nextreg, &cpu.palettes),
        }
    };
    for (i, p) in img.chunks_mut(4).enumerate() {
        p[..3].copy_from_slice(&rgb(state(i / w).0[0x4A]));
        p[3] = 255;
    }
    if cpu.l2_port & 2 != 0 {
        // NR $70: 256x192 by rows, 320x256 / 640x256 by columns (640: the
        // left pixel of each pair is shown); NR $43 bit 2: second palette
        let l2pal = |row: usize| if state(row).0[0x43] & 4 != 0 { 5 } else { 1 };
        let base = cpu.nextreg[0x12] as usize * 2;
        let byte = |page: usize, off: usize| cpu.pages.get(&(page as u8)).map_or(0, |p| p[off]);
        match (cpu.nextreg[0x70] >> 4) & 3 {
            0 => {
                for y in 0..192 {
                    let pal = state(32 + y).1;
                    for x in 0..256 {
                        let c = pal[l2pal(32 + y)][cpu.l2_pixel(x, y) as usize];
                        if c != 0xE3 {
                            put(&mut img, 32 + x, 32 + y, c);
                        }
                    }
                }
            }
            mode => {
                for y in 0..256 {
                    let pal = state(y).1;
                    for x in 0..320 {
                        let mut v = byte(base + x / 32, (x % 32) * 256 + y);
                        if mode == 2 {
                            v >>= 4;
                        }
                        let c = pal[l2pal(y)][v as usize];
                        if c != 0xE3 {
                            put(&mut img, x, y, c);
                        }
                    }
                }
            }
        }
    }
    let map = 0x4000 + (cpu.nextreg[0x6E] as usize & 0x3F) * 256;
    let tiles = 0x4000 + (cpu.nextreg[0x6F] as usize & 0x3F) * 256;
    if cpu.nextreg[0x6B] & 0x80 != 0 {
        for row in 0..32 {
            for col in 0..40 {
                let ch = cpu.mem[map + (row * 40 + col) * 2] as usize;
                let attr = cpu.mem[map + (row * 40 + col) * 2 + 1];
                for py in 0..8 {
                    let bits = cpu.mem[tiles + ch * 8 + py];
                    for px in 0..8 {
                        let bit = (bits >> (7 - px)) & 1;
                        let idx = (attr & 0xFE) | bit;
                        let tpal = if cpu.nextreg[0x6B] & 0x10 != 0 { 7 } else { 3 };
                        let c = state(row * 8 + py).1[tpal][idx as usize];
                        if c != 0xE3 {
                            put(&mut img, col * 8 + px, row * 8 + py, c);
                        }
                    }
                }
            }
        }
    }
    if cpu.nextreg[0x15] & 1 != 0 {
        for n in 0..128 {
            let a = cpu.sprite_attr[n];
            if a[3] & 0x80 == 0 {
                continue;
            }
            let x = a[0] as usize | ((a[2] as usize & 1) << 8);
            let y = a[1] as usize | ((a[4] as usize & 1) << 8);
            let pat = (a[3] & 63) as usize;
            let scale = if a[4] & 0x18 != 0 { 2 } else { 1 };
            let mirror = a[2] & 8 != 0;
            for sy in 0..16 * scale {
                for sx in 0..16 * scale {
                    let (px, py) = (sx / scale, sy / scale);
                    let px = if mirror { 15 - px } else { px };
                    let c = cpu.patterns[pat * 256 + py * 16 + px];
                    if c != 0xE3 {
                        let spal = if state(y + sy).0[0x43] & 8 != 0 { 6 } else { 2 };
                        put(&mut img, x + sx, y + sy, state(y + sy).1[spal][c as usize]);
                    }
                }
            }
        }
    }
    crate::assets::encode_png(w as u32, h as u32, &img)
}

/// `EXAMPLE=name FRAMES=n cargo test render_example -- --ignored --nocapture`
/// writes target/<name>.png with the emulated display.
#[test]
#[ignore]
fn render_example() {
    let name = std::env::var("EXAMPLE").unwrap_or("text".into());
    let frames_wanted: u32 = std::env::var("FRAMES").ok().and_then(|f| f.parse().ok()).unwrap_or(50);
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("../examples/{name}.lz80n"));
    let src = std::fs::read_to_string(&path).unwrap();
    let (nex, syms) = build(&format!("render_{name}"), &src).unwrap();
    let mut cpu = load_nex(&nex).unwrap();
    let end = syms["__main_end"];
    // stop at the start of a frame, so line_state holds one complete frame
    for _ in 0..1_000_000_000u64 {
        cpu.tick().unwrap();
        if cpu.frame_count >= frames_wanted.max(2) || (cpu.pc == end + 1 && cpu.frame_count >= 2) {
            if cpu.line == crate::emu::FRAME_START_LINE {
                break;
            }
        }
    }
    let frames = cpu.frame_count;
    let out = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("target/{name}.png"));
    std::fs::write(&out, render(&cpu)).unwrap();
    println!("{frames} frames -> {}", out.display());
}

#[test]
fn run_widening_compound_mul() {
    // (6*40 + 16) overflows a byte; the outer *2 must be computed at word width
    expect(
        "r_widen_mul",
        "byte r = 6\nbyte c = 16\nword a = (r * 40 + c) * 2\nprint(a)\nbyte x = 200\nword b = (x + x) * 3\nprint(b)\nword d = x * 3\nprint(d)",
        "512\n1200\n600\n",
    );
}

// ------------------------------------------------------------------
// Layer 2

#[test]
fn run_layer2() {
    let src = r#"
layer2_visible(true)
layer2_clear(TRANSPARENT)
plot(0, 0, 0xFF)
plot(255, 191, rgb(7, 0, 0))
plot(10, 200, 0x1C)            -- off screen: ignored
hline(250, 40, 20, 0x03)       -- clipped at x = 255
fill_rect(100, 60, 10, 5, 0x1C)
rect(20, 100, 30, 20, 0xFC)
line(0, 150, 63, 181, 0xE0)    -- crosses an 8K page boundary (y 159/160)
print(point(0, 0), point(255, 191), point(1, 0), point(10, 200))
border(BLUE)
"#;
    if let Some((out, cpu)) = run_with("r_l2", src, |_| {}) {
        assert_eq!(out, "255 224 227 0\n");
        assert_eq!(cpu.l2_port, 2);
        assert_eq!(cpu.l2_pixel(255, 191), 0xE0);
        assert_eq!(cpu.l2_pixel(249, 40), 0xE3);
        assert!((250..256).all(|x| cpu.l2_pixel(x, 40) == 0x03));
        assert_eq!(cpu.l2_pixel(0, 41), 0xE3, "hline must not wrap to the next row");
        assert!((100..110).all(|x| (60..65).all(|y| cpu.l2_pixel(x, y) == 0x1C)));
        assert_eq!(cpu.l2_pixel(110, 60), 0xE3);
        assert_eq!(cpu.l2_pixel(20, 100), 0xFC);
        assert_eq!(cpu.l2_pixel(49, 119), 0xFC);
        assert_eq!(cpu.l2_pixel(30, 110), 0xE3, "rect is an outline");
        assert_eq!(cpu.l2_pixel(0, 150), 0xE0);
        assert_eq!(cpu.l2_pixel(63, 181), 0xE0);
        let on_line = (0..64).filter(|&x| (150..182).any(|y| cpu.l2_pixel(x, y) == 0xE0)).count();
        assert_eq!(on_line, 64, "one pixel per column for a shallow line");
        assert_eq!(cpu.nextreg[0x4A], 0x02, "border(BLUE) -> fallback colour");
        assert_eq!(cpu.nextreg[0x68], 0x80, "ULA off");
    }
}

// ------------------------------------------------------------------
// DMA and palettes

#[test]
fn run_dma_and_addr() {
    let src = r#"
byte src[8]
byte dst[8]
for i = 0, 7 do src[i] = i * 10 end
dma_copy(addr(src), addr(dst), 8)
print(dst[0], dst[3], dst[7])
dma_fill(addr(dst[2]), 4, 99)
print(dst[1], dst[2], dst[5], dst[6])
struct P
    word a
    byte b
end
P p
P q
p.a = 1234
p.b = 7
dma_copy(addr(p), addr(q), 3)
print(q.a, q.b, addr(q) - addr(p))
dma_copy(addr(src), addr(dst), 0)
"#;
    if let Some((out, cpu)) = run_with("r_dma", src, |_| {}) {
        assert_eq!(out, "0 30 70\n10 99 99 60\n1234 7 3\n");
        assert_eq!(cpu.dma_transfers, 3, "zero-length copy must not start the DMA");
    }
}

#[test]
fn run_palette_and_l2_clear() {
    let src = r#"
palette(PAL_LAYER2, 5, rgb(7, 0, 0))
palette9(PAL_SPRITES, 200, rgb9(7, 7, 7))
palette(PAL_TEXT, 2 * WHITE + 1, 0x1C)
layer2_clear(5)
print(point(0, 0), point(255, 191), rgb9(1, 2, 3))
"#;
    if let Some((out, cpu)) = run_with("r_pal", src, |_| {}) {
        assert_eq!(out, "5 5 83\n");
        assert_eq!(cpu.palettes[1][5], 0xE0);
        assert_eq!(cpu.palettes[2][200], 0xFF);
        assert_eq!(cpu.palettes[3][15], 0x1C);
        assert_eq!(cpu.l2_pixel(100, 100), 5);
        assert!(cpu.dma_transfers >= 6, "layer2_clear uses the DMA");
    }
}

// ------------------------------------------------------------------
// Interrupts, copper, practical built-ins

#[test]
fn run_raster_interrupts() {
    let src = r#"
byte hits = 0
byte ticks = 0
interrupt raster(0)
    nextreg[0x4A] = 0xE0
end
interrupt raster(100)
    nextreg[0x4A] = 0x1C
    hits += 1
end
interrupt frame
    ticks += 1
end
word f0 = frames()
pause(10)
print(frames() - f0, hits >= 9 and hits <= 11, ticks >= 9 and ticks <= 11)
"#;
    if let Some((out, cpu)) = run_with("r_raster", src, |_| {}) {
        assert_eq!(out, "10 true true\n");
        assert_eq!(cpu.nextreg[0x22] & 0b110, 0b110, "ULA interrupt off, line interrupt on");
        assert_eq!(cpu.line_state[50].0[0x4A], 0xE0);
        assert_eq!(cpu.line_state[150].0[0x4A], 0x1C);
    }
}

#[test]
fn run_frame_interrupt_without_raster() {
    let src = "byte n = 0\ninterrupt frame\n    n += 1\nend\npause(5)\nprint(n, frames())";
    if let Some((out, cpu)) = run_with("r_frame_irq", src, |_| {}) {
        assert_eq!(out, "5 5\n");
        assert_eq!(cpu.nextreg[0x22] & 2, 0, "no line interrupt needed");
    }
}

#[test]
fn interrupt_errors() {
    assert!(err("function f()\nend\nf()\ninterrupt frame\n    f()\nend").contains("called both"));
    assert!(err("interrupt raster(400)\nend").contains("0..311"));
    assert!(err("byte l = 3\ninterrupt raster(l)\nend").contains("constant"));
    assert!(err("interrupt frame\nend\ninterrupt frame\nend").contains("twice"));
    assert!(err("interrupt vblank\nend").contains("interrupt raster"));
    assert!(err("function f()\n    interrupt frame\n    end\nend").contains("top level"));
    // separate functions are fine; constants work as line numbers
    ok("const SPLIT = 96\nfunction g()\nend\ninterrupt raster(SPLIT)\n    g()\nend\nfunction h()\nend\nh()");
}

#[test]
fn run_copper() {
    let src = r#"
copper_begin()
copper_wait(0)
copper_move(0x4A, 0xE0)
copper_wait(100)
copper_move(0x4A, 0x03)
copper_start()
pause(3)
"#;
    if let Some((_, cpu)) = run_with("r_copper", src, |_| {}) {
        assert_eq!(cpu.nextreg[0x62] >> 6, 3);
        assert_eq!(&cpu.copper[..10], &[0x80, 0, 0x4A, 0xE0, 0x80, 100, 0x4A, 0x03, 0xFF, 0xFF]);
        assert_eq!(cpu.line_state[50].0[0x4A], 0xE0);
        assert_eq!(cpu.line_state[150].0[0x4A], 0x03);
    }
}

#[test]
fn run_practical_builtins() {
    let src = r#"
cpu_speed(MHZ_7)
seed(1234)
byte bucket[10]
byte bad = 0
for i = 1, 500 do
    word r = random(10)
    if r >= 10 then bad += 1 else bucket[r] += 1 end
end
byte empty = 0
for i = 0, 9 do
    if bucket[i] < 20 then empty += 1 end
end
print(bad, empty)
seed(1234)
word a = random(0)
seed(1234)
print(a == random(0), any_key())
"#;
    if let Some((out, cpu)) = run_with("r_practical", src, |c| c.keys[0] = 0x1E) {
        assert_eq!(out, "0 0\ntrue true\n");
        assert_eq!(cpu.nextreg[0x07], 1);
    }
    expect("r_nokey", "print(any_key())", "false\n");
}

// ------------------------------------------------------------------
// fixed point and math

#[test]
fn run_fixed_arith() {
    expect(
        "r_fixed",
        r#"
fixed a = 1.5
fixed b = -0.25
const G = 0.125
print(a, b, G, a + b, a - b, a * b, a / 4, a * 3)
print(a * a, a / b, fixed(7) / 2.0, -a, 2 * a)
byte n = 3
sword s = -2
print(a * n, a / n, fixed(n) + a, fixed(s), sword(b), sword(a), round(a), round(b), byte(fixed(200 / 2)))
print(a > b, a == 1.5, b < 0, a >= 2, 0.1, 100.0 + 27.5)
fixed v = 0
for i = 1, 10 do v += 0.1 end
print(v)
v *= 2
v -= 1
print(v, 1.0 / 3.0)
"#,
        "1.5 -0.25 0.13 1.25 1.75 -0.38 0.38 4.5\n2.25 -6 3.5 -1.5 3\n4.5 0.5 4.5 -2 -1 1 2 0 100\ntrue true true false 0.1 127.5\n1.02\n1.03 0.33\n",
    );
}

#[test]
fn run_math_functions() {
    expect(
        "r_math",
        r#"
sbyte sb = -5
sword sw = -300
fixed f = -2.5
print(abs(sb), abs(sw), abs(f), abs(-7), abs(byte(9)))
print(min(3, 9), max(sw, 10), min(f, 1.0), max(f, -3), min(sb, sb), clamp(sw, -100, 100), clamp(f, -1, 1))
word big = 50000
word w2 = 60000
print(max(big, w2), min(big, w2), max(sw, sb))
print(sqrt(word(10000)), sqrt(word(2)), sqrt(word(65535)), sqrt(byte(0)), sqrt(2.0), sqrt(100.0), sqrt(0.25), sqrt(f))
print(sin(0), sin(64), sin(128), sin(192), cos(0), cos(128), sin(32))
print(atan2(0, 10), atan2(10, 0), atan2(0, -10), atan2(-10, 0), atan2(10, 10), atan2(-5, -5), atan2(0, 0), atan2(1.0, 1.0))
print(atan2(100, 3000), atan2(-30000, 20000))
"#,
        "5 300 2.5 7 9\n3 10 -2.5 -2.5 -5 -100 -1\n60000 50000 -5\n100 1 255 0 1.41 10 0.5 0\n0 1 0 -1 1 -1 0.71\n0 64 128 192 32 160 0 32\n1 216\n",
    );
}

#[test]
fn fixed_errors() {
    assert!(err("fixed a = 1.5\nbyte b = 2\nprint(a + b)").contains("fixed(x)"));
    assert!(err("fixed a = 1.5\nsword s = a").contains("found `fixed`"));
    assert!(err("fixed a = 200.0").contains("does not fit"));
    assert!(err("fixed a = 1.5\nprint(a & 1)").contains("bitwise"));
    assert!(err("fixed a = 1.5\nbyte n = 2\nprint(n / a)").contains("fixed(x)"));
    assert!(err("fixed a = 1.5 / 0").contains("division by zero"));
    assert!(err("function abs(byte x) -> byte\n    return x\nend").contains("reserved"));
    ok("struct P\n    fixed x\n    fixed y\nend\nP p\np.x = 1.25\nfixed arr[4]\narr[2] = p.x * 2\nfunction half(fixed v) -> fixed\n    return v / 2\nend\nprint(half(arr[2]))");
}

#[test]
fn run_layer2_double_buffer() {
    let src = r#"
layer2_visible(true)
layer2_clear(1)          -- visible buffer (bank 8)
layer2_flip()            -- show bank 8, draw into bank 11
layer2_clear(2)
plot(5, 5, 9)
print(point(5, 5), point(0, 0))
layer2_flip()            -- show bank 11, draw into bank 8
print(point(0, 0))
"#;
    if let Some((out, cpu)) = run_with("r_l2_flip", src, |_| {}) {
        assert_eq!(out, "9 2
1
");
        assert_eq!(cpu.nextreg[0x12], 11);
        assert_eq!(cpu.l2_pixel(5, 5), 9, "the drawn buffer is now visible");
        assert_eq!(cpu.l2_pixel(0, 0), 2);
    }
}

// ------------------------------------------------------------------
// strings

#[test]
fn run_strings_basic() {
    expect(
        "r_str_basic",
        r#"
string name = "Next"
string s
print(len(s), len(name), name)
s = "Hello, " .. name .. "!"
print(s, len(s))
s = s .. " " .. 42 .. " " .. -7 .. " " .. 1.5 .. " " .. (3 > 2)
print(s)
byte n = 200
sword m = -1234
print("n=" .. n .. " m=" .. m)
print(str(word(n) * 2), str(m), str(name), chr(65) .. chr(66))
print(sub("abcdef", 1, 3), sub("abcdef", 4, 10), sub("abc", 5, 2) == "", len(sub("abc", 0, 0)))
print(find("hello world", "world"), find("hello", "x"), find("abc", ""), find("ab", "abc"))
print(val("123"), val("-45"), val("7up"), val(""), val(str(m)))
print(asc("ABC", 0), asc("ABC", 2), asc("ABC", 3))
print(upper("Hello, World 1"), lower("MiXeD"))
"#,
        "0 4 Next\nHello, Next! 12\nHello, Next! 42 -7 1.5 true\nn=200 m=-1234\n400 -1234 Next AB\nbcd ef true 0\n6 255 0 255\n123 -45 7 0 -1234\n65 67 0\nHELLO, WORLD 1 mixed\n",
    );
}

#[test]
fn run_strings_compare_and_self_reference() {
    expect(
        "r_str_cmp",
        r#"
string a = "apple"
string b = "banana"
print(a == "apple", a ~= b, a < b, b < a)
print("ab" < "abc", "abc" < "ab", a <= "apple", b >= a)
a = "x" .. a                -- the right side is built before a is overwritten
print(a)
a = a .. a
print(a)
string s = ""
for i = 1, 30 do s = s .. "ab" end
print(len(s))               -- capped at 64
s = s .. "more"
print(len(s), sub(s, 60, 10))
"#,
        "true true true false\ntrue false true true\nxapple\nxapplexapple\n60\n64 more\n",
    );
}

#[test]
fn run_strings_functions_structs_arrays() {
    expect(
        "r_str_fn",
        r#"
function greet(string who, byte times) -> string
    string r = ""
    for i = 1, times do
        r = r .. "hi " .. who .. " "
    end
    return r
end

function shout(string s)
    s = upper(s)            -- string parameters are references
end

struct Player
    string name
    word score
end

class Board
    string title
    function caption() -> string
        return "[" .. self.title .. "]"
    end
end

print(greet("Bob", 2))
print(greet("A", 1) .. greet("B", 1))
string t = "quiet"
shout(t)
print(t)
Player p
p.name = "Ann"
p.score = 1200
Player q
q = p
q.name = q.name .. "ie"
print(p.name, q.name, q.score)
string list[3]
list[0] = "zero"
list[2] = "two"
byte k = 2
print(list[0], len(list[1]), list[k], list[k] .. list[0])
Board bd
bd.title = "Top"
print(bd.caption(), len(bd.caption()))
print(find(greet("x", 1), "x"))
"#,
        "hi Bob hi Bob \nhi A hi B \nQUIET\nAnn Annie 1200\nzero 0 two twozero\n[Top] 5\n3\n",
    );
}

#[test]
fn string_errors() {
    assert!(err("string s = \"a\"\nbyte b = s").contains("string cannot be used as a number"));
    assert!(err("string s = \"a\"\nprint(s == 1)").contains("cannot compare a string"));
    assert!(err("string s = 5").contains("expected a string"));
    assert!(err("byte b = len(5)").contains("expected a string"));
    assert!(err("str(5)").contains("not used"));
    expect("r_notfound", "print(find(\"abc\", \"z\") == NOT_FOUND)", "true
");
    let long = format!("string s = \"{}\"", "x".repeat(256));
    assert!(err(&long).contains("longer than 255"));
    // a long literal is truncated to 64 characters when stored
    let src = format!("const L = \"{}\"\nstring s = L\nprint(len(L), len(s), len(s .. L), find(L, \"y\"))", "x".repeat(100) + "y");
    expect("r_long_lit", &src, "101 64 64 100\n");
    assert!(err("function f() -> string\n    return\nend").contains("missing return value"));
}

// ------------------------------------------------------------------
// sound

#[test]
fn char_literals() {
    expect("r_chars", "print('A', 'a' - 'A', '\\n', '0' + 7)\nbyte c = 'x'\nprint(chr(c) .. chr('!'))", "65 32 10 55\nx!\n");
    assert!(err("byte c = 'ab'").contains("one character"));
}

#[test]
fn run_sound_direct() {
    let src = r#"
tone(0, 500)
volume(0, 15)
noise(4, 20)
volume(4, 9)
tone(8, note_period(57))    -- A4
print(note_period(57), note_period(69), note_period(0), playing(0))
"#;
    if let Some((out, cpu)) = run_with("r_snd_direct", src, |_| {}) {
        assert_eq!(out, "249 124 4095 false\n");
        assert_eq!(cpu.nextreg[0x08] & 2, 2, "TurboSound enabled");
        assert_eq!((cpu.ay[0][0], cpu.ay[0][1], cpu.ay[0][8]), (244u8, 1u8, 15u8));
        assert_eq!(cpu.ay[0][7], 0x3F & !1, "chip 0: tone A on");
        assert_eq!(cpu.ay[1][6], 20);
        assert_eq!(cpu.ay[1][9], 9);
        assert_eq!(cpu.ay[1][7], 0x3F & !(8 << 1), "chip 1: noise B on");
        assert_eq!((cpu.ay[2][4], cpu.ay[2][5]), (249, 0));
        assert_eq!(cpu.ay[2][7], 0x3F & !(1 << 2));
    }
}

/// Run frame by frame and record AY register snapshots after each frame.
fn sound_frames(name: &str, src: &str, frames: u32) -> Vec<[[u8; 16]; 3]> {
    let Some((nex, _)) = build(name, src) else { return vec![] };
    let mut cpu = load_nex(&nex).unwrap();
    let mut shots = Vec::new();
    let mut last = 0;
    for _ in 0..200_000_000u64 {
        cpu.tick().unwrap();
        if cpu.frame_count != last {
            last = cpu.frame_count;
            shots.push(cpu.ay);
            if last >= frames {
                break;
            }
        }
    }
    shots
}

#[test]
fn run_sound_play_and_beep() {
    let src = r#"
play(1, "o4 l4 c e8 r2 >c#")
beep(3, 69, 3)             -- A5 on chip 1, voice A
while true do vsync() end
"#;
    let shots = sound_frames("r_snd_play", src, 30);
    if shots.is_empty() {
        return;
    }
    let period = |s: &[[u8; 16]; 3], chip: usize, v: usize| s[chip][v * 2] as u16 | (s[chip][v * 2 + 1] as u16) << 8;
    let c4 = 1_750_000.0 / (16.0 * 440.0 * 2f64.powf((48.0 - 57.0) / 12.0));
    let e4 = 1_750_000.0 / (16.0 * 440.0 * 2f64.powf((52.0 - 57.0) / 12.0));
    let cs5 = 1_750_000.0 / (16.0 * 440.0 * 2f64.powf((61.0 - 57.0) / 12.0));
    // the note sequence on channel 1 (chip 0, voice B), one entry per frame
    let seq: Vec<(u16, u8)> = shots.iter().map(|s| (period(s, 0, 1), s[0][9])).collect();
    let first_c = seq.iter().position(|&(p, v)| p == c4.round() as u16 && v == 12).expect("c4 plays");
    // c: 4 frames (last one silent), e: 8 frames, rest: 2 frames, c#5
    let at = |k: usize| seq[first_c + k];
    assert_eq!(at(2).1, 12);
    assert_eq!(at(3).1, 0, "gap before the next note");
    assert_eq!(at(4).0, e4.round() as u16);
    assert_eq!(at(4).1, 12);
    assert_eq!(at(12).1, 0, "rest");
    assert_eq!(at(14).0, cs5.round() as u16);
    assert_eq!(at(14).1, 12);
    let end = seq.iter().rposition(|&(_, v)| v != 0).unwrap();
    assert!(seq[end + 1..].iter().all(|&(_, v)| v == 0), "silent after the tune");
    // beep: chip 1 voice A, A5 for 3 frames, then silent
    let beep: Vec<u8> = shots.iter().map(|s| s[1][8]).collect();
    assert_eq!(beep.iter().filter(|&&v| v == 12).count(), 3, "beep lasts 3 frames: {beep:?}");
    assert_eq!(*beep.last().unwrap(), 0);
}

#[test]
fn sound_errors() {
    // the driver's helpers must not be called from the main program
    assert!(err("play(0, \"c\")\nsound_tick()").contains("called both"));
}

/// The sound example: background music on channels 0 and 1, key 1 plays a
/// beep on channel 3 (chip 1), SPACE sweeps a laser on channel 6 (chip 2).
#[test]
fn example_sound_behaviour() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../examples/sound.lz80n");
    let src = std::fs::read_to_string(&path).unwrap();
    let Some((nex, _)) = build("ex_sound", &src) else { return };
    let mut cpu = load_nex(&nex).unwrap();
    let mut last = 0;
    let (mut melody_notes, mut bass_on, mut beep_on, mut laser_periods) = (HashSet::new(), false, false, Vec::new());
    for _ in 0..300_000_000u64 {
        cpu.tick().unwrap();
        if cpu.frame_count == last {
            continue;
        }
        last = cpu.frame_count;
        match last {
            30 => cpu.keys[3] = 0x1E,  // key 1 down
            36 => cpu.keys[3] = 0x1F,
            60 => cpu.keys[7] = 0x1E,  // SPACE down
            64 => cpu.keys[7] = 0x1F,
            _ => {}
        }
        if cpu.ay[0][8] != 0 {
            melody_notes.insert(cpu.ay[0][0] as u16 | (cpu.ay[0][1] as u16) << 8);
        }
        bass_on |= cpu.ay[0][9] != 0;
        beep_on |= (30..50).contains(&last) && cpu.ay[1][8] == 12;
        if (60..80).contains(&last) && cpu.ay[2][8] != 0 {
            laser_periods.push(cpu.ay[2][0] as u16 | (cpu.ay[2][1] as u16) << 8);
        }
        if last >= 200 {
            break;
        }
    }
    assert!(melody_notes.len() >= 4, "melody plays several notes: {melody_notes:?}");
    assert!(bass_on, "bass plays");
    assert!(beep_on, "key 1 beeps on channel 3");
    assert!(laser_periods.len() >= 10 && laser_periods.windows(2).all(|w| w[1] > w[0]), "laser sweeps: {laser_periods:?}");
}

/// benchmarks/benchmark.lz80n: correct results, and the per-run time of each
/// task from the emulator's T-state count (28 MHz, no wait states).
/// `cargo test benchmark -- --nocapture` prints the table.
#[test]
fn benchmark_lz80n() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../benchmarks/benchmark.lz80n");
    let src = std::fs::read_to_string(&path).unwrap();
    let Some((nex, syms)) = build("bench", &src) else { return };
    let mut cpu = load_nex(&nex).unwrap();
    let end = syms["__main_end"];
    for _ in 0..2_000_000_000u64 {
        if cpu.pc == end {
            break;
        }
        cpu.tick().unwrap();
    }
    assert_eq!(cpu.pc, end, "benchmark finished");
    let names = ["loop", "arith", "sieve", "print", "string", "sqrt", "plot"];
    let mut start = 0;
    let mut times = Vec::new();
    for &(v, t) in &cpu.marks {
        if v != 0 {
            start = t;
        } else {
            times.push((t - start) as f64 / 10.0 / 28_000.0); // ms per run
        }
    }
    assert_eq!(times.len(), 7);
    for (n, ms) in names.iter().zip(&times) {
        println!("{n:8} {ms:8.2} ms");
    }
    let text = screen_text(&cpu);
    assert!(text.contains("arith 500  primes 303  sqrt 20615"), "{text}");
}

#[test]
fn run_division_cases() {
    // byte dividends, large divisors (>= $8000), signed, by-constant multiply
    let src = r#"
word a = 200
word b = 7
print(a / b, a % b, word(65535) / 3, word(65535) % 1000, word(40000) / 40001, word(50000) / 40000, word(50000) % 40000)
print(word(12345) / 1, word(12345) / 256, word(100) / 300, word(9) % 10)
sword n = -1000
print(n / 7, n % 7, n / -7)
word m = 1234
print(m * 7, m * 10, m * 100, m * 255, m * 1000)
byte z = 0
print(m / z, m % z)
"#;
    expect("r_div", src, "28 4 21845 535 0 1 10000\n12345 48 0 9\n-142 -6 142\n8638 12340 57864 52526 54352\n65535 1234\n");
}

#[test]
fn run_for_loop_forms() {
    let src = r#"
word c = 0
for i = 0, 255 do c += 1 end
for i = 65530, 65535 do c += 1 end
for i = 5, 1, -1 do c += 1 end
for i = 3, 2 do c += 100 end
byte hi = 4
for i = 1, hi do c += 1 end
hi = 0
for i = 1, hi do c += 100 end
for i = 10, 0, -2 do c += 1 end
word w = 300
for i = 299, w do c += 1 end
print(c)
"#;
    expect("r_for_forms", src, &format!("{}\n", 256 + 6 + 5 + 4 + 6 + 2));
}

#[test]
fn run_division_by_constants() {
    // every unsigned constant divisor path: powers of two, 16- and 17-bit magic
    let mut src = String::from("word x = 0\nbyte b = 0\nword s = 0\n");
    let divs = [1u32, 2, 3, 7, 10, 16, 100, 255, 641, 1000, 4096, 32767, 40000, 65535];
    let xs = [0u32, 1, 9, 99, 255, 256, 999, 1000, 12345, 32768, 39999, 40000, 65534, 65535];
    let mut want = 0u32;
    for &x in &xs {
        src.push_str(&format!("x = {x}\n"));
        for &d in &divs {
            src.push_str(&format!("s += x / {d} + x % {d}\n"));
            want = (want + x / d + x % d) & 0xFFFF;
        }
    }
    let mut bwant = 0u32;
    for x in [0u32, 1, 7, 100, 200, 255] {
        src.push_str(&format!("b = {x}\n"));
        for d in [1u32, 3, 5, 8, 10, 100, 255] {
            src.push_str(&format!("s += b / {d} + b % {d}\n"));
            bwant = (bwant + x / d + x % d) & 0xFFFF;
        }
    }
    src.push_str("print(s)\n");
    expect("r_div_const", &src, &format!("{}\n", (want + bwant) & 0xFFFF));
}

#[test]
fn run_print_fast_path() {
    // wrapping at column 40, newlines inside a string, unprintable characters
    let src = r#"
at(0, 35)
write("abcdefgh")
write("x\ny")
print("")
print(str(5) .. "!")
at(5, 0)
write("q\tz")
"#;
    if let Some((_, cpu)) = run_with("r_print_fast", src, |_| {}) {
        let t = screen_text(&cpu);
        let lines: Vec<&str> = t.lines().collect();
        assert!(lines[0].ends_with("abcde"), "{t}");
        assert!(lines[1].starts_with("fghx"), "{t}");
        assert!(lines[2].starts_with('y'), "{t}");
        assert!(lines[3].starts_with("5!"), "{t}");
        assert!(lines[5].starts_with("q?z"), "{t}");
    }
}

// ------------------------------------------------------------------
// array initializers, compound assignment

#[test]
fn run_array_initializers() {
    let src = r#"
const N = 3
byte primes[] = {2, 3, 5, 7, 11}
word big[4] = {1000, 65535, N * 100}      -- the rest is 0
sbyte delta[] = {-1, 0, 1}
fixed speed[] = {0.5, 1, -1.25}
bool solid[] = {true, false, true}
byte letters[] = {'L', 'Z', 'X'}
string names[] = {"Ada", "Bob", "Cy"}
print(primes[4], big[0], big[1], big[2], big[3], delta[0], delta[2])
print(speed[0], speed[1], speed[2], solid[0], solid[1], letters[1], names[1], len(names[2]))

function local_table(byte i) -> byte
    byte t[] = {10, 20, 30}
    t[0] += 1                         -- changed, but restored on the next call
    return t[i]
end
print(local_table(0), local_table(0), local_table(2))

function local_names() -> string
    string n[2] = {"hi"}
    return n[0] .. "/" .. n[1] .. "/" .. str(len(n[1]))
end
print(local_names())
"#;
    expect(
        "r_arrinit",
        src,
        "11 1000 65535 300 0 -1 1\n0.5 1 -1.25 true false 90 Bob 2\n11 11 30\nhi//0\n",
    );
}

#[test]
fn run_compound_assignments() {
    let src = r#"
word w = 1000
w /= 7
print(w)
w %= 10
print(w)
byte b = 3
b <<= 4
print(b)
b >>= 2
print(b)
sword s = -100
s /= 3
s %= 7
print(s)
byte a[3] = {100, 50, 9}
a[1] /= 5
a[2] <<= 1
print(a[1], a[2])
"#;
    expect("r_compound", src, "142\n2\n48\n12\n-5\n10 18\n");
}

#[test]
fn array_initializer_errors() {
    assert!(err("byte t[2] = {1, 2, 3}").contains("3 values for an array of 2"));
    assert!(err("byte t[] = {1, 300}").contains("constants that fit"));
    assert!(err("byte x = 5\nbyte t[] = {x}").contains("constants that fit"));
    assert!(err("byte t[]").contains("needs an initializer list"));
    assert!(err("byte t = {1}").contains("needs an array"));
    assert!(err("byte t[3] = 5").contains("initialised with a list"));
    assert!(err("var t[] = {1}").len() > 0);
    assert!(err("struct P\n byte x\nend\nP ps[] = {1}").contains("`{...}` list"));
    assert!(err("string s[] = {5}").contains("string constants"));
    assert!(err("print({1, 2})").len() > 0);
}

#[test]
fn library_names_are_reserved() {
    // reserved even when the module is not used by the program
    assert!(err("byte tone = 3").contains("standard library: sound"));
    assert!(err("function line(byte a)\nend").contains("standard library: Layer 2"));
    assert!(err("byte snd_x = 1").contains("sound"));
    assert!(err("for rgb = 1, 2 do end").contains("Layer 2"));
    assert!(err("function f(byte volume)\nend").contains("sound"));
    assert!(err("struct Sprite\n byte x\nend").contains("sprite"));
    // field and method names are scoped to their class
    expect("r_lib_methods", "class Box\n byte line\n function update() -> byte\n return self.line + 1\n end\nend\nBox b\nb.line = 4\nprint(b.update())", "5\n");
}

#[test]
fn run_circles_and_ellipses() {
    let src = r#"
fill_circle(100, 100, 10, 7)
print(point(100, 100), point(110, 100), point(111, 100), point(100, 90), point(100, 89), point(90, 100))
circle(50, 50, 20, 9)
print(point(70, 50), point(30, 50), point(50, 30), point(50, 70), point(50, 50), point(64, 64) + point(65, 64) + point(64, 65))
ellipse(128, 150, 40, 20, 5)
print(point(168, 150), point(88, 150), point(128, 130), point(128, 170), point(128, 150), point(169, 150))
fill_ellipse(200, 40, 30, 8, 3)
print(point(230, 40), point(231, 40), point(200, 48), point(200, 49), point(215, 44))
fill_circle(-5, 5, 20, 4)              -- clipped at the left and top
fill_circle(250, 188, 12, 6)           -- clipped at the right and bottom
print(point(0, 5), point(14, 5), point(250, 191), point(255, 188))
"#;
    expect("r_circles", src, "7 7 0 7 0 7\n9 9 9 9 0 9\n5 5 5 5 0 0\n3 0 3 0 3\n4 4 6 6\n");
}

/// The outline of a circle has no gaps: every pixel has a neighbour.
#[test]
fn circle_outline_is_closed() {
    // one shape per run: where two outlines cross, one overwrites the other
    let shapes = [
        "circle(128, 96, 60, 1)",
        "ellipse(128, 96, 100, 30, 1)",
        "ellipse(128, 96, 20, 90, 1)",
        "circle(20, 20, 3, 1)",
    ];
    for (i, src) in shapes.iter().enumerate() {
        let Some((_, cpu)) = run_with(&format!("r_circle_closed{i}"), src, |_| {}) else { return };
        let px: Vec<(i32, i32)> = (0..192)
            .flat_map(|y| (0..256).map(move |x| (x, y)))
            .filter(|&(x, y)| cpu.l2_pixel(x as usize, y as usize) == 1)
            .collect();
        assert!(px.len() > 10, "{src}: {} pixels", px.len());
        let set: HashSet<_> = px.iter().copied().collect();
        for &(x, y) in &px {
            let n = (-1..=1)
                .flat_map(|dx| (-1..=1).map(move |dy| (dx, dy)))
                .filter(|&(dx, dy)| (dx, dy) != (0, 0) && set.contains(&(x + dx, y + dy)))
                .count();
            assert!(n >= 2, "{src}: pixel {x},{y} has {n} neighbours");
        }
    }
}

#[test]
fn run_multi_dim_arrays() {
    let src = r#"
byte grid[3][4]
for y = 0, 2 do
    for x = 0, 3 do
        grid[y][x] = y * 10 + x
    end
end
print(grid[0][0], grid[1][2], grid[2][3])
byte r = 2
byte c = 1
grid[r][c] += 100
print(grid[r][c], grid[2][0], grid[1][3])
word big[2][3] = {{1000, 2000, 3000}, {4000, 5000}}
print(big[0][2], big[1][1], big[1][2])
byte flat[2][3] = {1, 2, 3, 4, 5, 6}
print(flat[1][0], flat[0][2])
string names[][2] = {{"a", "b"}, {"c", "d"}, {"e"}}
print(names[2][0], names[1][1], len(names[2][1]))
sbyte cube[2][2][2] = {{{1, -2}, {3, 4}}, {{5, 6}, {7, -8}}}
print(cube[0][0][1], cube[1][1][1], cube[1][0][0])
struct P
    byte x
    byte y
end
P pts[2][3]
pts[1][2].x = 7
pts[1][2].y = 9
print(pts[1][2].x + pts[1][2].y, pts[0][0].x)
function local_t() -> byte
    byte t[2][2] = {{1, 2}, {3, 4}}
    t[1][1] += 1
    return t[1][1] * 10 + t[0][1]
end
print(local_t(), local_t())
struct Map
    byte cells[2][5]
    byte w
end
Map m
m.cells[1][4] = 42
m.w = 5
print(m.cells[1][4], m.w)
"#;
    expect("r_multidim", src, "0 12 23\n121 20 13\n3000 5000 0\n4 3\ne d 0\n-2 -8 5\n16 0\n52 52\n42 5\n");
}

#[test]
fn multi_dim_errors() {
    assert!(err("byte g[2][3]\ng[0][3] = 1").contains("out of bounds"));
    assert!(err("byte g[2][3]\ng[2][0] = 1").contains("out of bounds"));
    assert!(err("byte g[2][3] = {{1, 2, 3, 4}}").contains("row of 3"));
    assert!(err("byte g[2][] = {1}").contains("only the first size"));
    assert!(err("byte g[2][3]\nprint(g[1])").contains("array used without an index"));
}

/// A 100x90 test picture: pixel = (x % 8) << 5 | (y % 8) << 2; (1,1) transparent.
fn image_pixel(x: usize, y: usize) -> u8 {
    if (x, y) == (1, 1) { 0xE3 } else { ((x % 8) << 5 | (y % 8) << 2) as u8 }
}

#[test]
fn run_draw_image() {
    let (w, h) = (100usize, 90usize);
    let mut rgba = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let a = if (x, y) == (1, 1) { 0 } else { 255 };
            rgba.extend([((x % 8) << 5) as u8, ((y % 8) << 5) as u8, 0, a]);
        }
    }
    let dir = std::env::temp_dir().join("lz80nc_assets");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("pic.png");
    std::fs::write(&path, crate::assets::encode_png(w as u32, h as u32, &rgba)).unwrap();
    let src = format!(
        "asset pic = image(\"{}\")\nprint(image_width(pic), image_height(pic))\n\
         draw_image(pic, -10, 120)\ndraw_image(pic, 200, -5)\ndraw_image(pic, 300, 0)\ndraw_image(pic, 0, -200)",
        path.display().to_string().replace('\\', "/")
    );
    let Some((out, cpu)) = run_with("r_draw_image", &src, |_| {}) else { return };
    assert_eq!(out, "100 90\n");
    for sy in 0..192i32 {
        for sx in 0..256i32 {
            let mut want = 0;
            for (ox, oy) in [(-10, 120), (200, -5)] {
                let (ix, iy) = (sx - ox, sy - oy);
                if (0..w as i32).contains(&ix) && (0..h as i32).contains(&iy) {
                    let p = image_pixel(ix as usize, iy as usize);
                    if p != 0xE3 {
                        want = p; // transparent pixels leave the screen as it was
                    }
                }
            }
            assert_eq!(cpu.l2_pixel(sx as usize, sy as usize), want, "pixel {sx},{sy}");
        }
    }
    assert!(err("byte n = 1\ndraw_image(n, 0, 0)").contains("image asset"));
}

/// The 100x90 test picture (see `image_pixel`) written as a PNG; its path.
/// (Written once: tests running in parallel would read it half written.)
fn test_picture() -> String {
    static PATH: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    PATH.get_or_init(write_test_picture).clone()
}

fn write_test_picture() -> String {
    let (w, h) = (100usize, 90usize);
    let mut rgba = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let a = if (x, y) == (1, 1) { 0 } else { 255 };
            rgba.extend([((x % 8) << 5) as u8, ((y % 8) << 5) as u8, 0, a]);
        }
    }
    let dir = std::env::temp_dir().join("lz80nc_assets");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("part.png");
    std::fs::write(&path, crate::assets::encode_png(w as u32, h as u32, &rgba)).unwrap();
    path.display().to_string().replace('\\', "/")
}

/// `draw_image_part`: parts clipped to the picture and to the screen, across
/// the picture's 8K pages (81 rows of 100 pixels in each), transparent
/// pixels, empty parts.
#[test]
fn run_draw_image_part() {
    // (screen x, y, picture x, y, width, height)
    let parts: [(i32, i32, i32, i32, i32, i32); 9] = [
        (20, 30, 5, 6, 16, 16),
        (250, 100, 90, 80, 30, 30),   // 10x10 left in the picture, 6 columns on the screen
        (-3, -4, 40, 50, 12, 12),     // off the top left corner
        (180, 150, 50, 75, 20, 12),   // rows 75..86: across a page
        (60, 120, 0, 85, 300, 300),   // the bottom 5 rows
        (150, 10, 0, 0, 4, 4),        // (1, 1) is transparent
        (100, 60, 100, 0, 5, 5),      // nothing: left of the picture's right edge
        (100, 60, 0, 90, 5, 5),       // nothing: below the picture
        (100, 60, 0, 0, 0, 5),        // nothing: no width
    ];
    let mut src = format!("asset pic = image(\"{}\")\nlayer2_visible(true)\n", test_picture());
    for (x, y, px, py, w, h) in parts {
        src += &format!("draw_image_part(pic, {x}, {y}, {px}, {py}, {w}, {h})\n");
    }
    src += "print(1)\n";
    let Some((out, cpu)) = run_with("r_draw_image_part", &src, |_| {}) else { return };
    assert_eq!(out, "1\n");
    for sy in 0..192i32 {
        for sx in 0..256i32 {
            let mut want = 0;
            for (x, y, px, py, w, h) in parts {
                let (ix, iy) = (sx - x + px, sy - y + py);
                if sx >= x && sx < x + w && sy >= y && sy < y + h && ix < 100 && iy < 90 {
                    let p = image_pixel(ix as usize, iy as usize);
                    if p != 0xE3 {
                        want = p;
                    }
                }
            }
            assert_eq!(cpu.l2_pixel(sx as usize, sy as usize), want, "pixel {sx},{sy}");
        }
    }
    // 320x256: pixel by pixel, clipped at the right edge, across a page
    let src = format!(
        "asset pic = image(\"{}\")
layer2_visible(true)
layer2_mode(L2_320)
layer2_clear(0)
draw_image_part(pic, 300, 200, 70, 75, 30, 15)
word bad = 0
for y = 0, 14 do
    for x = 0, 19 do
        byte want = byte((70 + x) % 8) << 5 | byte((75 + y) % 8) << 2
        if point(300 + x, 200 + y) ~= want then bad += 1 end
    end
end
if point(299, 200) ~= 0 or point(300, 199) ~= 0 or point(300, 215) ~= 0 then bad += 1 end
print(bad)
",
        test_picture()
    );
    // (run, not expect: the self-hosted compiler takes asset paths of at most
    // 64 characters; selfhost_assets_match_rust draws parts with it)
    assert_eq!(run("r_draw_image_part_320", &src).unwrap(), "0\n");
    assert!(err("asset s = \"x.bin\"\ndraw_image_part(s, 0, 0, 0, 0, 8, 8)").contains("image asset"));
}

/// `draw_image` / `draw_image_part` mirrored (`FLIP_X`, `FLIP_Y`): clipped on
/// every side, across the picture's 8K pages, with and without TRANSPARENT
/// pixels (LDIRX / LDDRX, the DMA), and in 320x256 pixel by pixel.
#[test]
fn run_draw_image_flip() {
    // (screen x, y, picture x, y, width, height, flip); a width of 0 = the whole picture
    let parts: [(i32, i32, i32, i32, i32, i32, i32); 10] = [
        (10, 10, 0, 0, 0, 0, 1),
        (150, 100, 0, 0, 0, 0, 2),
        (-20, -30, 0, 0, 0, 0, 3),
        (200, 150, 0, 0, 0, 0, 3),     // off the bottom right corner
        (30, 120, 5, 70, 40, 20, 2),   // rows 70..89: across a page
        (-7, 60, 60, 2, 30, 50, 1),
        (120, -9, 3, 4, 300, 300, 3),
        (100, 20, 0, 0, 1, 1, 1),
        (100, 30, 0, 0, 0, 0, 0),
        (240, 180, 50, 50, 80, 80, 2),
    ];
    let mut src = format!("asset pic = image(\"{}\")\nlayer2_visible(true)\n", test_picture());
    for (x, y, px, py, w, h, f) in parts {
        if w == 0 {
            src += &format!("draw_image(pic, {x}, {y}, {f})\n");
        } else {
            src += &format!("draw_image_part(pic, {x}, {y}, {px}, {py}, {w}, {h}, {f})\n");
        }
    }
    src += "print(1)\n";
    let Some((out, cpu)) = run_with("r_draw_image_flip", &src, |_| {}) else { return };
    assert_eq!(out, "1\n");
    let model = |sx: i32, sy: i32, opaque: bool| -> u8 {
        let mut want = 0;
        for (x, y, px, py, w, h, f) in parts {
            let (w, h) = if w == 0 { (100, 90) } else { (w.min(100 - px), h.min(90 - py)) };
            let (mut u, mut v) = (sx - x, sy - y);
            if u < 0 || v < 0 || u >= w || v >= h {
                continue;
            }
            if f & 1 != 0 {
                u = w - 1 - u;
            }
            if f & 2 != 0 {
                v = h - 1 - v;
            }
            let p = image_pixel((px + u) as usize, (py + v) as usize);
            if p != 0xE3 || opaque {
                want = if p == 0xE3 { 0 } else { p };
            }
        }
        want
    };
    for sy in 0..192i32 {
        for sx in 0..256i32 {
            assert_eq!(cpu.l2_pixel(sx as usize, sy as usize), model(sx, sy, false), "pixel {sx},{sy}");
        }
    }
    // 320x256: pixel by pixel, mirrored both ways, off the right edge
    let src = format!(
        "asset pic = image(\"{}\")
layer2_visible(true)
layer2_mode(L2_320)
layer2_clear(0)
draw_image_part(pic, 300, 200, 70, 75, 30, 15, FLIP_X | FLIP_Y)
word bad = 0
for y = 0, 14 do
    for x = 0, 19 do
        byte want = byte((99 - x) % 8) << 5 | byte((89 - y) % 8) << 2
        if point(300 + x, 200 + y) ~= want then bad += 1 end
    end
end
if point(299, 200) ~= 0 or point(300, 199) ~= 0 or point(300, 215) ~= 0 then bad += 1 end
print(bad)
",
        test_picture()
    );
    assert_eq!(run("r_draw_image_flip_320", &src).unwrap(), "0\n");
    assert!(err("byte n = 1\ndraw_image(n, 0, 0, 1, 2)").contains("3 or 4"));
}

/// A picture without TRANSPARENT pixels mirrored upside down: its rows of
/// 32 pixels or more go through the DMA, bottom up.
#[test]
fn run_draw_image_flip_dma() {
    let (w, h) = (64usize, 140usize);
    let mut rgba = Vec::new();
    for y in 0..h {
        for x in 0..w {
            rgba.extend([(x * 4) as u8, (y * 2) as u8, 0, 255]);
        }
    }
    let dir = std::env::temp_dir().join("lz80nc_assets");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("opaque.png");
    std::fs::write(&path, crate::assets::encode_png(w as u32, h as u32, &rgba)).unwrap();
    let src = format!(
        "asset pic = image(\"{}\")\nlayer2_visible(true)\ndraw_image(pic, 20, 80, FLIP_Y)\ndraw_image(pic, 150, -10, FLIP_X)\nprint(1)\n",
        path.display().to_string().replace('\\', "/")
    );
    let Some((out, cpu)) = run_with("r_draw_image_flip_dma", &src, |_| {}) else { return };
    assert_eq!(out, "1\n");
    let px = |x: usize, y: usize| crate::assets::rgb_to_332((x * 4) as u8, (y * 2) as u8, 0);
    for sy in 0..192usize {
        for sx in 0..256usize {
            let mut want = 0;
            if (20..84).contains(&sx) && sy >= 80 {
                want = px(sx - 20, 139 - (sy - 80));
            }
            if (150..214).contains(&sx) && sy + 10 < 140 {
                want = px(63 - (sx - 150), sy + 10);
            }
            assert_eq!(cpu.l2_pixel(sx, sy), want, "pixel {sx},{sy}");
        }
    }
}

/// `layer2_copy` in every mode against a model: overlapping rectangles in
/// all directions, across 8K pages, clipped on every side, odd columns in
/// the 640 mode, empty ones.
#[test]
fn run_layer2_copy() {
    // (sx, sy, w, h, dx, dy)
    let fixed: [(i32, i32, i32, i32, i32, i32); 21] = [
        (0, 1, 256, 191, 0, 0),             // scroll up, down, left, right
        (0, 0, 256, 191, 0, 1),
        (1, 0, 255, 192, 0, 0),
        (0, 0, 255, 192, 1, 0),
        (0, 0, 700, 300, 0, 0),             // onto itself
        (0, 0, 700, 300, 8, 0),             // the whole screen, any mode
        (8, 0, 700, 300, 0, 0),
        (0, 0, 700, 300, 0, 8),
        (0, 8, 700, 300, 0, 0),
        (10, 20, 31, 5, 100, 60),           // 31, 32 and 33 bytes in a line
        (10, 20, 32, 31, 100, 60),
        (10, 20, 33, 32, 12, 20),
        (-5, -6, 40, 40, 60, 70),           // off the top left corner
        (60, 70, 40, 40, -7, -9),
        (230, 170, 100, 100, 3, 3),
        (3, 3, 100, 100, 230, 170),
        (20, 20, 0, 5, 0, 0),               // nothing
        (20, 20, 5, 0, 0, 0),
        (-50, 0, 50, 50, 10, 10),
        (700, 10, 50, 50, 10, 10),
        (-30000, 10, 65000, 50, 30000, 10),
    ];
    let mut seed = 12345u32;
    let mut rnd = |n: i32| {
        seed = seed.wrapping_mul(1103515245).wrapping_add(12345);
        ((seed >> 8) % n as u32) as i32
    };
    for (mode, (w, h)) in [(256usize, 192usize), (320, 256), (640, 256)].into_iter().enumerate() {
        let mut cases = fixed.to_vec();
        for i in 0..40 {
            let (sx, sy) = (rnd(w as i32 + 40) - 20, rnd(h as i32 + 40) - 20);
            let near = i % 2 == 0;
            let (dx, dy) = if near { (sx + rnd(9) - 4, sy + rnd(5) - 2) } else { (rnd(w as i32) - 20, rnd(h as i32) - 20) };
            cases.push((sx, sy, rnd(120), rnd(90), dx, dy));
        }
        let byte = |p: usize, i: usize| (p * 37 + i * 101 + (i >> 8) * 13 + (i * i >> 5)) as u8;
        // where pixel x, y is: page, offset, shift, mask
        let at = |x: usize, y: usize| match mode {
            0 => (y / 32, (y % 32) * 256 + x, 0, 0xFF),
            1 => (x / 32, (x % 32) * 256 + y, 0, 0xFF),
            _ => (x / 64, (x / 2 % 32) * 256 + y, if x % 2 == 0 { 4 } else { 0 }, 15u8),
        };
        // a few copies in each program: an error is easy to find
        for (n, part) in cases.chunks(4).enumerate() {
            let mut src = format!("layer2_visible(true)\nlayer2_mode({mode})\n");
            let mut want = vec![vec![0u8; w]; h];
            for (y, row) in want.iter_mut().enumerate() {
                for (x, v) in row.iter_mut().enumerate() {
                    let (p, o, s, m) = at(x, y);
                    *v = byte(p, o) >> s & m;
                }
            }
            for &(sx, sy, cw, ch, dx, dy) in part {
                src += &format!("layer2_copy({sx}, {sy}, {cw}, {ch}, {dx}, {dy})\n");
                let old = want.clone();
                for y in 0..h as i32 {
                    for x in 0..w as i32 {
                        let (i, j) = (x - dx, y - dy);
                        let (fx, fy) = (sx + i, sy + j);
                        if i >= 0 && j >= 0 && i < cw && j < ch && fx >= 0 && fy >= 0 && fx < w as i32 && fy < h as i32 {
                            want[y as usize][x as usize] = old[fy as usize][fx as usize];
                        }
                    }
                }
            }
            src += "print(1)\n";
            let fill = |cpu: &mut Cpu| {
                for p in 0..10 {
                    for a in 0..8192 {
                        cpu.pages.entry(16 + p as u8).or_insert_with(|| vec![0; 8192].try_into().unwrap())[a] = byte(p, a);
                    }
                }
            };
            let (out, cpu) = run_with(&format!("r_l2copy_{mode}_{n}"), &src, fill).unwrap();
            assert_eq!(out, "1\n");
            for y in 0..h {
                for x in 0..w {
                    let (p, o, s, m) = at(x, y);
                    assert_eq!(cpu.pages[&(16 + p as u8)][o] >> s & m, want[y][x], "pixel {x},{y}\n{src}");
                }
            }
        }
    }
    assert!(err("layer2_copy(0, 0, 8, 8, 1)").contains("argument"));
}

/// `layer2_copy`: an argument may call a function that copies too; while a
/// sample plays the CPU copies, in both directions.
#[test]
fn run_layer2_copy_nested_and_sample() {
    expect(
        "r_l2copy_nested",
        "layer2_clear(0)
hline(0, 0, 8, 3)
function f() -> sword
    layer2_copy(0, 0, 8, 1, 0, 100)
    return 50
end
layer2_copy(0, 0, 4, 1, 20, f())
print(point(0, 100), point(7, 100), point(8, 100), point(20, 50), point(23, 50), point(24, 50))
",
        "3 3 0 3 3 0\n",
    );
    let src = "asset hum = \"assets/hum.wav\"
asset pic = image(\"assets/landscape.png\")
layer2_clear(0)
draw_image(pic, 0, 0)
byte a = point(0, 5)
byte b = point(99, 5)
sample_loop(hum)
layer2_copy(0, 0, 100, 20, 1, 0)
bool ok = point(1, 5) == a and point(100, 5) == b
layer2_copy(1, 0, 100, 20, 0, 0)
ok = ok and point(0, 5) == a and point(99, 5) == b
draw_image(pic, 0, 60)
ok = ok and point(0, 65) == a and point(99, 65) == b
print(ok, sample_playing())
";
    let Some((out, _)) = run_with("r_l2copy_smp", src, |_| {}) else { return };
    assert_eq!(out, "true true\n");
}

/// examples/scroll.lz80n: after scrolling to the end of the world and part
/// of the way back, the screen is the landscape drawn afresh.
#[test]
fn run_scroll_example() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../examples/scroll.lz80n");
    let src = std::fs::read_to_string(path).unwrap().replace("\r\n", "\n");
    // (a bounded loop, then every pixel compared with a new column)
    let n = 600;
    let looped = src.replace("while true do\n    vsync()", &format!("for n = 1, {n} do\n    vsync()"));
    assert_ne!(looped, src);
    let (scrolled, a) = run_with("r_scroll", &(looped.clone() + "print(left)\n"), |_| {}).unwrap();
    let fresh = looped + "for i = 0, 255 do column(byte(i), left + i) end\nprint(left)\n";
    let (out, b) = run_with("r_scroll_fresh", &fresh, |_| {}).unwrap();
    // 512 steps to the right, 88 back
    assert!(scrolled.ends_with("848\n"), "{scrolled}");
    assert_eq!(scrolled, out);
    for y in 0..192 {
        for x in 0..256 {
            assert_eq!(a.l2_pixel(x, y), b.l2_pixel(x, y), "pixel {x},{y}");
        }
    }
}

/// Wide rows of a picture without transparent pixels go through the DMA,
/// narrow ones do not.
#[test]
fn run_draw_image_dma() {
    let src = |w: u32| format!("asset pic = image(\"assets/landscape.png\")\ndraw_image_part(pic, 0, 0, 0, 0, {w}, 10)\n");
    let base = run_with("r_img_dma0", &src(31), |_| {}).unwrap().1.dma_transfers;
    assert_eq!(base, 1, "only the zxnDDMA probe");
    for w in [32, 33, 256] {
        assert_eq!(run_with("r_img_dma", &src(w), |_| {}).unwrap().1.dma_transfers, 11, "width {w}");
    }
}

/// `draw_image` / `draw_image_part` with the zxnDDMA (core 3.03): one 2D
/// transfer per 8K page, mirrored, upside down (a transfer per row, the CPU
/// for narrow rows), with and without TRANSPARENT pixels, clipped on every
/// side. The screen must be the same as without the zxnDDMA, where the probe
/// must find none and the zxnDDMA must not be used.
#[test]
fn run_draw_image_zxnddma() {
    let dir = std::env::temp_dir().join("lz80nc_assets");
    std::fs::create_dir_all(&dir).unwrap();
    let png = |name: &str, w: usize, h: usize, hole: bool| {
        let mut rgba = Vec::new();
        for y in 0..h {
            for x in 0..w {
                let a = if hole && (x + 2 * y) % 7 == 0 { 0 } else { 255 };
                rgba.extend([(x * 5) as u8, (y * 3) as u8, ((x ^ y) * 9) as u8, a]);
            }
        }
        let path = dir.join(name);
        std::fs::write(&path, crate::assets::encode_png(w as u32, h as u32, &rgba)).unwrap();
        path.display().to_string().replace('\\', "/")
    };
    let masked = png("dd_masked.png", 100, 90, true);
    let opaque = png("dd_opaque.png", 70, 140, false);
    let mut src = format!(
        "asset a = image(\"{masked}\")\nasset b = image(\"{opaque}\")\nasset c = image(\"assets/landscape.png\")\nlayer2_visible(true)\nlayer2_clear(7)\n"
    );
    // (picture, screen x, y, part x, y, w, h; w = 0: the whole picture)
    let parts: [(&str, i32, i32, i32, i32, i32, i32); 11] = [
        ("c", -30, 20, 0, 0, 0, 0),
        ("a", 10, 10, 0, 0, 0, 0),
        ("a", -20, -30, 0, 0, 0, 0),
        ("b", 200, 100, 0, 0, 0, 0),
        ("b", 30, 120, 5, 70, 40, 20),
        ("a", -7, 60, 60, 2, 30, 50),
        ("a", 120, -9, 3, 4, 300, 300),
        ("b", 100, 20, 0, 0, 1, 1),
        ("a", 240, 180, 50, 50, 80, 80),
        ("b", 150, -10, 2, 60, 66, 70),
        ("c", 5, 150, 100, 0, 200, 40),
    ];
    for f in 0..4 {
        for (i, (pic, x, y, px, py, w, h)) in parts.iter().enumerate() {
            let (x, y) = (x + f * 3 - i as i32, y + f * 2);
            if *w == 0 {
                src += &format!("draw_image({pic}, {x}, {y}, {f})\n");
            } else {
                src += &format!("draw_image_part({pic}, {x}, {y}, {px}, {py}, {w}, {h}, {f})\n");
            }
        }
    }
    src += "print(1)\n";
    let Some((out, plain)) = run_with("r_img_ddma_off", &src, |_| {}) else { return };
    assert_eq!(out, "1\n");
    assert_eq!(plain.ddma_transfers, 0, "no zxnDDMA on core 3.02");
    let (out, dd) = run_with("r_img_ddma_on", &src, |c| c.zxnddma = true).unwrap();
    assert_eq!(out, "1\n");
    assert!(dd.ddma_transfers > 40, "the zxnDDMA drew them: {}", dd.ddma_transfers);
    for y in 0..192 {
        for x in 0..256 {
            assert_eq!(dd.l2_pixel(x, y), plain.l2_pixel(x, y), "pixel {x},{y}");
        }
    }
    // the probe leaves page 56 as it was
    assert_eq!(dd.pages.get(&56), plain.pages.get(&56));
}

#[test]
fn run_triangles() {
    let src = r#"
fill_triangle(10, 10, 60, 10, 10, 60, 5)
print(point(10, 10), point(60, 10), point(10, 60), point(30, 30), point(40, 40), point(61, 10))
fill_triangle(200, 100, 150, 180, 250, 150, 6)    -- any corner order
print(point(200, 100), point(200, 150), point(150, 180), point(250, 150), point(150, 100))
fill_triangle(-20, 100, 40, -30, 40, 230, 7)      -- clipped
print(point(0, 100), point(39, 0), point(39, 191), point(30, 100))
triangle(100, 20, 140, 20, 120, 60, 8)
print(point(100, 20), point(120, 20), point(120, 60), point(110, 40), point(120, 30))
"#;
    expect("r_triangles", src, "5 5 5 5 0 0\n6 6 6 6 0\n7 7 7 7\n8 8 8 8 0\n");
}

/// NextZXOS leaves the Layer 2 bank at 9 (NR $12), overlapping the shadow
/// bank 11: the runtime must set both buffers itself.
#[test]
fn layer2_buffers_do_not_overlap_under_nextzxos() {
    // frame 1: only the bottom third; frame 2 (other buffer): only the middle.
    // With overlapping buffers frame 1's bottom lands in frame 2's top third.
    let src = "fill_rect(0, 128, 256, 64, 3)\nlayer2_flip()\nfill_rect(0, 64, 256, 64, 2)\nlayer2_flip()";
    let Some((_, cpu)) = run_with("r_l2_nextzxos", src, |c| {
        c.nextreg[0x12] = 9;
        c.nextreg[0x13] = 11;
    }) else { return };
    assert_eq!(cpu.l2_pixel(10, 100), 2);
    assert_eq!(cpu.l2_pixel(10, 10), 0, "top third shows another frame");
    assert_eq!(cpu.l2_pixel(10, 150), 0);
}

#[test]
fn run_far_arrays() {
    let src = r#"
far byte big[30000]
far word w[10000]                       -- 20000 bytes: 3 pages
far sbyte grid[100][100]
far fixed speeds[] = {0.5, -1.25, 3}
far byte table[4][3] = {{1, 2, 3}, {4, 5, 6}}
for i = 0, 29999 do big[i] = byte(i & 255) end
word sum = 0
for i = 0, 29999 do sum += big[i] end
print(sum, big[8191], big[8192], big[29999])
w[0] = 1234
w[4095] = 4095
w[4096] = 4096                          -- first word of page 2
w[9999] = 65535
print(w[0], w[4095], w[4096], w[9999], w[5])
grid[99][99] = -7
grid[50][3] = 12
grid[50][3] += grid[99][99]
print(grid[50][3], grid[99][99], grid[0][0])
print(speeds[1], speeds[2], table[1][2], table[3][0])
byte j = 2
table[j][j] = big[j * 100] + table[1][1]   -- one far element into another
print(table[2][2])
"#;
    expect("r_far", src, "18920 255 0 47\n1234 4095 4096 65535 0\n5 -7 0\n-1.25 3 6 0\n205\n");
}

#[test]
fn far_array_pages_survive_interrupts() {
    // the frame handler reads another far array while the main loop works
    let src = r#"
far byte a[20000]
far byte b[20000]
byte seen = 0
interrupt frame
    seen = b[19999]
end
b[19999] = 9
for i = 0, 19999 do a[i] = 1 end
word s = 0
for i = 0, 19999 do s += a[i] end
print(s, seen)
"#;
    expect("r_far_irq", src, "20000 9\n");
}

#[test]
fn far_array_errors() {
    assert!(err("far byte a[10]\nprint(addr(a[1]))").contains("only be read or assigned"));
    assert!(err("far string s[3]").contains("numbers or `bool`"));
    assert!(err("far byte a[70000]").contains("64 KB") || err("far byte a[70000]").contains("array"));
    assert!(err("far byte x = 3").contains("array declaration"));
    assert!(err("function f()\n far byte a[3]\nend").contains("top level"));
    assert!(err("far byte g[2][3]\nprint(g[1])").contains("without an index"));
    assert!(err("far byte a[10]\na[10] = 1").contains("out of bounds"));
}

/// Pages that are not in the .nex hold garbage on real hardware: the
/// zero pages of far arrays must be cleared at startup.
#[test]
fn far_zero_pages_are_cleared() {
    let src = "far byte z[20000]\nfar byte t[3] = {7, 8, 9}\nprint(z[0], z[12345], z[19999], t[1])";
    let out = run_with("r_far_zero", src, |c| {
        for p in 28..40u8 {
            c.pages.entry(p).or_insert_with(|| vec![0xAA; 8192]);
        }
    });
    if let Some((out, _)) = out {
        assert_eq!(out, "0 0 0 8\n");
    }
}


/// `far noinit` arrays are not cleared: they keep what was in memory.
#[test]
fn far_noinit_pages_are_kept() {
    let src = "far noinit byte z[20000]\nfar byte t[300]\nfar noinit word w[2]\nw[1] = 500\nz[1] = 3\n\
               byte noinit = 4\nprint(z[0], z[1], z[19999], t[1], w[0], w[1], noinit)";
    let out = run_with("r_far_noinit", src, |c| {
        for p in 28..40u8 {
            c.pages.entry(p).or_insert_with(|| vec![0xAA; 8192]);
        }
    });
    if let Some((out, _)) = out {
        assert_eq!(out, "170 3 170 0 43690 500 4\n");
    }
    assert!(err("far noinit byte a[2] = {1, 2}").contains("no initial values"));
    assert!(err("far noinit byte a").contains("needs an array"));
}

/// Every function in its own code page gives the same results.
#[test]
fn run_banked_code() {
    let src = r#"
struct P
    byte x
    word y
end
class Counter
    word n
    function add(word k) -> word
        self.n += k
        return self.n
    end
end
function twice(word v) -> word
    return v * 2
end
function is_big(word v) -> bool
    return v > 100
end
function name(byte k) -> string
    if k == 0 then return "zero" end
    return "n" .. str(k)
end
function fill(P p, byte v)
    p.x = v
    p.y = twice(v) + 1
end
function deep(byte k) -> word
    -- calls through three pages
    return twice(word(k)) + twice(twice(word(k)))
end
word ticks = 0
function on_frame()
    ticks += 1
end
interrupt frame
    on_frame()
end
Counter c
P p
fill(p, 21)
print(twice(21), is_big(50), is_big(500), name(0), name(7))
print(p.x, p.y, deep(5), c.add(3), c.add(4))
if is_big(twice(60)) then print("big") else print("small") end
byte i = 0
while not is_big(word(i) * 10) do i += 1 end
print(i)
vsync()
vsync()
print(ticks >= 2)
"#;
    let want = "42 false true zero n7
21 43 30 3 7
big
11
true
";
    expect("r_unbanked", src, want);
    let Some((out, cpu)) = run_opts("r_banked", src, true, |_| {}) else { return };
    assert_eq!(out, want);
    assert!(cpu.slot2 == 10, "the main program runs with bank 5 at $4000");
}

/// Banked versions of the examples assemble, and the size estimate is close.
#[test]
fn examples_assemble_banked_and_estimate_sizes() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../examples");
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().and_then(|e| e.to_str()) != Some("lz80n") {
            continue;
        }
        let name = path.file_stem().unwrap().to_string_lossy().to_string();
        let src = std::fs::read_to_string(&path).unwrap();
        // the estimate never undercounts by much
        let asm = crate::compile_opts(&src, "t.nex", true, &dir, false).unwrap();
        if let Some((_, syms)) = build_opts(&format!("est_{name}"), &src, false) {
            let real = (syms["__program_end"] - 0x8000) as usize;
            let est = crate::codegen::resident_size(&asm);
            assert!(est + 64 >= real && est <= real + real / 8, "{name}: estimate {est}, real {real}");
        }
        build_opts(&format!("bank_{name}"), &src, true);
    }
}

/// A program far larger than the resident area: functions move into code
/// pages automatically and the program still runs.
#[test]
fn run_auto_banked_large_program() {
    let (nfun, nline) = (60u16, 60u16);
    let mut src = String::new();
    for f in 0..nfun {
        src += &format!("function f{f}(word v) -> word
");
        for j in 0..nline {
            src += &format!("    v = v * 3 + {}
", f * 7 + j);
        }
        src += "    return v
end
";
    }
    src += "word s = 1
";
    for f in 0..nfun {
        src += &format!("s = f{f}(s)
");
    }
    src += "print(s)
";
    let mut v: u16 = 1;
    for f in 0..nfun {
        for j in 0..nline {
            v = v.wrapping_mul(3).wrapping_add(f * 7 + j);
        }
    }
    let base = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../examples");
    let asm = crate::compile_with(&src, "t.nex", true, &base).unwrap();
    let pages = asm.matches("    MMU 2 e,").count();
    assert!(pages >= 2, "expected code pages, got {pages}");
    expect("r_auto_bank", &src, &format!("{v}
"));
}

/// Write `files` into a fresh temp folder and compile its `main.lz80n`.
fn include_compile(name: &str, files: &[(&str, &str)]) -> (PathBuf, Result<String, Vec<crate::diag::Diag>>) {
    let dir = std::env::temp_dir().join(format!("lz80nc_inc_{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    for (path, text) in files {
        let p = dir.join(path);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, text).unwrap();
    }
    let main = dir.join("main.lz80n");
    let src = std::fs::read_to_string(&main).unwrap();
    let r = crate::compile_main(&src, Some(&main), "t.nex", true, &dir, false);
    (dir, r)
}

#[test]
fn include_files_once_relative_paths() {
    // lib/b includes "a.lz80n" relative to lib/; a is included only once;
    // including main.lz80n again is ignored
    let (_, r) = include_compile(
        "once",
        &[
            ("main.lz80n", "include \"lib/a.lz80n\"\ninclude \"lib/b.lz80n\"\ninclude \"main.lz80n\"\nprint(twice(add(2, 3)))\n"),
            ("lib/a.lz80n", "function add(byte x, byte y) -> byte\n    return x + y\nend\n"),
            ("lib/b.lz80n", "include \"a.lz80n\"\nfunction twice(byte x) -> byte\n    return add(x, x)\nend\n"),
        ],
    );
    let asm = r.unwrap_or_else(|e| panic!("{:?}", e.iter().map(|d| d.to_string()).collect::<Vec<_>>()));
    assert!(asm.contains("f_twice") || asm.contains("twice"));
    // the program runs: same code through the normal test path
    expect(
        "include_run",
        "function add(byte x, byte y) -> byte\n    return x + y\nend\nfunction twice(byte x) -> byte\n    return add(x, x)\nend\nprint(twice(add(2, 3)))\n",
        "10\n",
    );
}

#[test]
fn include_errors_name_the_file() {
    // an error inside an included file reports that file
    let (_, r) = include_compile(
        "err",
        &[("main.lz80n", "include \"part.lz80n\"\nprint(1)\n"), ("part.lz80n", "byte a = 1\n\nbyte a = 2\n")],
    );
    let e = r.unwrap_err();
    assert!(e[0].file.as_deref().unwrap().ends_with("part.lz80n"), "{:?}", e[0].file);
    assert_eq!(e[0].pos.line, 3);
    // a missing file
    let (_, r) = include_compile("missing", &[("main.lz80n", "include \"nope.lz80n\"\n")]);
    let e = r.unwrap_err();
    assert!(e[0].msg.contains("cannot open") && e[0].file.is_none() && e[0].pos.line == 1, "{}", e[0]);
    // only at the top level
    let (_, r) = include_compile(
        "nested",
        &[("main.lz80n", "function f()\n    include \"x.lz80n\"\nend\n"), ("x.lz80n", "print(1)\n")],
    );
    assert!(r.unwrap_err()[0].msg.contains("top level"));
    // a syntax error in an included file
    let (_, r) = include_compile("syntax", &[("main.lz80n", "include \"s.lz80n\"\n"), ("s.lz80n", "print(1\n")]);
    let e = r.unwrap_err();
    assert!(e[0].file.as_deref().unwrap().ends_with("s.lz80n"));
}

#[test]
fn include_assets_relative_to_their_file() {
    let png = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../examples/assets/badge.png");
    let dir = std::env::temp_dir().join("lz80nc_inc_asset_src");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("gfx/pics")).unwrap();
    std::fs::copy(&png, dir.join("gfx/pics/badge.png")).unwrap();
    std::fs::write(dir.join("gfx/pictures.lz80n"), "asset badge = image(\"pics/badge.png\")\n").unwrap();
    std::fs::write(dir.join("main.lz80n"), "include \"gfx/pictures.lz80n\"\nlayer2_visible(true)\ndraw_image(badge, 10, 10)\n").unwrap();
    let main = dir.join("main.lz80n");
    let src = std::fs::read_to_string(&main).unwrap();
    let r = crate::compile_main(&src, Some(&main), "t.nex", true, &dir, false);
    assert!(r.is_ok(), "{:?}", r.err().map(|e| e.iter().map(|d| d.to_string()).collect::<Vec<_>>()));
}

#[test]
fn run_recursion() {
    expect(
        "rec_basic",
        "function fact(word n) -> word
    if n <= 1 then return 1 end
    return n * fact(n - 1)
end
function fib(byte n) -> word
    if n < 2 then return n end
    return fib(n - 1) + fib(n - 2)
end
-- the arguments read the caller's parameters, crossed over
function gcd(word a, word b) -> word
    if b == 0 then return a end
    return gcd(b, a % b)
end
-- mutual recursion
function is_even(byte n) -> bool
    if n == 0 then return true end
    return is_odd(n - 1)
end
function is_odd(byte n) -> bool
    if n == 0 then return false end
    return is_even(n - 1)
end
-- locals and a local array survive the inner calls
function sum_digits(word n) -> byte
    byte buf[6]
    byte d = byte(n % 10)
    buf[3] = d
    if n < 10 then return d end
    byte rest = sum_digits(n / 10)
    return buf[3] + rest
end
print(fact(8), fib(15), gcd(1071, 462))
print(is_even(10), is_odd(7), is_even(9))
print(sum_digits(59876))
",
        "40320 610 21\ntrue true false\n35\n",
    );
}

#[test]
fn run_recursion_methods_strings_and_ordinary_calls() {
    expect(
        "rec_more",
        "class Node
    byte value
    function count(byte n) -> byte
        if n == 0 then return self.value end
        return self.value + self.count(n - 1)
    end
end
Node a
a.value = 3
-- a string result built recursively
function stars(byte n) -> string
    if n == 0 then return \"\" end
    return \"*\" .. stars(n - 1)
end
-- Towers of Hanoi: moves counted in a global
word moves = 0
function hanoi(byte n, byte from, byte to, byte via)
    if n == 0 then return end
    hanoi(n - 1, from, via, to)
    moves += 1
    hanoi(n - 1, via, to, from)
end
hanoi(10, 1, 3, 2)
print(a.count(4), stars(5), moves)
",
        "15 ***** 1023\n",
    );
    // a non-recursive call gets no save/restore code
    let asm = crate::compile_source(
        "function f(byte x) -> byte\n return x + 1\nend\nfunction g() -> byte\n return f(1)\nend\nprint(g())",
        "t.nex",
    )
    .unwrap();
    assert!(!asm.contains("recursive call") && !asm.contains("rt_stack_overflow"));
}

#[test]
fn recursion_stack_overflow_is_caught() {
    let src = "function down(word n) -> word\n    byte pad[40]\n    pad[0] = 1\n    return down(n + 1) + 1\nend\nprint(down(0))\n";
    let Some((nex, syms)) = build("rec_overflow", src) else { return };
    let mut cpu = load_nex(&nex).unwrap();
    let handler = syms["rt_stack_overflow"];
    for _ in 0..5_000_000u64 {
        if cpu.pc == handler {
            return;
        }
        cpu.tick().unwrap();
    }
    panic!("the stack overflow handler was not reached");
}

#[test]
fn run_long() {
    expect(
        "long_basic",
        "long a = 100000
long b = -250000
long big = 2147483647
print(a, b, a + b, a - b)
print(a * 3, a * -7, 123456 * 789)
print(b / 7, b % 7, 1000000000 / 3)
print(big, -big - 1, big + 1)
word w = 60000
byte k = 200
long c = w * 1000 + k        -- word and byte widen to long
print(c, long(w) * 30)
print(a << 4, b >> 3, a & $FF00, a | 1)
print(a ~ -1, ~a)
print(a > b, a < b, a == 100000, b ~= -250000, a >= 100000, b <= -250001)
print(abs(b), min(a, b), max(a, b), clamp(5000000, 0, 999999))
print(word(a), byte(a), sword(b), long(-5))
-- a long array, a long field, a long parameter and result
long tab[] = {1, 70000, -3, 4000000000 - 4000000000}
struct Acc
    long total
    byte n
end
Acc acc
function add(Acc x, long v) -> long
    x.total += v
    x.n += 1
    return x.total
end
for i = 0, 3 do
    add(acc, tab[i])
end
print(acc.total, acc.n, \"total: \" .. str(acc.total * 2))
long i = 0
long sum = 0
while i < 100000 do
    sum += i
    i += 1000
end
print(sum)
",
        "100000 -250000 -150000 350000\n300000 -700000 97406784\n-35714 -2 333333333\n2147483647 -2147483648 -2147483648\n60000200 1800000\n1600000 -31250 34304 100001\n-100001 -100001\ntrue false true false true false\n250000 -250000 100000 999999\n34464 160 12144 -5\n69998 4 total: 139996\n4950000\n",
    );
}

#[test]
fn run_fixed16() {
    expect(
        "fixed16_basic",
        "fixed16 a = 1000.5
fixed16 b = -2.25
fixed16 tiny = 0.0001
print(a, b, a + b, a - b)
print(a * b, a / b)
print(a * 3, a / 4, b * -2, fixed16(7), fixed16(-300))
fixed f = 1.5
fixed16 g = f                  -- fixed widens to fixed16
print(g, g * g, g / 3, fixed(a / 100), long(a), word(a), sword(b))
print(a > b, b < -2, a == 1000.5, tiny > 0)
fixed16 pi = 3.14159
fixed16 r = 12.5
print(pi * r * r)
fixed16 x = 0
for k = 1, 10 do
    x += 0.1
end
print(x, abs(b), -a, min(a, b), max(a, b))
fixed16 v[] = {0.5, -1.25, 2}
print(v[0] + v[1] + v[2])
",
        "1000.5 -2.25 998.25 1002.75
-2251.125 -444.6666\n3001.5 250.125 4.5 7 -300\n1.5 2.25 0.5 10 1000 1000 -3\ntrue true true true\n490.8727\n1 2.25 -1000.5 -2.25 1000.5\n1.25\n",
    );
}

#[test]
fn long_errors() {
    assert!(err("long a = 5\nword w = a").contains("narrow"));
    assert!(err("fixed16 a = 1.5\nlong l = a").contains("long(x)"));
    assert!(err("word w = 5\nfixed16 f = w").contains("fixed16(x)"));
    assert!(err("fixed16 f = 1.5\nfixed16 g = f & 1").contains("bitwise"));
    assert!(err("long a = 5\nlong b = a / 0").contains("division by zero"));
    assert!(err("long a = 5000000000").contains("invalid number"));
    assert!(err("for i = 0, 100000 do\nend").contains("`while`"));
    assert!(err("far long x[10]").contains("not supported"));
    assert!(err("fixed f = 200.5").contains("does not fit"));
}


#[test]
fn run_struct_values() {
    expect(
        "struct_values",
        "struct Point
    sword x
    sword y
end
class Ship
    Point pos
    byte hp = 3
    string name
    function init(sword x, sword y)
        self.pos = Point(x, y)
        self.name = \"ship\"
    end
    function hit() -> byte
        self.hp -= 1
        return self.hp
    end
    function describe() -> string
        return self.name .. \" \" .. str(self.pos.x) .. \",\" .. str(self.pos.y) .. \" hp\" .. str(self.hp)
    end
end
class Boss extends Ship
    byte shield = 2
    function init(sword x, sword y)
        super.init(x, y)
        self.name = \"boss\"
        self.hp = 9
    end
    function hit() -> byte
        if self.shield > 0 then
            self.shield -= 1
            return self.hp
        end
        return super.hit()
    end
end
function add(Point a, Point b) -> Point
    return Point(a.x + b.x, a.y + b.y)
end
function mid(Point a, Point b) -> Point
    Point m = add(a, b)
    m.x /= 2
    m.y /= 2
    return m
end
function show(Ship s)
    print(s.describe())
end
Point p = Point(3, -4)
Point q = {10, 20}
Point r = add(p, q)
print(r.x, r.y)
r = mid(Point(0, 0), {8, 6})
print(r.x, r.y)
var z = add(r, r)
print(z.x, z.y)
p = Point(p.y, p.x)
print(p.x, p.y)
Point pts[] = {{1, 2}, {3, 4}, {5}}
print(pts[0].x, pts[1].y, pts[2].x, pts[2].y)
Ship s = Ship(1, 2)
Boss b = Boss(7, 8)
print(s.describe())
print(b.describe(), b.shield)
print(b.hit(), b.hit(), b.hit(), s.hit())
show(b)
Ship copy = b
print(copy.describe())
Ship fleet[] = {{{1, 1}, 5, \"a\"}, {{2, 2}}}
print(fleet[0].describe(), fleet[1].hp, fleet[1].name == \"\")
function local_test()
    Point a = {100, 200}
    Point c = Point(1)
    print(a.x + a.y, c.x, c.y)
    a.x = 0
end
local_test()
local_test()
",
        "13 16\n4 3\n8 6\n-4 3\n1 4 5 0\nship 1,2 hp3\nboss 7,8 hp9 2\n9 9 8 2\nboss 7,8 hp8\nboss 7,8 hp8\na 1,1 hp5 3 true\n300 1 0\n300 1 0\n",
    );
}

#[test]
fn struct_value_errors() {
    assert!(err("struct P\n byte x\nend\nbyte n = P(1)").contains("makes a `P`"));
    assert!(err("struct P\n byte x\nend\nP p = {1, 2}").contains("2 values"));
    assert!(err("struct P\n byte x\nend\nstruct Q\n byte x\nend\nQ q\nP p = q").contains("not a `P`"));
    assert!(err("class A extends B\nend").contains("unknown parent"));
    assert!(err("class A\n function f()\n  super.f()\n end\nend").contains("`super`"));
    assert!(err("struct P\n byte x\nend\nP p = P(1, 2)").contains("has 1 fields"));
}

#[test]
fn run_struct_lists_at_run_time() {
    expect(
        "struct_lists",
        "struct V
    sword x
    sword y
end
struct Pix
    V at
    byte c
end
V v = {3, 4}
v = {v.y, v.x}
print(v.x, v.y)
sword k = 7
V w = {k, k * 2}
Pix p = {{1, 2}, rgb(7, 0, 0)}
Pix q = {w, rgb(0, 7, 0)}
print(w.x, w.y, p.at.y, p.c, q.at.y, q.c)
",
        "4 3\n7 14 2 224 14 28\n",
    );
}

#[test]
fn run_struct_var_and_explicit_method() {
    expect(
        "struct_var",
        "struct Vec
    sword x
    sword y
end
function add(Vec p, Vec q) -> Vec
    return Vec(p.x + q.x, p.y + q.y)
end
class A
    byte n = 1
    function who() -> byte
        return self.n
    end
end
class B extends A
    function who() -> byte
        return 100 + A.who(self)
    end
end
var d = add({1, 2}, {3, 4})
B b
print(d.x, d.y, b.who(), A.who(b))
",
        "4 6 101 1\n",
    );
    assert!(err("struct V\n byte x\nend\nfunction f() -> V\n return {1}\nend\nbyte k = f().x").contains("in a variable first"));
}

#[test]
fn run_layer2_hires() {
    expect(
        "l2_hires",
        "layer2_mode(L2_320)
hline(250, 10, 20, 7)
print(point(249, 10), point(250, 10), point(256, 10), point(269, 10), point(270, 10))
hline(300, 11, 100, 8)
print(point(299, 11), point(300, 11), point(319, 11), point(320, 11))
fill_circle(224, 110, 36, 5)
print(point(224, 110), point(190, 110), point(258, 110), point(224, 80))
fill_circle(288, 110, 36, 6)
print(point(288, 110), point(300, 120))
plot(300, 255, 9)
print(point(300, 255), layer2_width(), layer2_height())
layer2_mode(L2_640)
layer2_clear(3)
plot(639, 255, 12)
plot(638, 255, 21)
hline(600, 3, 50, 9)
print(point(0, 0), point(639, 255), point(638, 255), point(599, 3), point(600, 3), point(639, 3))
print(layer2_width(), layer2_height())
layer2_mode(L2_256)
print(layer2_width(), layer2_height(), point(0, 192))
palette_select(PAL_LAYER2, true)
palette_select(PAL_SPRITES, true)
palette(PAL_LAYER2_2, 1, 2)
print(nextreg[0x43] & 0x0E, nextreg[0x43] >> 4)
palette_select(PAL_LAYER2, false)
print(nextreg[0x43] & 0x0E)
",
        "0 7 7 7 0
0 8 8 0
5 5 5 5
6 6
9 320 256
3 12 5 3 9 9
640 256
256 192 0
12 5
8
",
    );
}

/// A main program (no functions at all) far larger than the resident area:
/// its big statements become hidden functions, which are banked.
#[test]
fn run_large_main_program() {
    let (nblock, nline) = (60u16, 60u16);
    let mut src = String::from("word s = 1\nbyte pass = 0\nwhile true do\n    pass += 1\n    if pass > 2 then break end\n");
    for b in 0..nblock {
        src += &format!("    if s ~= {} or pass > 0 then\n", 70000 % 65536 + b as u32);
        for j in 0..nline {
            src += &format!("        s = s * 3 + {}\n", b * 7 + j);
        }
        src += "    end\n";
    }
    src += "end\nprint(s, pass)\n";
    let mut v: u16 = 1;
    for _ in 0..2 {
        for b in 0..nblock {
            for j in 0..nline {
                v = v.wrapping_mul(3).wrapping_add(b * 7 + j);
            }
        }
    }
    let base = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../examples");
    let asm = crate::compile_with(&src, "t.nex", true, &base).unwrap();
    let pages = asm.matches("    MMU 2 e,").count();
    assert!(pages >= 2, "expected code pages, got {pages}");
    assert!(asm.contains("mp_1:"), "parts of the main program moved out");
    expect("r_big_main", &src, &format!("{v} 3\n"));
}

/// A .wav file in a temp folder, for `asset` declarations in tests.
fn temp_wav(name: &str, rate: u32, samples: &[u8]) -> String {
    let dir = std::env::temp_dir().join("lz80nc_wav");
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join(format!("{name}.wav"));
    std::fs::write(&p, crate::assets::encode_wav(rate, samples)).unwrap();
    p.display().to_string().replace('\\', "/")
}

#[test]
fn run_sample_playback() {
    // 5000 bytes: more than the 4K ring buffer, so it is refilled
    let s: Vec<u8> = (0..5000u32).map(|i| (i * 7 % 251) as u8).collect();
    let path = temp_wav("ramp", 15625, &s);
    let src = format!(
        "asset boom = \"{path}\"
layer2_visible(true)
sample_play(boom)
print(sample_playing())
word n = 0
word t0 = frames()
while sample_playing() do
    layer2_clear(byte(n))      -- the DMA is busy: done by the CPU
    vsync()
    n += 1
end
word t = frames() - t0
print(t > 15, t < 40, point(10, 10) == byte(n - 1))
"
    );
    let Some((out, cpu)) = run_with("smp_play", &src, |_| {}) else { return };
    assert_eq!(out, "true\ntrue true true\n");
    assert!(cpu.dac.len() >= 5000 + 100, "{} bytes reached the DAC", cpu.dac.len());
    assert_eq!(&cpu.dac[..5000], &s[..], "the sample, in order");
    assert!(cpu.dac[5000..5100].iter().all(|&b| b == 0x80), "then silence");
    assert_eq!(cpu.nextreg[8] & 8, 8, "DACs enabled");
}

#[test]
fn run_sample_loop_and_stop() {
    let s: Vec<u8> = (0..300u32).map(|i| (i % 200 + 20) as u8).collect();
    let path = temp_wav("short", 8000, &s);
    let src = format!(
        "asset hum = \"{path}\"
sample_loop(hum)
for i = 1, 20 do vsync() end
print(sample_playing())
sample_stop()
print(sample_playing())
"
    );
    let Some((out, cpu)) = run_with("smp_loop", &src, |_| {}) else { return };
    assert_eq!(out, "true\nfalse\n");
    // 8 kHz for 20 frames: ~3200 bytes, the 300-byte sample over and over
    assert!(cpu.dac.len() > 2500, "{} bytes", cpu.dac.len());
    for (i, &b) in cpu.dac.iter().take(2400).enumerate() {
        assert_eq!(b, s[i % 300], "byte {i}");
    }
    assert!(err("asset x = \"ships.png\"\nsample_play(x)").contains("not a sample"));
}

fn tune_path() -> String {
    format!("{}/../examples/assets/tune.pt3", env!("CARGO_MANIFEST_DIR")).replace('\\', "/")
}

#[test]
fn pt3_render() {
    let d = std::fs::read(tune_path()).unwrap();
    let song = crate::pt3::render(&d).unwrap();
    // 5 positions x 32 lines x 4 frames, looping to position 1
    assert_eq!(song.frames.len(), 5 * 32 * 4);
    assert_eq!(song.loop_frame, 32 * 4);
    let f0 = song.frames[0];
    // channel A silent in the intro; B plays A-3 (note 33) with the minor
    // ornament: 0, 0, 3, 3 ... semitones
    assert_eq!(f0.regs[8], 0);
    let tone = |f: &crate::pt3::Frame, c: usize| f.regs[c * 2] as u16 | (f.regs[c * 2 + 1] as u16) << 8;
    assert_eq!(tone(&f0, 1), 0x01ce);
    assert_eq!(tone(&song.frames[2], 1), 0x0184); // + 3 semitones (C-4)
    // the lead starts with E-5 (note 52) at the loop
    let fl = song.frames[song.loop_frame];
    assert_eq!(tone(&fl, 0), 0x009a);
    assert!(fl.regs[8] > 0 && fl.regs[8] < 16);
    // the kick: noise on, then off; the snare: tone off on channel C
    assert_eq!(f0.regs[7] & 0x24, 0x00);
    assert!(song.frames[16..20].iter().any(|f| f.regs[7] & 4 != 0), "snare: no tone on C");
    // the buzzer bass in pattern 2: R13 written, envelope bit on channel C
    let f = song.frames.iter().position(|f| f.env).expect("envelope written");
    assert_eq!(song.frames[f].regs[13], 10);
    assert_eq!(song.frames[f].regs[10] & 16, 16);
    assert_eq!(song.frames[f].regs[11], 24);
    // the portamento in pattern 2 line 27: the tone moves between the notes
    let start = (2 * 32 + 27) * 4;
    let t: Vec<u16> = (start..start + 12).map(|i| tone(&song.frames[i], 0)).collect();
    assert!(t.windows(2).any(|w| w[0] != w[1]), "{t:?}");
    assert!(t[0] > t[11] && t[11] >= 0x0082, "{t:?}");

    let (bytes, loop_off) = crate::pt3::encode(&song);
    assert_eq!(&bytes[bytes.len() - 2..], &[0, 0x80]);
    assert_eq!(bytes[loop_off], 0xFF);
    assert_eq!(bytes[loop_off + 1] & 0x1F, 0x1F);
    assert!(crate::pt3::render(b"not a module").is_err());
}

#[test]
fn run_music_player() {
    let d = std::fs::read(tune_path()).unwrap();
    let song = crate::pt3::render(&d).unwrap();
    let src = format!(
        "asset tune = \"{}\"
music_play(tune, 1)
for i = 1, 150 do vsync() end
print(music_playing())
",
        tune_path()
    );
    let Some((out, cpu)) = run_with("mus_play", &src, |_| {}) else { return };
    assert_eq!(out, "true\n");
    // the chip holds one of the rendered frames from about frame 200
    let ay = cpu.ay[1];
    let hit = (140..160).find(|&k| song.frames[k].regs[..13] == ay[..13]);
    assert!(hit.is_some(), "AY 1 = {:?}", &ay[..14]);
    assert_eq!(cpu.ay[0][8], 0, "chip 0 untouched");

    // played once: silent at the end
    let src = format!(
        "asset tune = \"{}\"
cpu_speed(0)          -- 3.5 MHz: fewer emulated instructions
music_once(tune)
word t = frames()
while music_playing() do vsync() end
print(frames() - t)
",
        tune_path()
    );
    let Some((out, cpu)) = run_with("mus_once", &src, |_| {}) else { return };
    let n: usize = out.trim().parse().unwrap();
    assert!((640..650).contains(&n), "{n} frames");
    assert_eq!(&cpu.ay[0][8..11], &[0, 0, 0]);
    assert_eq!(cpu.ay[0][7] & 0x3F, 0x3F);
    assert!(err("asset x = \"ships.png\"\nmusic_play(x)").contains("not music"));
}

/// Where does a program spend its time? Runs PROFILE (an example name or a
/// .lz80n path) in the emulator for FRAMES frames (default 300, after 20
/// frames of start-up) and prints the T-states per routine: the routine is
/// the nearest function (`f_`), runtime routine (`rt_`), outlined
/// main-program chunk (`mp_`), the main program (`__start`) or the frame
/// interrupt (`__isr`) at or below the PC. `(vsync)` is time spent halted,
/// waiting for the next frame.
///
/// `PROFILE=shooter cargo test --release profile -- --ignored --nocapture`
#[test]
#[ignore]
fn profile() {
    let name = std::env::var("PROFILE").expect("PROFILE=example or file.lz80n");
    let frames: u32 = std::env::var("FRAMES").ok().and_then(|f| f.parse().ok()).unwrap_or(300);
    let path = if name.ends_with(".lz80n") {
        PathBuf::from(&name)
    } else {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("../examples/{name}.lz80n"))
    };
    let src = std::fs::read_to_string(&path).unwrap();
    let (nex, syms) = build("profile", &src).unwrap();
    let mut labels: Vec<(u16, &str)> = syms
        .iter()
        .filter(|(k, _)| {
            !k.contains('.')
                && (["f_", "rt_", "mp_"].iter().any(|p| k.starts_with(p))
                    || ["__start", "__isr", "__main_end"].contains(&k.as_str()))
        })
        .map(|(k, v)| (*v, k.as_str()))
        .collect();
    labels.sort();
    let mut cpu = load_nex(&nex).unwrap();
    while cpu.frame_count < 20 {
        cpu.tick().unwrap();
    }
    let mut time: HashMap<&str, u64> = HashMap::new();
    let t0 = cpu.t_states;
    while cpu.frame_count < 20 + frames {
        let (pc, t, halted) = (cpu.pc, cpu.t_states, cpu.halted);
        cpu.tick().unwrap();
        let i = labels.partition_point(|&(a, _)| a <= pc);
        let routine = if halted { "(vsync)" } else if i == 0 { "(?)" } else { labels[i - 1].1 };
        *time.entry(routine).or_default() += cpu.t_states - t;
    }
    let total = cpu.t_states - t0;
    let mut rows: Vec<_> = time.into_iter().collect();
    rows.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
    println!("{name}: {frames} frames, {} T per frame", total / frames as u64);
    for (routine, t) in rows.iter().take(25) {
        println!("{:>6.2}% {:>9} T/frame  {routine}", *t as f64 * 100.0 / total as f64, t / frames as u64);
    }
}

/// T-states between calls of `bench_start()` and `bench_stop(n)` in the
/// program named by BENCH (run with --ignored --nocapture).
#[test]
#[ignore]
fn bench() {
    let path = std::env::var("BENCH").expect("BENCH=file.lz80n");
    let src = std::fs::read_to_string(&path).unwrap();
    let (nex, syms) = build("bench", &src).unwrap();
    let mut cpu = load_nex(&nex).unwrap();
    let (start, stop, end) = (syms["f_bench_start"], syms["f_bench_stop"], syms["__main_end"]);
    let mut t0 = 0;
    for _ in 0..2_000_000_000u64 {
        if cpu.pc == end {
            return;
        }
        if cpu.pc == start {
            t0 = cpu.t_states;
        } else if cpu.pc == stop {
            println!("BENCH {:>3} {:>10}", cpu.a, cpu.t_states - t0);
        }
        cpu.tick().unwrap();
    }
    panic!("did not finish");
}

#[test]
fn run_branches_match_bool_values() {
    // every condition as a jump (if) and as a value (bool v = ...) must agree
    let conds = [
        "x > 100 or not (x < 50 and x ~= 7)",
        "x > 254",
        "x <= 3",
        "not (x == 0)",
        "s < 0",
        "s >= 0",
        "s > -1",
        "s <= 126",
        "s > 126 or s < -127",
        "w == 0",
        "w ~= 0",
        "w > 65000",
        "w <= 1200",
        "sw < 0",
        "sw >= 0 and x ~= 3 or s < -100",
        "not (sw > -2) and not (w == 300)",
    ];
    let mut src = String::from("word bad = 0\nfor i = 0, 255 do\n    byte x = byte(i)\n    sbyte s = sbyte(x)\n    word w = word(x) * 300\n    sword sw = sword(w)\n");
    for (k, c) in conds.iter().enumerate() {
        src.push_str(&format!(
            "    bool v{k} = {c}\n    bool j{k} = false\n    if {c} then j{k} = true end\n    if v{k} ~= j{k} then bad += 1 end\n"
        ));
    }
    src.push_str("end\nword n = 0\nwhile n < 10 or n == 12 do n += 1 end\nprint(bad, n)\n");
    expect("r_branches", &src, "0 10\n");
}

#[test]
fn run_update_in_place() {
    // t op= x on struct array fields (address once) must match plain variables
    let src = r#"
struct T
    byte b
    sbyte s
    word w
    sword sw
    fixed f
end
T t[4]
byte b = 0
sbyte s = 0
word w = 0
sword sw = 0
fixed f = 0.0
word bad = 0
byte k = 2
for i = 0, 40 do
    byte v = byte(i * 37)
    sbyte sv = sbyte(v)
    t[k].b += v       b += v
    t[k].b -= 3       b -= 3
    t[k].b += 1       b += 1
    t[k].b -= 255     b -= 255
    t[k].b &= 0xF7    b &= 0xF7
    t[k].b |= v       b |= v
    t[k].s += sv      s += sv
    t[k].s -= 1       s -= 1
    t[k].w += v       w += v
    t[k].w += 1       w += 1
    t[k].w -= 700     w -= 700
    t[k].w = t[k].w ~ 0x0F0F   w = w ~ 0x0F0F
    t[k].w -= word(v) * 3   w -= word(v) * 3
    t[k].w += sv      w += sv
    t[k].sw += sv     sw += sv
    t[k].sw -= 1      sw -= 1
    t[k].sw -= sw / 4
    sw -= sw / 4
    t[k].f += 1.25    f += 1.25
    t[k].f -= f / 8.0
    f -= f / 8.0
    if t[k].b ~= b or t[k].s ~= s or t[k].w ~= w or t[k].sw ~= sw or t[k].f ~= f then bad += 1 end
end
print(bad, t[1].w, t[3].b)
"#;
    expect("r_inplace", src, "0 0 0\n");
}

#[test]
fn run_word_byte_loads() {
    let src = r#"
struct Q
    byte pad
    word w
    sword s
end
Q q[3]
word g = 0x1234
sword n = -2
q[2].w = 0xABCD
q[2].s = -300
word a[4] = {1, 0x0201, 0xFF80, 4}
byte i = 2
print(byte(g), byte(g >> 8), byte(n), byte(n >> 8))
print(byte(q[i].w), byte(q[i].w >> 8), byte(q[i].s), byte(q[i].s >> 8))
print(byte(a[i]), byte(a[i] >> 8), sbyte(a[i]))
"#;
    expect("r_wordbyte", src, "52 18 254 255\n205 171 212 254\n128 255 -128\n");
}

#[test]
fn run_field_by_field() {
    let src = r#"
struct M
    word x
    sword y
    byte bx
    sbyte dx
    word dw
    fixed f
    fixed df
end
M m[3]
byte j = 1
m[j].x = 1000  m[j].y = -5  m[j].bx = 250  m[j].dx = -3  m[j].dw = 0x0F0F
m[j].f = 1.5  m[j].df = 0.25
m[j].x += m[j].dx
m[j].y -= m[j].dx
m[j].bx += m[j].dx
m[j].dw = m[j].dw ~ m[j].x
m[j].dw |= m[j].bx
m[j].x &= m[j].dw
m[j].f -= m[j].df
m[j].dx = -m[j].dx
m[j].y = -m[j].y
print(m[j].x, m[j].y, m[j].bx, m[j].dw, m[j].f, m[j].dx)
print(m[0].x, m[2].y)
"#;
    // x = 997; y = -2; bx = 247; dw = $F0F ^ 997 = $CEA, | 247 = $CFF (3327);
    // x = 997 & 3327 = 229; f = 1.25; dx = 3; y = 2
    expect("r_fieldfield", src, "229 2 247 3327 1.25 3\n0 0\n");
}

#[test]
fn run_sound_loop_flat_volume() {
    let src = r#"
play_loop(2, "v9 o5 l3 d- <b")
while true do vsync() end
"#;
    let shots = sound_frames("r_snd_loop", src, 24);
    if shots.is_empty() {
        return;
    }
    let period = |s: &[[u8; 16]; 3]| s[0][4] as u16 | (s[0][5] as u16) << 8;
    let p = |n: f64| (1_750_000.0 / (16.0 * 440.0 * 2f64.powf((n - 57.0) / 12.0))).round() as u16;
    let (db5, b4) = (p(61.0), p(59.0));
    let seq: Vec<(u16, u8)> = shots.iter().map(|s| (period(s), s[0][10])).collect();
    let first = seq.iter().position(|&(q, v)| q == db5 && v == 9).expect("d-5 at volume 9");
    // d-5 3 frames (last silent), b4 3 frames, then again from the start
    assert_eq!(seq[first + 1], (db5, 9));
    assert_eq!(seq[first + 2].1, 0);
    assert_eq!(seq[first + 3], (b4, 9));
    // the loop restarts in octave 4 (after `<`) only if `o5` is read again: it is
    assert_eq!(seq[first + 6], (db5, 9), "{seq:?}");
    assert_eq!(seq[first + 9], (b4, 9));
}

#[test]
#[ignore]
fn bench_sound_tick() {
    let src = "play_loop(0, \"o4 l2 cdefgab\")\nplay_loop(1, \"o3 l3 cegc\")\nplay_loop(2, \"o5 l1 c\")\nfor j = 1, 20 do\nfor i = 1, 30000 do end\nend\n";
    let (nex, syms) = build("bench_snd", src).unwrap();
    let mut cpu = load_nex(&nex).unwrap();
    let (tick, end) = (syms["f_sound_tick"], syms["__main_end"]);
    let (mut inside, mut t0, mut sp0, mut total, mut calls) = (false, 0, 0, 0u64, 0);
    let mut hist: HashMap<u16, u64> = HashMap::new();
    while cpu.pc != end {
        if !inside && cpu.pc == tick {
            inside = true;
            t0 = cpu.t_states;
            sp0 = cpu.sp;
            calls += 1;
        }
        let (pc, t1) = (cpu.pc, cpu.t_states);
        cpu.tick().unwrap();
        if inside {
            *hist.entry(pc).or_insert(0u64) += cpu.t_states - t1;
        }
        if inside && cpu.sp > sp0 {
            inside = false;
            total += cpu.t_states - t0;
        }
    }
    println!("SOUND {calls} calls, {} T per call", total / calls.max(1));
    let mut v: Vec<_> = hist.into_iter().collect();
    v.sort_by_key(|x| std::cmp::Reverse(x.1));
    let mut names: Vec<(u16, &String)> = syms.iter().map(|(k, v)| (*v, k)).collect();
    names.sort();
    for (pc, t) in v.iter().take(25) {
        let n = names.iter().rev().find(|(a, _)| a <= pc).map(|(a, n)| format!("{n}+{}", pc - a)).unwrap_or_default();
        println!("  {pc:04X} {t:>8} {n}");
    }
}

#[test]
fn run_print_number_edges() {
    expect(
        "r_numedges",
        "word a[9] = {0, 9, 10, 99, 100, 1000, 10000, 60009, 65535}\nfor i = 0, 8 do write(a[i], \" \") end\nprint()\nsword s = -32768\nprint(s, sword(-1), sword(-10), str(word(40000)))",
        "0 9 10 99 100 1000 10000 60009 65535 \n-32768 -1 -10 40000\n",
    );
}

#[test]
fn run_sqrt16_all_values() {
    // floor(sqrt(w)) for every 16-bit w: s*s <= w < (s+1)*(s+1)
    let src = "word bad = 0\nword w = 0\nwhile true do\n    long s = long(sqrt(w))\n    long v = long(w)\n    if s * s > v or (s + 1) * (s + 1) <= v then bad += 1 end\n    if w == 65535 then break end\n    w += 1\nend\nprint(bad, sqrt(word(65535)), sqrt(word(0)), sqrt(word(48)), sqrt(word(49)))\n";
    expect("r_sqrt16", src, "0 255 0 6 7\n");
}

#[test]
fn run_long_add_constant() {
    expect(
        "r_longk",
        "long x = 65535\nx += 1\nprint(x)\nx -= 65537\nprint(x)\nx += 65536\nprint(x)\nx = x - 0\nx = x + 2147418112\nprint(x)\nfixed16 f = 1.5\nf += 2.75\nprint(f)\nf -= 10\nprint(f)",
        "65536\n-1\n65535\n2147483647\n4.25\n-5.75\n",
    );
}

/// The old LZ80N line, for comparing the assembly version pixel by pixel.
const LINE_REF: &str = r#"
function line_ref(word x0, byte y0, word x1, byte y1, byte c)
    sword dx = x1 - x0
    sword dy = y1 - y0
    sbyte sx = 1
    sbyte sy = 1
    if dx < 0 then
        dx = -dx
        sx = -1
    end
    if dy < 0 then
        dy = -dy
        sy = -1
    end
    sword err = dx - dy
    while true do
        plot(x0, y0, c)
        if x0 == x1 and y0 == y1 then break end
        sword e2 = err + err
        if e2 > -dy then
            err -= dy
            x0 += sx
        end
        if e2 < dx then
            err += dx
            y0 += sy
        end
    end
end
"#;

#[test]
fn run_line_matches_reference() {
    let src = format!(
        "{LINE_REF}
word bad = 0
function check(word x0, byte y0, word x1, byte y1, word w, byte h)
    layer2_clear(0)
    line(x0, y0, x1, y1, 2)
    line_ref(x0, y0, x1, y1, 1)       -- 2 left: drawn only by line
    line(x0, y0, x1, y1, 3)           -- 1 left: drawn only by line_ref
    for y = 0, h do
        for x = 0, w - 1 do
            byte p = point(x, byte(y))
            if p == 1 or p == 2 then bad += 1 end
        end
    end
end
layer2_visible(true)
check(10, 10, 200, 40, 256, 191)
check(200, 40, 10, 10, 256, 191)
check(30, 180, 35, 0, 256, 191)
check(250, 5, 290, 150, 256, 191)
check(0, 0, 255, 191, 256, 191)
check(100, 100, 100, 100, 256, 191)
check(120, 50, 20, 51, 256, 191)
check(255, 191, 0, 0, 256, 191)
check(5, 190, 40, 2, 256, 191)
layer2_mode(L2_320)
check(5, 250, 319, 3, 320, 255)
check(300, 10, 20, 200, 320, 255)
print(bad)
"
    );
    expect("r_line_ref", &src, "0\n");
}

/// The stepped half widths (`l2_ell_next`) equal the square-root formula
/// (`ref_halfw`) on every row, for small radii exhaustively and for a
/// spread of radii up to 255.
#[test]
fn run_ellipse_rows_match_reference() {
    let reference = include_str!("../tests/fixtures/shapes_ref.lz80n");
    let src = format!(
        "{reference}
word bad = 0
word rows = 0
function check(byte rx, byte ry)
    l2_ell_start(0, 0, rx, ry)
    for dy = 0, ry do
        if l2_ell_next() ~= ref_halfw(rx, ry, dy) then bad += 1 end
        rows += 1
    end
end
for rx = 0, 24 do
    for ry = 0, 24 do check(rx, ry) end
end
byte big[] = {{1, 2, 3, 7, 31, 32, 60, 99, 127, 128, 200, 254, 255}}
for i = 0, 12 do
    for j = 0, 12 do check(big[i], big[j]) end
end
print(bad, rows)
"
    );
    expect("r_ellipse_rows", &src, "0 23881\n");
}

#[test]
fn run_shapes_match_reference() {
    let reference = include_str!("../tests/fixtures/shapes_ref.lz80n");
    let src = format!(
        "{reference}
word bad = 0
function count(word w, byte h)
    for y = 0, h do
        for x = 0, w - 1 do
            byte p = point(x, byte(y))
            if p == 1 or p == 2 then bad += 1 end
        end
    end
    layer2_clear(0)
end
function tri(sword a, sword b, sword c, sword d, sword e, sword f, word w, byte h)
    fill_triangle(a, b, c, d, e, f, 2)
    fill_triangle_ref(a, b, c, d, e, f, 1)
    fill_triangle(a, b, c, d, e, f, 3)
    count(w, h)
end
function ell(sword x, sword y, byte rx, byte ry, word w, byte h)
    ellipse(x, y, rx, ry, 2)
    ellipse_ref(x, y, rx, ry, 1)
    ellipse(x, y, rx, ry, 3)
    count(w, h)
    fill_ellipse(x, y, rx, ry, 2)
    fill_ellipse_ref(x, y, rx, ry, 1)
    fill_ellipse(x, y, rx, ry, 3)
    count(w, h)
end
layer2_visible(true)
tri(10, 10, 200, 60, 50, 180, 256, 191)
tri(128, 5, 128, 5, 128, 5, 256, 191)
tri(0, 100, 255, 100, 128, 100, 256, 191)
tri(-40, -30, 300, 90, 20, 250, 256, 191)
tri(250, 0, 3, 7, 140, 190, 256, 191)
tri(5, 5, 6, 180, 7, 90, 256, 191)
ell(128, 96, 60, 30, 256, 191)
ell(20, 20, 40, 9, 256, 191)
ell(200, 150, 3, 70, 256, 191)
ell(100, 100, 0, 0, 256, 191)
layer2_mode(L2_320)
tri(-10, 255, 330, 10, 160, -5, 320, 255)
ell(300, 200, 90, 80, 320, 255)
print(bad)
"
    );
    expect("r_shapes_ref", &src, "0\n");
}

/// Ellipses that lie on the screen take the unclipped paths (direct writes
/// in 256x192, rt_hline in 320x256); they must match the reference too.
#[test]
fn run_ellipses_on_screen_match_reference() {
    let reference = include_str!("../tests/fixtures/shapes_ref.lz80n");
    let src = format!(
        "{reference}
word bad = 0
-- compare inside the bounding box (one pixel around it)
function ell(sword x, sword y, byte rx, byte ry)
    for pass = 0, 1 do
        if pass == 0 then
            ellipse(x, y, rx, ry, 2)
            ellipse_ref(x, y, rx, ry, 1)
            ellipse(x, y, rx, ry, 3)
        else
            fill_ellipse(x, y, rx, ry, 2)
            fill_ellipse_ref(x, y, rx, ry, 1)
            fill_ellipse(x, y, rx, ry, 3)
        end
        for py = max(y - sword(ry) - 1, 0), min(y + sword(ry) + 1, sword(layer2_height()) - 1) do
            for px = max(x - sword(rx) - 1, 0), min(x + sword(rx) + 1, sword(layer2_width()) - 1) do
                byte p = point(word(px), byte(py))
                if p == 1 or p == 2 then bad += 1 end
            end
        end
        layer2_clear(0)
    end
end
layer2_visible(true)
ell(128, 96, 60, 30)
ell(40, 150, 9, 33)
ell(128, 96, 0, 50)
ell(128, 96, 127, 0)
ell(0, 191, 0, 0)
ell(127, 95, 127, 95)        -- touches all four edges
layer2_mode(L2_320)
ell(160, 128, 150, 100)
ell(159, 127, 159, 127)
print(bad)
"
    );
    expect("r_ellipses_on_screen", &src, "0\n");
}

/// `fill_rect` (unrolled writes, the zxnDDMA, an hline per row) draws what
/// plain hlines draw, in every mode, clipped and across 8K pages, with and
/// without the zxnDDMA.
#[test]
fn run_fill_rect_matches_hlines() {
    let body = |mode: &str, w: u32, h: u32| {
        let mut src = format!(
            r#"
word bad = 0
word drawn = 0
function check(word x, byte y, word w, word h, byte c)
    fill_rect(x, y, w, h, c)
    word rows = h
    byte yy = y
    while rows ~= 0 do
        if x < 1000 then hline(x, yy, w, 1) end
        rows -= 1
        if yy == 255 then break end
        yy += 1
    end
    -- all of it was drawn over: what is left of c was outside
    for py = max(sword(y) - 2, 0), min(sword(y) + sword(min(h, 300)) + 1, {h} - 1) do
        for px = max(sword(x) - 2, 0), min(sword(x) + sword(min(w, 700)) + 1, {w} - 1) do
            if point(word(px), byte(py)) == c then bad += 1 end
        end
    end
    layer2_clear(0)
    fill_rect(x, y, w, h, c)
    -- and every pixel inside has the colour
    rows = 0
    while rows < h and word(y) + rows < {h} do
        word i = 0
        while i < w and x + i < {w} do
            if point(x + i, y + byte(rows)) ~= c then bad += 1 end
            drawn += 1
            i += 1
        end
        rows += 1
    end
    layer2_clear(0)
end
layer2_visible(true)
layer2_mode({mode})
layer2_clear(0)
"#
        );
        for (x, y, rw, rh) in [
            (0, 0, 1, 1), (8, 16, 7, 7), (3, 30, 31, 5), (5, 28, 32, 9), (100, 20, 20, 50),
            (w - 3, 60, 9, 40), (w - 1, h - 1, 5, 5), (w - 40, h - 35, 100, 300), (w, 5, 4, 4),
            (30, h - 2, 8, 7), (33, 7, 0, 5), (33, 7, 5, 0), (0, 95, w, 3), (20, 200, 6, 60),
        ] {
            src += &format!("check({x}, {y}, {rw}, {rh}, 6)\n");
        }
        src += "print(bad, drawn > 1000)\n";
        src
    };
    for (mode, w, h) in [("L2_256", 256, 192), ("L2_320", 320, 256), ("L2_640", 640, 256)] {
        let src = body(mode, w, h);
        for dd in [false, true] {
            let (out, cpu) = run_with("r_fill_rect", &src, |c| c.zxnddma = dd).unwrap();
            assert_eq!(out, "0 true\n", "{mode}, zxnDDMA: {dd}");
            assert_eq!(cpu.ddma_transfers > 0, dd, "{mode}");
        }
    }
}

/// `layer2_clear` with the zxnDDMA fills every byte of the buffer, no more.
#[test]
fn run_layer2_clear_zxnddma() {
    for (mode, pages) in [("L2_256", 6u8), ("L2_320", 10), ("L2_640", 10)] {
        let src = format!("layer2_visible(true)\nlayer2_mode({mode})\nlayer2_clear(5)\nprint(1)\n");
        let (_, cpu) = run_with("r_clear_dd", &src, |c| {
            c.zxnddma = true;
            for p in 15..27 {
                c.pages.insert(p, vec![9; 8192]);
            }
        })
        .unwrap();
        assert_eq!(cpu.ddma_transfers, 1 + pages as u32, "the probe and one per page");
        let want = if mode == "L2_640" { 0x55 } else { 5 };
        for p in 16..16 + pages {
            assert!(cpu.pages[&p].iter().all(|&b| b == want), "{mode} page {p}");
        }
        assert!(cpu.pages[&15].iter().all(|&b| b == 9), "{mode}: before the screen");
        assert!(cpu.pages[&(16 + pages)].iter().all(|&b| b == 9), "{mode}: after the screen");
    }
}

#[test]
fn run_vline_matches_plots() {
    let src = r#"
word bad = 0
function vref(word x, byte y, word len, byte c)
    while len ~= 0 do
        plot(x, y, c)
        len -= 1
        if y == 255 then break end
        y += 1
    end
end
function check(word x, byte y, word len, word w, byte h)
    vline(x, y, len, 2)
    vref(x, y, len, 1)
    vline(x, y, len, 3)
    for yy = 0, h do
        for xx = 0, w - 1 do
            byte p = point(xx, byte(yy))
            if p == 1 or p == 2 then bad += 1 end
        end
    end
    layer2_clear(0)
end
layer2_visible(true)
check(0, 0, 192, 256, 191)
check(255, 30, 1000, 256, 191)
check(17, 31, 2, 256, 191)
check(40, 191, 5, 256, 191)
check(40, 200, 5, 256, 191)
check(300, 10, 50, 256, 191)
check(9, 9, 0, 256, 191)
layer2_mode(L2_320)
check(319, 0, 256, 320, 255)
check(100, 250, 30, 320, 255)
check(320, 0, 10, 320, 255)
layer2_mode(L2_640)
check(639, 5, 100, 640, 255)
check(2, 200, 400, 640, 255)
print(bad)
"#;
    expect("r_vline_ref", src, "0\n");
}

#[test]
fn run_hline_matches_plots() {
    let src = r#"
word bad = 0
function check(word x, byte y, word len)
    hline(x, y, len, 2)
    for i = 0, 300 do
        if word(i) < len then plot(x + word(i), y, 1) end
    end
    hline(x, y, len, 3)
    for yy = 0, 191 do
        for xx = 0, 255 do
            byte p = point(xx, byte(yy))
            if p == 1 or p == 2 then bad += 1 end
        end
    end
    layer2_clear(0)
end
layer2_visible(true)
check(0, 0, 256)
check(10, 5, 31)
check(10, 6, 32)
check(10, 7, 33)
check(240, 100, 100)
check(0, 191, 300)
check(5, 192, 50)
check(256, 50, 10)
check(100, 33, 1)
check(100, 34, 0)
print(bad)
"#;
    expect("r_hline_ref", src, "0\n");
}

#[test]
fn run_hline_hires_matches_plots() {
    let src = r#"
word bad = 0
function check(word x, byte y, word len, word w)
    hline(x, y, len, 2)
    word i = 0
    while i < len do
        if x + i < w then plot(x + i, y, 1) end
        i += 1
    end
    hline(x, y, len, 3)
    for xx = 0, w - 1 do
        for yy = 0, 2 do
            byte p = point(xx, y + byte(yy))
            if p == 1 or p == 2 then bad += 1 end
        end
    end
    layer2_clear(0)
end
layer2_visible(true)
layer2_mode(L2_320)
check(0, 10, 320, 320)
check(31, 11, 2, 320)
check(30, 12, 70, 320)
check(300, 13, 100, 320)
check(64, 14, 1, 320)
check(320, 15, 5, 320)
check(5, 16, 0, 320)
layer2_mode(L2_640)
check(0, 10, 640, 640)
check(1, 11, 1, 640)
check(1, 12, 2, 640)
check(1, 13, 3, 640)
check(2, 14, 1, 640)
check(63, 15, 66, 640)
check(600, 16, 100, 640)
check(639, 17, 9, 640)
check(640, 18, 4, 640)
print(bad)
"#;
    expect("r_hline_hi", src, "0\n");
}

#[test]
fn run_string_append_in_place() {
    let src = r#"
string s = "ab"
s = s .. s .. "-" .. 42 .. str(word(7)) .. chr(65)
print(s)
string t = ""
for i = 1, 70 do t = t .. "x" end
print(len(t))
string u = "q"
function grab() -> string
    u = "zz"
    return "!"
end
u = u .. grab()
print(u)
"#;
    expect("r_sappend", src, "abab-427A\n64\nq!\n");
}

#[test]
fn run_plot_y_offset() {
    expect(
        "r_ploty",
        "layer2_visible(true)\nbyte y = 10\nword x = 300\nplot(5, y + 3, 7)\nplot(6, y - 2, 8)\nplot(x - 290, y + 250, 9)\nprint(point(5, 13), point(6, 8), point(10, 4))",
        "7 8 9\n",
    );
}

/// The built-in assembler must produce exactly the NEX SjASMPlus makes, for
/// every example (runs only where SjASMPlus is installed: SJASMPLUS or tools/).
#[test]
fn builtin_assembler_matches_sjasmplus() {
    let Some(sj) = sjasmplus() else { return };
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../examples");
    let mut checked = 0;
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|e| e != "lz80n") {
            continue;
        }
        let stem = path.file_stem().unwrap().to_string_lossy().to_string();
        let src = std::fs::read_to_string(&path).unwrap();
        let Ok(asm) = crate::compile_main(&src, Some(&path), "t.nex", true, &dir, false) else { continue };
        let mine = crate::asm::assemble(&asm, &dir).unwrap_or_else(|e| panic!("{stem}: {}", e[0])).nex.unwrap().1;
        let tmp = std::env::temp_dir().join(format!("lz80nc_cmp_{stem}"));
        std::fs::create_dir_all(&tmp).unwrap();
        std::fs::write(tmp.join("t.asm"), &asm).unwrap();
        assert!(Command::new(&sj).current_dir(&tmp).args(["--nologo", "t.asm"]).status().unwrap().success());
        let theirs = std::fs::read(tmp.join("t.nex")).unwrap();
        assert_eq!(mine.len(), theirs.len(), "{stem}: NEX size differs");
        if let Some(i) = (0..mine.len()).find(|&i| mine[i] != theirs[i]) {
            panic!("{stem}: NEX differs at offset {i} (${i:X}): built-in {:02X}, sjasmplus {:02X}", mine[i], theirs[i]);
        }
        checked += 1;
    }
    assert!(checked > 10);
}


fn run_sd(name: &str, src: &str, files: &[(&str, &[u8])]) -> (String, crate::emu::EsxFs) {
    let fs = crate::emu::EsxFs::with_files(files);
    let (out, cpu) = run_with(name, src, move |cpu| cpu.esx = Some(fs)).unwrap();
    (out, cpu.esx.unwrap())
}

#[test]
fn file_write_read_seek_size() {
    let (out, fs) = run_sd(
        "file_rw",
        r#"
byte buf[16]
byte h = file_open("out.txt", FILE_WRITE)
print(h ~= FILE_ERROR, file_status)
for i = 0, 9 do buf[i] = '0' + i end
print(file_write(h, addr(buf), 10))
file_close(h)

h = file_open("out.txt", FILE_READ)
print(file_size(h))
file_seek(h, 4)
print(file_read(h, addr(buf), 16), buf[0] - '0', file_pos(h))
print(file_read(h, addr(buf), 16))
file_close(h)

h = file_open("out.txt", FILE_APPEND)
buf[0] = 'X'
file_write(h, addr(buf), 1)
file_close(h)

h = file_open("missing.txt", FILE_READ)
print(h == FILE_ERROR, file_status)
print(file_delete("out.txt"), file_delete("out.txt"))
"#,
        &[],
    );
    assert_eq!(out, "true 0\n10\n10\n6 4 10\n0\ntrue 5\ntrue false\n");
    assert!(fs.files.is_empty());
    assert_eq!(fs.open_handles(), 0);
    assert!(!fs.mmu_not_rom, "esxDOS called with RAM in MMU slot 0/1");
    assert!(!fs.with_interrupts, "esxDOS called with interrupts enabled");
}

#[test]
fn file_append_keeps_contents() {
    let (_, fs) = run_sd(
        "file_app",
        r#"
byte b[1]
b[0] = '!'
byte h = file_open("log.txt", FILE_APPEND)
file_write(h, addr(b), 1)
file_close(h)
"#,
        &[("log.txt", b"abc")],
    );
    assert_eq!(fs.files["log.txt"], b"abc!");
}

/// Byte-by-byte reading through the buffer, across 256-byte refills, and a
/// whole file loaded into a far (banked) array in chunks.
#[test]
fn file_getc_and_load_into_far_array() {
    let data: Vec<u8> = (0..3000u32).map(|i| (i * 7 + i / 256) as u8).collect();
    let sum: u32 = data.iter().map(|&b| b as u32).sum();
    let (out, _) = run_sd(
        "file_getc",
        r#"
far byte big[20000]
byte chunk[256]

-- 1: byte by byte
byte h = file_open("data.bin", FILE_READ)
word n = 0
word sum = 0
word c = file_getc(h)
while c ~= FILE_EOF do
    sum += c
    n += 1
    c = file_getc(h)
end
file_close(h)
print(n, sum)

-- 2: into banked memory
h = file_open("data.bin", FILE_READ)
word total = 0
word got = file_read(h, addr(chunk), 256)
while got > 0 do
    for i = 0, got - 1 do big[total + i] = chunk[i] end
    total += got
    got = file_read(h, addr(chunk), 256)
end
file_close(h)
word s2 = 0
for i = 0, total - 1 do s2 += big[i] end
print(total, s2, big[2999])
"#,
        &[("data.bin", &data)],
    );
    assert_eq!(out, format!("3000 {}\n3000 {} {}\n", sum as u16, sum as u16, data[2999]));
}

fn token_records(src: &str) -> Vec<u8> {
    crate::token_records(src)
}

/// Run selfhost/lexer.lz80n in the emulator on `src`; its tokens.bin.
fn selfhost_lex(nex: &[u8], syms: &HashMap<String, u16>, src: &str) -> Vec<u8> {
    let mut cpu = load_nex(nex).unwrap();
    cpu.esx = Some(crate::emu::EsxFs::with_files(&[("in.lz80n", src.as_bytes())]));
    let end = syms["__main_end"];
    let mut n = 0u64;
    while cpu.pc != end {
        cpu.tick().unwrap();
        n += 1;
        assert!(n < 2_000_000_000, "self-hosted lexer did not finish");
    }
    cpu.esx.unwrap().files.remove("tokens.bin").expect("no tokens.bin")
}

#[test]
fn selfhost_lexer_matches_rust() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..");
    let lexer_src = std::fs::read_to_string(root.join("selfhost/lexer.lz80n")).unwrap();
    let (nex, syms) = build_sh(&lexer_src);
    let mut inputs: Vec<(String, String)> = vec![];
    for entry in std::fs::read_dir(root.join("examples")).unwrap() {
        let p = entry.unwrap().path();
        if p.extension().is_some_and(|e| e == "lz80n") {
            inputs.push((p.display().to_string(), std::fs::read_to_string(&p).unwrap()));
        }
    }
    inputs.push(("selfhost/lexer.lz80n".into(), lexer_src.clone()));
    for (name, m) in [
        ("FILE", crate::prelude::FILE),
        ("SOUND", crate::prelude::SOUND),
        ("LAYER2", crate::prelude::LAYER2),
        ("SPRITES", crate::prelude::SPRITES),
        ("PALETTE", crate::prelude::PALETTE),
        ("COPPER", crate::prelude::COPPER),
    ] {
        inputs.push((format!("prelude {name}"), m.to_string()));
    }
    for (i, s) in [
        "x = 0x1F + $ff - 0b101 + 1_000 + 4294967295 'a' '\\n' '\\0'",
        "a <<= 1 b >>= 2 c != d ~= e -> f .. g . h <= >= << >> == = += -= *= /= %= &= |=",
        "f = 1.5 + 0.1 + 32767.99 + 3.14159265358979 + 0.5",
        "s = \"tab\\t nl\\n q\\\" bs\\\\ z\\0\"",
        "--[[ block\n comment ]] x --[[ unterminated",
        "x = 1 @",
        "y = 4294967296",
        "z = 0x",
        "w = 12ab",
        "s = \"open",
        "s = \"bad \\q\"",
        "c = 'ab'",
        "f = 32768.5",
        "asm x\nend",
        "asm\n  ld a,1  \n  nop ; end\n end ; done\nx",
        "asm\n  nop\n",
        "if a then b elseif c else d end while x do end for i = 1, 2 do break end",
        "! x",
        "",
        "   \n\t  -- only a comment",
    ]
    .iter()
    .enumerate()
    {
        inputs.push((format!("case {i}: {s:?}"), s.to_string()));
    }
    for (name, src) in &inputs {
        let want = token_records(src);
        let got = selfhost_lex(&nex, &syms, src);
        if got != want {
            let i = (0..want.len().min(got.len())).find(|&i| got[i] != want[i]).unwrap_or(want.len().min(got.len()));
            panic!(
                "{name}: token streams differ at byte {i} (lengths {} / {})\n rust: {:?}\n self: {:?}",
                want.len(),
                got.len(),
                &want[i.saturating_sub(8)..(i + 24).min(want.len())],
                &got[i.saturating_sub(8)..(i + 24).min(got.len())]
            );
        }
    }
}



/// The canonical text form of a syntax tree (the output of selfhost/parser.lz80n).
mod ast_text {
    use crate::ast::*;

    fn quoted(out: &mut String, bytes: &[u8]) {
        out.push('"');
        for &c in bytes {
            if !(32..=126).contains(&c) || c == b'"' || c == b'\\' {
                out.push_str(&format!("\\x{c:02X}"));
            } else {
                out.push(c as char);
            }
        }
        out.push('"');
    }

    fn open(out: &mut String, kind: &str, pos: crate::diag::Pos) {
        out.push_str(&format!("({kind} {}:{}", pos.line, pos.col));
    }

    fn ty(t: &TypeRef) -> String {
        match t {
            TypeRef::Prim(p) => p.name().to_string(),
            TypeRef::Named(n) => n.clone(),
        }
    }

    fn bin(op: BinOp) -> &'static str {
        use BinOp::*;
        match op {
            Add => "add", Sub => "sub", Mul => "mul", Div => "div", Mod => "mod", Concat => "concat",
            And => "and", Or => "or", Xor => "xor", Shl => "shl", Shr => "shr", Eq => "eq", Ne => "ne",
            Lt => "lt", Le => "le", Gt => "gt", Ge => "ge", LAnd => "land", LOr => "lor",
        }
    }

    fn opt(out: &mut String, e: &Option<Expr>) {
        match e {
            Some(e) => {
                out.push(' ');
                expr(out, e);
            }
            None => out.push_str(" _"),
        }
    }

    fn exprs(out: &mut String, list: &[Expr]) {
        for e in list {
            out.push(' ');
            expr(out, e);
        }
    }

    pub fn expr(out: &mut String, e: &Expr) {
        match &e.kind {
            ExprKind::Int(v) => {
                open(out, "int", e.pos);
                out.push_str(&format!(" {v}"));
            }
            ExprKind::Fixed(v) => {
                open(out, "fixed", e.pos);
                out.push_str(&format!(" {v}"));
            }
            ExprKind::Bool(b) => {
                open(out, "bool", e.pos);
                out.push_str(if *b { " true" } else { " false" });
            }
            ExprKind::Str(s) => {
                open(out, "str", e.pos);
                out.push(' ');
                quoted(out, &s.chars().map(|c| c as u32 as u8).collect::<Vec<_>>());
            }
            ExprKind::Name(n) => {
                open(out, "name", e.pos);
                out.push_str(&format!(" {n}"));
            }
            ExprKind::Index(b, i) => {
                open(out, "index", e.pos);
                out.push(' ');
                expr(out, b);
                out.push(' ');
                expr(out, i);
            }
            ExprKind::Field(b, n) => {
                open(out, "field", e.pos);
                out.push(' ');
                expr(out, b);
                out.push_str(&format!(" {n}"));
            }
            ExprKind::Call(n, args) => {
                open(out, "call", e.pos);
                out.push_str(&format!(" {n}"));
                exprs(out, args);
            }
            ExprKind::MethodCall(o, n, args) => {
                open(out, "method", e.pos);
                out.push(' ');
                expr(out, o);
                out.push_str(&format!(" {n}"));
                exprs(out, args);
            }
            ExprKind::Unary(op, x) => {
                open(out, "un", e.pos);
                out.push_str(match op {
                    UnOp::Neg => " neg",
                    UnOp::Not => " not",
                    UnOp::BitNot => " bitnot",
                });
                out.push(' ');
                expr(out, x);
            }
            ExprKind::Binary(op, l, r) => {
                open(out, "bin", e.pos);
                out.push_str(&format!(" {}", bin(*op)));
                out.push(' ');
                expr(out, l);
                out.push(' ');
                expr(out, r);
            }
            ExprKind::List(items) => {
                open(out, "list", e.pos);
                exprs(out, items);
            }
        }
        out.push(')');
    }

    fn body(out: &mut String, list: &[Stmt]) {
        out.push_str(" (body");
        for s in list {
            out.push(' ');
            stmt(out, s);
        }
        out.push(')');
    }

    pub fn stmt(out: &mut String, s: &Stmt) {
        match &s.kind {
            StmtKind::Far(inner, noinit) => {
                open(out, "far", s.pos);
                if *noinit {
                    out.push_str(" noinit");
                }
                out.push(' ');
                stmt(out, inner);
            }
            StmtKind::VarDecl { ty: t, name, array, init, is_const } => {
                open(out, "var", s.pos);
                out.push_str(&format!(" {}", t.as_ref().map(ty).unwrap_or("_".into())));
                out.push_str(&format!(" {name}"));
                opt(out, array);
                opt(out, init);
                out.push_str(if *is_const { " const" } else { " -" });
            }
            StmtKind::Assign { target, op, value } => {
                open(out, "assign", s.pos);
                out.push_str(&format!(" {}", op.map(bin).unwrap_or("=")));
                out.push(' ');
                expr(out, target);
                out.push(' ');
                expr(out, value);
            }
            StmtKind::If { arms, otherwise } => {
                open(out, "if", s.pos);
                for (c, b) in arms {
                    out.push_str(" (arm ");
                    expr(out, c);
                    body(out, b);
                    out.push(')');
                }
                if let Some(o) = otherwise {
                    out.push_str(" (else");
                    for s in o {
                        out.push(' ');
                        stmt(out, s);
                    }
                    out.push(')');
                }
            }
            StmtKind::While { cond, body: b } => {
                open(out, "while", s.pos);
                out.push(' ');
                expr(out, cond);
                body(out, b);
            }
            StmtKind::For { var, start, end, step, body: b } => {
                open(out, "for", s.pos);
                out.push_str(&format!(" {var} "));
                expr(out, start);
                out.push(' ');
                expr(out, end);
                opt(out, step);
                body(out, b);
            }
            StmtKind::Return(e) => {
                open(out, "return", s.pos);
                opt(out, e);
            }
            StmtKind::Break => open(out, "break", s.pos),
            StmtKind::Expr(e) => {
                open(out, "expr", s.pos);
                out.push(' ');
                expr(out, e);
            }
            StmtKind::Asm(b) => {
                open(out, "asm", s.pos);
                out.push(' ');
                quoted(out, b.as_bytes());
            }
            StmtKind::Asset { name, path, image } => {
                open(out, "asset", s.pos);
                out.push_str(&format!(" {name} "));
                quoted(out, &path.chars().map(|c| c as u32 as u8).collect::<Vec<_>>());
                out.push_str(if *image { " image" } else { " file" });
            }
        }
        out.push(')');
    }

    fn func(out: &mut String, f: &Func) {
        open(out, "func", f.pos);
        out.push_str(&format!(" {} (params", f.name));
        for (n, t) in &f.params {
            out.push_str(&format!(" (p {n} {})", ty(t)));
        }
        out.push(')');
        let ret = match (&f.ret, f.ret_str, &f.ret_named) {
            (Some(t), _, _) => t.name().to_string(),
            (None, true, _) => "string".into(),
            (None, false, Some(n)) => n.clone(),
            _ => "_".into(),
        };
        out.push_str(&format!(" {ret}"));
        body(out, &f.body);
        out.push(')');
    }

    pub fn program(p: &Program) -> String {
        let mut out = String::new();
        for item in &p.items {
            match item {
                Item::Func(f) => func(&mut out, f),
                Item::Interrupt(line, b, pos, _) => {
                    open(&mut out, "interrupt", *pos);
                    match line {
                        Some(e) => {
                            out.push(' ');
                            expr(&mut out, e);
                        }
                        None => out.push_str(" frame"),
                    }
                    body(&mut out, b);
                    out.push(')');
                }
                Item::Struct(sd) => {
                    open(&mut out, "struct", sd.pos);
                    out.push_str(&format!(" {} {} (fields", sd.name, sd.parent.as_deref().unwrap_or("_")));
                    for f in &sd.fields {
                        out.push(' ');
                        open(&mut out, "f", f.pos);
                        out.push_str(&format!(" {} {}", f.name, ty(&f.ty)));
                        opt(&mut out, &f.array);
                        opt(&mut out, &f.init);
                        out.push(')');
                    }
                    out.push_str(") (methods");
                    for m in &sd.methods {
                        out.push(' ');
                        func(&mut out, m);
                    }
                    out.push_str("))");
                }
                Item::Stmt(s) => stmt(&mut out, s),
            }
            out.push('\n');
        }
        out
    }

    /// Lex + parse with the Rust front end; the tree or `error L:C message`.
    pub fn of_source(src: &str) -> String {
        let r = crate::lexer::lex(src).and_then(crate::parser::parse);
        match r {
            Ok(p) => program(&p),
            Err(d) => format!("error {}:{} {}\n", d.pos.line, d.pos.col, d.msg),
        }
    }
}

/// Run a self-hosted stage (a NEX) on the virtual SD card `files`; the files afterwards.
fn run_stage(
    nex: &[u8],
    syms: &HashMap<String, u16>,
    files: std::collections::HashMap<String, Vec<u8>>,
) -> std::collections::HashMap<String, Vec<u8>> {
    let mut cpu = load_nex(nex).unwrap();
    let mut fs = crate::emu::EsxFs::default();
    fs.files = files;
    cpu.esx = Some(fs);
    let end = syms["__main_end"];
    let mut n = 0u64;
    while cpu.pc != end {
        if let Err(e) = cpu.tick() {
            panic!("self-hosted stage crashed: {e}");
        }
        n += 1;
        assert!(n < 4_000_000_000, "self-hosted stage did not finish");
    }
    cpu.esx.unwrap().files
}

#[test]
fn selfhost_parser_matches_rust() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..");
    let lexer_src = std::fs::read_to_string(root.join("selfhost/lexer.lz80n")).unwrap();
    let parser_src = std::fs::read_to_string(root.join("selfhost/parser.lz80n")).unwrap();
    let (lex_nex, lex_syms) = build_sh(&lexer_src);
    let (par_nex, par_syms) = build_in(&root.join("selfhost"), &parser_src);
    let mut inputs: Vec<(String, String)> = vec![];
    for entry in std::fs::read_dir(root.join("examples")).unwrap() {
        let p = entry.unwrap().path();
        if p.extension().is_some_and(|e| e == "lz80n") {
            inputs.push((p.display().to_string(), std::fs::read_to_string(&p).unwrap()));
        }
    }
    inputs.push(("selfhost/lexer.lz80n".into(), lexer_src.clone()));
    inputs.push(("selfhost/parser.lz80n".into(), parser_src.clone()));
    inputs.push(("selfhost/parser_core.lz80n".into(), std::fs::read_to_string(root.join("selfhost/parser_core.lz80n")).unwrap()));
    for (name, m) in [
        ("FILE", crate::prelude::FILE),
        ("SOUND", crate::prelude::SOUND),
        ("LAYER2", crate::prelude::LAYER2),
        ("SPRITES", crate::prelude::SPRITES),
        ("PALETTE", crate::prelude::PALETTE),
        ("COPPER", crate::prelude::COPPER),
    ] {
        inputs.push((format!("prelude {name}"), m.to_string()));
    }
    for (i, s) in [
        "x = -5 y = --5 z = -1.5 w = -(3) v = - - 2.25",
        "a = 1 + 2 * 3 - 4 / 5 % 6 .. \"s\" << 1 >> 2 & 3 ~ 4 | 5 == 6 ~= 7 < 8 <= 9 > 10 >= 11 and not b or c",
        "x += 1 x -= 1 x *= 2 x /= 2 x %= 3 x &= 4 x |= 5 x <<= 1 x >>= 1 a[i].f.g[2] = h(1, 2).m(3)",
        "if a then b() elseif c then d() elseif e then else f() end if x then end",
        "for i = 1, 10, 2 do break end for j = a, b do return end while x do return 5 end",
        "byte a[] = {1, 2, 3} word m[2][3] = {{1,2,3},{4,5,6}} far byte big[1000] const K = 4 var v = K",
        "Vec2 p = {1, 2} string s = \"x\\ty\" bool b",
        "struct P\n byte x = 1\n word t[4]\nend\nclass B extends P\n function m(byte a, P o) -> word return a end\n function n() end\nend",
        "function f(byte a, word b) -> string return \"\" end function g() -> Vec2 end function h() end",
        "interrupt raster(96) nextreg[0x4A] = 1 end interrupt frame ticks += 1 end",
        "asset s = \"a.png\" asset i = image(\"b.png\")",
        "asm\n ld a,1\nend",
        "x = 4294967295 y = 0x80000000",
        "x = ",
        "byte a[] = 5",
        "byte b = {1}",
        "byte c[]",
        "byte d[2][]",
        "1 = x",
        "f",
        "f(1)(2)",
        "far byte q",
        "if x then",
        "function f() function g() end end",
        "interrupt timer end",
        "asset a = 5",
        "asset a = image(5)",
        "struct S 5 end",
        "x = {}",
        "x = (1",
        "x = 1.5.y",
        "return",
        "x = 99999999999",
        "f(1, )",
        "a.b.5",
    ]
    .iter()
    .enumerate()
    {
        inputs.push((format!("case {i}: {s:?}"), s.to_string()));
    }
    for (name, src) in &inputs {
        let want = ast_text::of_source(src);
        let mut files = std::collections::HashMap::new();
        files.insert("in.lz80n".to_string(), src.as_bytes().to_vec());
        let files = run_stage(&lex_nex, &lex_syms, files);
        let files = run_stage(&par_nex, &par_syms, files);
        let got = String::from_utf8_lossy(files.get("ast.txt").expect("no ast.txt")).to_string();
        if got != want {
            let (mut wl, mut gl) = (want.lines(), got.lines());
            let mut line = 1;
            loop {
                match (wl.next(), gl.next()) {
                    (Some(a), Some(b)) if a == b => line += 1,
                    (a, b) => {
                        let cut = |s: Option<&str>| s.map(|s| s.chars().take(600).collect::<String>()).unwrap_or_default();
                        let (a, b) = (cut(a), cut(b));
                        let i = a.chars().zip(b.chars()).take_while(|(x, y)| x == y).count();
                        panic!("{name}: line {line} differs at column {i}\n rust: {}\n self: {}", &a[i.saturating_sub(60).min(a.len())..], &b[i.saturating_sub(60).min(b.len())..]);
                    }
                }
            }
        }
    }
}


/// Assemble `asm` with selfhost/asm.lz80n in the emulator: (NEX or the
/// asm.err text, T-states).
fn selfhost_assemble(nex: &[u8], syms: &HashMap<String, u16>, asm: &str) -> (Result<Vec<u8>, String>, u64) {
    let mut cpu = load_nex(nex).unwrap();
    cpu.esx = Some(crate::emu::EsxFs::with_files(&[("in.asm", asm.as_bytes())]));
    let end = syms["__main_end"];
    let mut n = 0u64;
    while cpu.pc != end {
        if let Err(e) = cpu.tick() {
            panic!("self-hosted assembler crashed: {e}");
        }
        n += 1;
        assert!(n < 20_000_000_000, "self-hosted assembler did not finish");
    }
    let t = cpu.t_states;
    let mut files = cpu.esx.unwrap().files;
    if let Some(e) = files.remove("asm.err") {
        return (Err(String::from_utf8_lossy(&e).to_string()), t);
    }
    (files.remove("t.nex").ok_or_else(|| "no t.nex written".to_string()), t)
}

fn selfhost_asm_check(names: &[&str]) {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..");
    let asm_src = std::fs::read_to_string(root.join("selfhost/asm.lz80n")).unwrap();
    let (nex, syms) = build_sh(&asm_src);
    let dir = root.join("examples");
    for name in names {
        let path = dir.join(format!("{name}.lz80n"));
        let src = std::fs::read_to_string(&path).unwrap();
        let asm = crate::compile_main(&src, Some(&path), "t.nex", true, &dir, false).unwrap();
        let want = crate::asm::assemble(&asm, &dir).unwrap().nex.unwrap().1;
        let (got, t) = selfhost_assemble(&nex, &syms, &asm);
        let got = got.unwrap_or_else(|e| panic!("{name}: self-hosted assembler: {e}"));
        eprintln!("{name}: {} lines, {:.1} s at 28 MHz", asm.lines().count(), t as f64 / 28e6);
        assert_eq!(got.len(), want.len(), "{name}: NEX size differs");
        if let Some(i) = (0..want.len()).find(|&i| got[i] != want[i]) {
            let a = i.saturating_sub(6);
            let r = crate::asm::assemble(&asm, &dir).unwrap();
            let mut near: Vec<(&String, &i64)> = r.symbols.iter().filter(|(_, v)| **v >= 0x8000 && **v <= 0x8000 + (i as i64 - 512)).collect();
            near.sort_by_key(|x| *x.1);
            panic!(
                "{name}: NEX differs at offset {i} (${i:X}): self-hosted {:02X}, Rust {:02X}\n self {:02X?}\n rust {:02X?}\n after {:?}",
                got[i], want[i], &got[a..i + 10], &want[a..i + 10], near.last()
            );
        }
    }
}

/// selfhost/asm.lz80n makes the same NEX as the Rust assembler.
#[test]
fn selfhost_asm_matches_rust() {
    selfhost_asm_check(&["hello", "strings"]);
}

/// Every example (slow: `cargo test --release selfhost_asm_all -- --ignored`).
#[test]
#[ignore]
fn selfhost_asm_all_examples() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../examples");
    let mut names: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| {
            let p = e.unwrap().path();
            (p.extension()? == "lz80n").then(|| p.file_stem().unwrap().to_string_lossy().to_string())
        })
        .collect();
    names.sort();
    selfhost_asm_check(&names.iter().map(|s| s.as_str()).collect::<Vec<_>>());
}

/// Every instruction form of the Rust encoder's test table, plus data
/// directives and expressions, through both assemblers.
#[test]
fn selfhost_asm_all_instruction_forms() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..");
    let enc = std::fs::read_to_string(root.join("compiler/src/asm/encode.rs")).unwrap();
    let mut body = String::from("    DEVICE ZXSPECTRUMNEXT\n    ORG $8000\nlab equ $8010\nlen equ 7\nstart:\n");
    for line in enc.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("(\"") {
            if let Some((insn, _)) = rest.split_once("\", &[") {
                // jr/djnz targets are relative: tested below with a near label
                if insn.starts_with("jr") || insn.starts_with("djnz") {
                    continue;
                }
                body.push_str(&format!("    {}\n", insn.replace("\\\"", "\"")));
            }
        }
    }
    body.push_str(
        r#"    db "text",0,'a','bc',"q\"\n"
    db -1, 255, %1010, 0b11, 0x1F, 1Fh, 101b, 99d, 'A'+1, high $1234, low($1234), (lab >> 8) & $FF
    dw lab, -2, $FFFF, lab - start, 2 * 3 + 4, 17 / 5, 17 % 5, 1 << 4 | 1, ~0 & $FF, !0, 3 > 2, 2 <= 1
    dd 70000, -1
    ds 5
    ds 3, $AA
    align 16
.local: dw .local, start.local
    ex (sp),iy
    in f,(c)
    bsra de,b
    bsrf de,b
    brlc de,b
    mirror
    mul
    sll b
    sli c
    ld iyh,5
    ld (ix-128),b
    out (c),b
    jr .local
    jr nc,.local
    djnz .local
    jr $
    MMU 1 n, 40
    ORG $3FFE
    db 1,2,3,4
    SAVENEX OPEN "t.nex", start, $FDFD, 2
    SAVENEX CORE 3,1,10
    SAVENEX CFG 5, $1234, 1
    SAVENEX AUTO
    SAVENEX CLOSE
"#,
    );
    let want = crate::asm::assemble(&body, &root).unwrap_or_else(|e| panic!("rust: {}\n{body}", e[0])).nex.unwrap().1;
    let src = std::fs::read_to_string(root.join("selfhost/asm.lz80n")).unwrap();
    let (nex, syms) = build_sh(&src);
    let got = selfhost_assemble(&nex, &syms, &body).0.unwrap_or_else(|e| panic!("self-hosted: {e}"));
    assert_eq!(got.len(), want.len());
    if let Some(i) = (0..want.len()).find(|&i| got[i] != want[i]) {
        panic!("differs at offset {i}: self {:02X?} rust {:02X?}", &got[i.saturating_sub(4)..i + 8], &want[i.saturating_sub(4)..i + 8]);
    }
}

#[test]
fn selfhost_asm_errors() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..");
    let src = std::fs::read_to_string(root.join("selfhost/asm.lz80n")).unwrap();
    let (nex, syms) = build_sh(&src);
    for (asm, want) in [
        ("    ORG $8000\n    ld a,nosuch\n", "2: undefined symbol `nosuch`"),
        ("    ORG $8000\n    jr far\n    ds 200\nfar: nop\n", "2: jr/djnz target out of range"),
        ("    ORG $8000\n    frobnicate a\n", "2: unknown instruction `frobnicate`"),
        ("    ORG $8000\n    ld (hl),(hl)\n", "2: invalid instruction `(hl),(hl)`"),
        ("x: nop\nx: nop\n", "2: label `x` defined twice"),
        ("    ORG $8000\n    ld a,300\n", "2: value does not fit in a byte: `300`"),
        ("    MMU 1 e, 28\n    ORG $3FFF\n    db 1,2\n", "3: data does not fit in an MMU slot"),
        ("    ASSERT 1 > 2, \"too big\"\n", "1: too big"),
    ] {
        let (r, _) = selfhost_assemble(&nex, &syms, asm);
        assert_eq!(r.err().as_deref().map(str::trim_end), Some(want), "{asm}");
        assert!(crate::asm::assemble(asm, &root).is_err(), "the Rust assembler accepts {asm}");
    }
}

/// The runtime files the self-hosted code generator copies from the SD card.
fn selfhost_runtime_files() -> Vec<(String, Vec<u8>)> {
    crate::selfhost_support_files()
}

/// The support files in a folder that the test assembler's INCBIN falls
/// back to when a file is not next to the source (out.asm of the self-hosted
/// compiler takes lib/rt_core.bin).
pub(crate) fn sh_support_dir() -> PathBuf {
    static DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    DIR.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("lz80n_sh_support_{}", std::process::id()));
        for (n, d) in crate::selfhost_support_files() {
            let p = dir.join(n);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, d).unwrap();
        }
        dir
    })
    .clone()
}

struct SelfHost {
    lex: (Vec<u8>, HashMap<String, u16>),
    cg: (Vec<u8>, HashMap<String, u16>),
    assets: (Vec<u8>, HashMap<String, u16>),
}

impl SelfHost {
    fn new() -> SelfHost {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..");
        let lexer_src = std::fs::read_to_string(root.join("selfhost/lexer.lz80n")).unwrap();
        let cg_src = std::fs::read_to_string(root.join("selfhost/codegen.lz80n")).unwrap();
        let as_src = std::fs::read_to_string(root.join("selfhost/assets.lz80n")).unwrap();
        SelfHost {
            lex: build_sh(&lexer_src),
            cg: build_in(&root.join("selfhost"), &cg_src),
            assets: build_in(&root.join("selfhost"), &as_src),
        }
    }

    /// Lexer, code generator and (if it lists assets) the asset stage on
    /// an SD card with these files: the assembly and the SD card after them.
    fn compile_sd(&self, sources: &[(&str, &[u8])]) -> Result<(String, std::collections::HashMap<String, Vec<u8>>), String> {
        let mut files = std::collections::HashMap::new();
        for (n, d) in sources {
            files.insert(n.to_string(), d.to_vec());
        }
        for (n, d) in selfhost_runtime_files() {
            files.insert(n, d);
        }
        let mut files = run_stage(&self.lex.0, &self.lex.1, files);
        if files.contains_key("assets.on") {
            files = run_stage(&self.assets.0, &self.assets.1, files);
            if let Some(e) = files.get("assets.err") {
                return Err(String::from_utf8_lossy(e).trim_end().to_string());
            }
        }
        let files = run_stage(&self.cg.0, &self.cg.1, files);
        if let Some(e) = files.get("codegen.err") {
            return Err(String::from_utf8_lossy(e).trim_end().to_string());
        }
        let asm = String::from_utf8_lossy(files.get("out.asm").expect("no out.asm")).to_string();
        Ok((asm, files))
    }

    /// The assembly the self-hosted compiler makes for `src`, or its error.
    fn compile(&self, src: &str) -> Result<String, String> {
        // (the stages include buildlog.lz80n)
        let log = include_str!("../../selfhost/buildlog.lz80n");
        self.compile_files(&[("in.lz80n", src.as_bytes()), ("buildlog.lz80n", log.as_bytes())])
    }

    /// Like compile, with more source files on the SD card (includes).
    fn compile_files(&self, sources: &[(&str, &[u8])]) -> Result<String, String> {
        let mut files = std::collections::HashMap::new();
        for (n, d) in sources {
            files.insert(n.to_string(), d.to_vec());
        }
        for (n, d) in selfhost_runtime_files() {
            files.insert(n, d);
        }
        let files = run_stage(&self.lex.0, &self.lex.1, files);
        let files = run_stage(&self.cg.0, &self.cg.1, files);
        if let Some(e) = files.get("codegen.err") {
            return Err(String::from_utf8_lossy(e).trim_end().to_string());
        }
        Ok(String::from_utf8_lossy(files.get("out.asm").expect("no out.asm")).to_string())
    }
}

/// Run an assembled program in the emulator: what it prints.
fn run_asm(asm: &str) -> String {
    run_asm_cpu(asm).0
}

/// Run an assembled program in the emulator: what it prints, and the machine.
fn run_asm_cpu(asm: &str) -> (String, Cpu) {
    let out = crate::asm::assemble(asm, std::path::Path::new(".")).unwrap_or_else(|e| panic!("assembler: {}", e[0]));
    let syms = out.symbols16();
    let mut cpu = load_nex(&out.nex.unwrap().1).unwrap();
    cpu.esx = Some(crate::emu::EsxFs::default());
    let (putc, newline, end) = (syms["rt_putc"], syms["rt_newline"], syms["__main_end"]);
    let pchr = syms.get("rt_pp_chr").copied().unwrap_or(0xFFFF);
    let (isr, mut prev) = (syms.get("__isr").copied().unwrap_or(0xFFFF), 0u16);
    let mut s = String::new();
    for _ in 0..200_000_000u64 {
        if cpu.pc == end {
            return (s, cpu);
        }
        let from_isr = prev >= isr && prev < isr.saturating_add(512);
        if !from_isr && (cpu.pc == putc || cpu.pc == pchr) && cpu.a != 10 {
            s.push(cpu.a as char);
        } else if !from_isr && cpu.pc == newline {
            s.push('\n');
        }
        prev = cpu.pc;
        cpu.tick().unwrap_or_else(|e| panic!("emulator: {e}\noutput so far:\n{s}"));
    }
    panic!("program did not terminate; output so far:\n{s}");
}

/// Programs compiled by selfhost/codegen.lz80n print what the same programs
/// compiled by the Rust compiler print.
#[test]
fn selfhost_codegen_runs_like_rust() {
    let sh = SelfHost::new();
    let programs: &[&str] = &[
        r#"print("Hi", 42, true, false, 300, 70000 - 4465)"#,
        r#"
byte a = 200
byte b = 100
word w = a + b
byte c = a + b
print(w, c, a * 2, a / 3, a % 7, a - b, b - a)
sbyte s = -5
sword t = -1000
print(s, t, s * 3, t / 7, t % 7, s - 120, -s, 0 - t)
print(a & 0x0F, a | 1, a ~ 0xFF, ~a, a << 2, a >> 3, s >> 1, t >> 2, w << 7)
word big = 65535
print(big + 1, big * big, word(s), sword(big), byte(t), sbyte(200), sword(s))
"#,
        r#"
const K = 3 * 4
const NEG = -7
byte x = K
print(K, NEG, x + NEG, K << 2)
var v = 1000
var u = 7
print(v, u)
"#,
        r#"
byte a = 5
word w = 300
sbyte s = -3
print(a < 6, a <= 5, a > 5, a >= 6, a == 5, a ~= 5, w > a, s < a, s < 0, w == 300)
print(a > 3 and w < 1000, a > 9 or s < 0, not (a == 5), not true)
bool b = a > 4
print(b, not b)
"#,
        r#"
byte n = 7
if n > 5 then
    print("big")
elseif n > 2 then
    print("mid")
else
    print("small")
end
for i = 1, 5 do write(i, " ") end
print("")
for i = 10, 0, -3 do write(i, " ") end
print("")
for i = 250, 255 do write(i, " ") end
print("")
for i = 0, 20, 7 do write(i, " ") end
print("")
for i = -3, 3 do write(i, " ") end
print("")
word k = 0
while true do
    k += 1
    if k == 4 then break end
end
print(k)
byte total = 0
for i = 1, 10 do
    if i == 8 then break end
    total += i
end
print(total)
"#,
        r#"
function add(byte x, word y) -> word
    return x + y
end
function sq(byte x) -> word
    return x * x
end
function neg(sword v) -> sword
    return -v
end
function even(byte v) -> bool
    return v % 2 == 0
end
function hello()
    print("hello")
end
hello()
print(add(5, 1000), sq(200), neg(-300), neg(7), even(4), even(7), add(byte(sq(3)), sq(byte(sq(2)))))
"#,
        r#"
byte t[5]
word ws[] = {100, 200, 300}
byte pr[] = {2, 3, 5, 7, 11}
for i = 0, 4 do t[i] = i * i end
t[2] += 10
print(t[0], t[1], t[2], t[3], t[4], ws[0] + ws[2], pr[4], ws[1])
word sum = 0
for i = 0, 4 do sum += pr[i] * t[i] end
print(sum)
memory[0xC000] = 77
print(memory[0xC000])
function fill(byte v)
    byte loc[3]
    for i = 0, 2 do loc[i] = v + i end
    print(loc[0], loc[1], loc[2])
end
fill(9)
"#,
        r#"
word f0 = 0
word f1 = 1
for i = 1, 20 do
    word f2 = f0 + f1
    f0 = f1
    f1 = f2
end
print(f1)
function gcd(word a, word b) -> word
    while b ~= 0 do
        word t = a % b
        a = b
        b = t
    end
    return a
end
print(gcd(1071, 462), gcd(17, 5))
word primes = 0
for n = 2, 200 do
    bool p = true
    for d = 2, 14 do
        if d < n and n % d == 0 then
            p = false
            break
        end
    end
    if p then primes += 1 end
end
print(primes)
"#,
        r#"
byte r
asm
    ld a,42
    ld (g_r),a
end
print(r)
"#,
    ];
    for (i, src) in programs.iter().enumerate() {
        let want = run(&format!("sh_cg_{i}"), src).unwrap();
        let asm = sh.compile(src).unwrap_or_else(|e| panic!("program {i}: self-hosted compiler: {e}\n{src}"));
        let got = run_asm(&asm);
        assert_eq!(got, want, "program {i}:\n{src}");
    }
}

/// Strings, long, far arrays, addr(), the file module, includes and code
/// banking through the self-hosted compiler.
#[test]
fn selfhost_codegen_strings_long_far_files() {
    let sh = SelfHost::new();
    let programs: &[&str] = &[
        r#"
string a = "Hello"
string b = a .. ", " .. "Next" .. "!"
print(b, len(b), asc(b, 1), asc(b, 99))
string c = chr(65) .. chr(66) .. 7 .. true .. -3
print(c, str(1234) .. "x", c == "AB7true-3", c ~= b, "abc" < "abd", "b" > "abc", "ab" <= "ab", "" < "a")
string arr[] = {"zero", "one", "two"}
arr[1] = arr[1] .. "!"
print(arr[0], arr[1], arr[2], len(arr[2]))
function shout(string s, byte n) -> byte
    s = s .. "?"
    return len(s) + n
end
string m = "hm"
print(shout(m, 1), m)
string w = ""
for i = 0, 9 do w = w .. i end
print(w)
"#,
        r#"
long x = 100000
long y = -70000
print(x + y, x - y, x * 3, y / 7, y % 7, -x, x / 3 * 3, x > y, y < 0, x == 100000)
long big = 0x7FFFFFFF
print(big, big + 1, x << 4, y >> 3, x & 0xFFFF, x | 1, x ~ 255)
word w = 65535
long z = w + 1
print(z, long(w) * long(w), word(z + 5), byte(x), sword(y))
function sq(long v) -> long
    return v * v
end
print(sq(46340), sq(-3))
long acc = 0
for i = 1, 1000 do acc += i * i end
print(acc)
"#,
        r#"
far byte big[20000]
far word ws[5000]
for i = 0, 19999, 997 do big[i] = byte(i % 251) end
ws[4999] = 12345
ws[0] = ws[4999] + 1
word s = 0
for i = 0, 19999, 997 do s += big[i] end
print(s, ws[0], ws[4999], big[1])
byte buf[4]
buf[2] = 9
print(addr(buf) + 2 == addr(buf[2]), memory[addr(buf) + 2])
"#,
        r#"
byte b[8]
byte h = file_open("t.txt", FILE_WRITE)
for i = 0, 7 do b[i] = 'a' + i end
print(file_write(h, addr(b), 8))
file_close(h)
h = file_open("t.txt", FILE_READ)
print(file_size(h))
word c = file_getc(h)
string got = ""
while c ~= FILE_EOF do
    got = got .. chr(byte(c))
    c = file_getc(h)
end
file_close(h)
print(got, file_delete("t.txt"), file_open("t.txt", FILE_READ) == FILE_ERROR)
"#,
    ];
    for (i, src) in programs.iter().enumerate() {
        let (want, _) = run_sd(&format!("sh_cg2_{i}"), src, &[]);
        let asm = sh.compile(src).unwrap_or_else(|e| panic!("program {i}: self-hosted compiler: {e}\n{src}"));
        let got = run_asm(&asm);
        assert_eq!(got, want, "program {i}:\n{src}");
    }

    // include (each file once)
    let main = "include \"lib.lz80n\"\ninclude \"lib.lz80n\"\nprint(twice(21), K)\n";
    let lib = "const K = 5\nfunction twice(byte x) -> word\n    return x * 2\nend\n";
    let asm = sh.compile_files(&[("in.lz80n", main.as_bytes()), ("lib.lz80n", lib.as_bytes())]).unwrap();
    assert_eq!(run_asm(&asm), "42 5\n");

    // code banking: more code than the resident area holds
    let mut big = String::new();
    for f in 0..50 {
        big.push_str(&format!("function f{f}(word x) -> word\n    word r = x\n"));
        for k in 0..10 {
            big.push_str(&format!("    r = r * 3 + {k} - (r >> 2) + (r & {f})\n"));
        }
        big.push_str("    return r\nend\n");
    }
    big.push_str("word t = 0\n");
    for f in 0..50 {
        big.push_str(&format!("t = t + f{f}({f})\n"));
    }
    big.push_str("print(t)\n");
    let want = run("sh_cg2_big", &big).unwrap();
    let asm = sh.compile(&big).unwrap_or_else(|e| panic!("big: {e}"));
    assert!(asm.contains("MMU 2 e"), "no banked code");
    assert_eq!(run_asm(&asm), want);
}

/// Run a NEX made from `asm` with SD card `files`; the files afterwards.
fn run_asm_files(asm: &str, files: std::collections::HashMap<String, Vec<u8>>) -> std::collections::HashMap<String, Vec<u8>> {
    let out = crate::asm::assemble(asm, std::path::Path::new(".")).unwrap_or_else(|e| panic!("assembler: {}", e[0]));
    let syms = out.symbols16();
    run_stage(&out.nex.unwrap().1, &syms, files)
}

/// The self-hosted compiler compiles the self-hosted lexer; that lexer
/// makes the same tokens as the lexer compiled by lz80nc.
#[test]
fn selfhost_compiles_lexer() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..");
    let sh = SelfHost::new();
    let lexer_src = std::fs::read_to_string(root.join("selfhost/lexer.lz80n")).unwrap();
    let asm = sh.compile(&lexer_src).unwrap_or_else(|e| panic!("self-hosted compiler: {e}"));
    for input in ["examples/hello.lz80n", "examples/shooter.lz80n", "selfhost/lexer.lz80n"] {
        let src = std::fs::read(root.join(input)).unwrap();
        let mut files = std::collections::HashMap::new();
        files.insert("in.lz80n".to_string(), src.clone());
        let want = run_stage(&sh.lex.0, &sh.lex.1, files.clone()).remove("tokens.bin").unwrap();
        let got = run_asm_files(&asm, files).remove("tokens.bin").expect("no tokens.bin");
        assert_eq!(got.len(), want.len(), "{input}: token stream length");
        assert!(got == want, "{input}: token streams differ");
    }
}

/// The self-hosted compiler compiles the self-hosted parser and assembler;
/// they give the same results as their lz80nc-compiled versions.
#[test]
fn selfhost_compiles_parser_and_assembler() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..");
    let sh = SelfHost::new();
    let rd = |p: &str| std::fs::read(root.join(p)).unwrap();
    // parser
    let asm = sh
        .compile_files(&[("in.lz80n", &rd("selfhost/parser.lz80n")), ("parser_core.lz80n", &rd("selfhost/parser_core.lz80n"))])
        .unwrap_or_else(|e| panic!("self-hosted compiler (parser): {e}"));
    let (par_nex, par_syms) = build_in(&root.join("selfhost"), &String::from_utf8(rd("selfhost/parser.lz80n")).unwrap());
    for input in ["examples/hello.lz80n", "examples/shooter.lz80n"] {
        let mut files = std::collections::HashMap::new();
        files.insert("in.lz80n".to_string(), rd(input));
        let toks = run_stage(&sh.lex.0, &sh.lex.1, files);
        let want = run_stage(&par_nex, &par_syms, toks.clone()).remove("ast.txt").unwrap();
        let got = run_asm_files(&asm, toks).remove("ast.txt").expect("no ast.txt");
        assert!(got == want, "{input}: syntax trees differ");
    }
    // assembler
    let asm_src = String::from_utf8(rd("selfhost/asm.lz80n")).unwrap();
    let asm = sh.compile(&asm_src).unwrap_or_else(|e| panic!("self-hosted compiler (asm): {e}"));
    let dir = root.join("examples");
    let path = dir.join("hello.lz80n");
    let prog = crate::compile_main(&std::fs::read_to_string(&path).unwrap(), Some(&path), "t.nex", true, &dir, false).unwrap();
    let want = crate::asm::assemble(&prog, &dir).unwrap().nex.unwrap().1;
    let mut files = std::collections::HashMap::new();
    files.insert("in.asm".to_string(), prog.into_bytes());
    let got = run_asm_files(&asm, files);
    assert!(got.get("asm.err").is_none(), "{}", String::from_utf8_lossy(&got["asm.err"]));
    assert!(got["t.nex"] == want, "hello: NEX differs");
}

/// Values near each other through IY: random statements on arrays, struct
/// arrays and objects give the same results as with -O0 (every address on
/// its own), also while an interrupt handler uses IY.
#[test]
fn run_near_elements_match_o0() {
    struct Rng(u32);
    impl Rng {
        fn n(&mut self, n: u32) -> u32 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 17;
            self.0 ^= self.0 << 5;
            self.0 % n
        }
    }
    // y 2..5, x 2..6 in loops; `v`: a byte 0..3 the statements may change
    fn idx(r: &mut Rng, v: &str) -> String {
        match r.n(6) {
            0 | 1 => v.into(),
            2 => format!("{v} + {}", r.n(3)),
            3 => format!("{} + {v}", r.n(3)),
            4 => format!("{v} - {}", r.n(3)),
            _ => ["1", "v", "3"][r.n(3) as usize].into(),
        }
    }
    fn place(r: &mut Rng) -> (String, &'static str) {
        let i = idx(r, "x");
        match r.n(11) {
            0..=2 => (format!("g[{}][{i}]", idx(r, "y")), "byte"),
            3 | 4 => (format!("h[{}][{i}]", idx(r, "y")), "word"),
            5 => (format!("ps[{i}].a"), "byte"),
            6 => (format!("ps[{i}].b"), "sbyte"),
            7 => (format!("ps[{i}].c"), "word"),
            8 => (format!("ps[{i}].d"), "sword"),
            9 => (format!("ps[{i}].t[{}]", ["1", "v"][r.n(2) as usize]), "byte"),
            _ => (["self.n", "self.t[2]", "self.t[v]"][r.n(3) as usize].into(), "byte"),
        }
    }
    fn expr(r: &mut Rng, ty: &str, depth: u32) -> String {
        if depth == 0 || r.n(4) == 0 {
            return match r.n(8) {
                0 => format!("{}", r.n(100)),
                1 => format!("{ty}(b)"),
                _ => format!("{ty}({})", place(r).0),
            };
        }
        let (a, b) = (expr(r, ty, depth - 1), expr(r, ty, depth - 1));
        match r.n(8) {
            0 => format!("{ty}(({a}) >> {})", 1 + r.n(3)),
            1 => format!("{ty}(({a}) * {})", 2 + r.n(9)),
            2 => format!("{ty}(min({a}, {ty}(b)))"),
            k => format!("{ty}(({a}) {} ({b}))", ["+", "-", "&", "|", "+"][k as usize - 3]),
        }
    }
    fn stmt(r: &mut Rng, depth: u32) -> String {
        match r.n(if depth == 0 { 7 } else { 10 }) {
            0 => "b = byte(b * 5 + 1)\n".into(),
            1 => "v = b & 3\n".into(),
            2 => {
                let (p, t) = place(r);
                format!("{p} = {t}({})\n", 1 + r.n(100))
            }
            3 => {
                let (p, t) = place(r);
                format!("{p} += {}\n", expr(r, t, 1))
            }
            4..=6 => {
                let (p, t) = place(r);
                format!("{p} = {}\n", expr(r, t, 2))
            }
            7 => "touch(self)\n".into(),
            _ => {
                let c = format!("{} {} {}", expr(r, "word", 1), ["<", ">", "==", "~="][r.n(4) as usize], expr(r, "word", 1));
                let c = if r.n(2) == 0 { format!("{c} and {} > 20", place(r).0) } else { c };
                let (s, t, u) = (stmt(r, depth - 1), stmt(r, depth - 1), stmt(r, depth - 1));
                format!("if {c} then\n{s}{t}else\n{u}end\n")
            }
        }
    }
    let program = |seed: u32| {
        let mut r = Rng(seed * 7919 + 1);
        let mut src = String::from(
            "struct T
    byte a
    sbyte b
    word c
    sword d
    byte t[4]
end
class O
    byte n
    byte t[5]
end
byte g[9][10]
word h[9][11]
T ps[10]
O obj
byte other[4][5]
word ticks = 0
interrupt frame
    for y = 1, 2 do
        for x = 1, 3 do
            other[y][x] = other[y - 1][x] + other[y + 1][x] + other[y][x - 1] + other[y][x + 1] + 1
        end
    end
    ticks += 1
end
function touch(O o)
    for i = 1, 3 do
        o.t[i] = o.t[i - 1] + o.t[i + 1] + o.t[i] + o.n
    end
end
word sum = 0
function check()
    for y = 0, 8 do
        for x = 0, 9 do sum = sum * 3 + g[y][x] + h[y][x] end
    end
    for i = 0, 9 do
        sum = sum * 3 + ps[i].a + word(ps[i].b) + ps[i].c + word(ps[i].d)
        for k = 0, 3 do sum = sum * 3 + ps[i].t[k] end
    end
    for k = 0, 4 do sum = sum * 3 + obj.t[k] + obj.n end
    print(sum)
end
for y = 0, 8 do
    for x = 0, 9 do
        g[y][x] = byte(y * 17 + x * 5)
        h[y][x] = word(y) * 1717 + x * 91
        ps[x].c = word(x) * 777
        ps[x].b = sbyte(byte(x * 29))
    end
end
",
        );
        for f in 0..12 {
            src += &format!("function f{f}(O self_)\n    byte b = {}\n    byte v = {}\n    for y = 2, 5 do\n        for x = 2, 6 do\n", r.n(200), r.n(4));
            for _ in 0..3 + r.n(6) {
                src += &stmt(&mut r, 2).replace("self", "self_");
            }
            src += &format!("        end\n    end\nend\nf{f}(obj)\ncheck()\n");
        }
        src + "print(ticks > 0)\n"
    };
    let results: Vec<usize> = std::thread::scope(|s| {
        let work: Vec<_> = (0..8u32)
            .map(|k| {
                s.spawn(move || {
                    let mut uses = 0;
                    for seed in k * 5..k * 5 + 5 {
                        let src = program(seed);
                        let run = |opt: bool| {
                            let asm = crate::compile_opts(&src, "t.nex", opt, &PathBuf::from("."), false)
                                .unwrap_or_else(|e| panic!("{}\n{src}", e[0]));
                            (run_asm(&asm), asm.matches("pop iy\n").count())
                        };
                        let ((plain, n0), (near, n1)) = (run(false), run(true));
                        assert_eq!(near, plain, "seed {seed}:\n{src}");
                        assert_eq!(n0, 1, "-O0: only in rt_esx");
                        uses += n1 - 2;
                    }
                    uses
                })
            })
            .collect();
        work.into_iter().map(|w| w.join().unwrap()).collect()
    });
    assert!(results.iter().sum::<usize>() > 300, "IY is used: {results:?}");
}

/// An index that wraps around (a byte 0 - 1, 255 + 1) is not taken as near.
#[test]
fn run_near_elements_wrap() {
    let src = r#"
struct P
    byte a
    byte b
    byte c
end
P ps[256]
function f(byte i) -> byte
    byte s = ps[i - 1].a + ps[i].a + ps[i + 1].a + ps[i - 1].b + ps[i + 1].b
    return s
end
ps[255].a = 1
ps[0].a = 2
ps[1].a = 4
ps[254].a = 8
ps[255].b = 16
ps[1].b = 32
ps[0].b = 64
print(f(0), f(255), f(1))
"#;
    let o0 = {
        let asm = crate::compile_opts(src, "t.nex", false, &PathBuf::from("."), false).unwrap();
        run_asm(&asm)
    };
    expect("r_near_wrap", src, &o0);
}

/// The self-hosted code generator must not bring in the drawing module.
/// Its strings/comments describe generated code, not calls made by this program.
#[test]
fn selfhost_codegen_needs_no_layer2_module() {
    for (name, src) in crate::SELFHOST_SOURCES {
        if ["codegen.lz80n", "parser_core.lz80n", "asset_info.lz80n", "buildlog.lz80n"].contains(name) {
            assert!(!crate::prelude::uses_layer2(&crate::prelude::references(&crate::lexer::lex(src).unwrap()).names), "{name} names something of the Layer 2 module");
        }
    }
}

/// Bootstrap: the code generator compiled by lz80nc (stage 1) compiles its
/// own source (stage 2). Stage 2 must make the same assembly as stage 1,
/// for test programs and for its own source (a fixed point).
#[test]
fn selfhost_bootstrap() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..");
    let rd = |p: &str| std::fs::read(root.join(p)).unwrap();
    let mut sh = SelfHost::new();
    let sources: Vec<(&str, Vec<u8>)> = vec![("in.lz80n", rd("selfhost/codegen.lz80n")), ("parser_core.lz80n", rd("selfhost/parser_core.lz80n")), ("asset_info.lz80n", rd("selfhost/asset_info.lz80n")), ("buildlog.lz80n", rd("selfhost/buildlog.lz80n"))];
    let as_refs = |v: &Vec<(&'static str, Vec<u8>)>| v.iter().map(|(n, d)| (*n, d.clone())).collect::<Vec<_>>();
    let srcs = as_refs(&sources);
    let refs: Vec<(&str, &[u8])> = srcs.iter().map(|(n, d)| (*n, d.as_slice())).collect();
    let t = std::time::Instant::now();
    let asm2 = sh.compile_files(&refs).unwrap_or_else(|e| panic!("stage 1 compiling codegen.lz80n: {e}"));
    eprintln!("stage 1 -> stage 2: {} lines of assembly, {:.1} s", asm2.lines().count(), t.elapsed().as_secs_f64());
    let out = crate::asm::assemble(&asm2, std::path::Path::new(".")).unwrap_or_else(|e| panic!("assembling stage 2: {}", e[0]));
    let stage1 = std::mem::replace(&mut sh.cg, (out.nex.clone().unwrap().1, out.symbols16()));
    // test programs: same assembly from both stages
    let progs = [
        "print(\"Hi\", 42)",
        "function f(byte n) -> word\n    if n < 2 then return 1 end\n    return n * f(n - 1)\nend\nstring s = \"x\" .. f(5)\nlong l = 100000 * 3\nprint(s, l)\n",
    ];
    for p in progs {
        let a2 = sh.compile(p).unwrap();
        let sh1 = SelfHost { lex: sh.lex.clone(), cg: stage1.clone(), assets: sh.assets.clone() };
        let a1 = sh1.compile(p).unwrap();
        assert!(a1 == a2, "stage 1 and stage 2 differ for:\n{p}");
    }
    // the fixed point
    let t = std::time::Instant::now();
    let asm3 = sh.compile_files(&refs).unwrap_or_else(|e| panic!("stage 2 compiling codegen.lz80n: {e}"));
    eprintln!("stage 2 -> stage 3: {:.1} s", t.elapsed().as_secs_f64());
    assert!(asm3 == asm2, "stage 2 compiles itself differently from stage 1");
}


/// lz80nc --export-selfhost, then the whole chain on the virtual SD card:
/// lexer.nex starts codegen.nex, which starts asm.nex (M_EXECCMD
/// `nexload`), which writes out.nex; out.nex prints what it should.
#[test]
fn selfhost_export_and_chain() {
    let dir = std::env::temp_dir().join("lz80n_export_test");
    let _ = std::fs::remove_dir_all(&dir);
    let built = crate::export_selfhost(&dir).unwrap();
    let mut base = crate::emu::EsxFs::default();
    for (name, data) in sd_files(&dir) {
        base.files.insert(name, data);
    }
    // each stage starts the next one (M_EXECCMD "nexload ...")
    let chain = |mut fs: crate::emu::EsxFs| {
        let mut next = "lexer.nex".to_string();
        let mut stages = vec![];
        loop {
            let (_, nex, syms) = built.iter().find(|b| b.0 == next).unwrap_or_else(|| panic!("no {next}"));
            stages.push(next.clone());
            let mut cpu = load_nex(nex).unwrap();
            fs.exec.clear();
            cpu.esx = Some(fs);
            let end = syms["__main_end"] as u16;
            let mut n = 0u64;
            while cpu.pc != end {
                cpu.tick().unwrap();
                n += 1;
                assert!(n < 4_000_000_000, "{next} did not finish");
                if !cpu.esx.as_ref().unwrap().exec.is_empty() {
                    break;
                }
            }
            fs = cpu.esx.unwrap();
            match fs.exec.first().and_then(|c| c.strip_prefix("nexload ")) {
                Some(n) => next = n.to_string(),
                None => break,
            }
        }
        for err in ["codegen.err", "assets.err", "asm.err"] {
            assert!(fs.files.get(err).is_none(), "{}", String::from_utf8_lossy(&fs.files[err]));
        }
        (stages, fs)
    };
    let prog = "function sq(word x) -> word\n    return x * x\nend\nstring s = \"sq\" .. sq(12)\nprint(s, 1000000 / 3)\n";
    let mut fs = base.clone();
    fs.files.insert("in.lz80n".into(), prog.as_bytes().to_vec());
    let (stages, fs) = chain(fs);
    assert_eq!(stages, ["lexer.nex", "codegen.nex", "asm.nex"]);
    let asm = String::from_utf8(fs.files["out.asm"].clone()).unwrap();
    let rust = crate::asm::assemble(&asm, &dir).unwrap();
    assert!(fs.files["out.nex"] == rust.nex.as_ref().unwrap().1, "out.nex differs from the Rust assembler's");
    let want = run("sh_chain", prog).unwrap();
    assert_eq!(run_asm(&asm), want);

    // with assets: lexer -> codegen -> assets -> asm; out.nex run as it is
    let ex = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../examples/assets");
    let prog = "asset sheet = \"assets/sprites.png\"\nasset pic = image(\"assets/badge.png\")\nasset zap = \"assets/zap.wav\"\nsprite_load(0, sheet)\nsprite[0].show(1)\nlayer2_visible(true)\ndraw_image(pic, 10, 20)\nsample_play(zap)\nprint(sprite[0].pattern, image_width(pic), sample_playing())\n";
    let mut fs = base.clone();
    fs.files.insert("in.lz80n".into(), prog.as_bytes().to_vec());
    for f in ["sprites.png", "badge.png", "zap.wav"] {
        fs.files.insert(format!("assets/{f}"), std::fs::read(ex.join(f)).unwrap());
    }
    let (stages, fs) = chain(fs);
    assert_eq!(stages, ["lexer.nex", "assets.nex", "codegen.nex", "asm.nex"]);
    let (want, rcpu) = run_with("sh_chain_assets", prog, |_| {}).unwrap();
    let mut cpu = load_nex(&fs.files["out.nex"]).unwrap();
    cpu.esx = Some(crate::emu::EsxFs::default());
    // the symbols of the program, from the Rust assembler on the same files
    let adir = std::env::temp_dir().join("lz80n_export_assets");
    let _ = std::fs::remove_dir_all(&adir);
    for (n, d) in &fs.files {
        let p = adir.join(n);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, d).unwrap();
    }
    let asm = String::from_utf8(fs.files["out.asm"].clone()).unwrap();
    let syms = crate::asm::assemble(&asm, &adir).unwrap().symbols16();
    let (putc, newline, end) = (syms["rt_putc"], syms["rt_newline"], syms["__main_end"]);
    let pchr = syms.get("rt_pp_chr").copied().unwrap_or(0xFFFF);
    // (an interrupt returning to rt_putc / rt_newline is not a new call)
    let (isr, mut prev) = (syms["__isr"], 0u16);
    let mut got = String::new();
    while cpu.pc != end {
        let from_isr = prev >= isr && prev < isr + 512;
        if !from_isr && (cpu.pc == putc || cpu.pc == pchr) && cpu.a != 10 {
            got.push(cpu.a as char);
        } else if !from_isr && cpu.pc == newline {
            got.push('\n');
        }
        prev = cpu.pc;
        cpu.tick().unwrap();
    }
    assert_eq!(got, want);
    assert_eq!(rcpu.patterns, cpu.patterns, "patterns");
    for page in 16u8..28 {
        assert_eq!(rcpu.pages.get(&page), cpu.pages.get(&page), "Layer 2 page {page}");
    }
}

/// Layer 2 graphics, palettes and hardware registers through the
/// self-hosted compiler: the same pictures as with lz80nc.
#[test]
fn selfhost_codegen_layer2() {
    let sh = SelfHost::new();
    let programs: &[&str] = &[
        r#"
layer2_visible(true)
layer2_clear(rgb(0, 0, 1))
for i = 0, 255 do plot(i, i % 192, byte(i)) end
hline(10, 100, 200, rgb(7, 7, 0))
vline(5, 0, 192, 0x1C)
line(0, 0, 255, 191, 0xE0)
line(255, 0, 0, 191, 0x03)
rect(20, 20, 60, 40, 0xFF)
fill_rect(100, 120, 50, 30, 0x92)
circle(128, 96, 50, 0x1F)
fill_circle(60, 150, 20, 0xE3)
ellipse(180, 60, 40, 20, 0x6D)
fill_ellipse(200, 150, 30, 15, 0x49)
triangle(10, 180, 60, 130, 110, 185, 0xFC)
fill_triangle(150, 10, 240, 40, 170, 90, 0x1C)
print(point(10, 100), point(0, 0), point(128, 46), rgb(7, 7, 3), TRANSPARENT)
print(layer2_width(), layer2_height())
"#,
        r#"
layer2_mode(L2_320)
layer2_clear(0)
for y = 0, 255, 17 do hline(0, byte(y), 320, byte(y)) end
for x = 0, 319, 13 do plot(x, 128, 0xFF) end
circle(160, 128, 100, 0xE0)
print(layer2_width(), layer2_height(), point(300, 128))
"#,
        r#"
palette(PAL_LAYER2, 5, rgb(1, 2, 3))
palette9(PAL_TEXT, 3, rgb9(7, 0, 7))
nextreg[0x4A] = 0x1C
byte r = 0x4A
print(nextreg[r], nextreg[0x4A] + 1)
border(3)
copper_begin()
copper_wait(96)
copper_move(0x4A, 0xE0)
copper_start()
port[0x123B] = 2
print(abs(-5), abs(7), min(3, 9), max(3, 9), min(-2, 5), max(word(70000 - 4465), 7))
print(frames() < 1000, kempston() & 0, key(KEY_A), random(1))
"#,
    ];
    for (i, src) in programs.iter().enumerate() {
        let (want, rcpu) = run_with(&format!("sh_l2_{i}"), src, |_| {}).unwrap();
        let asm = sh.compile(src).unwrap_or_else(|e| panic!("program {i}: self-hosted compiler: {e}\n{src}"));
        let (got, scpu) = run_asm_cpu(&asm);
        assert_eq!(got, want, "program {i}: output\n{src}");
        // the Layer 2 buffers (banks 8..17: pages 16..35)
        for page in 16u8..36 {
            let a = rcpu.pages.get(&page).cloned().unwrap_or_else(|| vec![0; 8192]);
            let b = scpu.pages.get(&page).cloned().unwrap_or_else(|| vec![0; 8192]);
            if let Some(k) = (0..8192).find(|&k| a[k] != b[k]) {
                panic!("program {i}: Layer 2 page {page} differs at {k}: lz80nc {:02X}, self-hosted {:02X}", a[k], b[k]);
            }
        }
        assert_eq!(rcpu.palettes, scpu.palettes, "program {i}: palettes");
        assert_eq!(rcpu.nextreg[0x4A], scpu.nextreg[0x4A], "program {i}: NextReg $4A");
        assert_eq!(rcpu.copper, scpu.copper, "program {i}: copper list");
        assert_eq!(rcpu.border, scpu.border, "program {i}: border");
    }
}

/// Structs and classes (fields, defaults, methods, `self`, inheritance,
/// `super`, struct arrays and values) and sprites compiled by the
/// self-hosted compiler: the same output and sprite attributes as with lz80nc.
#[test]
fn selfhost_codegen_structs() {
    let sh = SelfHost::new();
    let programs: &[&str] = &[
        r#"
struct Point
    sword x
    sword y
end
struct Rect
    Point a
    Point b
    byte tag = 7
    string name
    word w[3]
end
Point p = {3, -4}
Point q
q = p
q.x += 10
print(p.x, p.y, q.x, q.y)
Rect r
print(r.tag, len(r.name))
r = {{1, 2}, {30, 40}, 9, "box", {5, 6, 7}}
print(r.a.x, r.b.y, r.tag, r.name, r.w[0] + r.w[1] + r.w[2])
r.b = p
r.name = r.name .. "!"
print(r.b.x, r.b.y, r.name)
Point pts[4]
for i = 0, 3 do
    pts[i].x = sword(i) * 10
    pts[i].y = -sword(i)
end
sword sum = 0
for i = 0, 3 do sum += pts[i].x + pts[i].y end
print(sum, pts[2].x)
p = {p.y, p.x}
print(p.x, p.y)
function swap(Point a) -> Point
    return {a.y, a.x}
end
function area(Rect x) -> word
    return word(x.b.x - x.a.x) * word(x.b.y - x.a.y)
end
Point s = swap(q)
print(s.x, s.y, area(r), area({{0, 0}, {4, 5}}))
function name_of(Rect x) -> string
    return "R:" .. x.name
end
print(name_of(r), len(name_of(r)))
"#,
        r#"
class Counter
    word n = 100
    byte step = 1
    function bump()
        self.n += self.step
    end
    function get() -> word
        return self.n
    end
    function add(Counter other) -> word
        return self.n + other.n
    end
end
Counter c
c.bump()
c.bump()
print(c.get(), c.n)
Counter d = Counter(5, 2)
d.bump()
print(d.n, c.add(d), d.add(Counter(1, 1)))
Counter many[3]
many[1].bump()
for i = 0, 2 do write(many[i].get(), " ") end
print("")
class Ball
    word x
    word y
    sbyte dx = 1
    function init(word px, word py)
        self.x = px
        self.y = py
        self.dx = -1
    end
    function move()
        self.x = word(sword(self.x) + self.dx)
    end
    function describe() -> string
        return "ball " .. self.x .. "," .. self.y
    end
end
Ball b = Ball(10, 20)
b.move()
print(b.describe(), b.dx)
class Bouncy extends Ball
    byte bounces
    function move()
        super.move()
        self.bounces += 1
    end
    function fact(byte n) -> word
        if n <= 1 then return 1 end
        return word(n) * self.fact(n - 1)
    end
end
Bouncy y = Bouncy(50, 60)
y.move()
y.move()
Ball.move(y)
print(y.x, y.y, y.bounces, y.describe(), y.fact(6))
Ball copy = y
print(copy.x, copy.dx)
"#,
        r#"
for i = 0, 3 do
    sprite[i].position(word(i) * 20 + 32, 100)
    sprite[i].show(i)
end
sprite[1].mirror_x = true
sprite[1].update()
sprite[2].hide()
sprite[3].scale = 1
sprite[3].update()
print(sprite[0].id, sprite[3].id, sprite[0].x, sprite[1].x, sprite[0].overlaps(sprite[1]), sprite[3].visible)
"#,
    ];
    for (i, src) in programs.iter().enumerate() {
        let (want, rcpu) = run_with(&format!("sh_st_{i}"), src, |_| {}).unwrap();
        let asm = sh.compile(src).unwrap_or_else(|e| panic!("program {i}: self-hosted compiler: {e}\n{src}"));
        let (got, scpu) = run_asm_cpu(&asm);
        assert_eq!(got, want, "program {i}: output\n{src}");
        assert_eq!(rcpu.sprite_attr, scpu.sprite_attr, "program {i}: sprite attributes");
    }
}




/// Which examples the self-hosted compiler compiles (and assembles); a
/// report, not a check: `cargo test --release selfhost_codegen_examples -- --ignored --nocapture`.
#[test]
#[ignore]
fn selfhost_codegen_examples() {
    let sh = SelfHost::new();
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../examples");
    let mut names: Vec<_> = std::fs::read_dir(&root)
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "lz80n"))
        .collect();
    names.sort();
    // the assets and included files of the examples on the SD card
    let mut extra: Vec<(String, Vec<u8>)> = vec![];
    for sub in ["assets", "lib"] {
        for e in std::fs::read_dir(root.join(sub)).unwrap() {
            let p = e.unwrap().path();
            if p.metadata().unwrap().len() < 200_000 {
                extra.push((format!("{sub}/{}", p.file_name().unwrap().to_string_lossy()), std::fs::read(&p).unwrap()));
            }
        }
    }
    let dir = std::env::temp_dir().join("lz80n_sh_examples");
    for p in names {
        let src = std::fs::read_to_string(&p).unwrap();
        let name = p.file_name().unwrap().to_string_lossy().to_string();
        let mut srcs: Vec<(&str, &[u8])> = vec![("in.lz80n", src.as_bytes())];
        for (n, d) in &extra {
            srcs.push((n, d));
        }
        match sh.compile_sd(&srcs) {
            Ok((asm, files)) => {
                let _ = std::fs::remove_dir_all(&dir);
                for (n, d) in &files {
                    let p = dir.join(n);
                    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
                    std::fs::write(p, d).unwrap();
                }
                match crate::asm::assemble(&asm, &dir) {
                    Ok(_) => eprintln!("EXAMPLE ok {name}"),
                    Err(e) => eprintln!("EXAMPLE asm-error {name}: {}", e[0]),
                }
            }
            Err(e) => eprintln!("EXAMPLE skip {name}: {e}"),
        }
    }
}

/// A PNG with uncompressed (stored) deflate blocks, made by hand.
fn stored_png(w: u32, h: u32, ctype: u8, depth: u8, raw: &[u8]) -> Vec<u8> {
    fn crc32(d: &[u8]) -> u32 {
        let mut c = 0xFFFF_FFFFu32;
        for &b in d {
            c ^= b as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            }
        }
        !c
    }
    fn chunk(out: &mut Vec<u8>, t: &[u8], body: &[u8]) {
        out.extend((body.len() as u32).to_be_bytes());
        let mut c = t.to_vec();
        c.extend(body);
        out.extend(&c);
        out.extend(crc32(&c).to_be_bytes());
    }
    let mut z = vec![0x78, 0x01];
    let blocks: Vec<&[u8]> = raw.chunks(100).collect();
    for (i, b) in blocks.iter().enumerate() {
        z.push((i + 1 == blocks.len()) as u8);
        z.extend((b.len() as u16).to_le_bytes());
        z.extend((!(b.len() as u16)).to_le_bytes());
        z.extend(*b);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &x in raw {
        a = (a + x as u32) % 65521;
        b = (b + a) % 65521;
    }
    z.extend((b << 16 | a).to_be_bytes());
    let mut out = vec![137, 80, 78, 71, 13, 10, 26, 10];
    let mut ihdr = w.to_be_bytes().to_vec();
    ihdr.extend(h.to_be_bytes());
    ihdr.extend([depth, ctype, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &ihdr);
    // the image data in two IDAT chunks
    let half = z.len() / 2;
    chunk(&mut out, b"IDAT", &z[..half]);
    chunk(&mut out, b"IDAT", &z[half..]);
    chunk(&mut out, b"IEND", &[]);
    out
}

/// PNG files of many kinds, made with the png crate.
fn test_pngs() -> Vec<(String, Vec<u8>)> {
    let mut v = vec![];
    let mk = |w: u32, h: u32, color: png::ColorType, depth: png::BitDepth, data: &[u8], pal: Option<(&[u8], &[u8])>, trns: Option<&[u8]>, comp: png::Compression, filt: png::FilterType| {
        let mut out = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut out, w, h);
            enc.set_color(color);
            enc.set_depth(depth);
            enc.set_compression(comp);
            enc.set_filter(filt);
            if let Some((p, t)) = pal {
                enc.set_palette(p.to_vec());
                if !t.is_empty() {
                    enc.set_trns(t.to_vec());
                }
            }
            if let Some(t) = trns {
                enc.set_trns(t.to_vec());
            }
            let mut wr = enc.write_header().unwrap();
            wr.write_image_data(data).unwrap();
        }
        out
    };
    let mut seed = 12345u32;
    let mut rnd = move || {
        seed = seed.wrapping_mul(1103515245).wrapping_add(12345);
        (seed >> 16) as u8
    };
    use png::{BitDepth as D, ColorType as C, Compression as Z, FilterType as F};
    let (w, h) = (32u32, 16u32);
    let rgba: Vec<u8> = (0..w * h * 4).map(|i| if i % 4 == 3 { if i % 7 == 0 { 0 } else { 255 } } else { rnd() }).collect();
    let rgb: Vec<u8> = (0..w * h * 3).map(|_| rnd()).collect();
    let rgb16: Vec<u8> = (0..w * h * 6).map(|_| rnd()).collect();
    let rgba16: Vec<u8> = (0..w * h * 8).map(|_| rnd()).collect();
    let ga: Vec<u8> = (0..w * h * 2).map(|_| rnd()).collect();
    let gray: Vec<u8> = (0..w * h).map(|i| (i * 3) as u8).collect();
    let smooth: Vec<u8> = (0..w * h * 3).map(|i| (i / 40) as u8).collect();
    for (k, (filt, comp)) in [(F::NoFilter, Z::Fast), (F::Sub, Z::Best), (F::Up, Z::Default), (F::Avg, Z::Best), (F::Paeth, Z::Fast)].into_iter().enumerate() {
        v.push((format!("rgba{k}.png"), mk(w, h, C::Rgba, D::Eight, &rgba, None, None, comp, filt)));
        v.push((format!("smooth{k}.png"), mk(w, h, C::Rgb, D::Eight, &smooth, None, None, comp, filt)));
    }
    v.push(("rgb.png".into(), mk(w, h, C::Rgb, D::Eight, &rgb, None, Some(&[0, rgb[0], 0, rgb[1], 0, rgb[2]]), Z::Default, F::Paeth)));
    v.push(("rgb16.png".into(), mk(w, h, C::Rgb, D::Sixteen, &rgb16, None, None, Z::Default, F::Avg)));
    v.push(("rgba16.png".into(), mk(w, h, C::Rgba, D::Sixteen, &rgba16, None, None, Z::Best, F::Up)));
    v.push(("ga.png".into(), mk(w, h, C::GrayscaleAlpha, D::Eight, &ga, None, None, Z::Default, F::Sub)));
    v.push(("gray.png".into(), mk(w, h, C::Grayscale, D::Eight, &gray, None, Some(&[0, 9]), Z::Default, F::Paeth)));
    for (d, bits) in [(D::One, 1u32), (D::Two, 2), (D::Four, 4)] {
        let n = (w * bits).div_ceil(8) * h;
        let data: Vec<u8> = (0..n).map(|_| rnd()).collect();
        v.push((format!("gray{bits}.png"), mk(w, h, C::Grayscale, d, &data, None, None, Z::Default, F::Up)));
        let pal: Vec<u8> = (0..(3 << bits)).map(|_| rnd()).collect();
        let trns: Vec<u8> = (0..(1u32 << bits).min(3)).map(|i| (i * 100) as u8).collect();
        v.push((format!("pal{bits}.png"), mk(w, h, C::Indexed, d, &data, Some((&pal, &trns)), None, Z::Fast, F::NoFilter)));
    }
    let idx: Vec<u8> = (0..w * h).map(|_| rnd()).collect();
    let pal: Vec<u8> = (0..768).map(|_| rnd()).collect();
    v.push(("pal8.png".into(), mk(w, h, C::Indexed, D::Eight, &idx, Some((&pal, &[])), None, Z::Best, F::NoFilter)));
    // a stored (uncompressed) deflate stream
    let mut raw = vec![];
    for y in 0..h {
        raw.push((y % 5) as u8);
        raw.extend(&rgb[(y * w * 3) as usize..((y + 1) * w * 3) as usize]);
    }
    v.push(("stored.png".into(), stored_png(w, h, 2, 8, &raw)));
    v
}

/// The asset stage (selfhost/assets.lz80n) converts PNG and WAV files like
/// compiler/src/assets.rs: sprite patterns, pictures and samples.
#[test]
fn selfhost_assets_match_rust() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..");
    let src = std::fs::read_to_string(root.join("selfhost/assets.lz80n")).unwrap();
    let stage = build_in(&root.join("selfhost"), &src);
    let mut files = std::collections::HashMap::new();
    let mut list = String::new();
    let mut want: Vec<(String, Vec<u8>)> = vec![];
    let mut n = 0;
    let dir = std::env::temp_dir().join("lz80n_assets_test");
    std::fs::create_dir_all(&dir).unwrap();
    let mut pngs = test_pngs();
    for f in ["sprites.png", "ships.png", "badge.png", "landscape.png"] {
        pngs.push((format!("assets/{f}"), std::fs::read(root.join("examples/assets").join(f)).unwrap()));
    }
    for (name, data) in &pngs {
        let p = dir.join(name.replace('/', "_"));
        std::fs::write(&p, data).unwrap();
        // patterns, when it is a sheet of 16x16 cells
        if let Ok(a) = crate::assets::load(&p) {
            n += 1;
            list.push_str(&format!("p t{n} {name}\n"));
            want.push((format!("a_t{n}.bin"), a.bytes));
        }
        let img = crate::assets::load_image(&p).unwrap_or_else(|e| panic!("{name}: {e}"));
        n += 1;
        list.push_str(&format!("i t{n} {name}\n"));
        want.push((format!("a_t{n}.bin"), img.pages.concat()));
        want.push((format!("a_t{n}.msk"), vec![img.masked as u8]));
        files.insert(name.clone(), data.clone());
    }
    let mut wavs: Vec<(String, Vec<u8>)> = vec![];
    for f in ["boom.wav", "zap.wav", "hum.wav"] {
        wavs.push((format!("assets/{f}"), std::fs::read(root.join("examples/assets").join(f)).unwrap()));
    }
    // other formats and rates: 16-bit stereo, 44.1 kHz (resampled), 3 kHz
    let wav = |rate: u32, chans: u16, bits: u16, n: usize| {
        let data: Vec<u8> = (0..n * chans as usize * bits as usize / 8).map(|i| (i * 37 % 251) as u8).collect();
        let mut w = Vec::new();
        w.extend(b"RIFF");
        w.extend(&(36 + data.len() as u32).to_le_bytes());
        w.extend(b"WAVEfmt ");
        w.extend(&16u32.to_le_bytes());
        w.extend(&1u16.to_le_bytes());
        w.extend(&chans.to_le_bytes());
        w.extend(&rate.to_le_bytes());
        w.extend(&(rate * chans as u32 * bits as u32 / 8).to_le_bytes());
        w.extend(&(chans * bits / 8).to_le_bytes());
        w.extend(&bits.to_le_bytes());
        w.extend(b"LIST\x03\x00\x00\x00abc\x00");
        w.extend(b"data");
        w.extend(&(data.len() as u32).to_le_bytes());
        w.extend(data);
        w
    };
    wavs.push(("s16.wav".into(), wav(22050, 2, 16, 3000)));
    wavs.push(("s44.wav".into(), wav(44100, 1, 16, 5000)));
    wavs.push(("s3.wav".into(), wav(3000, 2, 8, 700)));
    for (name, data) in &wavs {
        let smp = crate::assets::wav_to_sample(data).unwrap();
        n += 1;
        list.push_str(&format!("w t{n} {name}\n"));
        want.push((format!("a_t{n}.bin"), smp.bytes));
        files.insert(name.clone(), data.clone());
    }
    // the declarations in a program: lexed, then the asset stage
    let mut prog = String::new();
    for line in list.lines() {
        let mut it = line.splitn(3, ' ');
        let (k, n, p) = (it.next().unwrap(), it.next().unwrap(), it.next().unwrap());
        if k == "i" {
            prog.push_str(&format!("asset {n} = image(\"{p}\")\n"));
        } else {
            prog.push_str(&format!("asset {n} = \"{p}\"\n"));
        }
    }
    files.insert("in.lz80n".into(), prog.into_bytes());
    let lexer_src = std::fs::read_to_string(root.join("selfhost/lexer.lz80n")).unwrap();
    let lex = build_sh(&lexer_src);
    let files = run_stage(&lex.0, &lex.1, files);
    assert!(files.contains_key("assets.on"), "the lexer should mark the assets");
    let out = run_stage(&stage.0, &stage.1, files);
    if let Some(e) = out.get("assets.err") {
        panic!("asset stage: {}\n{list}", String::from_utf8_lossy(e));
    }
    for (f, bytes) in want {
        let got = out.get(&f).unwrap_or_else(|| panic!("no {f}\n{list}"));
        if let Some(k) = (0..bytes.len().max(got.len())).find(|&k| bytes.get(k) != got.get(k)) {
            panic!("{f}: differs at {k} (lz80nc {:?}, self-hosted {:?}), lengths {} / {}\n{list}", bytes.get(k), got.get(k), bytes.len(), got.len());
        }
    }
}

/// Assets compiled by the self-hosted compiler (PNG patterns, .spr files,
/// pictures, samples): the same output, patterns, sprites and Layer 2
/// pages as with lz80nc.
#[test]
fn selfhost_codegen_assets() {
    let sh = SelfHost::new();
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..");
    let ex = root.join("examples");
    let spr: Vec<u8> = (0..512).map(|i| (i * 7) as u8).collect();
    std::fs::write(ex.join("assets/test_tmp.spr"), &spr).unwrap();
    let programs: &[&str] = &[
        r#"
asset sheet = "assets/sprites.png"
asset ships = "assets/ships.png"
asset more = "assets/test_tmp.spr"
sprite_load(0, sheet)
sprite_load(2, ships)
sprite_load(60, more)
sprites_visible(true, false)
for i = 0, 3 do
    sprite[i].position(word(i) * 40 + 32, 80)
    sprite[i].show(i)
end
print(sprite[1].pattern, sprite[3].x)
"#,
        r#"
asset landscape = image("assets/landscape.png")
asset badge = image("assets/badge.png")
const W = image_width(badge)
layer2_visible(true)
layer2_clear(0)
draw_image(landscape, 0, 40)
draw_image(badge, 100, 20)
draw_image(badge, -10, 180)
draw_image_part(badge, 200, 100, 8, 8, 16, 16)
draw_image_part(landscape, -4, 150, 32, 40, 64, 48)
draw_image(badge, 180, 60, FLIP_X)
draw_image(landscape, 20, 150, FLIP_Y)
byte fl = FLIP_X | FLIP_Y
draw_image_part(badge, 230, 2, 4, 3, 30, 20, fl)
layer2_copy(0, 40, 200, 60, 3, 44)
layer2_copy(0, 100, 90, 20, 5, 100)
print(W, image_height(badge), image_width(landscape), image_height(landscape))
far byte big[20000]
big[19999] = 5
print(big[19999] + 1)
"#,
        r#"
asset boom = "assets/boom.wav"
asset hum = "assets/hum.wav"
print(sample_playing())
sample_play(boom)
print(sample_playing())
sample_stop()
print(sample_playing())
sample_loop(hum)
vsync()
print(sample_playing())
sample_stop()
"#,
    ];
    let mut sd: Vec<(String, Vec<u8>)> = vec![];
    for f in ["sprites.png", "ships.png", "test_tmp.spr", "landscape.png", "badge.png", "boom.wav", "hum.wav"] {
        sd.push((format!("assets/{f}"), std::fs::read(ex.join("assets").join(f)).unwrap()));
    }
    // sets of patterns chosen by number
    let sets: Vec<String> = sprite_set_cases().into_iter().map(|c| c.0).collect();
    for k in 0..5 {
        let f = format!("assets/set{k}_tmp.spr");
        std::fs::write(ex.join(&f), sprite_set(k)).unwrap();
        sd.push((f, sprite_set(k)));
    }
    let programs: Vec<&str> = programs.iter().copied().chain(sets.iter().map(|s| s.as_str())).collect();
    let dir = std::env::temp_dir().join("lz80n_sh_assets");
    for (i, src) in programs.iter().enumerate() {
        let (want, rcpu) = run_with(&format!("sh_as_{i}"), src, |_| {}).unwrap();
        let mut srcs: Vec<(&str, &[u8])> = vec![("in.lz80n", src.as_bytes())];
        for (n, d) in &sd {
            srcs.push((n, d));
        }
        let (asm, files) = sh.compile_sd(&srcs).unwrap_or_else(|e| panic!("program {i}: self-hosted compiler: {e}\n{src}"));
        let _ = std::fs::remove_dir_all(&dir);
        for (n, d) in &files {
            let p = dir.join(n);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, d).unwrap();
        }
        let out = crate::asm::assemble(&asm, &dir).unwrap_or_else(|e| panic!("program {i}: assembler: {}", e[0]));
        let syms = out.symbols16();
        let mut cpu = load_nex(&out.nex.unwrap().1).unwrap();
        cpu.esx = Some(crate::emu::EsxFs::default());
        let (putc, newline, end) = (syms["rt_putc"], syms["rt_newline"], syms["__main_end"]);
        let pchr = syms.get("rt_pp_chr").copied().unwrap_or(0xFFFF);
        let (isr, mut prev) = (syms["__isr"], 0u16);
        let mut got = String::new();
        let mut n = 0u64;
        while cpu.pc != end {
            let from_isr = prev >= isr && prev < isr + 512;
            if !from_isr && (cpu.pc == putc || cpu.pc == pchr) && cpu.a != 10 {
                got.push(cpu.a as char);
            } else if !from_isr && cpu.pc == newline {
                got.push('\n');
            }
            prev = cpu.pc;
            cpu.tick().unwrap();
            n += 1;
            assert!(n < 500_000_000, "program {i} did not finish");
        }
        assert_eq!(got, want, "program {i}: output\n{src}");
        assert_eq!(rcpu.patterns, cpu.patterns, "program {i}: patterns");
        assert_eq!(rcpu.sprite_attr, cpu.sprite_attr, "program {i}: sprites");
        for page in 16u8..28 {
            let a = rcpu.pages.get(&page).cloned().unwrap_or_else(|| vec![0; 8192]);
            let b = cpu.pages.get(&page).cloned().unwrap_or_else(|| vec![0; 8192]);
            if let Some(k) = (0..8192).find(|&k| a[k] != b[k]) {
                panic!("program {i}: Layer 2 page {page} differs at {k}: lz80nc {:02X}, self-hosted {:02X}", a[k], b[k]);
            }
        }
    }
    let _ = std::fs::remove_file(ex.join("assets/test_tmp.spr"));
    for k in 0..5 {
        let _ = std::fs::remove_file(ex.join(format!("assets/set{k}_tmp.spr")));
    }
}


/// Arrays of more dimensions (globals, locals, far, struct fields,
/// initializer rows), string constants and the string / number built-ins
/// compiled by the self-hosted compiler: the same output as with lz80nc.
#[test]
fn selfhost_codegen_arrays_strings() {
    let sh = SelfHost::new();
    let programs: &[&str] = &[
        r#"
byte m[3][4] = {{1, 2, 3}, {4, 5, 6, 7}, {8}}
word w[2][2][3]
sword flat[][3] = {1, 2, 3, 4, 5, 6, 7}
for y = 0, 2 do
    for x = 0, 3 do write(m[y][x], " ") end
end
print("")
for a = 0, 1 do
    for b = 0, 1 do
        for c = 0, 2 do w[a][b][c] = word(a) * 100 + word(b) * 10 + word(c) end
    end
end
print(w[1][0][2], w[0][1][1], w[1][1][2], flat[2][0], flat[1][2])
m[2][3] += 40
print(m[2][3], addr(m[1][0]) - addr(m))
far word big[100][50]
big[99][49] = 1234
big[3][7] = 37
print(big[99][49], big[3][7], big[3][8])
function local_grid() -> word
    byte g[2][3] = {{9, 8, 7}, {6, 5}}
    g[1][2] = 4
    return word(g[0][0]) * 100 + word(g[1][1]) * 10 + g[1][2]
end
print(local_grid())
struct Board
    byte cells[3][3]
    byte turn
end
Board bd
bd.cells[1][2] = 5
bd.cells[2][2] = 9
bd.turn = 1
print(bd.cells[1][2] + bd.cells[2][2], bd.turn)
Board boards[2]
boards[1].cells[0][1] = 3
print(boards[1].cells[0][1], boards[0].cells[0][1])
string names[2][2] = {{"a", "b"}, {"c"}}
print(names[0][1], names[1][0], len(names[1][1]))
"#,
        r#"
const TITLE = "LZ80N"
const N = 3
string parts[] = {TITLE, "next"}
print(TITLE, len(TITLE), parts[0] .. "/" .. parts[1])
string s = "Hello, World"
print(upper(s), lower(s), sub(s, 7, 5), sub(s, 10, 9), len(sub(s, 20, 3)))
print(find(s, "World"), find(s, "xyz"), find(upper(s), lower("LD")), find(s, sub("o, W", 0, 2)))
print(val("-45"), val("7up"), val(""), val(sub("x123", 1, 3)) + 1)
print(clamp(5, 1, 3), clamp(-5, -2, 9), clamp(200, 10, 100), clamp(word(70), 1, 50))
print(sqrt(0), sqrt(16), sqrt(1000), sqrt(65535))
string t = upper("abc") .. sub(TITLE, 2, N)
print(t)
"#,
    ];
    for (i, src) in programs.iter().enumerate() {
        let want = run(&format!("sh_ar_{i}"), src).unwrap();
        let asm = sh.compile(src).unwrap_or_else(|e| panic!("program {i}: self-hosted compiler: {e}\n{src}"));
        assert_eq!(run_asm(&asm), want, "program {i}\n{src}");
    }
}

/// `fixed` / `fixed16` arithmetic, conversions, constants, arrays, fields
/// and the math built-ins compiled by the self-hosted compiler: the same
/// output as with lz80nc.
#[test]
fn selfhost_codegen_fixed() {
    let sh = SelfHost::new();
    let programs: &[&str] = &[
        r#"
const G = 0.25
const BIG = 300.5
fixed v = 1.5
fixed g = G
word n = 3
v += g * 2
print(v, v * n, v / 2, -v, v * 1.5, v / 0.75, v % 1, v >> 1, v << 2)
print(fixed(n) + 0.5, sword(-1.25), byte(v), round(2.5), round(-2.5), round(v))
print(v > 1, v < g, v == 2, abs(-v), min(v, g), max(v, 3), clamp(v, 0, 1.75))
fixed arr[] = {0.5, 1, -2.25}
print(arr[0] + arr[1] + arr[2])
struct Body
    fixed x
    fixed vy
    byte tag = 3
end
Body b
b.x = 1.5
b.vy = -0.5
for i = 1, 4 do
    b.vy += G
    b.x += b.vy
end
print(b.x, b.vy)
function half(fixed f) -> fixed
    return f / 2
end
print(half(5), half(v) * half(v))
string s = "v=" .. v .. " g=" .. g
print(s)
print(sin(0), sin(64), cos(0), sin(32), cos(128), atan2(1, 1), atan2(-1.0, -1.0), atan2(0, 5))
print(sqrt(2.0), sqrt(16.0), sqrt(-1.0), sqrt(100))
"#,
        r#"
fixed16 sum = 0
for k = 1, 1000 do sum += 0.001 end
print(sum)
fixed16 a = 1000.25
fixed16 b = -3.5
print(a + b, a - b, a * b, a / b, a * 3, a / 4, -a, a > b, a == 1000.25)
fixed f = 2.75
print(fixed16(f) + a, fixed(b), long(a), sword(b), fixed16(7), fixed16(20000) / 2)
long l = 5
print(fixed16(l) * 1.5, BIG16, a >> 2, b << 1)
const BIG16 = 12345.5
fixed16 t[] = {1.5, -2, 30000.125}
print(t[0] + t[1] + t[2], min(a, b), max(a, b), abs(b))
"#,
    ];
    for (i, src) in programs.iter().enumerate() {
        let want = run(&format!("sh_fx_{i}"), src).unwrap();
        let asm = sh.compile(src).unwrap_or_else(|e| panic!("program {i}: self-hosted compiler: {e}\n{src}"));
        assert_eq!(run_asm(&asm), want, "program {i}\n{src}");
    }
}

/// Interrupt handlers (frame, raster lines, the frame line itself, 32-bit
/// code in a handler) compiled by the self-hosted compiler: the same output
/// and raster state as with lz80nc.
#[test]
fn selfhost_codegen_interrupts() {
    let sh = SelfHost::new();
    let programs: &[&str] = &[
        r#"
byte hits = 0
byte ticks = 0
interrupt raster(0)
    nextreg[0x4A] = 0xE0
end
interrupt raster(100)
    nextreg[0x4A] = 0x1C
    hits += 1
end
interrupt frame
    ticks += 1
end
word f0 = frames()
pause(10)
print(frames() - f0, hits >= 9 and hits <= 11, ticks >= 9 and ticks <= 11)
"#,
        "byte n = 0\ninterrupt frame\n    n += 1\nend\npause(5)\nprint(n, frames())",
        r#"
long total = 0
word calls = 0
function bump(word k)
    calls += k
end
interrupt raster(192)
    total += 100000
    bump(2)
end
interrupt raster(250)
    nextreg[0x4A] = 3
end
long x = 7
pause(4)
x = x * 1000 + 5
print(x, total >= 300000, calls >= 6)
"#,
    ];
    for (i, src) in programs.iter().enumerate() {
        let (want, rcpu) = run_with(&format!("sh_irq_{i}"), src, |_| {}).unwrap();
        let asm = sh.compile(src).unwrap_or_else(|e| panic!("program {i}: self-hosted compiler: {e}\n{src}"));
        let (got, scpu) = run_asm_cpu(&asm);
        assert_eq!(got, want, "program {i}\n{src}");
        assert_eq!(rcpu.nextreg[0x22] & 0b110, scpu.nextreg[0x22] & 0b110, "program {i}: line interrupt");
        for line in [50usize, 150, 200, 260] {
            assert_eq!(rcpu.line_state[line].0[0x4A], scpu.line_state[line].0[0x4A], "program {i}: line {line}");
        }
    }
}

/// A main program too large for the resident area: the self-hosted
/// compiler moves its statements into code pages (chunks called in order).
#[test]
fn selfhost_codegen_large_main() {
    let sh = SelfHost::new();
    let mut src = String::from("word x = 1\nword y = 0\n");
    for b in 0..80 {
        src.push_str("if x ~= 12345 then\n");
        for k in 0..20 {
            src.push_str(&format!("    x = x * 3 + {}\n    y = y ~ x\n", b * 20 + k));
        }
        src.push_str("end\n");
        if b % 10 == 0 {
            src.push_str("print(x, y)\n");
        }
    }
    src.push_str("print(x, y)\n");
    let want = run("sh_big", &src).unwrap();
    let asm = sh.compile(&src).unwrap_or_else(|e| panic!("self-hosted compiler: {e}"));
    assert!(asm.contains("__mc_0_bank:"), "the main program should be in code pages");
    assert_eq!(run_asm(&asm), want);
}

/// Music: the asset stage renders a .pt3 module into the same AY register
/// stream as compiler/src/pt3.rs, and a program playing it compiled by the
/// self-hosted compiler leaves the AY chips as with lz80nc.
#[test]
fn selfhost_codegen_music() {
    let sh = SelfHost::new();
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..");
    let tune = std::fs::read(root.join("examples/assets/tune.pt3")).unwrap();
    let (want_bytes, want_loop) = crate::pt3::encode(&crate::pt3::render(&tune).unwrap());
    let programs: &[&str] = &[
        "asset tune = \"assets/tune.pt3\"\nmusic_play(tune, 1)\nfor i = 1, 150 do vsync() end\nprint(music_playing())\nmusic_stop()\nprint(music_playing())\n",
        "asset tune = \"assets/tune.pt3\"\ncpu_speed(0)\nmusic_once(tune)\nword t = frames()\nwhile music_playing() do vsync() end\nprint(frames() - t)\n",
    ];
    let dir = std::env::temp_dir().join("lz80n_sh_music");
    for (i, src) in programs.iter().enumerate() {
        let (want, rcpu) = run_with(&format!("sh_mus_{i}"), src, |_| {}).unwrap();
        let (asm, files) = sh
            .compile_sd(&[("in.lz80n", src.as_bytes()), ("assets/tune.pt3", &tune)])
            .unwrap_or_else(|e| panic!("program {i}: self-hosted compiler: {e}"));
        let got_bytes = &files["a_tune.bin"];
        if let Some(k) = (0..want_bytes.len().max(got_bytes.len())).find(|&k| want_bytes.get(k) != got_bytes.get(k)) {
            panic!("the rendered stream differs at {k}: pt3.rs {:?}, assets.lz80n {:?}", want_bytes.get(k), got_bytes.get(k));
        }
        let inf = &files["a_tune.inf"];
        assert_eq!(u32::from_le_bytes(inf[4..8].try_into().unwrap()) as usize, want_loop, "loop offset");
        let _ = std::fs::remove_dir_all(&dir);
        for (n, d) in &files {
            let p = dir.join(n);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, d).unwrap();
        }
        let out = crate::asm::assemble(&asm, &dir).unwrap_or_else(|e| panic!("program {i}: assembler: {}", e[0]));
        let syms = out.symbols16();
        let mut cpu = load_nex(&out.nex.unwrap().1).unwrap();
        cpu.esx = Some(crate::emu::EsxFs::default());
        let (putc, newline, end) = (syms["rt_putc"], syms["rt_newline"], syms["__main_end"]);
        let pchr = syms.get("rt_pp_chr").copied().unwrap_or(0xFFFF);
        let (isr, mut prev) = (syms["__isr"], 0u16);
        let mut got = String::new();
        let mut n = 0u64;
        while cpu.pc != end {
            let from_isr = prev >= isr && prev < isr + 512;
            if !from_isr && (cpu.pc == putc || cpu.pc == pchr) && cpu.a != 10 {
                got.push(cpu.a as char);
            } else if !from_isr && cpu.pc == newline {
                got.push('\n');
            }
            prev = cpu.pc;
            cpu.tick().unwrap();
            n += 1;
            assert!(n < 2_000_000_000, "program {i} did not finish");
        }
        assert_eq!(got, want, "program {i}: output");
        assert_eq!(rcpu.ay, cpu.ay, "program {i}: AY registers");
    }
}

/// The editor (ide.nex) on the virtual SD card, driven by an ide.key
/// script: type a program, save it, Build -> Compile; the compiler chain
/// comes back to the editor, which shows the result (and, after an error,
/// puts the cursor on its line).
#[test]
fn selfhost_ide() {
    let dir = std::env::temp_dir().join("lz80n_export_editor");
    let _ = std::fs::remove_dir_all(&dir);
    let built = crate::export_selfhost(&dir).unwrap();
    let mut base = crate::emu::EsxFs::default();
    for (name, data) in sd_files(&dir) {
        base.files.insert(name, data);
    }
    // one program: until its end or until it starts the next one
    let run = |name: &str, fs: crate::emu::EsxFs| -> (crate::emu::EsxFs, crate::emu::Cpu, Option<String>) {
        let (_, nex, syms) = built.iter().find(|b| b.0 == name).unwrap_or_else(|| panic!("no {name}"));
        let mut cpu = load_nex(nex).unwrap();
        let mut fs = fs;
        fs.exec.clear();
        cpu.esx = Some(fs);
        let end = syms["__main_end"] as u16;
        let mut n = 0u64;
        while cpu.pc != end {
            cpu.tick().unwrap();
            n += 1;
            assert!(n < 4_000_000_000, "{name} did not finish");
            if !cpu.esx.as_ref().unwrap().exec.is_empty() {
                break;
            }
        }
        eprintln!("{name}: {:.2} s at 28 MHz", cpu.t_states as f64 / 28e6);
        let fs = cpu.esx.take().unwrap();
        // esxDOS (and the dot command nexload) with the ROM and the system
        // variables mapped
        assert!(!fs.mmu_not_rom, "{name}: esxDOS called without ROM / bank 5 in slots 0-2");
        let next = fs.exec.first().and_then(|c| c.strip_prefix("nexload ")).map(String::from);
        (fs, cpu, next)
    };
    // a screen row of the 80x32 tilemap at $6000
    let row = |cpu: &crate::emu::Cpu, r: usize| -> String {
        (0..80).map(|c| cpu.mem[0x6000 + r * 160 + c * 2] as char).collect::<String>().trim_end().to_string()
    };
    // EXTEND + key, cursor keys
    let ext = |c: u8| 0x80 | c;
    let (left, up) = (3u8, 1u8);
    // the editor types, saves (Save as prompt), compiles, then the chain
    // comes back to it
    let edit_and_compile = |script: Vec<u8>, extra: &[(&str, &[u8])]| {
        let mut fs = base.clone();
        for (n, d) in extra {
            fs.files.insert(n.to_string(), d.to_vec());
        }
        fs.files.insert("ide.key".into(), script);
        let (mut fs, cpu, next) = run("ide.nex", fs);
        assert_eq!(next.as_deref(), Some("lexer.nex"), "status: {}", row(&cpu, 31));
        for f in ["ide.on", "chain.on", "in.lz80n", "ide.ses"] {
            assert!(fs.files.contains_key(f), "no {f}");
        }
        let mut stages = vec![];
        let mut next = "lexer.nex".to_string();
        let mut backdrop = vec![];
        loop {
            stages.push(next.clone());
            let (f, scpu, n) = run(&next, fs);
            if backdrop.is_empty() {
                backdrop = (0..32).map(|r| row(&scpu, r)).collect();
            }
            fs = f;
            match n {
                Some(n) => next = n,
                None => panic!("the chain ended at {next} without the editor"),
            }
            if next == "ide.nex" {
                break;
            }
        }
        // the editor again, with an empty script: it shows the result and ends
        fs.files.insert("ide.key".into(), vec![]);
        let (fs, cpu, next) = run("ide.nex", fs);
        assert_eq!(next, None);
        assert!(!fs.files.contains_key("ide.on"), "ide.on left behind");
        // behind the stages' window: the IDE's screen (ide.scr) as it was
        assert!(backdrop[0].contains("File  Edit  Search  Build  Help"), "{}", backdrop[0]);
        assert!(backdrop[31].contains("Compiling..."), "{}", backdrop[31]);
        assert!(!fs.files.contains_key("ide.scr"), "ide.scr left behind");
        (stages, fs, cpu, backdrop)
    };
    let mut script = b"function sq(word x) -> word\rreturn x * x\rend\rprint(\"sq\", sq(1))".to_vec();
    script.extend([left, left, b'2']);
    script.extend([ext(b's')]);
    script.extend(b"prog.lz80n\r");
    script.push(ext(b'b'));
    let (stages, fs, cpu, backdrop) = edit_and_compile(script, &[]);
    assert_eq!(stages, ["lexer.nex", "codegen.nex", "asm.nex"]);
    assert_eq!(backdrop[1], "   1 function sq(word x) -> word");
    assert!(backdrop[0].ends_with("prog.lz80n"), "{}", backdrop[0]);
    // (ENTER indents the line after `function`, `end` goes back by itself)
    let prog = "function sq(word x) -> word\n    return x * x\nend\nprint(\"sq\", sq(12))\n";
    assert_eq!(String::from_utf8_lossy(&fs.files["prog.lz80n"]), prog);
    assert_eq!(fs.files["in.lz80n"], fs.files["prog.lz80n"]);
    assert!(row(&cpu, 31).contains("compiled: out.nex"), "status: {}", row(&cpu, 31));
    // the build log of the stages, shown in a box at the bottom
    let log = String::from_utf8_lossy(&fs.files["build.log"]).to_string();
    let lines: Vec<&str> = log.lines().collect();
    assert_eq!(lines[0], "LZ80N: compiling prog.lz80n", "{log}");
    for (i, stage) in ["lexer: ", "codegen: ", "asm: "].iter().enumerate() {
        assert!(lines[i + 1].starts_with(stage) && lines[i + 1].ends_with(" s)"), "{log}");
    }
    let screen: Vec<String> = (0..32).map(|r| row(&cpu, r)).collect();
    let top = screen.iter().position(|l| l.contains("Build output")).expect("no build output box");
    assert!(screen[top + 1].contains("LZ80N: compiling prog.lz80n"), "{}", screen[top + 1]);
    assert!(screen[top + 4].contains("asm: "), "{}", screen[top + 4]);
    assert!(row(&cpu, 0).contains("prog.lz80n"), "menu bar: {}", row(&cpu, 0));
    assert_eq!(row(&cpu, 1), "   1 function sq(word x) -> word");
    assert_eq!(row(&cpu, 4), "   4 print(\"sq\", sq(12))");
    // the highlighting: `function` a keyword, `word` a type
    let attr = |r: usize, c: usize| cpu.mem[0x6000 + r * 160 + c * 2 + 1] >> 1;
    assert_eq!((attr(1, 5), attr(1, 17), attr(4, 11)), (21, 22, 24));
    let asm = String::from_utf8(fs.files["out.asm"].clone()).unwrap();
    assert_eq!(run_asm(&asm), crate::tests::run("sh_editor", prog).unwrap());

    // an error: the editor comes back with the cursor on its line
    let mut script = b"print(1)\rprint(nope)".to_vec();
    script.extend([ext(up), ext(b's')]);
    script.extend(b"bad.lz80n\r");
    script.push(ext(b'b'));
    let (stages, fs, cpu, _) = edit_and_compile(script, &[]);
    assert_eq!(stages, ["lexer.nex", "codegen.nex"]);
    assert!(fs.files.contains_key("codegen.err"));
    let status = row(&cpu, 31);
    assert!(status.contains("error 2:7"), "status: {status}");
    let log = String::from_utf8_lossy(&fs.files["build.log"]).to_string();
    assert!(log.lines().last().unwrap().starts_with("error 2:7 "), "{log}");
    assert!(status.contains("Ln     2"), "status: {status}");
    let ses = String::from_utf8_lossy(&fs.files["ide.ses"]).to_string();
    assert!(ses.starts_with("bad.lz80n\n1\n6\n"), "ide.ses: {ses:?}");

    // an error in an included file: the IDE opens it (the main file stays)
    let mut script = b"include \"inc.lz80n\"\rprint(1)".to_vec();
    script.extend([ext(b's')]);
    script.extend(b"main.lz80n\r");
    script.push(ext(b'b'));
    let (_, fs, cpu, _) = edit_and_compile(script, &[("inc.lz80n", b"print(2)\nprint(nope)\n")]);
    let status = row(&cpu, 31);
    assert!(status.contains("error inc.lz80n:2:7"), "status: {status}");
    assert!(status.contains("Ln     2"), "status: {status}");
    // two tabs: the main program in brackets, the included file (open)
    let bar = row(&cpu, 0);
    assert!(bar.ends_with("[main.lz80n] inc.lz80n"), "menu bar: {bar}");
    let at = bar.find(" inc.lz80n").unwrap() + 1;
    let attr0 = |c: usize| cpu.mem[0x6000 + c * 2 + 1] >> 1;
    assert_eq!((attr0(at), attr0(at - 3)), (29, 28), "the open tab highlighted");
    assert_eq!(row(&cpu, 2), "   2 print(nope)");
    let ses = String::from_utf8_lossy(&fs.files["ide.ses"]).to_string();
    let lines: Vec<&str> = ses.lines().collect();
    assert!(lines[0] == "inc.lz80n" && lines[5] == "main.lz80n" && lines[6] == "2 1", "ide.ses: {ses:?}");
    assert!(lines[7] == "main.lz80n" && lines[12] == "inc.lz80n", "ide.ses: {ses:?}");

    // the mouse arrow during a compile: a stage shows it where the IDE left it
    // (ide.ptr), the frame interrupt moves it, and it is written back
    {
        let mut fs = base.clone();
        fs.files.insert("in.lz80n".into(), b"print(1)\n".to_vec());
        fs.files.insert("ide.on".into(), b"in.lz80n\n".to_vec());
        let mut scr = vec![b' '; 5120];
        scr.extend(vec![0u8; 54 + 256]);
        fs.files.insert("ide.scr".into(), scr);
        fs.files.insert("ide.ptr".into(), vec![1, 100, 0, 80, 0]);
        let (_, nex, _) = built.iter().find(|b| b.0 == "lexer.nex").unwrap();
        let mut cpu = load_nex(nex).unwrap();
        fs.exec.clear();
        cpu.esx = Some(fs);
        let mut n = 0u64;
        let mut f = cpu.frame_count;
        while cpu.esx.as_ref().unwrap().exec.is_empty() {
            cpu.tick().unwrap();
            n += 1;
            assert!(n < 400_000_000, "lexer.nex did not finish");
            if cpu.frame_count != f {
                f = cpu.frame_count;
                cpu.mouse[0] = cpu.mouse[0].wrapping_add(2);
            }
        }
        assert!(cpu.nextreg[0x15] & 1 != 0, "sprites on");
        let ptr = &cpu.esx.as_ref().unwrap().files["ide.ptr"];
        let x = ptr[1] as u16 | (ptr[2] as u16) << 8;
        assert!(ptr[0] == 1 && x > 100 && ptr[3] == 80, "ide.ptr: {ptr:?}");
    }

    // Build -> Export: the program and the folder data beside its source, into export/
    let png = std::fs::read(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../examples/assets/badge.png")).unwrap();
    let big: Vec<u8> = (0..3000u32).map(|i| (i * 7) as u8).collect();
    let game: [(&str, &[u8]); 6] = [
        ("game/main.lz80n", b"include \"part.lz80n\"\nprint(hit())\nasset p = image(\"p.png\")\n"),
        ("game/part.lz80n", b"function hit() -> byte\n    return 7\nend\n"),
        ("game/p.png", &png),
        ("game/data/one.lev", &big),
        ("game/data/more/two.lev", b"two"),
        ("ide.ses", b"game/part.lz80n\n0\n0\n0\n0\ngame/main.lz80n\n"),
    ];
    let (_, fs, cpu, _) = edit_and_compile(vec![ext(b'E')], &game);
    assert!(row(&cpu, 31).contains("exported: game/export/main.nex and 2 files"), "status: {}", row(&cpu, 31));
    assert!(fs.files["game/export/main.nex"] == fs.files["out.nex"]);
    assert!(fs.files["game/export/data/one.lev"] == big && fs.files["game/export/data/more/two.lev"] == b"two");
    assert_eq!(fs.made.iter().map(|s| s.as_str()).collect::<Vec<_>>(), ["game/export", "game/export/data", "game/export/data/more"]);
    assert!(!fs.files.contains_key("ide.exp"));

    // EXT CAPS+O in the line of a picture, a sound ...: it is shown, a key goes back to the IDE
    let asset = |n: &str| std::fs::read(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../examples/assets").join(n)).unwrap();
    for (line, name, data) in [
        ("asset p = image(\"p.png\")", "game/p.png", png.clone()),
        ("asset p = \"b.wav\"", "game/b.wav", asset("boom.wav")),
        ("asset p = \"t.pt3\"", "game/t.pt3", asset("tune.pt3")),
        ("asset p = \"s.spr\"", "game/s.spr", (0..768u32).map(|i| i as u8).collect()),
    ] {
    let mut fs = base.clone();
    fs.files.insert(name.into(), data);
    fs.files.insert("game/main.lz80n".into(), format!("print(1)\n\n{line}\n").into_bytes());
    fs.files.insert("ide.ses".into(), b"game/main.lz80n\n2\n0\n0\n0\ngame/main.lz80n\n".to_vec());
    fs.files.insert("ide.key".into(), vec![ext(b'O')]);
    let mut next = "ide.nex".to_string();
    while next != "out.nex" {
        let (f, cpu, n) = run(&next, fs);
        fs = f;
        next = n.unwrap_or_else(|| panic!("{next} ended: {}", row(&cpu, 31)));
        assert!(!fs.files.contains_key("assets.err") && !fs.files.contains_key("codegen.err"), "{:?}", fs.files.get("in.lz80n").map(|d| String::from_utf8_lossy(d)));
    }
    let mut cpu = load_nex(&fs.files["out.nex"]).unwrap();
    fs.exec.clear();
    cpu.esx = Some(fs);
    let mut n = 0u64;
    let f = cpu.frame_count;
    while cpu.esx.as_ref().unwrap().exec.is_empty() {
        cpu.tick().unwrap();
        n += 1;
        assert!(n < 400_000_000, "the picture did not go back to the IDE");
        cpu.keys = [0x1F; 8];
        if (100..110).contains(&(cpu.frame_count - f)) {
            cpu.keys[7] = 0x1E;
        }
    }
    let mut fs = cpu.esx.take().unwrap();
    assert_eq!(fs.exec, ["nexload ide.nex"]);
    fs.files.insert("ide.key".into(), vec![]);
    let (fs, cpu, _) = run("ide.nex", fs);
    assert_eq!(row(&cpu, 3), format!("   3 {line}"));
    assert!(row(&cpu, 31).starts_with(" Ln     3") && !fs.files.contains_key("ide.view"), "{}", row(&cpu, 31));
    assert!(!row(&cpu, 20).contains("Build output"));
    }

    // a program in a folder (examples/): opened with the file browser; its
    // include and its picture are relative to that folder
    let prog = b"include \"lib/two.lz80n\"\nasset pic = image(\"assets/p.png\")\nprint(two(), image_width(pic))\n";
    let extra: [(&str, &[u8]); 3] = [
        ("examples/m.lz80n", prog),
        ("examples/lib/two.lz80n", b"function two() -> byte\n    return 2\nend\n"),
        ("examples/assets/p.png", &png),
    ];
    // File -> Open: examples/ (the first folder), m.lz80n (the letter m), compile
    let script = vec![0x80 | b'o', 13, b'm', 13, 0x80 | b'b'];
    let (stages, fs, cpu, _) = edit_and_compile(script, &extra);
    assert_eq!(stages, ["lexer.nex", "assets.nex", "codegen.nex", "asm.nex"]);
    assert!(row(&cpu, 31).contains("compiled: out.nex"), "status: {}", row(&cpu, 31));
    assert!(row(&cpu, 0).contains("examples/m.lz80n"), "{}", row(&cpu, 0));
    // the picture was converted from examples/assets/p.png
    assert!(fs.files.contains_key("a_pic.bin"), "no a_pic.bin");
    let log = String::from_utf8_lossy(&fs.files["build.log"]).to_string();
    assert!(log.starts_with("LZ80N: compiling examples/m.lz80n"), "{log}");
}

/// The editor reads the keyboard matrix: letters, SYMBOL SHIFT symbols,
/// CAPS SHIFT letters and CAPS+0 (DELETE).
#[test]
fn selfhost_ide_keyboard() {
    let src = include_str!("../../selfhost/ide.lz80n");
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../selfhost");
    let asm = crate::compile_main(src, Some(&dir.join("ide.lz80n")), "ide.nex", true, &dir, false).unwrap();
    let out = crate::asm::assemble(&asm, &dir).unwrap();
    let mut cpu = load_nex(&out.nex.unwrap().1).unwrap();
    // (ide.on: as after a compile, no splash screen)
    cpu.esx = Some(crate::emu::EsxFs::with_files(&[("ide.on", b"")]));
    // (half-row, bit) of the keys; CAPS = (0, 0), SYMBOL = (7, 1)
    let (caps, sym) = ((0usize, 0u8), (7usize, 1u8));
    let keys: Vec<Vec<(usize, u8)>> = vec![
        vec![(6, 4)],         // h
        vec![(5, 2)],         // i
        vec![sym, (6, 1)],    // =
        vec![caps, (2, 4)],   // T
        vec![(4, 1)],         // 9
        vec![caps, (4, 0)],   // DELETE
        vec![(1, 0)],         // a
        vec![caps, (3, 4)],   // cursor left (CAPS+5)
        vec![caps, (3, 4)],
        vec![(1, 1)],         // s
        vec![caps, (4, 0)],   // DELETE
        vec![(6, 2)],         // k
        vec![caps, (4, 2)],   // cursor right (CAPS+8)
        vec![(6, 3)],         // j
        vec![(6, 0)],         // ENTER
        vec![(6, 1)],         // l
        vec![caps, (4, 3)],   // cursor up (CAPS+7)
        vec![(6, 3)],         // j
        vec![caps, (4, 4)],   // cursor down (CAPS+6)
        vec![(6, 2)],         // k
        vec![(8, 1)],         // the Next's cursor left key (NextReg $B0 bit 1)
        vec![(6, 3)],         // j
    ];
    let mut k = 0;
    let mut phase = 0u32;
    let start = cpu.frame_count;
    let mut n = 0u64;
    while k < keys.len() || cpu.frame_count < start + 6 * keys.len() as u32 + 50 {
        let f = cpu.frame_count;
        cpu.tick().unwrap();
        n += 1;
        assert!(n < 400_000_000, "too slow");
        if cpu.frame_count == f || k >= keys.len() || cpu.frame_count < start + 20 {
            continue;
        }
        phase += 1;
        // 3 frames down, 3 frames up
        cpu.keys = [0xFF; 8];
        cpu.nextreg[0xB0] = 0;
        if phase % 6 < 3 {
            for &(r, b) in &keys[k] {
                if r == 8 {
                    cpu.nextreg[0xB0] |= 1 << b;
                } else {
                    cpu.keys[r] &= !(1 << b);
                }
            }
        } else if phase % 6 == 5 {
            k += 1;
        }
    }
    let row: String = (0..80).map(|c| cpu.mem[0x6000 + 160 + c * 2] as char).collect();
    // hi=Ta, left twice, s, DELETE (the s), k: hi=kTa; right, j: hi=kTja;
    // ENTER (splits: a), l: la; up (column 1), j: hji=kTj; down, k: lak
    assert_eq!(row.trim_end(), "   1 hji=kTj");
    let row2: String = (0..80).map(|c| cpu.mem[0x6000 + 2 * 160 + c * 2] as char).collect();
    assert_eq!(row2.trim_end(), "   2 lajk");
}

/// The files of an exported folder, with their paths (`lib/rt_lib.asm`).
fn sd_files(dir: &std::path::Path) -> Vec<(String, Vec<u8>)> {
    let mut out = vec![];
    let mut todo = vec![dir.to_path_buf()];
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(&d).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                todo.push(p);
            } else {
                let name = p.strip_prefix(dir).unwrap().to_string_lossy().replace('\\', "/");
                out.push((name, std::fs::read(&p).unwrap()));
            }
        }
    }
    out
}

/// The IDE alone (ide.nex built by lz80nc), on a virtual SD card.
fn ide_cpu(files: &[(&str, &[u8])]) -> (crate::emu::Cpu, u16) {
    let src = include_str!("../../selfhost/ide.lz80n");
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../selfhost");
    let asm = crate::compile_main(src, Some(&dir.join("ide.lz80n")), "ide.nex", true, &dir, false).unwrap();
    let out = crate::asm::assemble(&asm, &dir).unwrap();
    let end = out.symbols16()["__main_end"];
    let mut cpu = load_nex(&out.nex.unwrap().1).unwrap();
    cpu.esx = Some(crate::emu::EsxFs::with_files(files));
    (cpu, end)
}

fn ide_row(cpu: &crate::emu::Cpu, r: usize) -> String {
    (0..80).map(|c| cpu.mem[0x6000 + r * 160 + c * 2] as char).collect::<String>().trim_end().to_string()
}

fn ide_attr(cpu: &crate::emu::Cpu, r: usize, c: usize) -> u8 {
    cpu.mem[0x6000 + r * 160 + c * 2 + 1] >> 1
}

/// Selections from the keyboard: EXT M (mark) and the cursor keys, EXT A,
/// copy, cut and paste of characters and of lines.
#[test]
fn selfhost_ide_selection() {
    let ext = |c: u8| 0x80 | c;
    let (left, right, up, down) = (3u8, 4u8, 1u8, 2u8);
    let mut k = b"abc\rdef".to_vec();
    // "ab" to the end of "def"
    k.extend([ext(up), ext(b'm'), right, right, ext(b'c'), ext(down), ext(right), ext(b'v')]);
    // everything, pasted on a new last line
    k.extend([ext(b'a'), ext(b'c'), ext(down), ext(right), 13, ext(b'v')]);
    // abc / defab / abc / defab: cut "fab\n" (line 2 col 3 .. line 3 col 1),
    // paste it at the end of the last line
    k.extend([ext(up), down, ext(left), right, right, ext(b'm'), down, left, left, ext(b'x')]);
    k.extend([ext(down), ext(right), ext(b'v')]);
    // copy a whole line (no selection) and paste it above the first one
    k.extend([ext(up), ext(b'c'), ext(b'v')]);
    k.extend([ext(b's')]);
    k.extend(b"t.txt\r");
    let (mut cpu, end) = ide_cpu(&[("ide.key", &k)]);
    let mut n = 0u64;
    while cpu.pc != end {
        cpu.tick().unwrap();
        n += 1;
        assert!(n < 2_000_000_000, "the IDE did not finish");
    }
    let fs = cpu.esx.as_ref().unwrap();
    let got = String::from_utf8_lossy(&fs.files["t.txt"]).to_string();
    assert_eq!(got, "abc\nabc\ndeabc\ndefabfab\n\n", "status: {}", ide_row(&cpu, 31));
}

/// The mouse: a drag selects (shown in the selection colour), EXT X cuts
/// it, the right button's menu pastes it back; a click on a line number
/// selects the line; the menu bar opens with a click.
#[test]
fn selfhost_ide_mouse() {
    let text = b"first line\nsecond line\nthird line\n";
    let (mut cpu, _) = ide_cpu(&[("p.txt", text), ("ide.ses", b"p.txt\n0\n0\n0\n0\n"), ("ide.on", b"")]);
    // whole frames, with the mouse moved by (dx, dy) pointer pixels and the
    // buttons (bit 1 left, bit 0 right; 1 = up)
    let mut px = 160i32;
    let mut py = 128i32;
    let frame = |cpu: &mut crate::emu::Cpu, n: u32| {
        let f = cpu.frame_count;
        while cpu.frame_count < f + n {
            cpu.tick().unwrap();
        }
    };
    frame(&mut cpu, 20);
    let mut go = |cpu: &mut crate::emu::Cpu, x: i32, y: i32, buttons: u8| {
        // the editor clamps to 0..319 / 0..255
        let x = x.clamp(0, 319);
        let y = y.clamp(0, 255);
        while px != x || py != y {
            let dx = (x - px).clamp(-100, 100);
            let dy = (y - py).clamp(-100, 100);
            cpu.mouse[0] = cpu.mouse[0].wrapping_add(dx as u8);
            cpu.mouse[1] = cpu.mouse[1].wrapping_sub(dy as u8); // the mouse's y grows upwards
            px += dx;
            py += dy;
            frame(cpu, 1);
        }
        cpu.mouse[2] = 0xFC | buttons;
        frame(cpu, 2);
    };
    let cell = |col: i32, row: i32| ((5 + col) * 4 + 1, row * 8 + 3);
    // drag from "first |line" (col 6, row 1) to "sec|ond" (col 3, row 2)
    let (x, y) = cell(6, 1);
    go(&mut cpu, x, y, 3);
    go(&mut cpu, x, y, 1);
    let (x, y) = cell(3, 2);
    go(&mut cpu, x, y, 1);
    go(&mut cpu, x, y, 3);
    frame(&mut cpu, 2);
    assert_eq!(ide_attr(&cpu, 1, 5 + 6), 36, "selected");
    assert_eq!(ide_attr(&cpu, 1, 5 + 10), 36, "the line break selected");
    assert_eq!(ide_attr(&cpu, 2, 5 + 2), 36, "selected");
    assert_ne!(ide_attr(&cpu, 1, 5 + 5), 36, "not selected");
    // EXTEND, then X: cut
    let press = |cpu: &mut crate::emu::Cpu, keys: &[(usize, u8)]| {
        let f = cpu.frame_count;
        cpu.keys = [0x1F; 8];
        for &(r, b) in keys {
            cpu.keys[r] &= !(1 << b);
        }
        while cpu.frame_count < f + 3 {
            cpu.tick().unwrap();
        }
        cpu.keys = [0x1F; 8];
        while cpu.frame_count < f + 6 {
            cpu.tick().unwrap();
        }
    };
    press(&mut cpu, &[(0, 0), (7, 1)]);
    press(&mut cpu, &[(0, 2)]);
    assert_eq!(ide_row(&cpu, 1), "   1 first ond line");
    // the right button at the end of line 3: its menu, then Paste
    let (x, y) = cell(10, 2);
    go(&mut cpu, x, y, 3);
    go(&mut cpu, x, y, 2);
    go(&mut cpu, x, y, 3);
    frame(&mut cpu, 2);
    assert!(ide_row(&cpu, 3).contains("Undo"), "the menu: {}", ide_row(&cpu, 3));
    assert!(ide_row(&cpu, 4).contains("Cut"), "the menu: {}", ide_row(&cpu, 4));
    let paste_row = (0..32).find(|&r| ide_row(&cpu, r).contains("Paste")).expect("no Paste in the menu");
    go(&mut cpu, x, paste_row as i32 * 8 + 3, 3);
    go(&mut cpu, x, paste_row as i32 * 8 + 3, 1);
    go(&mut cpu, x, paste_row as i32 * 8 + 3, 3);
    frame(&mut cpu, 2);
    assert_eq!(ide_row(&cpu, 2), "   2 third lineline");
    assert_eq!(ide_row(&cpu, 3), "   3 sec");
    // a line number selects the line
    go(&mut cpu, 4, 8 + 3, 1);
    go(&mut cpu, 4, 8 + 3, 3);
    frame(&mut cpu, 2);
    assert_eq!((ide_attr(&cpu, 1, 5), ide_attr(&cpu, 1, 5 + 14)), (36, 36));
    // the menu bar: File
    go(&mut cpu, 2 * 4 + 1, 3, 1);
    go(&mut cpu, 2 * 4 + 1, 3, 3);
    frame(&mut cpu, 2);
    assert!(ide_row(&cpu, 1).contains("New"), "File menu: {}", ide_row(&cpu, 1));
    // still there after the cursor blinked (its line is under the menu)
    frame(&mut cpu, 60);
    assert!(ide_row(&cpu, 1).contains("New"), "File menu after a blink: {}", ide_row(&cpu, 1));
    assert!(ide_row(&cpu, 5).contains("Save as"), "File menu: {}", ide_row(&cpu, 5));
    assert!(ide_row(&cpu, 0).contains("LZ80N IDE"));
}

/// The right button never touches the text by itself: its menu leaves the
/// screen and the file as they were when it is closed; over the manual it
/// goes back (no menu: that would work on the text behind it), and the
/// manual's bar is there in place of the menus.
#[test]
fn selfhost_ide_right_button() {
    let mut text = String::new();
    for i in 0..60 {
        text += &format!("function f{i}(byte a) -> byte    -- number {i}\n    return a + {i}\nend\n");
    }
    let help: Vec<(String, String)> = crate::ide_help().into_iter().map(|(n, t)| (format!("lib/help/{n}"), t)).collect();
    let mut files: Vec<(&str, &[u8])> = help.iter().map(|(n, t)| (n.as_str(), t.as_bytes())).collect();
    files.extend([("p.lz80n", text.as_bytes()), ("ide.ses", &b"p.lz80n\n0\n0\n0\n0\n"[..]), ("ide.on", b"")]);
    let (mut cpu, _) = ide_cpu(&files);
    let frames = |cpu: &mut crate::emu::Cpu, n: u32| {
        let f = cpu.frame_count;
        while cpu.frame_count < f + n {
            cpu.tick().unwrap();
        }
    };
    let press = |cpu: &mut crate::emu::Cpu, keys: &[(usize, u8)]| {
        for &(r, b) in keys {
            cpu.keys[r] &= !(1 << b);
        }
        frames(cpu, 3);
        cpu.keys = [0x1F; 8];
        frames(cpu, 12);
    };
    let (mut px, mut py) = (160i32, 128i32);
    // button: 1 left, 2 right
    let mut click = |cpu: &mut crate::emu::Cpu, col: i32, row: i32, button: u8| {
        let (x, y) = (col * 4 + 1, row * 8 + 3);
        while px != x || py != y {
            let (dx, dy) = ((x - px).clamp(-100, 100), (y - py).clamp(-100, 100));
            cpu.mouse[0] = cpu.mouse[0].wrapping_add(dx as u8);
            cpu.mouse[1] = cpu.mouse[1].wrapping_sub(dy as u8);
            px += dx;
            py += dy;
            frames(cpu, 1);
        }
        cpu.mouse[2] = if button == 1 { 0xFD } else { 0xFE };
        frames(cpu, 2);
        cpu.mouse[2] = 0xFF;
        frames(cpu, 30);
    };
    let rows = |cpu: &crate::emu::Cpu| (0..31).map(|r| ide_row(cpu, r)).collect::<Vec<_>>();
    frames(&mut cpu, 60);
    let before = rows(&cpu);
    assert!(before[1].contains("function f0"), "{before:?}");
    // the menu at several places, closed with BREAK, a click beside it, and
    // opened twice
    for (col, row) in [(20, 3), (70, 12), (2, 29), (40, 20)] {
        click(&mut cpu, col, row, 2);
        assert!(rows(&cpu).iter().any(|r| r.contains("Undo")), "no menu at {col}, {row}");
        press(&mut cpu, &[(0, 0), (7, 0)]);
        assert_eq!(rows(&cpu), before, "after BREAK at {col}, {row}");
        click(&mut cpu, col, row, 2);
        click(&mut cpu, 30, 15, 2);
        click(&mut cpu, 78, 1, 1);
        assert_eq!(rows(&cpu), before, "after a click at {col}, {row}");
    }
    // the manual: the bar, ENTER by double click, Back, the right button
    click(&mut cpu, 29, 0, 1);
    click(&mut cpu, 29, 2, 1);
    frames(&mut cpu, 60);
    assert!(ide_row(&cpu, 0).contains("Back") && ide_row(&cpu, 1).contains("LANGUAGE HELP"), "{:?}", rows(&cpu));
    for back in [1u8, 2] {
        let link = (1..30).find(|&r| ide_row(&cpu, r) == " Types").expect("no topic");
        click(&mut cpu, 5, link as i32, 1);
        click(&mut cpu, 5, link as i32, 1);
        frames(&mut cpu, 60);
        assert!((1..31).all(|r| ide_row(&cpu, r) != " Operators"), "not opened");
        if back == 1 { click(&mut cpu, 2, 0, 1) } else { click(&mut cpu, 20, 10, 2) }
        frames(&mut cpu, 60);
        let at = (1..31).find(|&r| ide_attr(&cpu, r, 0) == 36).expect("no cursor line");
        assert_eq!((ide_row(&cpu, at).as_str(), ide_row(&cpu, at + 2).as_str()), (" Types", " Operators"), "back with button {back}");
    }
    let contents = rows(&cpu);
    // (nothing to go back to: it stays)
    click(&mut cpu, 20, 10, 2);
    assert_eq!(rows(&cpu), contents);
    // Index, then Back; Close: the text is as it was
    click(&mut cpu, 18, 0, 1);
    frames(&mut cpu, 60);
    assert!(ide_row(&cpu, 1).contains("INDEX"), "{}", ide_row(&cpu, 1));
    click(&mut cpu, 47, 0, 1);
    assert_eq!(rows(&cpu), before);
}

/// The splash screen at the start (the logo, the version from
/// version.txt), closed by a key.
#[test]
fn selfhost_ide_splash() {
    let (mut cpu, end) = ide_cpu(&[("lib/version.txt", b"9.8.7\n")]);
    let f = cpu.frame_count;
    while cpu.frame_count < f + 30 {
        cpu.tick().unwrap();
    }
    // the logo: block tiles in the stripe colours
    let logo: Vec<u8> = (0..80).map(|c| cpu.mem[0x6000 + 8 * 160 + c * 2]).collect();
    assert!(logo.iter().any(|&t| t >= 128 && t <= 130), "no logo");
    assert_eq!(ide_attr(&cpu, 8, 25), 39);
    assert!(ide_row(&cpu, 19).contains("IDE 2.1.0 - LZ80N 9.8.7"), "{}", ide_row(&cpu, 19));
    // a box over the editor: the menu bar and the status line around it
    assert!(ide_row(&cpu, 0).contains("LZ80N IDE"), "{}", ide_row(&cpu, 0));

    // a key: the editor
    cpu.keys[6] &= !(1 << 4);
    let f = cpu.frame_count;
    while cpu.frame_count < f + 4 {
        cpu.tick().unwrap();
    }
    cpu.keys = [0x1F; 8];
    while cpu.frame_count < f + 10 {
        cpu.tick().unwrap();
    }
    assert!(ide_row(&cpu, 0).contains("LZ80N IDE"), "{}", ide_row(&cpu, 0));
    assert_eq!(ide_row(&cpu, 1), "   1", "the key closing the splash is not typed");
    let _ = end;

    // the menu (EDIT), down twice, up: only the highlight moves
    let (mut cpu, end) = ide_cpu(&[("ide.key", &[7, 2, 2, 1])]);
    while cpu.pc != end {
        cpu.tick().unwrap();
    }
    assert!(ide_row(&cpu, 2).contains("Open"), "{}", ide_row(&cpu, 2));
    let hi: Vec<u8> = (1..6).map(|r| ide_attr(&cpu, r, 2)).collect();
    assert_eq!(hi, [33, 29, 33, 33, 33], "item 2 highlighted");
}

/// Edit -> Format code (EXT I): the blocks indented, the line ends trimmed,
/// `asm` lines left as they are.
#[test]
fn selfhost_ide_format() {
    let text = [
        "function f(word x) -> word   ",
        "if x > 2 then",
        "  return x -- a comment (with a bracket",
        "      elseif x == 1 then",
        "return 1",
        "        else",
        "while x < 9 do x += 1 end",
        "end",
        "   return 0",
        " end",
        "",
        "byte t[3] = {",
        "1, 2,",
        "3 }",
        "   asm",
        "label:  ld a, 1",
        "        ret ; end",
        "      end",
        "print(\"do (\", 'x')",
    ]
    .join("\n")
        + "\n";
    let want = [
        "function f(word x) -> word",
        "    if x > 2 then",
        "        return x -- a comment (with a bracket",
        "    elseif x == 1 then",
        "        return 1",
        "    else",
        "        while x < 9 do x += 1 end",
        "    end",
        "    return 0",
        "end",
        "",
        "byte t[3] = {",
        "    1, 2,",
        "    3 }",
        "asm",
        "label:  ld a, 1",
        "        ret ; end",
        "end",
        "print(\"do (\", 'x')",
    ]
    .join("\n")
        + "\n";
    let keys = [0x80 | b'i', 0x80 | b's'];
    let (mut cpu, end) = ide_cpu(&[("p.lz80n", text.as_bytes()), ("ide.ses", b"p.lz80n\n0\n0\n0\n0\n"), ("ide.key", &keys)]);
    while cpu.pc != end {
        cpu.tick().unwrap();
    }
    let got = String::from_utf8(cpu.esx.as_ref().unwrap().files["p.lz80n"].clone()).unwrap();
    assert_eq!(got, want, "status: {}", ide_row(&cpu, 31));
}

/// Scrolling: the tilemap rows move and only the new rows are drawn; the
/// screen must be the same as drawn from scratch.
#[test]
fn selfhost_ide_scroll() {
    let text: String = (1..=200).map(|i| format!("word v{i} = {i} -- line {i}\n")).collect();
    let mut keys = vec![2u8; 45];             // down: the text scrolls up
    keys.extend([1u8; 20]);                   // up, 5 of them scroll
    keys.extend([6u8, 6, 5]);                 // page down twice, page up
    let (mut cpu, end) = ide_cpu(&[("p.lz80n", text.as_bytes()), ("ide.ses", b"p.lz80n\n0\n0\n0\n0\n"), ("ide.key", &keys)]);
    let t0 = cpu.t_states;
    while cpu.pc != end {
        cpu.tick().unwrap();
    }
    eprintln!("{} keys: {:.2} s at 28 MHz", keys.len(), (cpu.t_states - t0) as f64 / 28e6);
    // the cursor: 45 down, 20 up: 25; page down twice, up: 55 (line 56)
    let status = ide_row(&cpu, 31);
    assert!(status.contains("Ln    56"), "{status}");
    let top = (1..=30).map(|r| ide_row(&cpu, r)).collect::<Vec<_>>();
    let first: usize = top[0].split_whitespace().next().unwrap().parse().unwrap();
    for (i, row) in top.iter().enumerate() {
        let n = first + i;
        assert_eq!(row, &format!("{n:>4} word v{n} = {n} -- line {n}"), "row {}", i + 1);
    }
    // the scroll bar's thumb: rows of the same colour, one block
    let thumb: Vec<u8> = (1..=30).map(|r| ide_attr(&cpu, r, 79)).collect();
    let blocks = thumb.windows(2).filter(|w| w[0] != w[1]).count();
    assert!(blocks <= 2 && thumb.contains(&38), "{thumb:?}");
}

/// File -> Open: the file browser (folders first, then the program files,
/// sorted; the other files left out); into a folder and open a file there.
#[test]
fn selfhost_ide_browser() {
    let files: [(&str, &[u8]); 5] = [
        ("zz.txt", b"notes\n"),
        ("a.lz80n", b"print(1)\n"),
        ("x.nex", b"NEX"),
        ("sub/b.lz80n", b"print(\"b\")\n"),
        ("sub/deep/c.lz80n", b"print(3)\n"),
    ];
    let run = |keys: &[u8]| {
        let mut fs: Vec<(&str, &[u8])> = files.to_vec();
        fs.push(("ide.key", keys));
        let (mut cpu, end) = ide_cpu(&fs);
        while cpu.pc != end {
            cpu.tick().unwrap();
        }
        cpu
    };
    let cpu = run(&[0x80 | b'o']);
    // the box: columns 14..65
    let box_rows: Vec<String> = (2..8)
        .map(|r| (14..66).map(|c| cpu.mem[0x6000 + r * 160 + c * 2] as char).collect::<String>().trim().to_string())
        .collect();
    assert_eq!(box_rows[0], "Open: ./");
    assert_eq!(box_rows[1], "<type a name>");
    assert_eq!(box_rows[2], "sub/");
    assert!(box_rows[3].starts_with("a.lz80n") && box_rows[3].ends_with(" 9"), "{:?}", box_rows[3]);
    assert!(box_rows[4].starts_with("zz.txt"), "{:?}", box_rows[4]);
    assert_eq!(box_rows[5], "", "x.nex is left out");
    assert_eq!(ide_attr(&cpu, 4, 20), 29, "sub/ selected");
    // into sub/, down to b.lz80n (past ../ and deep/), open it
    let cpu = run(&[0x80 | b'o', 13, 2, 2, 13]);
    assert!(ide_row(&cpu, 0).contains("sub/b.lz80n"), "{}", ide_row(&cpu, 0));
    assert_eq!(ide_row(&cpu, 1), "   1 print(\"b\")");
    // a letter jumps: z
    let cpu = run(&[0x80 | b'o', b'z', 13]);
    assert!(ide_row(&cpu, 0).contains("zz.txt"), "{}", ide_row(&cpu, 0));
}

/// The language manual in the IDE: EXT H at a word opens it there; F finds
/// a text, ENTER on a line of the contents opens the chapter.
#[test]
fn selfhost_ide_manual() {
    let help: Vec<(String, String)> = crate::ide_help().into_iter().map(|(n, t)| (format!("lib/help/{n}"), t)).collect();
    let run = |keys: &[u8]| {
        let files: Vec<(&str, &[u8])> = help.iter().map(|(n, t)| (n.as_str(), t.as_bytes())).collect();
        ide_run(&files, keys)
    };
    const LAST: usize = 30;
    // the cursor line: its row and text
    let cursor = |cpu: &crate::emu::Cpu| {
        let r = (1..=LAST).find(|&r| ide_attr(cpu, r, 0) == 36).expect("no cursor line");
        (r, ide_row(cpu, r))
    };
    // `upper` under the cursor, EXT H
    let mut k = b"s = upper".to_vec();
    k.push(0x80 | b'h');
    let cpu = run(&k);
    let (at, text) = cursor(&cpu);
    assert!(text.contains("upper(s)"), "{text}");
    assert!(ide_row(&cpu, LAST + 1).contains("Manual"), "{}", ide_row(&cpu, LAST + 1));
    // See also: ENTER on `asc` opens it, DELETE comes back
    let rows: Vec<String> = (1..=LAST).map(|r| ide_row(&cpu, r)).collect();
    let asc = (at..rows.len()).find(|&r| rows[r].trim_start().starts_with("asc(s, i)")).expect("no See also line");
    k.extend(vec![2u8; asc + 1 - at]);
    k.push(13);
    let (_, text) = cursor(&run(&k));
    assert!(text.trim_start().starts_with("asc(s, i)") && text.contains("byte"), "{text}");
    k.push(8);
    let (_, text) = cursor(&run(&k));
    assert_eq!(text, rows[asc]);
    // a word the help does not have
    let mut k = b"nothing".to_vec();
    k.push(0x80 | b'h');
    let cpu = run(&k);
    assert!(ide_row(&cpu, LAST + 1).contains("no help for nothing"), "{}", ide_row(&cpu, LAST + 1));
    assert!(ide_row(&cpu, 1).contains("nothing"), "the text stays: {}", ide_row(&cpu, 1));
    // Help -> Language manual, find the contents line "9. Strings", ENTER
    let menu = [7u8, 4, 4, 4, 4, 2, 13];
    let cpu = run(&menu);
    assert!(ide_row(&cpu, 1).contains("LANGUAGE HELP"), "{}", ide_row(&cpu, 1));
    assert!(ide_row(&cpu, 0).contains("Back"), "{}", ide_row(&cpu, 0));
    let mut k = menu.to_vec();
    k.push(b'f');
    k.extend(b"9. Strings\r");
    k.push(13);
    let cpu = run(&k);
    assert!(ide_row(&cpu, 1).starts_with(" 9. Strings"), "{}", ide_row(&cpu, 1));
    assert_eq!(ide_attr(&cpu, 1, 40), 36, "the cursor line");
    assert!(!(1..=LAST).any(|r| ide_row(&cpu, r).contains("**") || ide_row(&cpu, r).contains('`')), "Markdown marks on the screen");
    // right: the next chapter; BREAK: back to the text
    let mut k2 = k.clone();
    k2.extend([4u8]);
    let cpu = run(&k2);
    assert!(ide_row(&cpu, 1).starts_with(" 10."), "{}", ide_row(&cpu, 1));
    assert_eq!(ide_attr(&cpu, 1, 60), 36);
    k2.push(10);
    let cpu = run(&k2);
    assert_eq!(ide_row(&cpu, 1), "   1");
    // closed and opened again: at the same place
    let mut k3 = k.clone();
    k3.extend([2u8, 2, 2]);
    let (_, place) = cursor(&run(&k3));
    k3.push(10);
    k3.extend(menu);
    let (_, text) = cursor(&run(&k3));
    assert_eq!(text, place);
    // I: the index; find in it looks through the other topics too
    let mut k3 = menu.to_vec();
    k3.push(b'i');
    assert!(ide_row(&run(&k3), 1).contains("INDEX"));
    let mut k3 = menu.to_vec();
    k3.push(b'f');
    k3.extend(b"a ball that bounces\r");
    let (_, text) = cursor(&run(&k3));
    assert!(text.contains("A ball that bounces"), "{text}");
    // not anywhere
    let mut k3 = menu.to_vec();
    k3.push(b'f');
    k3.extend(b"qqqq\r");
    let cpu = run(&k3);
    assert!(ide_row(&cpu, LAST + 1).contains("not found: qqqq"), "{}", ide_row(&cpu, LAST + 1));
}

/// The IDE with files and an ide.key script, until the script's end.
fn ide_run(files: &[(&str, &[u8])], keys: &[u8]) -> crate::emu::Cpu {
    let mut fs = files.to_vec();
    fs.push(("ide.key", keys));
    let (mut cpu, end) = ide_cpu(&fs);
    let mut n = 0u64;
    while cpu.pc != end {
        cpu.tick().unwrap();
        n += 1;
        assert!(n < 3_000_000_000, "the IDE did not finish: {}", ide_row(&cpu, 31));
    }
    cpu
}

fn ide_file(cpu: &crate::emu::Cpu, name: &str) -> String {
    let fs = cpu.esx.as_ref().unwrap();
    match fs.files.get(name) {
        Some(d) => String::from_utf8_lossy(d).to_string(),
        None => panic!("no {name}; status: {}", ide_row(cpu, 31)),
    }
}

const XK: u8 = 0x80; // EXTEND + the key
const K_LEFT: u8 = 3;
const K_RIGHT: u8 = 4;
const K_UP: u8 = 1;
const K_DOWN: u8 = 2;
const K_BS: u8 = 8;
const K_DEL: u8 = 9;
const K_BRK: u8 = 10;

/// Projects: EXT CAPS+P asks for the file's name and writes it, EXT CAPS+M sets the main
/// program; opening the .prj brings the files back; EXT CAPS+F finds in the files that are not
/// open too; EXT CAPS+O opens the file a line names.
#[test]
fn selfhost_ide_projects() {
    let main: &[u8] = b"include \"part.lz80n\"\nprint(hit())\n";
    let part: &[u8] = b"-- a part\nfunction hit() -> byte\n    return 7\nend\n";
    let files: Vec<(&str, &[u8])> = vec![("game/main.lz80n", main), ("game/part.lz80n", part), ("other.txt", b"other\n"), ("ide.ses", b"game/main.lz80n\n0\n0\n0\n0\n")];
    let named = [XK | b'P', 13];
    let cpu = ide_run(&files, &named);
    assert_eq!(ide_file(&cpu, "game/main.prj"), "LZ80N project\nmain=main.lz80n\ntext=main.lz80n\nline=1\nfront=0\n");
    assert!(ide_row(&cpu, 31).contains("project game/main.prj"), "{}", ide_row(&cpu, 31));
    // the include opened from its line, a file outside the project, all saved again
    let mut k = named.to_vec();
    k.extend([XK | b'O', K_DOWN, K_DOWN, XK | b'o', K_UP, 13]);
    k.extend(b"other.txt\r");
    k.push(XK | b'2');
    k.push(XK | b'P');
    let cpu = ide_run(&files, &k);
    let prj = ide_file(&cpu, "game/main.prj");
    assert_eq!(prj, "LZ80N project\nmain=main.lz80n\ntext=main.lz80n\nline=1\ntext=part.lz80n\nline=3\ntext=:other.txt\nline=1\nfront=1\n");
    assert_eq!(ide_row(&cpu, 3), "   3     return 7");
    assert!(ide_row(&cpu, 0).contains("[game/main.l"), "{}", ide_row(&cpu, 0));
    // closed (File, the tenth item): an empty file
    k.push(7);
    k.extend([K_DOWN; 9]);
    k.push(13);
    let cpu = ide_run(&files, &k);
    assert!(ide_row(&cpu, 31).contains("the project is closed"), "{}", ide_row(&cpu, 31));
    assert_eq!(ide_row(&cpu, 1), "   1");
    // opened by its name: the three files, the second one in front, on its line
    let mut fs = files[..3].to_vec();
    fs.push(("game/main.prj", prj.as_bytes()));
    let mut k = vec![XK | b'o', K_UP, 13];
    k.extend(b"game/main.prj\r");
    let cpu = ide_run(&fs, &k);
    assert_eq!(ide_row(&cpu, 3), "   3     return 7");
    assert!(ide_row(&cpu, 31).contains("Ln     3") && ide_row(&cpu, 31).contains("project game/main.prj"), "{}", ide_row(&cpu, 31));
    let ses = ide_file(&cpu, "ide.ses");
    assert!(ses.contains("\n3 1\n") && ses.ends_with("game/main.prj\n"), "{ses}");
    // the session knows the project
    fs.push(("ide.ses", ses.as_bytes()));
    let cpu = ide_run(&fs, &[]);
    assert!(ide_row(&cpu, 31).contains("Project game/main.prj"), "{}", ide_row(&cpu, 31));
    // not a project
    let bad: Vec<(&str, &[u8])> = vec![("bad.prj", b"hello\n")];
    let mut k = vec![XK | b'o', K_UP, 13];
    k.extend(b"bad.prj\r");
    let cpu = ide_run(&bad, &k);
    assert!(ide_row(&cpu, 31).contains("is not a project"), "{}", ide_row(&cpu, 31));

    // find in all files: the list, then to the place in the file that was not open
    let mut k = vec![XK | b'F'];
    k.extend(b"HIT\r");
    let cpu = ide_run(&files, &k);
    let rows: Vec<String> = (2..6).map(|r| ide_row(&cpu, r)).collect();
    assert!(rows[0].contains("Found: HIT"), "{rows:?}");
    assert!(rows[1].contains("main.lz80n  print(hit())") && rows[2].contains("part.lz80n  function hit() -> byte"), "{rows:?}");
    k.extend([K_DOWN, 13]);
    let cpu = ide_run(&files, &k);
    assert!(ide_row(&cpu, 0).ends_with("game/part.lz80n"), "{}", ide_row(&cpu, 0));
    assert!(ide_row(&cpu, 31).contains("Ln     2"), "{}", ide_row(&cpu, 31));
    let cpu = ide_run(&files, &[XK | b'F', b'q', b'q', b'q', 13]);
    assert!(ide_row(&cpu, 31).contains("not found in 2 files: qqq"), "{}", ide_row(&cpu, 31));
    let cpu = ide_run(&files, &[K_DOWN, XK | b'O']);
    assert!(ide_row(&cpu, 31).contains("no file name in this line"), "{}", ide_row(&cpu, 31));
}

/// Undo (EXT Z) and redo (EXT Y): typing is undone a word at a time, a run
/// of DELETEs at once; cut, paste, select all + delete, format; the
/// modified mark comes back to the saved state.
#[test]
fn selfhost_ide_undo() {
    let save = |k: &mut Vec<u8>, name: &str| {
        k.push(XK | b's');
        k.extend(name.as_bytes());
        k.push(13);
    };
    // words, then the line break and x
    let mut k = b"abc def\rx".to_vec();
    k.extend([XK | b'z', XK | b'z']);
    save(&mut k, "u.txt");
    let cpu = ide_run(&[], &k);
    assert_eq!(ide_file(&cpu, "u.txt"), "abc def\n");
    let mut k = b"abc def\rx".to_vec();
    k.extend([XK | b'z', XK | b'z', XK | b'z']);
    save(&mut k, "u.txt");
    assert_eq!(ide_file(&ide_run(&[], &k), "u.txt"), "abc\n");
    // all undone, two of them done again; a new change drops the rest
    let mut k = b"abc def\rx".to_vec();
    k.extend([XK | b'z'; 4]);
    k.extend([XK | b'y', XK | b'y']);
    save(&mut k, "u.txt");
    assert_eq!(ide_file(&ide_run(&[], &k), "u.txt"), "abc def\n");
    let mut k = b"abc def\rx".to_vec();
    k.extend([XK | b'z', XK | b'z', b'!', XK | b'y']);
    save(&mut k, "u.txt");
    let cpu = ide_run(&[], &k);
    assert_eq!(ide_file(&cpu, "u.txt"), "abc def!\n");
    // DELETE three times: one step; delete forward too
    let mut k = b"hello".to_vec();
    k.extend([K_BS, K_BS, K_BS, XK | b'z']);
    k.extend([XK | K_LEFT, K_DEL, K_DEL, XK | b'z', XK | b'y']);
    save(&mut k, "u.txt");
    assert_eq!(ide_file(&ide_run(&[], &k), "u.txt"), "llo\n");

    // a file: select all, delete, undo; cut lines, paste them, undo both
    let text = b"one\n  two\nthree\n";
    let files: [(&str, &[u8]); 2] = [("p.txt", text), ("ide.ses", b"p.txt\n0\n0\n0\n0\n")];
    let mut k = vec![XK | b'a', K_BS, XK | b'z'];
    k.extend([K_DOWN, XK | b'x', XK | b'x', K_DOWN, XK | b'v', XK | b'z', XK | b'z', XK | b'z']);
    k.push(XK | b's');
    let cpu = ide_run(&files, &k);
    assert_eq!(ide_file(&cpu, "p.txt"), "one\n  two\nthree\n", "status: {}", ide_row(&cpu, 31));
    let mut k = vec![K_DOWN, XK | b'x', XK | b'x', K_DOWN, XK | b'v', XK | b'z', XK | b'y'];
    k.push(XK | b's');
    assert_eq!(ide_file(&ide_run(&files, &k), "p.txt"), "three\none\n");
    // format, undo
    let cpu = ide_run(&files, &[XK | b'i', XK | b'z', XK | b's']);
    assert_eq!(ide_file(&cpu, "p.txt"), "one\n  two\nthree\n");
    let cpu = ide_run(&files, &[XK | b'i', XK | b'z', XK | b'y', XK | b's']);
    assert_eq!(ide_file(&cpu, "p.txt"), "one\ntwo\nthree\n");
    // the modified mark: a change, then undone: none; saved, changed, undone
    let cpu = ide_run(&files, b"x\x08");
    assert!(ide_row(&cpu, 0).contains("p.txt*"), "{}", ide_row(&cpu, 0));
    let cpu = ide_run(&files, &[b'x', XK | b'z']);
    assert!(ide_row(&cpu, 0).ends_with("p.txt"), "{}", ide_row(&cpu, 0));
    let cpu = ide_run(&files, &[b'x', XK | b's', b'y', XK | b'z']);
    assert!(ide_row(&cpu, 0).ends_with("p.txt"), "{}", ide_row(&cpu, 0));
    assert_eq!(ide_file(&cpu, "p.txt"), "xone\n  two\nthree\n");
    let cpu = ide_run(&files, &[b'x', XK | b's', XK | b'z']);
    assert!(ide_row(&cpu, 0).contains("p.txt*"), "{}", ide_row(&cpu, 0));
    // nothing more to undo
    let cpu = ide_run(&files, &[b'x', XK | b'z', XK | b'z']);
    assert!(ide_row(&cpu, 31).contains("nothing to undo"), "{}", ide_row(&cpu, 31));
    // the first save keeps the old file as p.txt.bak
    let cpu = ide_run(&files, &[b'x', XK | b's', b'y', XK | b's']);
    assert_eq!(ide_file(&cpu, "p.txt.bak"), "one\n  two\nthree\n");
    assert_eq!(ide_file(&cpu, "p.txt"), "xyone\n  two\nthree\n");
}

/// Where a self-hosted stage spends its time: PC samples by function.
/// `STAGE=asm|codegen|lexer cargo test --release profile_stage -- --ignored --nocapture`
#[test]
#[ignore]
fn profile_stage() {
    let stage = std::env::var("STAGE").unwrap_or("asm".into());
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..");
    let dir = root.join("selfhost");
    let src = std::fs::read_to_string(dir.join(format!("{stage}.lz80n"))).unwrap();
    let asm = crate::compile_main(&src, Some(&dir.join(format!("{stage}.lz80n"))), "t.nex", true, &dir, false).unwrap();
    let out = crate::asm::assemble(&asm, &dir).unwrap();
    let syms = out.symbols16();
    // the page of each label (code pages are mapped at $4000 by MMU 2)
    let mut page = 0u8;
    let mut labels: Vec<(u8, u16, String)> = vec![];
    for line in asm.lines() {
        let t = line.trim();
        if let Some(p) = t.strip_prefix("MMU 2 e, ") {
            page = p.trim().parse().unwrap_or(0);
        }
        if !line.starts_with(' ') && !line.starts_with('.') && !line.starts_with(';') && line.ends_with(':') {
            let name = &line[..line.len() - 1];
            if name.starts_with("__L") { continue; }
            if let Some(&a) = syms.get(name) {
                let pg = if (0x4000..0x6000).contains(&a) { page } else { 0 };
                labels.push((pg, a, name.to_string()));
            }
        }
    }
    labels.sort();
    // the input: the program's stage files
    let prog = std::fs::read_to_string(root.join(std::env::var("PROG").unwrap_or("examples/hello.lz80n".into()))).unwrap();
    let sh = SelfHost::new();
    let (_, mut files) = sh.compile_sd(&[("in.lz80n", prog.as_bytes())]).unwrap();
    if stage == "asm" {
        files.retain(|k, _| k == "out.asm");
    } else {
        let lexed = {
            let mut f = std::collections::HashMap::new();
            f.insert("in.lz80n".to_string(), prog.into_bytes());
            for (n, d) in selfhost_runtime_files() {
                f.insert(n, d);
            }
            if stage == "lexer" { f } else { run_stage(&sh.lex.0, &sh.lex.1, f) }
        };
        files = lexed;
    }
    for (n, d) in selfhost_runtime_files() {
        files.entry(n).or_insert(d);
    }
    let mut cpu = load_nex(&out.nex.unwrap().1).unwrap();
    let mut fs = crate::emu::EsxFs::default();
    fs.files = files;
    cpu.esx = Some(fs);
    let end = syms["__main_end"];
    let mut hist: HashMap<String, u64> = HashMap::new();
    let mut callers: HashMap<String, u64> = HashMap::new();
    let mut last_t = cpu.t_states;
    while cpu.pc != end {
        let pc = cpu.pc;
        cpu.tick().unwrap();
        let dt = cpu.t_states - last_t;
        last_t = cpu.t_states;
        let pg = if (0x4000..0x6000).contains(&pc) { cpu.slot2 } else { 0 };
        // the callers of the busiest runtime routines
        if let Ok(w) = std::env::var("CALLERS") {
            if let Some(&a) = syms.get(&w) {
                if pc == a {
                    let ret = cpu.mem[cpu.sp as usize] as u16 | (cpu.mem[cpu.sp as usize + 1] as u16) << 8;
                    let rpg = if (0x4000..0x6000).contains(&ret) { cpu.slot2 } else { 0 };
                    let j = labels.partition_point(|l| (l.0, l.1) <= (rpg, ret));
                    let name = if j > 0 { format!("caller {}", labels[j - 1].2) } else { "caller ?".into() };
                    *callers.entry(name).or_default() += 1;
                }
            }
        }
        let i = labels.partition_point(|l| (l.0, l.1) <= (pg, pc));
        let name = if i > 0 { labels[i - 1].2.clone() } else { format!("?{pc:04X}") };
        *hist.entry(name).or_default() += dt;
    }
    let total: u64 = hist.values().sum();
    let mut v: Vec<_> = hist.into_iter().collect();
    v.sort_by(|a, b| b.1.cmp(&a.1));
    eprintln!("{stage}: {:.2} s at 28 MHz", total as f64 / 28e6);
    for (n, t) in v.iter().take(40) {
        eprintln!("{:6.2}%  {:8.3} s  {n}", *t as f64 * 100.0 / total as f64, *t as f64 / 28e6);
    }
    let mut c: Vec<_> = callers.into_iter().collect();
    c.sort_by(|a, b| b.1.cmp(&a.1));
    for (n, k) in c.iter().take(15) {
        eprintln!("{k:8} calls  {n}");
    }
}

#[test]
#[ignore]
fn dump_selfhost_asm() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..");
    let prog = std::fs::read_to_string(root.join(std::env::var("PROG").unwrap_or("examples/hello.lz80n".into()))).unwrap();
    let sh = SelfHost::new();
    let (asm, _) = sh.compile_sd(&[("in.lz80n", prog.as_bytes())]).unwrap();
    std::fs::write(std::env::temp_dir().join("sh_out.asm"), asm).unwrap();
}

/// The assembler's one pass: lines with forward references are assembled
/// again at the end; a forward reference that may change a size (or an
/// error) runs the classic passes. Same NEX as the Rust assembler.
#[test]
fn selfhost_asm_forward_refs() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..");
    let src = std::fs::read_to_string(root.join("selfhost/asm.lz80n")).unwrap();
    let (nex, syms) = build_sh(&src);
    let tail = "    SAVENEX OPEN \"t.nex\", start, $FDFD, 2\n    SAVENEX AUTO\n    SAVENEX CLOSE\n";
    for (body, one_pass) in [
        // forward calls, jumps, local labels, data; a kept line that crosses
        // an `n` MMU slot; an EQU defined after its use
        (
            "    DEVICE ZXSPECTRUMNEXT\n    ORG $8000\nstart:\n    call later\n    ld hl,later.x\n    jr .fwd\n    nop\n.fwd: ld a,(ix+off)\n    dw later, .fwd, start.fwd\n    db high later, low later\n    jp later\nlater:\n    nop\n.x: ret\n    MMU 1 n, 40\n    ORG $3FFD\n    db 1\n    dw fin, fin\n    db 7\nfin: nop\n    ld bc,fin.y\n.y: nop\noff equ 5\n",
            true,
        ),
        // db lines of plain bytes (one block), one across an `n` MMU slot,
        // and the forms that take the slow way
        (
            "    DEVICE ZXSPECTRUMNEXT\n    ORG $8000\nstart:\n    db $1, 255 , 0,$Ab,7\t, $ff\n    db 0\n    dz 1,2\n    defb $10,20\n    db 1fh, 'a', \"b\", -1, 2+3, $123 & $FF\n    MMU 1 n, 41\n    ORG $3FFC\n    db $10,$20,$30,$40,$50,$60\n    db 1\n",
            true,
        ),
        // DS with a size defined later: the classic passes
        ("    DEVICE ZXSPECTRUMNEXT\n    ORG $8000\nstart:\n    call later\n    ds count, $AA\nlater: ret\ncount equ 3\n", false),
        // EQU and ORG with forward references
        ("    DEVICE ZXSPECTRUMNEXT\n    ORG $8000\nstart:\n    jp later\nsize equ later - start\n    dw size\n    ORG $8100\nlater: ret\n", false),
    ] {
        let body = format!("{body}{tail}");
        let want = crate::asm::assemble(&body, &root).unwrap_or_else(|e| panic!("rust: {}\n{body}", e[0])).nex.unwrap().1;
        let mut cpu = load_nex(&nex).unwrap();
        cpu.esx = Some(crate::emu::EsxFs::with_files(&[("in.asm", body.as_bytes())]));
        let end = syms["__main_end"];
        while cpu.pc != end {
            cpu.tick().unwrap();
        }
        let files = cpu.esx.unwrap().files;
        if let Some(e) = files.get("asm.err") {
            panic!("self-hosted: {}\n{body}", String::from_utf8_lossy(e));
        }
        let log = String::from_utf8_lossy(&files["build.log"]).to_string();
        assert_eq!(log.contains("asm: 1 pass, "), one_pass, "{log}\n{body}");
        let got = &files["t.nex"];
        assert_eq!(got.len(), want.len(), "{body}");
        if let Some(i) = (0..want.len()).find(|&i| got[i] != want[i]) {
            panic!("differs at offset {i}: self {:02X?} rust {:02X?}\n{body}", &got[i.saturating_sub(4)..i + 8], &want[i.saturating_sub(4)..i + 8]);
        }
    }
    // a source with CRLF line ends (in.asm written on a PC)
    let crlf = "    DEVICE ZXSPECTRUMNEXT\n    ORG $8000\nstart:\n    call later ; a comment\n    db \"a;b\", 1\nlater: ret\n".to_string() + tail;
    let want = crate::asm::assemble(&crlf, &root).unwrap().nex.unwrap().1;
    let got = selfhost_assemble(&nex, &syms, &crlf.replace('\n', "\r\n")).0.unwrap();
    assert!(got == want, "CRLF source");
    // errors after a kept line: as the classic passes report them
    let (r, _) = selfhost_assemble(&nex, &syms, "    ORG $8000\n    call later\n    ld a,300\nlater: ret\n");
    assert_eq!(r.err().as_deref().map(str::trim_end), Some("3: value does not fit in a byte: `300`"));
    let (r, _) = selfhost_assemble(&nex, &syms, "    ORG $8000\n    call later\n    jp nosuch\nlater: ret\n");
    assert_eq!(r.err().as_deref().map(str::trim_end), Some("3: undefined symbol `nosuch`"));
}


/// Several files open: tabs in the menu bar, EXT N / O open new tabs, EXT 1-4
/// and EXT W switch; EXT Q closes, asking about the changes first (Y saves,
/// a new file through Save as; N drops them; BREAK cancels); the session
/// keeps the open files, a new file's text too.
#[test]
fn selfhost_ide_files() {
    let files: [(&str, &[u8]); 3] = [("a.txt", b"aaa\n"), ("b.txt", b"bbb\n"), ("ide.ses", b"a.txt\n0\n0\n0\n0\n")];
    // a new tab with text, b.txt opened by its name
    let open_b = [XK | b'o', K_UP, 13, b'b', b'.', b't', b'x', b't', 13];
    let mut k = vec![XK | b'n'];
    k.extend(b"new");
    k.extend(open_b);
    let cpu = ide_run(&files, &k);
    assert!(ide_row(&cpu, 0).ends_with("a.txt (new)* b.txt"), "{}", ide_row(&cpu, 0));
    assert_eq!(ide_row(&cpu, 1), "   1 bbb");
    let at = ide_row(&cpu, 0).find("b.txt").unwrap();
    assert_eq!(ide_attr(&cpu, 0, at), 29, "the open tab");
    // EXT 2: the new file; EXT W: the next one (b.txt), again: a.txt
    let mut k2 = k.clone();
    k2.extend([XK | b'2']);
    assert_eq!(ide_row(&ide_run(&files, &k2), 1), "   1 new");
    let mut k2 = k.clone();
    k2.extend([XK | b'2', XK | b'w', XK | b'w']);
    assert_eq!(ide_row(&ide_run(&files, &k2), 1), "   1 aaa");
    // the session: the three files, the new one's text in ide.t1
    let cpu = ide_run(&files, &k);
    let ses = ide_file(&cpu, "ide.ses");
    let lines: Vec<&str> = ses.lines().collect();
    assert_eq!(&lines[6..], ["3 2", "a.txt", "0", "0", "0", "0", "", "0", "3", "0", "2", "b.txt", "0", "0", "0", "0"], "{ses}");
    assert_eq!(ide_file(&cpu, "ide.t1"), "new\n");
    // ... and back: the same tabs, the new file with its text and changed
    let fs = cpu.esx.as_ref().unwrap();
    let ses_b = fs.files["ide.ses"].clone();
    let t1 = fs.files["ide.t1"].clone();
    let files2: [(&str, &[u8]); 4] = [("a.txt", b"aaa\n"), ("b.txt", b"bbb\n"), ("ide.ses", &ses_b), ("ide.t1", &t1)];
    let cpu = ide_run(&files2, &[XK | b'2']);
    assert!(ide_row(&cpu, 0).ends_with("a.txt (new)* b.txt"), "{}", ide_row(&cpu, 0));
    assert_eq!(ide_row(&cpu, 1), "   1 new");
    // (the session at the end of the script keeps it again)
    assert_eq!(ide_file(&cpu, "ide.t1"), "new\n");

    // EXT Q on the new file: the question
    let mut k2 = k.clone();
    k2.extend([XK | b'2', XK | b'q']);
    let cpu = ide_run(&files, &k2);
    assert!(ide_row(&cpu, 13).contains("Save the changes to (new)?"), "{}", ide_row(&cpu, 13));
    assert!(ide_row(&cpu, 15).contains("[Y] Yes   [N] No   [BREAK] Cancel"), "{}", ide_row(&cpu, 15));
    // N: dropped (b.txt opens, the next one)
    let mut k3 = k2.clone();
    k3.push(b'n');
    let cpu = ide_run(&files, &k3);
    assert!(ide_row(&cpu, 0).ends_with("a.txt b.txt"), "{}", ide_row(&cpu, 0));
    assert_eq!(ide_row(&cpu, 1), "   1 bbb");
    // BREAK: nothing happens
    let mut k3 = k2.clone();
    k3.push(K_BRK);
    let cpu = ide_run(&files, &k3);
    assert!(ide_row(&cpu, 0).ends_with("a.txt (new)* b.txt"), "{}", ide_row(&cpu, 0));
    assert_eq!(ide_row(&cpu, 13), "~", "the question closed");
    // Y: Save as, then closed
    let mut k3 = k2.clone();
    k3.push(b'y');
    k3.extend(b"c.txt\r");
    let cpu = ide_run(&files, &k3);
    assert_eq!(ide_file(&cpu, "c.txt"), "new\n");
    assert!(ide_row(&cpu, 0).ends_with("a.txt b.txt"), "{}", ide_row(&cpu, 0));
    // a changed file with a name: Y saves it; no changes: closed at once
    let mut k3 = vec![b'X', XK | b'q', b'y'];
    k3.extend([XK | b'q']);
    let cpu = ide_run(&files, &k3);
    assert_eq!(ide_file(&cpu, "a.txt"), "Xaaa\n");
    assert!(ide_row(&cpu, 0).contains("(new)"), "{}", ide_row(&cpu, 0));
    // a file open already: its tab
    let mut k3 = k.clone();
    k3.extend([XK | b'o', K_UP, 13, b'a', b'.', b't', b'x', b't', 13]);
    let cpu = ide_run(&files, &k3);
    assert!(ide_row(&cpu, 0).ends_with("a.txt (new)* b.txt"), "{}", ide_row(&cpu, 0));
    assert_eq!(ide_row(&cpu, 1), "   1 aaa");
    // four open: EXT N replaces this one, asking first
    let mut k3 = k.clone();
    k3.extend([XK | b'n', b'4', XK | b'n']);
    let cpu = ide_run(&files, &k3);
    assert!(ide_row(&cpu, 13).contains("Save the changes to (new)?"), "{}", ide_row(&cpu, 13));
    k3.push(b'n');
    let cpu = ide_run(&files, &k3);
    assert!(ide_row(&cpu, 0).ends_with("a.txt (new)* b.txt (new)"), "{}", ide_row(&cpu, 0));
    // Save all; the recent files (File -> Recent files)
    let mut k3 = vec![b'1', XK | b'o', K_UP, 13, b'b', b'.', b't', b'x', b't', 13, b'2'];
    k3.push(XK | b'n');
    k3.extend([7, 2, 2, 2, 2, 2, 13]);
    let cpu = ide_run(&files, &k3);
    assert_eq!(ide_file(&cpu, "a.txt"), "1aaa\n");
    assert_eq!(ide_file(&cpu, "b.txt"), "2bbb\n");
    assert_eq!(ide_file(&cpu, "ide.rec"), "b.txt\n");
    let files3: [(&str, &[u8]); 3] = [("a.txt", b"aaa\n"), ("b.txt", b"bbb\n"), ("ide.rec", b"b.txt\nsub/z.txt\n")];
    let cpu = ide_run(&files3, &[7, 2, 2, 13]);
    assert!(ide_row(&cpu, 2).contains("Recent files"), "{}", ide_row(&cpu, 2));
    assert!(ide_row(&cpu, 3).contains("b.txt") && ide_row(&cpu, 4).contains("sub/z.txt"), "{}", ide_row(&cpu, 4));
    let cpu = ide_run(&files3, &[7, 2, 2, 13, 13]);
    assert_eq!(ide_row(&cpu, 1), "   1 bbb");
}

/// Find (any case unless Search -> Match case), the match selected; EXT J /
/// EXT P next and previous; Replace (EXT E) one at a time or all.
#[test]
fn selfhost_ide_find() {
    let text = b"Alpha beta\nalpha BETA\ngamma alpha\n";
    let files: [(&str, &[u8]); 2] = [("p.txt", text), ("ide.ses", b"p.txt\n0\n0\n0\n0\n")];
    let status = |keys: &[u8]| ide_row(&ide_run(&files, keys), 31);
    let mut k = vec![XK | b'f'];
    k.extend(b"alpha\r");
    assert!(status(&k).contains("Ln     1 Col   6"), "{}", status(&k));
    let cpu = ide_run(&files, &k);
    assert_eq!((ide_attr(&cpu, 1, 5), ide_attr(&cpu, 1, 9), ide_attr(&cpu, 1, 10), ide_attr(&cpu, 1, 11)), (36, 36, 31, 20), "the match selected");
    let mut k2 = k.clone();
    k2.extend([XK | b'j', XK | b'j']);
    assert!(status(&k2).contains("Ln     3 Col  12"), "{}", status(&k2));
    k2.push(XK | b'p');
    assert!(status(&k2).contains("Ln     2 Col   6"), "{}", status(&k2));
    k2.extend([XK | b'j', XK | b'j']);
    assert!(status(&k2).contains("Ln     1 Col   6"), "around the end: {}", status(&k2));
    // match case: Search -> Match case
    let mut k2 = vec![7, K_RIGHT, K_RIGHT, K_DOWN, K_DOWN, K_DOWN, K_DOWN, 13, XK | b'f'];
    k2.extend(b"alpha\r");
    assert!(status(&k2).contains("Ln     2 Col   6"), "{}", status(&k2));
    // typing replaces the match
    let mut k2 = vec![XK | b'f'];
    k2.extend(b"BETA\rX");
    k2.push(XK | b's');
    assert_eq!(ide_file(&ide_run(&files, &k2), "p.txt"), "Alpha X\nalpha BETA\ngamma alpha\n");
    // replace: yes, no, yes, stop
    let mut k2 = vec![XK | b'e'];
    k2.extend(b"alpha\rZ\r");
    k2.extend([b'y', b'n', b'y', K_BRK, XK | b's']);
    let cpu = ide_run(&files, &k2);
    assert_eq!(ide_file(&cpu, "p.txt"), "Z beta\nalpha BETA\ngamma Z\n", "status: {}", ide_row(&cpu, 31));
    // all: a -> aa (the text gets longer, every one once)
    let mut k2 = vec![XK | b'e'];
    k2.extend(b"a\raa\ra");
    k2.push(XK | b's');
    let cpu = ide_run(&files, &k2);
    assert_eq!(ide_file(&cpu, "p.txt"), "aalphaa betaa\naalphaa BETaa\ngaammaa aalphaa\n");
    k2.pop();
    let cpu = ide_run(&files, &k2);
    assert!(ide_row(&cpu, 31).contains("replaced: 10"), "{}", ide_row(&cpu, 31));
    // ... one undo step
    let mut k2 = vec![XK | b'e'];
    k2.extend(b"a\raa\ra");
    k2.extend([XK | b'z', XK | b's']);
    assert_eq!(ide_file(&ide_run(&files, &k2), "p.txt"), "Alpha beta\nalpha BETA\ngamma alpha\n");
}

/// ENTER indents after the first line of a block, `end` / `else` / a closing
/// bracket go back by themselves; EXT T / EXT CAPS+T indent and unindent
/// the lines, EXT - comments them.
#[test]
fn selfhost_ide_lines() {
    let typed = |text: &[u8]| {
        let mut k = text.to_vec();
        k.push(XK | b's');
        k.extend(b"t.lz80n\r");
        ide_file(&ide_run(&[], &k), "t.lz80n")
    };
    assert_eq!(
        typed(b"function f(byte a)\rif a > 1 then\rprint(1)\relse\rprint(2)\rend\rend"),
        "function f(byte a)\n    if a > 1 then\n        print(1)\n    else\n        print(2)\n    end\nend\n"
    );
    assert_eq!(typed(b"byte t[2] = {\r1, 2\r}\rwhile true do\rbreak\rend"), "byte t[2] = {\n    1, 2\n}\nwhile true do\n    break\nend\n");
    // `endx` is not `end`; a block closed on its line: no indentation
    assert_eq!(typed(b"if a then\rendx = 1\rif b then c() end\rd()"), "if a then\n    endx = 1\n    if b then c() end\n    d()\n");

    let text = b"a\n  b\n\nc\n";
    let files: [(&str, &[u8]); 2] = [("p.txt", text), ("ide.ses", b"p.txt\n0\n0\n0\n0\n")];
    let run = |keys: &[u8]| {
        let mut k = keys.to_vec();
        k.push(XK | b's');
        ide_file(&ide_run(&files, &k), "p.txt")
    };
    assert_eq!(run(&[XK | b'a', XK | b't']), "    a\n      b\n\n    c\n");
    assert_eq!(run(&[XK | b'a', XK | b't', XK | b'T', XK | b'T']), "a\nb\n\nc\n");
    assert_eq!(run(&[XK | b't', XK | b't', b'x']), "        xa\n  b\n\nc\n");
    assert_eq!(run(&[XK | b'a', XK | b't', XK | b'z']), "a\n  b\n\nc\n");
    assert_eq!(run(&[XK | b'a', XK | b'-']), "-- a\n--   b\n\n-- c\n");
    assert_eq!(run(&[XK | b'a', XK | b'-', XK | b'-']), "a\n  b\n\nc\n");
    assert_eq!(run(&[K_DOWN, XK | b'-']), "a\n  -- b\n\nc\n");
}

/// Go to the definition (EXT D: this file, an included file opened in a
/// tab), the function list (EXT U), bookmarks (EXT 9, EXT 0), the bracket
/// pair at the cursor.
#[test]
fn selfhost_ide_navigate() {
    let main = b"include \"lib/m.lz80n\"\nfunction sq(word x) -> word\n    return x * x\nend\nprint(sq(two()))\n";
    let files: [(&str, &[u8]); 3] = [("p.lz80n", main), ("lib/m.lz80n", b"-- m\nfunction two() -> byte\n    return 2\nend\n"), ("ide.ses", b"p.lz80n\n0\n0\n0\n0\n")];
    let st = |cpu: &crate::emu::Cpu| ide_row(cpu, 31);
    // `sq` in the last line
    let to_sq = [XK | K_DOWN, K_RIGHT, K_RIGHT, K_RIGHT, K_RIGHT, K_RIGHT, K_RIGHT, K_RIGHT];
    let mut k = to_sq.to_vec();
    k.push(XK | b'd');
    let cpu = ide_run(&files, &k);
    assert!(st(&cpu).contains("Ln     2 Col  10"), "{}", st(&cpu));
    // `two`: in lib/m.lz80n, opened in a tab
    let mut k = to_sq.to_vec();
    k.extend([K_RIGHT, K_RIGHT, K_RIGHT, XK | b'd']);
    let cpu = ide_run(&files, &k);
    assert!(ide_row(&cpu, 0).ends_with("p.lz80n lib/m.lz80n"), "{}", ide_row(&cpu, 0));
    assert!(st(&cpu).contains("Ln     2 Col  10"), "{}", st(&cpu));
    // the function list: sq selected (the one above the cursor), ENTER
    let cpu = ide_run(&files, &[XK | K_DOWN, XK | b'u']);
    assert!(ide_row(&cpu, 3).contains("function sq(word x) -> word") && ide_row(&cpu, 3).ends_with("2"), "{}", ide_row(&cpu, 3));
    assert_eq!(ide_attr(&cpu, 3, 20), 29);
    let cpu = ide_run(&files, &[XK | K_DOWN, XK | b'u', 13]);
    assert!(st(&cpu).contains("Ln     2 Col  10"), "{}", st(&cpu));
    // bookmarks: line 3 and 5; from the top: 3, then 5, then 3 again
    let bm = [K_DOWN, K_DOWN, XK | b'9', K_DOWN, K_DOWN, XK | b'9', XK | K_UP];
    let mut k = bm.to_vec();
    k.push(XK | b'0');
    let cpu = ide_run(&files, &k);
    assert!(st(&cpu).contains("Ln     3"), "{}", st(&cpu));
    assert_eq!((ide_row(&cpu, 3).as_bytes()[4], ide_attr(&cpu, 3, 4)), (b'>', 46));
    k.extend([XK | b'0', XK | b'0']);
    assert!(st(&ide_run(&files, &k)).contains("Ln     3"));
    // a line inserted above: the marks move with their lines
    let mut k = bm.to_vec();
    k.extend([13, XK | b'0']);
    assert!(st(&ide_run(&files, &k)).contains("Ln     4"));
    // the pair at the cursor: after `print(sq(two()))`, the brackets of
    // print; on `function`, its `end`
    let cpu = ide_run(&files, &[XK | K_DOWN, XK | K_RIGHT]);
    assert_eq!((ide_attr(&cpu, 5, 5 + 5), ide_attr(&cpu, 5, 5 + 15), ide_attr(&cpu, 5, 5 + 8)), (45, 45, 20));
    let cpu = ide_run(&files, &[K_DOWN]);
    assert_eq!((ide_attr(&cpu, 2, 6), ide_attr(&cpu, 4, 5), ide_attr(&cpu, 4, 7)), (45, 45, 45));
}


/// EXT SPACE finishes names: from the library, the program, an included file, the fields behind
/// a point; the status line shows what a function wants.
#[test]
fn selfhost_ide_completion() {
    let main = "include \"part.lz80n\"\nstruct Player\n    fixed xpos, ypos\n    byte lives\nend\nclass Ship extends Player\n    Player partner\n    function shoot(byte how)\n        self.lives = how\n    end\nend\nfunction fly_away(byte speed, string why) -> bool\n    return true\nend\nPlayer hero\nShip ship[3]\n-- fly_in_comment\n\n";
    let part = "const FLY_HIGH = 5\nfunction flying(byte a)\nend\nstruct Rock\n    byte weight\nend\n";
    let help: Vec<(String, String)> = crate::ide_help().into_iter().map(|(n, t)| (format!("lib/help/{n}"), t)).collect();
    let names = &help.iter().find(|h| h.0.ends_with("names.txt")).unwrap().1;
    let ses: &[u8] = b"p.lz80n\n0\n0\n0\n0\n";
    let files = [("p.lz80n", main.as_bytes()), ("part.lz80n", part.as_bytes()), ("lib/help/names.txt", names.as_bytes()), ("ide.ses", ses), ("ide.hint", b"1")];
    let run = |text: &str, keys: &[u8]| {
        let mut k = vec![XK | K_DOWN];
        k.extend(text.bytes());
        k.extend(keys);
        ide_run(&files, &k)
    };
    let line = |text: &str, keys: &[u8]| {
        let mut k = keys.to_vec();
        k.push(XK | b's');
        let cpu = run(text, &k);
        ide_file(&cpu, "p.lz80n").trim_end().lines().last().unwrap().to_string()
    };
    let sp = XK | b' ';
    // one name only; with ( and, when the function wants nothing, )
    assert_eq!(line("layer2_cle", &[sp]), "layer2_clear(");
    assert_eq!(line("vsy", &[sp]), "vsync()");
    assert_eq!(line("key_spa", &[sp]), "KEY_SPACE");
    // a list: fly_away, FLY_HIGH, flying
    assert_eq!(line("fly", &[sp, 13]), "fly_away(");
    assert_eq!(line("fly", &[sp, K_DOWN, 13]), "FLY_HIGH");
    assert_eq!(line("fly", &[sp, K_UP, sp]), "flying(");
    assert_eq!(line("fl", &[sp, b'y', b'i', 13]), "flying(");
    assert_eq!(line("fly", &[sp, K_BRK, b'x']), "flyx");
    assert_eq!(line("flyi", &[sp, XK | b'z']), "flyi");
    // behind a point
    assert_eq!(line("hero.x", &[sp]), "hero.xpos");
    assert_eq!(line("hero.", &[sp, K_DOWN, 13]), "hero.xpos");
    assert_eq!(line("ship[1].pa", &[sp]), "ship[1].partner");
    assert_eq!(line("ship[1].partner.y", &[sp]), "ship[1].partner.ypos");
    assert_eq!(line("ship[2].sh", &[sp]), "ship[2].shoot(");
    assert_eq!(line("sprite[0].mirror_x = sprite[1].overl", &[sp]), "sprite[0].mirror_x = sprite[1].overlaps(");
    assert_eq!(line("--layer2_cle", &[sp]), "--layer2_cle");
    // the list on the screen
    let cpu = run("fly", &[sp]);
    let r = (0..30).find(|&r| ide_row(&cpu, r).ends_with(" fly")).expect("no line");
    let rows: Vec<String> = (1..4).map(|i| ide_row(&cpu, r + i)).collect();
    assert!(rows[0].contains(" fly_away(byte speed, string why) -> bool"), "{rows:?}");
    assert!(rows[1].contains(" FLY_HIGH"), "{rows:?}");
    assert!(rows[2].contains(" flying(byte a)"), "{rows:?}");
    // gone again, it leaves nothing behind; the same screen as after typing the name
    let screen = |text: &str, keys: &[u8]| {
        let cpu = run(text, keys);
        (0..30).map(|r| ide_row(&cpu, r) + "\n").collect::<String>()
    };
    let up = [XK | K_UP, 13, K_UP];
    for start in [&[][..], &up[..]] {
        let typed = |t: &[u8]| [start, t].concat();
        assert_eq!(screen("", &typed(&[b'f', b'l', sp, b'y', K_BS, b'y', b'i', 13])), screen("", &typed(b"flying(")));
    }
    // the status line: what a function wants, the next part marked; names of the library
    let st = |text: &str| run(text, &[]);
    let cpu = st("plot(1, ");
    let s = ide_row(&cpu, 31);
    println!("{s}");
    assert!(s.starts_with(" plot("), "{s}");
    let c = s.find(',').unwrap() + 2;
    assert_eq!((ide_attr(&cpu, 31, c - 3), ide_attr(&cpu, 31, c)), (30, 29));
    let s = ide_row(&st("if fly_away(3, "), 31);
    assert!(s.starts_with(" fly_away(byte speed, string why) -> bool"), "{s}");
    let s = ide_row(&st("flying("), 31);
    assert!(s.starts_with(" flying(byte a)"), "{s}");
    let s = ide_row(&st("layer2_"), 31);
    println!("{s}");
    assert!(s.contains(":  layer2_"), "{s}");
}

/// CAPS LOCK (CAPS+2) held down switches once (it does not repeat); pressed
/// again it switches back.
#[test]
fn selfhost_ide_caps_lock() {
    let (mut cpu, _) = ide_cpu(&[("ide.on", b"")]);
    let frames = |cpu: &mut crate::emu::Cpu, n: u32| {
        let f = cpu.frame_count;
        while cpu.frame_count < f + n {
            cpu.tick().unwrap();
        }
    };
    frames(&mut cpu, 20);
    let caps2 = |cpu: &mut crate::emu::Cpu, down: bool| {
        cpu.keys = [0x1F; 8];
        if down {
            cpu.keys[0] &= !1; // CAPS SHIFT
            cpu.keys[3] &= !2; // 2
        }
    };
    caps2(&mut cpu, true);
    let mut seen = vec![];
    for _ in 0..25 {
        frames(&mut cpu, 4);
        seen.push(ide_row(&cpu, 31).contains("CAPS"));
    }
    assert!(seen.iter().all(|&c| c), "CAPS while held: {seen:?}");
    caps2(&mut cpu, false);
    frames(&mut cpu, 5);
    assert!(ide_row(&cpu, 31).contains("CAPS"), "{}", ide_row(&cpu, 31));
    caps2(&mut cpu, true);
    frames(&mut cpu, 5);
    caps2(&mut cpu, false);
    frames(&mut cpu, 5);
    assert!(!ide_row(&cpu, 31).contains("CAPS"), "{}", ide_row(&cpu, 31));
}

// Regression for #46: source descriptions must not become library dependencies.
fn selection_build(src: &str, optimize: bool) -> crate::asm::Assembled {
    let asm = crate::compile_opts(src, "t.nex", optimize, &PathBuf::from("."), false).unwrap();
    crate::asm::assemble(&asm, &PathBuf::from(".")).unwrap()
}

#[test]
fn library_selection_ignores_comments_and_longer_identifiers() {
    for optimize in [false, true] {
        let plain = selection_build("print(1)", optimize).nex.unwrap().1;
        for comment in [
            "-- rectangle palette sprite copper file_open play( layer2_mode\n",
            "--[[ circle\n palette Sprite sound_tick layer2_mode ]]\n",
        ] {
            assert_eq!(plain, selection_build(&format!("{comment}print(1)"), optimize).nex.unwrap().1);
        }
        let plain = selection_build("word count = 1\nprint(count)", optimize).nex.unwrap().1;
        for name in ["rnge_circle_count", "rnge_palette_count", "sprite_count", "copper_count", "rnge_file_open_count", "rnge_sound_count"] {
            assert_eq!(plain, selection_build(&format!("word {name} = 1\nprint({name})"), optimize).nex.unwrap().1);
        }
    }
}

#[test]
fn library_selection_ignores_string_contents() {
    for optimize in [false, true] {
        let plain = selection_build("print(\"planet\")", optimize);
        let described = selection_build("print(\"circle\")", optimize);
        assert_eq!(plain.symbols["__program_end"], described.symbols["__program_end"]);
        assert!(!described.symbols.contains_key("f_circle"));
        let text = selection_build("print(\"palette sprite copper file_open play(\")", optimize);
        for name in ["f_palette", "g_sprite", "f_copper_begin", "f_file_open", "f_play"] {
            assert!(!text.symbols.contains_key(name), "{name}");
        }
    }
}

#[test]
fn library_selection_preserves_real_uses_of_every_module() {
    for (source, name) in [
        ("circle(10,10,2,7)", "f_circle"),
        ("palette(PAL_LAYER2,0,7)", "f_palette"),
        ("sprite[0].show(1)", "g_sprite"),
        ("copper_begin()", "f_copper_begin"),
        ("print(file_exists(\"x\"))", "f_file_exists"),
        ("sound_off(0)", "f_sound_off"),
        ("print(L2_320)", "f_circle"),
    ] {
        assert!(selection_build(source, true).symbols.contains_key(name), "{source}");
    }
}

#[test]
fn library_selection_ignores_asm_comments_and_quoted_data() {
    let a = "asm\n ld hl,1\n call rt_print_u16\nend";
    let b = "asm\n ld hl,1 ; rectangle palette sprite copper file_open play(\n call rt_print_u16 ; rt_l2_clear rt_dd_fill\nend";
    assert_eq!(selection_build(a, true).nex.unwrap().1, selection_build(b, true).nex.unwrap().1);
    let names = crate::asm::identifiers("ex af,af' ; f_circle\n db \"f_palette;g_sprite\",'x'\n call f_copper_begin\n");
    assert!(!names.contains(&"f_circle"));
    assert!(!names.contains(&"f_palette"));
    assert!(!names.contains(&"g_sprite"));
    assert!(names.contains(&"f_copper_begin"));
    assert!(!selection_build("asm\n db \"f_circle\"\nend", true).symbols.contains_key("f_circle"));
}

#[test]
fn library_selection_preserves_asm_symbol_references() {
    for (source, symbol) in [
        ("asm\n call f_circle\nend", "f_circle"),
        ("asm\n ld hl,p_palette_colour\nend", "f_palette"),
        ("asm\n ld hl,g_sprite\nend", "g_sprite"),
        ("asm\n call m_Sprite_update\nend", "m_Sprite_update"),
        ("asm\n call f_file_exists\nend", "f_file_exists"),
        ("asm\n call rt_l2_clear\nend", "rt_l2_clear"),
    ] {
        assert!(selection_build(source, true).symbols.contains_key(symbol), "{source}");
    }
}

#[test]
fn library_selection_hires_comment_does_not_change_far_allocation() {
    let src = "far byte data[8]\ndata[0] = 1\nprint(data[0])";
    let commented = format!("-- layer2_mode\n{src}");
    assert_eq!(selection_build(src, true).nex.unwrap().1, selection_build(&commented, true).nex.unwrap().1);
}

#[test]
fn library_selection_reads_included_tokens() {
    let dir = std::env::temp_dir().join(format!("lz80nc_selection_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("part.lz80n");
    let build = || crate::compile_opts("include \"part.lz80n\"\nprint(1)", "t.nex", true, &dir, false).unwrap();
    std::fs::write(&file, "-- rectangle palette sprite\n").unwrap();
    assert!(!build().contains("f_circle:"));
    std::fs::write(&file, "circle(10,10,2,7)\n").unwrap();
    assert!(build().contains("f_circle:"));
    std::fs::remove_file(file).unwrap();
    std::fs::remove_dir(dir).unwrap();
}

#[test]
fn library_selection_does_not_confuse_native_wrapper_parameters() {
    let src = "function palette_configure(word x) -> word\n asm\n ld hl,(p_palette_configure_x)\n end\n return x\nend\nprint(palette_configure(1))";
    let out = selection_build(src, true);
    assert!(!out.symbols.contains_key("f_palette"));
    assert!(out.symbols.contains_key("f_palette_configure"));
    expect("r_selection_wrapper", src, "1\n");
}

/// Fields and methods may have the names of library functions.
#[test]
fn library_selection_ignores_members() {
    let class = |a: &str, b: &str, c: &str| {
        format!("class Song\n    byte {a}\n    word {b} = 5\n    function {c}()\n        self.{a} += 1\n    end\nend\nSong s\ns.{c}()\nprint(s.{a}, s.{b})\n")
    };
    let plain = selection_build(&class("va", "vb", "vc"), true);
    let named = selection_build(&class("volume", "line", "play"), true);
    assert_eq!(plain.symbols["__program_end"], named.symbols["__program_end"]);
    // the function itself, next to a field of the same name
    let both = format!("{}line(0, 0, 9, 9, 7)\n", class("volume", "line", "play"));
    let both = selection_build(&both, true);
    assert!(both.symbols.contains_key("f_line") && !both.symbols.contains_key("f_volume"));
}

/// `fr_n` and `tr_edge` are internal names of the Layer 2 module, not
/// reserved ones: assembly that uses the program's own must not pull it in.
#[test]
fn library_selection_ignores_own_asm_symbols() {
    expect("r_selection_own_global", "word fr_n = 7\nasm\n ld hl,(g_fr_n)\n inc hl\n ld (g_fr_n),hl\nend\nprint(fr_n)", "8\n");
    let src = "function tr_edge(byte k)\n print(k)\nend\nasm\n ld a,5\n ld (p_tr_edge_k),a\n call f_tr_edge\nend";
    expect("r_selection_own_function", src, "5\n");
}

const TWO_JOYSTICKS: &str = "byte n = 1\nprint(kempston(), kempston(0), kempston(1), kempston(n), kempston(n - 1))\nif kempston(1) & JOY_FIRE2 ~= 0 then print(\"fire 2\") end\n";

#[test]
fn run_two_joysticks() {
    if let Some((out, _)) = run_with("r_joy2", TWO_JOYSTICKS, |cpu| {
        cpu.kempston = 1;
        cpu.kempston2 = 34;
    }) {
        assert_eq!(out, "1 1 34 34 1\nfire 2\n");
    }
    for bad in ["print(kempston(2))", "print(kempston(0, 1))"] {
        assert!(crate::compile_source(bad, "t.nex").is_err(), "{bad}");
    }
}

/// `layer2_clip` takes pixels; the hardware counts X in 1, 2 or 4 pixels.
#[test]
fn run_layer2_clip() {
    for (mode, x2, want) in [("L2_256", 247, [8, 247, 16, 175]), ("L2_320", 311, [4, 155, 16, 175]), ("L2_640", 631, [2, 157, 16, 175])] {
        // twice: the second call starts at X1 again
        let src = format!("layer2_mode({mode})\nnextreg[0x18] = 99\nlayer2_clip(0, 0, 9, 9)\nlayer2_clip(8, 16, {x2}, 175)\nprint(1)\n");
        if let Some((_, cpu)) = run_with(&format!("r_clip_{mode}"), &src, |_| {}) {
            assert_eq!(cpu.l2_clip, want, "{mode}");
        }
    }
}

#[test]
fn selfhost_codegen_joysticks_and_clip() {
    let sh = SelfHost::new();
    // (no joystick in run_asm_cpu: the ports themselves are in the assembly)
    let asm = sh.compile(TWO_JOYSTICKS).unwrap();
    assert!(asm.contains("ld bc,$001f") && asm.contains("ld c,$37"), "{asm}");
    assert_eq!(run_asm_cpu(&asm).0, "0 0 0 0 0\n");
    let src = "layer2_mode(L2_320)\nlayer2_clip(8, 16, 311, 175)\nprint(JOY_FIRE2)\n";
    let (out, cpu) = run_asm_cpu(&sh.compile(src).unwrap());
    assert_eq!(out, "32\n");
    assert_eq!(cpu.l2_clip, [4, 155, 16, 175]);
}

/// The compiler on the Next: comments, strings, longer names and members do
/// not add a module; its real uses do, across the blocks of 512 bytes too.
#[test]
fn selfhost_library_selection() {
    let sh = SelfHost::new();
    let runtime = selfhost_runtime_files();
    // (from the tokens: the code generator leaves out unused functions)
    let modules = |src: &str| -> Vec<&str> {
        let mut files: HashMap<String, Vec<u8>> = runtime.iter().cloned().collect();
        files.insert("in.lz80n".into(), src.as_bytes().to_vec());
        let files = run_stage(&sh.lex.0, &sh.lex.1, files);
        let tokens = &files["tokens.bin"];
        [("sprite", "sprites_visible"), ("layer2", "layer2_visible"), ("palette", "palette_select"), ("file", "file_opendir"), ("copper", "copper_stop"), ("sound", "sound_mix")]
            .into_iter()
            .filter(|(_, name)| tokens.windows(name.len()).any(|w| w == name.as_bytes()))
            .map(|m| m.0)
            .collect()
    };
    for src in [
        "-- circle palette sprite copper file_open play(\nprint(1)",
        "--[[ circle\n palette ] \" ' sprite ]]print(1)",
        "print(\"circle \\\" palette sprite play(\")",
        "print('\"') -- circle \"\nprint('\\'') -- sprite",
        "word rnge_circle_count = 1\nword my_file_x = 2\nprint(rnge_circle_count, my_file_x)",
        "asm\n ex af,af' ; circle\n ex af,af'\n nop ; f_palette\nend\nprint(1)",
    ] {
        assert!(modules(src).is_empty(), "{:?}\n{src}", modules(src));
    }
    for (src, module) in [
        ("fill_rect(1, 1, 5, 5, 7)", "layer2"),
        ("fill_circle(9, 9, 5, 7)", "layer2"),
        ("fill_ellipse(9, 9, 5, 7, 7)", "layer2"),
        ("fill_triangle(1, 1, 5, 5, 1, 7, 7)", "layer2"),
        ("--[[ x ]]circle(9, 9, 5, 7)", "layer2"),
        ("print(\"-- [[\") circle(9, 9, 5, 7)", "layer2"),
        ("print(5 - -3) circle(9, 9, 5, 7)", "layer2"),
        ("string s = \"a\"..file_exists(\"x\")\nprint(s)", "file"),
        ("print(PAL_ULA)", "palette"),
        ("asm\n ex af,af'\n ex af,af'\n call f_copper_begin\nend", "copper"),
        ("asm\n ld hl,p_palette_colour\nend", "palette"),
        ("play(0, \"c\")", "sound"),
    ] {
        assert_eq!(modules(src), [module], "{src}");
    }
    // around the ends of the blocks: code, and the end of a comment
    for n in (488..=516).step_by(4) {
        let pad = " ".repeat(n);
        assert_eq!(modules(&format!("{pad}circle(9, 9, 5, 7)")), ["layer2"], "{n}");
        assert!(modules(&format!("print(1){pad}-- circle")).is_empty(), "{n}");
        assert!(modules(&format!("{pad}word rnge_circle = 1")).is_empty(), "{n}");
    }
}

/// The picture of the sprites: colour by place, for sprite_pixels.
fn sprite_picture(cpu: &mut crate::emu::Cpu) -> HashMap<(usize, usize), u8> {
    // patterns 4.. of a group of 3 x 2 (48 x 32 pixels), every pixel another
    // colour in its row and column; never the transparent $E3
    for p in 0..6 {
        for i in 0..256 {
            let (x, y) = (p % 3 * 16 + i % 16, p / 3 * 16 + i / 16);
            cpu.patterns[(4 + p) * 256 + i] = group_colour(x, y);
        }
    }
    let mut out = HashMap::new();
    cpu.sprite_pixels(|x, y, c| {
        assert!(out.insert((x, y), c).is_none(), "two parts at {x}, {y}");
    });
    out
}

fn group_colour(x: usize, y: usize) -> u8 {
    ((x * 7 + y * 53) % 0xE3) as u8
}

/// A composed sprite is one picture in every direction and size, its top
/// left corner at x, y; through both compilers.
#[test]
fn composite_sprites() {
    let sh = SelfHost::new();
    for case in 0..10u32 {
        let (mx, my, rot, scale) = (case & 1 != 0, case & 2 != 0, case & 4 != 0, if case > 7 { case as usize - 7 } else { 0 });
        let src = format!(
            "sprite[2].compose(3, 2)\nsprite[2].mirror_x = {mx}\nsprite[2].mirror_y = {my}\nsprite[2].rotate = {rot}\nsprite[2].scale = {scale}\nsprite[2].position(60, 230)\nsprite[2].show(4)\nprint(sprite[2].x, sprite[7].cols)\n"
        );
        let (out, mut cpu) = run_with(&format!("r_compose_{case}"), &src, |_| {}).unwrap();
        assert_eq!(out, "60 0\n");
        let got = sprite_picture(&mut cpu);
        let (w, h) = if rot { (32, 48) } else { (48, 32) };
        assert_eq!(got.len(), (w * h) << (2 * scale), "case {case}");
        for sy in 0..h << scale {
            for sx in 0..w << scale {
                let (mut u, mut v) = (sx >> scale, sy >> scale);
                if mx {
                    u = w - 1 - u;
                }
                if my {
                    v = h - 1 - v;
                }
                if rot {
                    (u, v) = (v, 31 - u);
                }
                assert_eq!(got.get(&(60 + sx, 230 + sy)), Some(&group_colour(u, v)), "case {case}: {sx}, {sy}");
            }
        }
        if case % 3 == 0 {
            let (out, scpu) = run_asm_cpu(&sh.compile(&src).unwrap());
            assert_eq!(out, "60 0\n");
            assert_eq!(scpu.sprite_attr, cpu.sprite_attr, "case {case}: self-hosted");
        }
    }
}

#[test]
fn composite_sprite_parts() {
    let src = r#"
sprite[0].position(100, 100)
sprite[0].palette = 1
sprite[0].show(4)
sprite[1].attach(-16, 8, 1)
sprite[2].attach(16, 8, 1)
sprite[2].mirror_x = true
sprite[2].palette = 2
sprite[2].update()
sprite[3].position(200, 40)
sprite[3].show(5)
-- groups: their whole rectangle counts, a part on its own does not
sprite[10].compose(2, 3)
sprite[10].position(50, 50)
sprite[10].show(0)
sprite[20].position(81, 97)
sprite[20].show(0)
print(sprite[10].overlaps(sprite[20]), sprite[20].overlaps(sprite[10]), sprite[11].overlaps(sprite[20]))
sprite[10].rotate = true
sprite[10].update()
print(sprite[10].overlaps(sprite[20]))
sprite[20].position(97, 81)
print(sprite[10].overlaps(sprite[20]))
sprite[10].hide()
sprite[20].hide()
print(sprite[1].x == 65520)
sprite[126].compose(3, 3)
print(sprite[127].cols, sprite[0].cols)
"#;
    let (out, cpu) = run_with("r_attach", src, |_| {}).unwrap();
    assert_eq!(out, "true true false\nfalse\ntrue\ntrue\n0 1\n");
    assert_eq!(cpu.sprite_attr[1], [0xF0, 8, 1, 0xC1, 0x41]);
    assert_eq!(cpu.sprite_attr[2], [16, 8, 0x20 | 8 | 1, 0xC1, 0x41]);
    let mut cpu = cpu;
    let got = sprite_picture(&mut cpu);
    assert_eq!(got.len(), 4 * 256);
    assert_eq!(got[&(100, 100)], group_colour(0, 0).wrapping_add(16));
    assert_eq!(got[&(84, 108)], group_colour(16, 0).wrapping_add(16));
    assert_eq!(got[&(116, 108)], group_colour(31, 0).wrapping_add(48));
    // back to ordinary sprites
    let src = "sprite[0].compose(2, 1)\nsprite[0].show(4)\nsprite[1].compose(1, 1)\nsprite[1].position(7, 9)\nprint(sprite[1].cols)\n";
    let (out, cpu) = run_with("r_detach", src, |_| {}).unwrap();
    assert_eq!(out, "1\n");
    assert_eq!(cpu.sprite_attr[1], [7, 9, 0, 0xC1, 0x20]);
}

/// The composite example: the saucer (sprites 0..5) and its moon follow
/// sprite 0 to the right while P is held.
#[test]
fn example_composite_behaviour() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../examples/composite.lz80n");
    let src = std::fs::read_to_string(&path).unwrap();
    let asm = crate::compile_with(&src, "t.nex", true, path.parent().unwrap()).unwrap();
    let nex = crate::asm::assemble(&asm, path.parent().unwrap()).unwrap().nex.unwrap().1;
    let mut cpu = load_nex(&nex).unwrap();
    cpu.keys[5] &= !1; // P
    while cpu.frame_count < 20 {
        cpu.tick().unwrap();
    }
    let x = cpu.sprite_attr[0][0] as usize;
    assert!(x > 140, "{x}");
    let (mut left, mut right, mut top) = (512, 0, 512);
    cpu.sprite_pixels(|px, py, _| {
        left = left.min(px);
        right = right.max(px);
        top = top.min(py);
    });
    assert_eq!((left, right, top), (x, x + 52 + 13, 100 - 12 + 2));
}

// ------------------------------------------------------------ --debug (debug.rs)

fn debug_build(path: &std::path::Path, optimize: bool, bank_all: bool, debug: bool) -> (crate::Compiled, crate::asm::Assembled) {
    let src = std::fs::read_to_string(path).unwrap();
    let dir = path.parent().unwrap();
    let c = crate::compile_debug(&src, Some(path), "t.nex", optimize, dir, bank_all, debug)
        .unwrap_or_else(|e| panic!("{}: {}", path.display(), e[0]));
    let out = crate::asm::assemble(&c.asm, dir).unwrap_or_else(|e| panic!("{}: {}", path.display(), e[0]));
    (c, out)
}

/// The numbers of `"key": N` in the lines of one list of the debug file.
fn debug_rows(json: &str, list: &str, keys: &[&str]) -> Vec<Vec<i64>> {
    json.split(&format!("\"{list}\": [\n")).nth(1).unwrap().split("\n  ]").next().unwrap().lines()
        .map(|l| keys.iter().map(|k| {
            let v = l.split(&format!("\"{k}\": ")).nth(1).unwrap_or_else(|| panic!("{k} in {l}"));
            v.split([',', ' ', '}']).next().unwrap().parse().unwrap_or(-1)
        }).collect())
        .collect()
}

/// `--debug` changes nothing in the program, without it there are no markers,
/// and the statements do not overlap: the examples, the self-hosted compiler.
#[test]
fn debug_same_program() {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut paths = vec![];
    for d in ["examples", "selfhost"] {
        for e in std::fs::read_dir(root.join(d)).unwrap() {
            let p = e.unwrap().path();
            let part = ["parser", "parser_core", "buildlog", "asset_info", "project", "complete"].iter().any(|n| p.ends_with(format!("{n}.lz80n")));
            if p.extension().is_some_and(|x| x == "lz80n") && !part {
                paths.push(p);
            }
        }
    }
    assert!(paths.len() > 25);
    paths.sort();
    let next = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| loop {
                let Some(p) = paths.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) else { break };
                for (o, b) in [(true, false), (false, false), (true, true), (false, true)] {
                    // (the IDE and the code generator are too large without the optimiser)
                    if !o && !b && p.parent().unwrap().ends_with("selfhost") {
                        continue;
                    }
                    let (c, out) = debug_build(p, o, b, false);
                    assert!(!c.asm.contains(crate::debug::MARK) && c.info.is_none() && out.marks.is_empty());
                    let (d, dout) = debug_build(p, o, b, true);
                    let nex = out.nex.unwrap().1;
                    assert!(nex == dout.nex.as_ref().unwrap().1, "{} -O{} bank_all {b}: another program", p.display(), o as u8);
                    let plain: String = d.asm.split_inclusive('\n').filter(|l| !crate::debug::is_mark(l)).collect();
                    assert!(plain == c.asm, "{}: another assembly", p.display());
                    let json = crate::debug::json(d.info.as_ref().unwrap(), &d.files, &dout, &nex, o);
                    let mut rows = debug_rows(&json, "statements", &["page", "start", "end"]);
                    rows.iter_mut().for_each(|r| r[0] = if r[1] < 0x8000 { r[0] } else { -1 });
                    rows.sort();
                    for w in rows.windows(2) {
                        assert!(w[0][0] != w[1][0] || w[0][2] <= w[1][1], "{}: {:?} overlaps {:?}", p.display(), w[0], w[1]);
                    }
                }
            });
        }
    });
}

/// Every statement at its place: file, line, column; the variables, read from
/// the memory of the running program.
#[test]
fn debug_places() {
    let dir = std::env::temp_dir().join(format!("lz80n-debug-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("lib")).unwrap();
    let write = |n: &str, t: &str| std::fs::write(dir.join(n), t).unwrap();
    write("lib/fx.lz80n", "function fx()\n    asm\n        nop\n\n        ld a,2\n    end\nend\n");
    write(
        "main.lz80n",
        r#"include "lib/fx.lz80n"
struct Point
    word x
    fixed dy
end
struct Thing
    byte id
    Point pos
end
Thing things[4]
function touch(Thing t, byte n) -> word
    for i = 0, 3 do
        if n == i then
            t.pos.x += 5
        elseif n == 9 then
            break
        else
            t.id = 7
        end
    end
    return t.pos.x
end
byte k = 0
while k < 3 do
    k += 1
end
word r = touch(things[2], 1)
fx()
sprite[0].hide()
"#,
    );
    let path = dir.join("main.lz80n");
    for (optimize, bank_all) in [(false, false), (true, false), (false, true)] {
        let (c, out) = debug_build(&path, optimize, bank_all, true);
        let nex = out.nex.as_ref().unwrap().1.clone();
        let json = crate::debug::json(c.info.as_ref().unwrap(), &c.files, &out, &nex, optimize);
        assert!(json.contains("{ \"library\": \"sprites\" }"), "{json}");
        let rows = debug_rows(&json, "statements", &["file", "line", "col"]);
        if !optimize {
            for want in [
                [0, 12, 5], [0, 13, 9], [0, 14, 13], [0, 15, 18], [0, 16, 13], [0, 18, 13], [0, 21, 5], [0, 22, 1],
                [0, 23, 1], [0, 24, 1], [0, 25, 5], [0, 27, 1], [0, 28, 1], [0, 29, 1],
                [1, 3, 9], [1, 5, 9], [1, 7, 1],
            ] {
                assert!(rows.contains(&want.to_vec()), "{want:?} not in {rows:?}");
            }
        }
        assert!(!rows.contains(&vec![1, 4, 1]) && rows.iter().all(|r| r[0] < 3));
        // things[2]: `id` 7 and `pos.x` 5; `r`
        let var = |name: &str| {
            let l = json.lines().find(|l| l.contains(&format!("\"name\": \"{name}\", \"kind\": \"global\""))).unwrap();
            l.split("\"address\": ").nth(1).unwrap().split(' ').next().unwrap().parse::<usize>().unwrap()
        };
        assert!(json.contains("\"name\": \"Thing\", \"extends\": null, \"size\": 5"));
        let mut cpu = load_nex(&nex).unwrap();
        let end = out.symbols["__main_end"] as u16;
        // in front of every return address: the call of that function
        for name in ["touch", "fx"] {
            let l = json.lines().find(|l| l.contains("\"return\"") && l.contains(&format!("\"to\": \"{name}\""))).unwrap();
            let ret: usize = l.split("\"return\": ").nth(1).unwrap().split(',').next().unwrap().parse().unwrap();
            if !bank_all {
                let to = cpu.mem[ret - 2] as i64 | (cpu.mem[ret - 1] as i64) << 8;
                assert_eq!((cpu.mem[ret - 3], to), (0xCD, out.symbols[&format!("f_{name}")]), "{name}");
                assert!(json.contains(&format!("\"name\": \"{name}\", \"file\": {}", (name == "fx") as u8)));
                assert!(json.contains(&format!("\"address\": {to}, \"page\": 4, \"banked\": false")));
            }
        }
        for _ in 0..3_000_000 {
            if cpu.pc == end {
                break;
            }
            cpu.tick().unwrap();
        }
        assert_eq!(cpu.pc, end);
        let at = var("things") + 2 * 5;
        assert_eq!((cpu.mem[at], cpu.mem[at + 1], cpu.mem[var("r")]), (7, 5, 5), "-O{} {bank_all}", optimize as u8);
    }
    std::fs::remove_dir_all(&dir).ok();
}

/// An error in an `asm` block: the line in the source, in an included file
/// too; one that no statement made stays at the assembly.
#[test]
fn assembler_errors_in_the_source() {
    let dir = std::env::temp_dir().join(format!("lz80n-asmerr-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("lib")).unwrap();
    std::fs::write(dir.join("lib/fx.lz80n"), "function fx()\n    asm\n        nop\n\n        frob\n    end\nend\n").unwrap();
    let main = "include \"lib/fx.lz80n\"\nfx()\nasm\n  frob\n  ld a,nosuch\nend\nbyte big[40000]\n";
    let path = dir.join("main.lz80n");
    std::fs::write(&path, main).unwrap();
    let c = |debug| crate::compile_debug(main, Some(&path), "t.nex", true, &dir, false, debug).unwrap();
    let Err(errs) = crate::asm::assemble(&c(false).asm, &dir) else { panic!("errors expected") };
    let at = crate::debug::located(&errs, &c(true).asm, &dir, |f| Some(["main", "fx"][f as usize].to_string()));
    let mut got: Vec<&String> = at.values().collect();
    got.sort();
    assert_eq!(got, [
        "fx:5:9: error: unknown instruction `frob`",
        "main:4:3: error: unknown instruction `frob`",
        "main:5:3: error: undefined symbol `nosuch`",
    ]);
    // the program is too large, too
    assert!(errs.len() > 3);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
#[ignore]
fn speed_of_completion() {
    let help: Vec<(String, String)> = crate::ide_help().into_iter().map(|(n, t)| (format!("lib/help/{n}"), t)).collect();
    let names = &help.iter().find(|h| h.0.ends_with("names.txt")).unwrap().1;
    for (n, times) in [("shooter", 1usize), ("shooter x 3", 3)] {
        let src = include_str!("../../examples/shooter.lz80n").replace('\r', "").repeat(times) + "\n\n";
        let files = [("p.lz80n", src.as_bytes()), ("lib/help/names.txt", names.as_bytes()), ("ide.ses", b"p.lz80n\n0\n0\n0\n0\n" as &[u8])];
        let t = |keys: &[u8]| ide_run(&files, keys).t_states as f64 / 28_000_000.0;
        let (a, b, c) = (t(&[XK | K_DOWN, b's']), t(&[XK | K_DOWN, b's', XK | b' ']), t(&[XK | K_DOWN, b's', XK | b' ', K_BRK, XK | b' ']));
        println!("{n}: {} lines, first {:.2} s, then {:.2} s", src.lines().count(), b - a, c - b);
    }
}
