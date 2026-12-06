//! Programs run on the built-in Agon (agon_emu): the eZ80 in ADL mode, MOS
//! and the VDP's text screen.

use crate::agon_emu::{Agon, Mos};
use crate::codegen::Target;
use std::path::PathBuf;

fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// Compile and assemble for the Agon: the MOS executable.
pub fn build(src: &str) -> Vec<u8> {
    let asm = crate::compile_for(src, None, "t.bin", true, &dir())
        .unwrap_or_else(|e| panic!("{}", e.iter().map(|d| d.to_string()).collect::<Vec<_>>().join("\n")));
    let out = crate::asm::assemble(&asm, &dir())
        .unwrap_or_else(|e| panic!("{}", e.iter().map(|e| e.to_string()).collect::<Vec<_>>().join("\n")));
    out.bin.expect("DEVICE AGON image")
}

/// Run `bin` with these files until it ends.
pub fn run_bin(bin: &[u8], files: &[(&str, &[u8])]) -> Agon {
    let mut m = Agon::new(bin, Mos::with_files(files));
    m.run(4_000_000_000).unwrap_or_else(|e| panic!("{e}\n{}", m.vdp.text()));
    m
}

/// Build and run `src`: the machine at the end.
pub fn run(src: &str) -> Agon {
    run_bin(&build(src), &[])
}

/// The text on the screen (rows without trailing spaces, no empty rows at the end).
pub fn screen(m: &Agon) -> String {
    m.vdp.text().trim_end().to_string()
}

#[test]
fn ez80_hello() {
    let m = run("print(\"Hello\", 1 + 2)");
    assert_eq!(screen(&m), "Hello 3");
}

#[test]
fn ez80_core_language() {
    let m = run(r#"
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
"#);
    let want = "Hello, world 12 HELLO, WORLD dlrow ,olleH 7\n-176 -2 1234 40320\n8.13 12 1\n300000 14285";
    assert_eq!(screen(&m), want);
}

/// Every example that builds for the Agon runs (300 frames, or to its end)
/// without an instruction, MOS call or VDU command the machine does not know.
#[test]
fn ez80_examples_run() {
    let ex = dir().join("../examples");
    let mut names: Vec<String> = std::fs::read_dir(&ex)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.ends_with(".lz80n"))
        .collect();
    names.sort();
    let mut bad = vec![];
    for n in &names {
        let path = ex.join(n);
        let src = std::fs::read_to_string(&path).unwrap();
        let asm = match crate::compile_for(&src, Some(&path), "t.bin", true, &ex) {
            Ok(a) => a,
            Err(_) => continue, // (Next only)
        };
        let bin = match crate::asm::assemble(&asm, &ex) {
            Ok(o) => o.bin.unwrap(),
            Err(_) => continue, // (Next hardware in inline assembly)
        };
        let mut files: Vec<(String, Vec<u8>)> = vec![];
        for e in std::fs::read_dir(ex.join("assets")).unwrap().flatten() {
            files.push((format!("assets/{}", e.file_name().to_string_lossy()), std::fs::read(e.path()).unwrap()));
        }
        let refs: Vec<(&str, &[u8])> = files.iter().map(|(a, b)| (a.as_str(), b.as_slice())).collect();
        let mut m = Agon::new(&bin, Mos::with_files(&refs));
        if let Err(e) = m.run_frames(300) {
            bad.push(format!("{n}: {e}"));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// The SD card of the self-hosted compiler for the Agon (what
/// --export-selfhost writes) as files, without chain.on (each stage run
/// on its own).
fn selfhost_files() -> Vec<(String, Vec<u8>)> {
    let mut f = selfhost_sd();
    f.retain(|(n, _)| n != "chain.on");
    f
}

/// The whole SD card --export-selfhost writes (chain.on too).
pub(crate) fn selfhost_sd() -> Vec<(String, Vec<u8>)> {
    use std::sync::OnceLock;
    static FILES: OnceLock<Vec<(String, Vec<u8>)>> = OnceLock::new();
    FILES
        .get_or_init(|| {
            let sd = std::env::temp_dir().join(format!("lz80n-ez80-sd-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&sd);
            crate::export_selfhost_agon(&sd).unwrap();
            let mut out = vec![];
            fn walk(base: &std::path::Path, d: &std::path::Path, out: &mut Vec<(String, Vec<u8>)>) {
                for e in std::fs::read_dir(d).unwrap().flatten() {
                    let p = e.path();
                    if p.is_dir() {
                        walk(base, &p, out);
                    } else {
                        let rel = p.strip_prefix(base).unwrap().to_string_lossy().replace('\\', "/");
                        out.push((rel, std::fs::read(&p).unwrap()));
                    }
                }
            }
            walk(&sd, &sd, &mut out);
            let _ = std::fs::remove_dir_all(&sd);
            out
        })
        .clone()
}

/// Run the stages (lexer.bin, ...) one after the other on these files; the
/// files at the end.
fn run_stages(files: Vec<(String, Vec<u8>)>, stages: &[&str]) -> Mos {
    let mut mos = Mos::default();
    mos.files = files.into_iter().collect();
    for st in stages {
        let bin = mos.files[&format!("{st}.bin")].clone();
        let mut m = Agon::new(&bin, mos);
        m.run(20_000_000_000).unwrap_or_else(|e| panic!("{st}: {e}\n{}", m.vdp.text()));
        mos = std::mem::take(&mut m.mos);
    }
    mos
}

/// The self-hosted compiler on the Agon compiles examples: the same binary
/// as the Rust assembler makes from its assembly.
#[test]
fn ez80_selfhost_pipeline() {
    let ex = dir().join("../examples");
    for name in ["text", "strings", "recursion", "classes", "tables", "bignum", "life", "shapes", "banks", "inherit"] {
        let mut files = selfhost_files();
        files.push(("in.lz80n".into(), std::fs::read(ex.join(format!("{name}.lz80n"))).unwrap()));
        let t = std::time::Instant::now();
        let mos = run_stages(files, &["lexer", "codegen", "asm"]);
        for e in ["codegen.err", "asm.err", "lexer.err"] {
            if let Some(d) = mos.files.get(e) {
                panic!("{name}: {e}: {}", String::from_utf8_lossy(d));
            }
        }
        let asm = String::from_utf8_lossy(&mos.files["out.asm"]).to_string();
        let want = crate::asm::assemble(&asm, &ex).unwrap_or_else(|e| panic!("{name}: {}", e[0])).bin.unwrap();
        let got = &mos.files["out.bin"];
        assert!(*got == want, "{name}: out.bin differs ({} / {} bytes)", got.len(), want.len());
        eprintln!("{name}: {:.1} s", t.elapsed().as_secs_f64());
    }
}
