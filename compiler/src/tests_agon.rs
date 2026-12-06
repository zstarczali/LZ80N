//! The Agon target: the programs build into MOS executables, and the Next
//! hardware gives clear errors. (Running them needs an Agon emulator: see
//! docs; the built-in test emulator is a Z80N.)

use crate::codegen::Target;
use std::path::PathBuf;

fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn agon(src: &str) -> Result<String, String> {
    crate::compile_for(src, None, "t.bin", true, &dir(), false, Target::Agon)
        .map_err(|e| e.iter().map(|d| d.to_string()).collect::<Vec<_>>().join("\n"))
}

/// Compile and assemble: the MOS executable and its symbols.
fn build(src: &str) -> (Vec<u8>, std::collections::HashMap<String, i64>) {
    let asm = agon(src).unwrap_or_else(|e| panic!("{e}"));
    let out = crate::asm::assemble(&asm, &dir())
        .unwrap_or_else(|e| panic!("{}", e.iter().map(|e| e.to_string()).collect::<Vec<_>>().join("\n")));
    (out.bin.expect("DEVICE AGON image"), out.symbols)
}

const CORE: &str = r#"
function fact(byte n) -> word
    if n <= 1 then return 1 end
    return n * fact(n - 1)
end
function rev(string s) -> string
    if len(s) <= 1 then return s end
    return rev(sub(s, 1, len(s) - 1)) .. sub(s, 0, 1)
end
string s = "Hello"
s = s .. ", world"
print(s, len(s), upper(s), rev(s), find(s, "world"))
sword a = -1234
print(a / 7, a % 7, abs(a), fact(8))
fixed f = 3.25
print(f * 2.5, sqrt(144), sin(64))
long big = 100000
print(big * 3, big / 7)
at(2, 3)
ink(RED)
print(frames(), random(10), key(KEY_SPACE), any_key())
pause(1)
vsync()
cls()
"#;

#[test]
fn mos_executable() {
    let (bin, syms) = build(CORE);
    assert_eq!(bin[0], 0xC3, "jp __init");
    assert_eq!(&bin[0x40..0x45], b"MOS\0\x01", "MOS header, ADL");
    assert_eq!(syms["__start"], 0x040000);
    // data and stack in the 64K data segment, the code after them
    assert!(syms["__stack_top"] <= 0x050000);
    assert_eq!(syms["__main"], syms["__stack_top"]);
    assert!(syms["rt_print_u16"] < syms["__stack_top"], "the runtime is in the data segment");
}

#[test]
fn next_output_unchanged() {
    let asm = crate::compile_source("print(1)", "t.nex").unwrap();
    assert!(asm.contains("DEVICE ZXSPECTRUMNEXT"));
    assert!(!asm.contains("DEVICE AGON"));
}

/// More than 64K of code: it runs on past the data segment.
#[test]
fn code_beyond_64k() {
    let mut src = String::new();
    for i in 0..400 {
        src.push_str(&format!(
            "function f{i}(word x) -> word\n    word a = x * {}\n    string s = \"f{i}\"\n    if len(s) > 10 then print(s) end\n    for k = 1, 3 do a = a + k * {} end\n    return a % 13\nend\n",
            i % 7 + 1,
            i % 5
        ));
    }
    src.push_str("word t = 0\n");
    for i in 0..400 {
        src.push_str(&format!("t = t + f{i}({})\n", i % 50));
    }
    src.push_str("print(t)\n");
    let (bin, syms) = build(&src);
    assert!(syms["__program_end"] > 0x050000, "{:X}", syms["__program_end"]);
    assert!(syms["f_f399"] > 0x050000);
    assert_eq!(bin.len() as i64, syms["__program_end"] - 0x040000);
}

#[test]
fn file_module() {
    let (_, syms) = build(
        r#"
byte buf[16]
byte h = file_open("t.txt", FILE_WRITE)
file_write(h, addr(buf), 16)
file_close(h)
h = file_open("t.txt", FILE_READ)
print(file_size(h), file_pos(h), file_read(h, addr(buf), 16), file_getc(h))
file_seek(h, 3)
file_close(h)
byte d = file_opendir(".")
while file_readdir(d, addr(buf)) do end
file_close(d)
print(file_exists("t.txt"), file_delete("t.txt"), file_exec("cd /"))
"#,
    );
    assert!(syms.contains_key("f_file_mos"));
}

#[test]
fn next_hardware_errors() {
    for (src, msg) in [
        ("nextreg[7] = 3", "Next hardware: not available on the Agon"),
        ("byte x = port[254]", "Next hardware: not available on the Agon"),
        ("copper_start()", "the copper module is not available on the Agon"),
        ("sample_stop()", "`sample_stop` is not available on the Agon"),
        ("interrupt raster(96)\n    print(1)\nend", "raster interrupts are ZX Spectrum Next hardware"),
        ("asset snd = \"../examples/assets/x.wav\"", "not available on the Agon"),
        ("asm\n    nextreg $07,3\nend", ""),
    ] {
        match agon(src) {
            Err(e) => assert!(e.contains(msg), "{src}: {e}"),
            Ok(asm) => {
                // Z80N instructions in inline asm: the assembler reports them
                let e = crate::asm::assemble(&asm, &dir()).err().unwrap_or_else(|| panic!("{src}: no error"));
                assert!(e[0].msg.contains("Z80N"), "{src}: {}", e[0]);
            }
        }
    }
}

/// Layer 2 drawing through the VDP: every function of the module.
#[test]
fn layer2_module() {
    let (_, syms) = build(
        r#"
layer2_mode(L2_320)
layer2_clear(rgb(0, 0, 1))
print(layer2_width(), layer2_height(), point(1, 2))
plot(1, 2, 3)
hline(1, 2, 30, 4)
vline(1, 2, 30, 5)
line(1, 2, 300, 200, 6)
rect(1, 2, 30, 40, 7)
fill_rect(1, 2, 30, 40, 8)
circle(-10, 20, 30, 9)
fill_circle(100, 100, 30, 10)
ellipse(100, 100, 40, 20, 11)
fill_ellipse(100, 100, 40, 20, 12)
triangle(1, 2, 30, 40, 50, 6, 13)
fill_triangle(1, 2, 30, 40, 50, 6, 14)
layer2_visible(true)
layer2_flip()
"#,
    );
    assert!(syms.contains_key("rt_plot_xy"));
    assert_eq!(syms["RT_L2_DBL"], 1, "layer2_flip: a double-buffered mode");
}

/// Sprites through the VDP: the sheet is converted to RGBA2222.
#[test]
fn sprites_module() {
    let (_, syms) = build(
        r#"
asset sheet = "../examples/assets/sprites.png"
sprite_load(0, sheet)
sprites_visible(true, false)
sprite[3].mirror_x = true
sprite[3].scale = 2
sprite[3].position(100, 100)
sprite[3].show(1)
print(sprite_collision(), sprite[3].overlaps(sprite[0]))
sprite[3].hide()
"#,
    );
    assert!(syms.contains_key("rt_spr_update"));
    assert!(syms.contains_key("rt_l2_setmode"), "sprites need the graphics mode");
}

/// Sound: the AY registers go to VDP audio channels; the driver runs from vsync.
#[test]
fn sound_module() {
    let (_, syms) = build(
        r#"
play_loop(0, "o4 l10 c d e f g")
beep(3, 57, 20)
tone(4, 200)
noise(7, 10)
volume(7, 15)
ay_write(0, 8, 12)
byte buf[10]
dma_fill(addr(buf[0]), 10, 7)
dma_copy(addr(buf[0]), addr(buf[5]), 5)
while playing(0) do vsync() end
sound_off(4)
"#,
    );
    assert!(syms.contains_key("rt_snd_run"), "vsync runs the sound driver");
    assert!(syms.contains_key("rt_ay_voice"));
}

/// Pictures: RGBA2222 data above the data segment, VDP bitmaps on first use.
#[test]
fn pictures() {
    let (bin, syms) = build(
        r#"
asset land = image("../examples/assets/landscape.png")
cpu_speed(3)
border(1)
draw_image(land, -10, 20)
draw_image_part(land, 5, 6, 16, 16, 32, 24)
print(image_width(land), image_height(land))
"#,
    );
    let px = syms["a_land_px"];
    assert!(px > syms["__stack_top"], "the pixels are after the data segment: {px:#x}");
    assert!(bin.len() > 256 * 192, "the picture is in the program");
    assert!(syms.contains_key("rt_draw_part"));
}

/// `far` arrays: 24-bit memory after the program (cleared at the start) or,
/// with data, in it.
#[test]
fn far_arrays() {
    let (_, syms) = build(
        r#"
far byte big[60000]
far word w[30000]
far byte init[] = {1, 2, 3}
far noinit byte scratch[1000]
big[59999] = init[2]
w[29999] = word(big[59999]) * 3
print(w[29999], scratch[5])
"#,
    );
    let end = syms["__program_end"];
    assert_eq!(syms["far_big"], end);
    assert_eq!(syms["far_w"], end + 60000);
    assert_eq!(syms["far_scratch"], end + 120000);
    assert!(syms["far_init"] < end, "with data: in the program");
}

/// Inline asm is Z80 code: the assembler gives it `.SIS` like the rest.
#[test]
fn inline_asm() {
    let (_, syms) = build("byte x = 5\nasm\n    ld a,(g_x)\n    add a,a\n    ld (g_x),a\n    mul d,e\nend\nprint(x)");
    assert!(syms.contains_key("g_x"));
}

// ---- running on an Agon emulator ----
//
// The tests below run MOS executables in the Fab Agon Emulator's headless
// build (agon-cli-emulator, MOS 3): `cargo test --release agon_emu -- --ignored`.
// Its folder: $AGON_EMULATOR, else ~/Dev/fab-agon-emulator.

fn emulator_dir() -> Option<PathBuf> {
    let d = std::env::var_os("AGON_EMULATOR")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Dev/fab-agon-emulator")))?;
    d.join("target/release/agon-cli-emulator").exists().then_some(d)
}

/// Run MOS commands (`exec`ed from a script on the SD card `sd`) and return
/// the console output; it ends when "LZ80N-DONE" is echoed or after `secs`.
pub(crate) fn agon_exec(sd: &std::path::Path, commands: &[String], secs: u64) -> String {
    use std::io::{Read, Write};
    use std::process::{Command, Stdio};
    use std::sync::{Arc, Mutex};
    let emu = emulator_dir().expect("no Agon emulator (set AGON_EMULATOR)");
    let mut script = commands.join("\r\n");
    script.push_str("\r\necho LZ80N-DONE\r\n");
    std::fs::write(sd.join("run.txt"), script).unwrap();
    let mut child = Command::new(emu.join("target/release/agon-cli-emulator"))
        .current_dir(&emu)
        .args(["--mos", "firmware/mos_platform.bin", "-u", "-z", "--sdcard"])
        .arg(sd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let out = Arc::new(Mutex::new(Vec::new()));
    let mut stdout = child.stdout.take().unwrap();
    let o2 = out.clone();
    std::thread::spawn(move || {
        let mut buf = [0u8; 4096];
        while let Ok(n) = stdout.read(&mut buf) {
            if n == 0 {
                break;
            }
            o2.lock().unwrap().extend_from_slice(&buf[..n]);
        }
    });
    let mut stdin = child.stdin.take().unwrap();
    let t0 = std::time::Instant::now();
    let text = |o: &Arc<Mutex<Vec<u8>>>| String::from_utf8_lossy(&o.lock().unwrap()).to_string();
    while !text(&out).contains("MOS Version") && t0.elapsed().as_secs() < 10 {
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    std::thread::sleep(std::time::Duration::from_millis(1500));
    let _ = stdin.write_all(b"exec run.txt\n");
    let _ = stdin.flush();
    loop {
        let t = text(&out);
        if t.contains("LZ80N-DONE") || t0.elapsed().as_secs() > secs {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    let _ = child.kill();
    let _ = child.wait();
    let t = text(&out);
    assert!(t.contains("LZ80N-DONE"), "the Agon emulator did not finish:\n{t}");
    t
}

/// A self-hosted stage (selfhost/NAME.lz80n) built for the Agon.
fn agon_stage(name: &str) -> Vec<u8> {
    let sh = dir().join("../selfhost");
    let path = sh.join(format!("{name}.lz80n"));
    let src = std::fs::read_to_string(&path).unwrap();
    let asm = crate::compile_for(&src, Some(&path), &format!("{name}.bin"), true, &sh, false, Target::Agon)
        .unwrap_or_else(|e| panic!("{}", e.iter().map(|d| d.to_string()).collect::<Vec<_>>().join("\n")));
    let out = crate::asm::assemble(&asm, &sh)
        .unwrap_or_else(|e| panic!("{name}: {}", e.iter().map(|e| e.to_string()).collect::<Vec<_>>().join("\n")));
    out.bin.unwrap()
}

/// A fresh SD card folder with the stages built for the Agon.
fn agon_sd(tag: &str, stages: &[&str]) -> PathBuf {
    let sd = std::env::temp_dir().join(format!("lz80n-agon-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&sd);
    std::fs::create_dir_all(&sd).unwrap();
    for st in stages {
        std::fs::write(sd.join(format!("{st}.bin")), agon_stage(st)).unwrap();
    }
    sd
}

/// The self-hosted lexer built for the Agon gives the Rust lexer's tokens.
#[test]
#[ignore]
fn agon_emu_selfhost_lexer() {
    let root = dir().join("..");
    let lexer_src = std::fs::read_to_string(root.join("selfhost/lexer.lz80n")).unwrap();
    let sd = agon_sd("lexer", &["lexer"]);
    let mut inputs: Vec<(String, String)> = vec![];
    for entry in std::fs::read_dir(root.join("examples")).unwrap() {
        let p = entry.unwrap().path();
        if p.extension().is_some_and(|e| e == "lz80n") {
            inputs.push((p.display().to_string(), std::fs::read_to_string(&p).unwrap()));
        }
    }
    inputs.sort();
    inputs.push(("selfhost/lexer.lz80n".into(), lexer_src.clone()));
    for (i, s) in ["x = 0x1F + $ff - 0b101 + 1_000 + 4294967295 'a' '\\n' '\\0'", "f = 1.5 + 0.1 + 32767.99", "s = \"open", "asm\n  nop\n"].iter().enumerate() {
        inputs.push((format!("case {i}"), s.to_string()));
    }
    let mut cmds = vec![];
    for (i, (_, src)) in inputs.iter().enumerate() {
        std::fs::write(sd.join(format!("c{i}.lz80n")), src).unwrap();
        cmds.push(format!("rename c{i}.lz80n in.lz80n"));
        cmds.push("lexer".into());
        cmds.push(format!("rename tokens.bin t{i}.bin"));
        cmds.push(format!("rename in.lz80n c{i}.lz80n"));
    }
    let log = agon_exec(&sd, &cmds, 600);
    for (i, (name, src)) in inputs.iter().enumerate() {
        let want = crate::token_records(src);
        let got = std::fs::read(sd.join(format!("t{i}.bin"))).unwrap_or_else(|_| panic!("{name}: no tokens\n{log}"));
        if got != want {
            let k = (0..want.len().min(got.len())).find(|&k| got[k] != want[k]).unwrap_or(want.len().min(got.len()));
            panic!("{name}: token streams differ at byte {k} (lengths {} / {})", want.len(), got.len());
        }
    }
    let _ = std::fs::remove_dir_all(&sd);
}

/// The self-hosted lexer and parser built for the Agon give the Rust
/// parser's syntax tree.
#[test]
#[ignore]
fn agon_emu_selfhost_parser() {
    let root = dir().join("..");
    let sd = agon_sd("parser", &["lexer", "parser"]);
    let mut inputs: Vec<(String, String)> = vec![];
    for entry in std::fs::read_dir(root.join("examples")).unwrap() {
        let p = entry.unwrap().path();
        if p.extension().is_some_and(|e| e == "lz80n") {
            inputs.push((p.display().to_string(), std::fs::read_to_string(&p).unwrap()));
        }
    }
    inputs.sort();
    for f in ["selfhost/lexer.lz80n", "selfhost/parser.lz80n"] {
        inputs.push((f.into(), std::fs::read_to_string(root.join(f)).unwrap()));
    }
    for (i, s) in ["if a then b() elseif c then d() elseif e then else f() end if x then end", "x = ", "f(1)(2)", "x = 99999999999"].iter().enumerate() {
        inputs.push((format!("case {i}"), s.to_string()));
    }
    let mut cmds = vec![];
    for (i, (_, src)) in inputs.iter().enumerate() {
        std::fs::write(sd.join(format!("c{i}.lz80n")), src).unwrap();
        cmds.push(format!("rename c{i}.lz80n in.lz80n"));
        cmds.push("lexer".into());
        cmds.push("parser".into());
        cmds.push(format!("rename ast.txt a{i}.txt"));
        cmds.push(format!("rename in.lz80n c{i}.lz80n"));
    }
    let log = agon_exec(&sd, &cmds, 900);
    for (i, (name, src)) in inputs.iter().enumerate() {
        let want = crate::tests::ast_text::of_source(src);
        let got = std::fs::read_to_string(sd.join(format!("a{i}.txt"))).unwrap_or_else(|_| panic!("{name}: no ast.txt\n{log}"));
        if got != want {
            let line = want.lines().zip(got.lines()).take_while(|(a, b)| a == b).count();
            panic!("{name}: line {} differs\n rust: {:?}\n self: {:?}", line + 1, want.lines().nth(line), got.lines().nth(line));
        }
    }
    let _ = std::fs::remove_dir_all(&sd);
}

/// The whole self-hosted compiler on the Agon (lexer, codegen, asm, built by
/// `--target agon --export-selfhost`): its out.bin is the Rust assembler's
/// output for the same out.asm (the assets converted as by the Rust compiler).
#[test]
#[ignore]
fn agon_emu_selfhost_pipeline() {
    let root = dir().join("..");
    let sd = std::env::temp_dir().join(format!("lz80n-agon-pipeline-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&sd);
    crate::export_selfhost_agon(&sd).unwrap();
    let _ = std::fs::remove_file(sd.join("chain.on"));
    // (the pictures and sprite sheets of the examples)
    std::fs::create_dir_all(sd.join("assets")).unwrap();
    for e in std::fs::read_dir(root.join("examples/assets")).unwrap() {
        let e = e.unwrap();
        std::fs::copy(e.path(), sd.join("assets").join(e.file_name())).unwrap();
    }
    let plain = ["banks", "bignum", "classes", "hires", "inherit", "life", "palette", "recursion", "shapes", "sound", "strings", "tables", "text"];
    let with_assets = ["images", "tiles", "layer2", "math"];
    for name in plain.iter().chain(with_assets.iter()) {
        let stages: &[&str] =
            if with_assets.contains(name) { &["lexer", "assets", "codegen", "asm"] } else { &["lexer", "codegen", "asm"] };
        let cmds: Vec<String> = stages.iter().map(|s| s.to_string()).collect();
        for f in ["in.asm", "out.asm", "out.bin", "asm.err", "codegen.err", "assets.err"] {
            let _ = std::fs::remove_file(sd.join(f));
        }
        std::fs::copy(root.join(format!("examples/{name}.lz80n")), sd.join("in.lz80n")).unwrap();
        let log = agon_exec(&sd, &cmds, 300);
        // the converted assets: those of the Rust compiler
        let src = std::fs::read_to_string(sd.join("in.lz80n")).unwrap();
        for line in src.lines().filter(|l| l.starts_with("asset ")) {
            let aname = line[6..].split('=').next().unwrap().trim();
            let path = sd.join(line.split('"').nth(1).unwrap());
            let want: Vec<u8> = if line.contains("image(") {
                crate::assets::load_image(&path).unwrap().pages.concat()
            } else {
                crate::assets::load(&path).unwrap().bytes
            }
            .into_iter()
            .map(crate::runtime_agon::rgba2222)
            .collect();
            let got = std::fs::read(sd.join(format!("a_{aname}.bin"))).unwrap_or_else(|_| panic!("{name}: no a_{aname}.bin\n{log}"));
            assert!(got == want, "{name}: a_{aname}.bin differs from the Rust conversion");
        }
        let got = std::fs::read(sd.join("out.bin")).unwrap_or_else(|_| panic!("{name}: no out.bin\n{log}"));
        let asm = std::fs::read_to_string(sd.join("out.asm")).unwrap();
        let want = crate::asm::assemble(&asm, &sd).unwrap_or_else(|e| panic!("{name}: {}", e[0])).bin.unwrap();
        assert!(got == want, "{name}: out.bin differs from the Rust assembler's ({} / {} bytes)", got.len(), want.len());
    }
    let _ = std::fs::remove_dir_all(&sd);
}

/// `interrupt frame`: chained in front of MOS's VBLANK handler, taken out
/// again at the end; the palette module sets colours with VDU 19.
#[test]
fn frame_interrupt_and_palette() {
    let (_, syms) = build("word ticks = 0\ninterrupt frame\n    ticks += 1\nend\npalette(PAL_LAYER2, 3, 0xE0)\nprint(ticks, rgb9(7, 0, 0))");
    for l in ["rt_irq_install", "rt_irq_restore", "rt_isr", "i_frame", "f_pal_vdu"] {
        assert!(syms.contains_key(l), "{l}");
    }
}
