//! lz80nc — LZ80N compiler.
//!
//! Usage: lz80nc <input.lz80n> [-o out.nex] [-S] [--sym] [--sjasmplus PATH]

mod asm;
mod assets;
mod ast;
mod codegen;
mod diag;
mod font;
mod helptext;
mod include;
mod lexer;
mod parser;
mod peephole;
mod prelude;
mod pt3;
mod runtime;
mod runtime_agon;

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

pub fn compile_source(src: &str, nex_name: &str) -> Result<String, Vec<diag::Diag>> {
    compile_with(src, nex_name, true, Path::new("."))
}

pub fn compile_with(src: &str, nex_name: &str, optimize: bool, base_dir: &Path) -> Result<String, Vec<diag::Diag>> {
    compile_opts(src, nex_name, optimize, base_dir, false)
}

/// `bank_all`: put every function into its own code page (tests).
pub fn compile_opts(
    src: &str,
    nex_name: &str,
    optimize: bool,
    base_dir: &Path,
    bank_all: bool,
) -> Result<String, Vec<diag::Diag>> {
    compile_main(src, None, nex_name, optimize, base_dir, bank_all)
}

/// `main`: the path of the main source file (so including it again is
/// recognised). Errors in included files carry their file name.
pub fn compile_main(
    src: &str,
    main: Option<&Path>,
    nex_name: &str,
    optimize: bool,
    base_dir: &Path,
    bank_all: bool,
) -> Result<String, Vec<diag::Diag>> {
    compile_for(src, main, nex_name, optimize, base_dir, bank_all, codegen::Target::Next)
}

/// Compile for `target`: the ZX Spectrum Next (a NEX) or the Agon (a MOS executable).
pub fn compile_for(
    src: &str,
    main: Option<&Path>,
    nex_name: &str,
    optimize: bool,
    base_dir: &Path,
    bank_all: bool,
    target: codegen::Target,
) -> Result<String, Vec<diag::Diag>> {
    let target_name = if target == codegen::Target::Agon { "agon" } else { "next" };
    let sources = include::expand(src, main, base_dir, target_name).map_err(|d| vec![d])?;
    let files = sources.files.clone();
    let name_files = |errs: Vec<diag::Diag>| -> Vec<diag::Diag> {
        errs.into_iter()
            .map(|mut d| {
                if d.pos.file > 0 && d.file.is_none() {
                    d.file = files.get(d.pos.file as usize).map(|p| p.display().to_string());
                }
                d
            })
            .collect()
    };
    let src = sources.text.as_str();
    let mut prog = parser::parse(sources.tokens).map_err(|d| name_files(vec![d]))?;
    let reserved = library_name_errors(&prog);
    if !reserved.is_empty() {
        return Err(name_files(reserved));
    }
    let agon = target == codegen::Target::Agon;
    let sound_agon = prelude::sound_agon();
    for (used, lib_src, name) in [
        (prelude::uses_sound(src), if agon { sound_agon.as_str() } else { prelude::SOUND }, "sound"),
        (prelude::uses_copper(src), prelude::COPPER, "copper"),
        (prelude::uses_file(src), if agon { prelude::FILE_AGON } else { prelude::FILE }, "file"),
        (prelude::uses_palette(src), if agon { prelude::PALETTE_AGON } else { prelude::PALETTE }, "palette"),
        (prelude::uses_layer2(src) || agon && (prelude::uses_sprites(src) || src.contains("draw_image")), if agon { prelude::LAYER2_AGON } else { prelude::LAYER2 }, "layer2"),
        (prelude::uses_sprites(src), if agon { prelude::SPRITES_AGON } else { prelude::SPRITES }, "sprites"),
    ] {
        if used && agon && !prelude::AGON_MODULES.contains(&name) {
            return Err(vec![diag::Diag::new(
                diag::Pos::default(),
                format!("the {name} module is not available on the Agon (yet)"),
            )]);
        }
        if used {
            let toks = lexer::lex(lib_src).expect("prelude lexes");
            let lib = parser::parse(toks).expect("prelude parses");
            prog.items.splice(0..0, lib.items);
        }
    }
    let opts = codegen::Options {
        nex_name: nex_name.to_string(),
        optimize,
        base_dir: base_dir.to_path_buf(),
        file_dirs: sources.dirs,
        bank_all,
        l2_hires: src.contains("layer2_mode"),
        target,
    };
    let out = codegen::compile(&prog, &opts).map_err(name_files)?;
    Ok(out.asm)
}

/// Declarations in the user's program that take a standard library name.
fn library_name_errors(prog: &ast::Program) -> Vec<diag::Diag> {
    use ast::{Item, Stmt, StmtKind};
    fn check(name: &str, pos: diag::Pos, out: &mut Vec<diag::Diag>) {
        if let Some(m) = prelude::library_module(name) {
            out.push(diag::Diag::new(pos, format!("`{name}` is a reserved name (standard library: {m} module)")));
        }
    }
    fn stmts(list: &[Stmt], out: &mut Vec<diag::Diag>) {
        for s in list {
            match &s.kind {
                StmtKind::VarDecl { name, .. } | StmtKind::Asset { name, .. } => check(name, s.pos, out),
                StmtKind::For { var, body, .. } => {
                    check(var, s.pos, out);
                    stmts(body, out);
                }
                StmtKind::While { body, .. } => stmts(body, out),
                StmtKind::Far(inner, _) => stmts(std::slice::from_ref(inner), out),
                StmtKind::If { arms, otherwise } => {
                    for (_, b) in arms {
                        stmts(b, out);
                    }
                    if let Some(b) = otherwise {
                        stmts(b, out);
                    }
                }
                _ => {}
            }
        }
    }
    fn func(f: &ast::Func, is_method: bool, out: &mut Vec<diag::Diag>) {
        if !is_method {
            check(&f.name, f.pos, out);
        }
        for (p, _) in &f.params {
            check(p, f.pos, out);
        }
        stmts(&f.body, out);
    }
    let mut out = Vec::new();
    for item in &prog.items {
        match item {
            Item::Func(f) => func(f, false, &mut out),
            Item::Interrupt(_, body, _) => stmts(body, &mut out),
            Item::Struct(sd) => {
                check(&sd.name, sd.pos, &mut out);
                for m in &sd.methods {
                    func(m, true, &mut out);
                }
            }
            Item::Stmt(s) => stmts(std::slice::from_ref(s), &mut out),
        }
    }
    out
}

/// The sources of the self-hosted compiler (selfhost/), built into lz80nc.
pub const SELFHOST_SOURCES: &[(&str, &str)] = &[
    ("lexer.lz80n", include_str!("../../selfhost/lexer.lz80n")),
    ("parser_core.lz80n", include_str!("../../selfhost/parser_core.lz80n")),
    ("parser.lz80n", include_str!("../../selfhost/parser.lz80n")),
    ("codegen.lz80n", include_str!("../../selfhost/codegen.lz80n")),
    ("asm.lz80n", include_str!("../../selfhost/asm.lz80n")),
    ("asset_info.lz80n", include_str!("../../selfhost/asset_info.lz80n")),
    ("buildlog.lz80n", include_str!("../../selfhost/buildlog.lz80n")),
    ("assets.lz80n", include_str!("../../selfhost/assets.lz80n")),
    ("ide.lz80n", include_str!("../../selfhost/ide.lz80n")),
];

/// The files the self-hosted compiler reads from the SD card besides the
/// program: the runtime texts and the modules (in `lib/`), and `expand.on`
/// (the lexer expands includes and modules).
pub fn selfhost_support_files() -> Vec<(String, Vec<u8>)> {
    let startup = runtime::STARTUP.trim_end();
    let startup = startup.strip_suffix("ei").expect("startup ends with ei");
    let mut font = String::from("rt_font:\n");
    for glyph in font::bytes().chunks(8) {
        let row: Vec<String> = glyph.iter().map(|b| format!("${b:02X}")).collect();
        font.push_str(&format!("    db {}\n", row.join(",")));
    }
    let mut files: Vec<(String, Vec<u8>)> = vec![
        ("lib/rt_start.asm".into(), startup.as_bytes().to_vec()),
        ("lib/rt_lib.asm".into(), runtime::RUNTIME.as_bytes().to_vec()),
        ("lib/rt_font.asm".into(), font.into_bytes()),
        ("lib/rt_long.asm".into(), runtime::long().into_bytes()),
        ("lib/rt_banked.asm".into(), runtime::BANKED.as_bytes().to_vec()),
        ("lib/rt_images.asm".into(), runtime::IMAGES.as_bytes().to_vec()),
        ("lib/rt_samples.asm".into(), runtime::SAMPLES.as_bytes().to_vec()),
        ("lib/rt_notes.asm".into(), codegen::notes_asm().into_bytes()),
        ("lib/rt_trig.asm".into(), codegen::trig_asm().into_bytes()),
        ("lib/rt_music.asm".into(), runtime::MUSIC.as_bytes().to_vec()),
        ("lib/lib_file.lz80n".into(), prelude::FILE.as_bytes().to_vec()),
        ("lib/lib_layer2.lz80n".into(), prelude::LAYER2.as_bytes().to_vec()),
        ("lib/lib_palette.lz80n".into(), prelude::PALETTE.as_bytes().to_vec()),
        ("lib/lib_copper.lz80n".into(), prelude::COPPER.as_bytes().to_vec()),
        ("lib/lib_sprites.lz80n".into(), prelude::SPRITES.as_bytes().to_vec()),
        ("lib/lib_sound.lz80n".into(), prelude::SOUND.as_bytes().to_vec()),
        ("lib/lib_consts.lz80n".into(), {
            let mut c = String::from("-- the built-in constants (compiler/src/codegen.rs)\n");
            for (n, v) in codegen::builtin_consts() {
                c.push_str(&format!("const {n} = {v}\n"));
            }
            c.push_str("const TARGET = 0\n");
            c.into_bytes()
        }),
        ("expand.on".into(), b"1".to_vec()),
    ];
    // the runtime and the font, assembled at $8000, and their labels: the
    // self-hosted code generator puts them in with INCBIN and EQUs
    let core_src = format!(
        "    OPT --zxnext\n    DEVICE ZXSPECTRUMNEXT\n    ORG $8000\n{}\n{}\nrt_core_end:\n",
        runtime::RUNTIME,
        String::from_utf8_lossy(&files.iter().find(|f| f.0 == "lib/rt_font.asm").unwrap().1)
    );
    let (bin, syms) = asm::assemble_block(&core_src, Path::new("."), "rt_core_end").expect("the runtime assembles");
    let mut names: Vec<_> = syms.iter().filter(|(n, _)| !n.contains('.') && *n != "rt_core_end").collect();
    names.sort();
    let mut sym = String::from("; the labels of rt_core.bin (the runtime and the font at $8000)\n");
    for (n, v) in names {
        sym.push_str(&format!("{n} equ ${v:04X}\n"));
    }
    files.extend(module_tokens(&files));
    files.push(("lib/rt_core.bin".into(), bin));
    files.push(("lib/rt_core.sym".into(), sym.into_bytes()));
    files
}

/// The standard modules, lexed: the self-hosted lexer copies their
/// records instead of lexing them (a word: the number of tokens, then the
/// records of selfhost/lexer.lz80n without the T_EOF; lines of file 0).
fn module_tokens(files: &[(String, Vec<u8>)]) -> Vec<(String, Vec<u8>)> {
    let mut toks = vec![];
    for (name, data) in files {
        if let Some(stem) = name.strip_suffix(".lz80n") {
            let mut rec = token_records(&String::from_utf8_lossy(data));
            // (without the T_EOF record)
            assert_eq!(rec[rec.len() - 5], 66, "{name} lexes");
            rec.truncate(rec.len() - 5);
            // (counted as the lexer counts them: `asm`, its body and `end` are one)
            let lexed = crate::lexer::lex_partial(&String::from_utf8_lossy(data)).0;
            let bodies = lexed.iter().filter(|t| matches!(t.tok, crate::lexer::Tok::AsmBody(_))).count();
            let n = lexed.len() - 1 - 2 * bodies;
            let mut out = (n as u16).to_le_bytes().to_vec();
            out.extend(rec);
            toks.push((format!("{stem}.tok"), out));
        }
    }
    toks
}

/// The SD card files of the self-hosted compiler on the Agon: the runtime
/// texts (runtime_agon.rs, assembled with every program), the Agon versions
/// of the modules, `TARGET = 1`.
pub fn selfhost_support_files_agon() -> Vec<(String, Vec<u8>)> {
    use runtime_agon as rt;
    let text = |s: &str| s.as_bytes().to_vec();
    let mut files: Vec<(String, Vec<u8>)> = vec![
        ("lib/rt_start.asm".into(), text(rt::STARTUP)),
        ("lib/rt_lib.asm".into(), rt::runtime().into_bytes()),
        ("lib/rt_spr.asm".into(), text(rt::SPR)),
        ("lib/rt_img.asm".into(), text(rt::IMG)),
        ("lib/rt_snd.asm".into(), text(rt::SND)),
        ("lib/rt_irq.asm".into(), text(rt::IRQ)),
        ("lib/rt_rec.asm".into(), text(rt::RECURSION)),
        ("lib/rt_long.asm".into(), runtime::long_for(true).into_bytes()),
        ("lib/rt_notes.asm".into(), codegen::notes_asm().into_bytes()),
        ("lib/rt_trig.asm".into(), codegen::trig_asm().into_bytes()),
        ("lib/rt_data.asm".into(), text(rt::DATA)),
        ("lib/rt_tsh.asm".into(), text(rt::TSH_DATA)),
        ("lib/rt_tshn.asm".into(), text(rt::TSH_NONE)),
        ("lib/rt_sprd.asm".into(), text(rt::SPR_DATA)),
        ("lib/rt_sndd.asm".into(), text(rt::SND_DATA)),
        ("lib/rt_imgd.asm".into(), text(rt::IMG_DATA)),
        (
            "lib/rt_stack.asm".into(),
            format!(
                "__stack_bottom:\n    ds {}\n__stack_top:\n    ASSERT __stack_top <= $050000, \"the data (variables, arrays, strings) and the stack do not fit in the 64K data segment\"\n",
                rt::STACK_SIZE
            )
            .into_bytes(),
        ),
        ("lib/lib_file.lz80n".into(), text(prelude::FILE_AGON)),
        ("lib/lib_layer2.lz80n".into(), text(prelude::LAYER2_AGON)),
        ("lib/lib_palette.lz80n".into(), text(prelude::PALETTE_AGON)),
        ("lib/lib_sprites.lz80n".into(), text(prelude::SPRITES_AGON)),
        ("lib/lib_sound.lz80n".into(), prelude::sound_agon().into_bytes()),
        ("lib/lib_consts.lz80n".into(), {
            let mut c = String::from("-- the built-in constants (compiler/src/codegen.rs)\n");
            for (n, v) in codegen::builtin_consts() {
                c.push_str(&format!("const {n} = {v}\n"));
            }
            c.push_str("const TARGET = 1\n");
            c.into_bytes()
        }),
        ("expand.on".into(), b"1".to_vec()),
    ];
    files.extend(module_tokens(&files));
    files
}

/// The Rust lexer's tokens in the record format of selfhost/lexer.lz80n.
pub fn token_records(src: &str) -> Vec<u8> {
    use crate::lexer::Tok::*;
    let mut out = vec![];
    let head = |out: &mut Vec<u8>, kind: u8, line: u32, col: u32| {
        out.push(kind);
        out.extend((line as u16).to_le_bytes());
        out.extend((col as u16).to_le_bytes());
    };
    let text = |out: &mut Vec<u8>, s: &[u8]| {
        out.extend((s.len() as u16).to_le_bytes());
        out.extend(s);
    };
    let (toks, err) = crate::lexer::lex_partial(src);
    for t in &toks {
        let kind: u8 = match &t.tok {
            Ident(_) => 0, Int(_) => 1, DotDot => 2, Fixed(_) => 3, Str(_) => 4, AsmBody(_) => 5,
            And => 6, Or => 7, Not => 8, If => 9, Then => 10, Elseif => 11, Else => 12, End => 13,
            While => 14, Do => 15, For => 16, Function => 17, Return => 18, Break => 19, Const => 20,
            Var => 21, True => 22, False => 23, Asm => 24, Struct => 25, Class => 26, Asset => 27,
            Interrupt => 28, Far => 29, Include => 30,
            Plus => 31, Minus => 32, Star => 33, Slash => 34, Percent => 35, Amp => 36, Pipe => 37,
            Tilde => 38, Shl => 39, Shr => 40, EqEq => 41, NotEq => 42, Lt => 43, Le => 44, Gt => 45,
            Ge => 46, Assign => 47, PlusEq => 48, MinusEq => 49, StarEq => 50, AmpEq => 51,
            PipeEq => 52, SlashEq => 53, PercentEq => 54, ShlEq => 55, ShrEq => 56,
            LParen => 57, RParen => 58, LBracket => 59, RBracket => 60, LBrace => 61, RBrace => 62,
            Comma => 63, Dot => 64, Arrow => 65, Eof => 66,
        };
        head(&mut out, kind, t.pos.line, t.pos.col);
        match &t.tok {
            Ident(s) | AsmBody(s) => text(&mut out, s.as_bytes()),
            Str(s) => text(&mut out, &s.chars().map(|c| c as u32 as u8).collect::<Vec<_>>()),
            Int(v) | Fixed(v) => out.extend((*v as u32).to_le_bytes()),
            _ => {}
        }
    }
    if let Some(e) = err {
        head(&mut out, 255, e.pos.line, e.pos.col);
        let m = e.msg.as_bytes();
        text(&mut out, &m[..m.len().min(64)]);
    }
    out
}

/// A program built for the SD card: (file name, NEX, symbols).
pub type Built = (String, Vec<u8>, std::collections::HashMap<String, i64>);

/// Write everything the self-hosted compiler needs on the Next into `dir`:
/// the support files, the sources, `chain.on` (each stage starts the next)
/// and lexer.nex, codegen.nex, asm.nex built from the sources.
/// The self-hosted compiler for the Agon (`--target agon --export-selfhost
/// DIR`): the stages as MOS executables, the runtime texts, the modules.
pub fn export_selfhost_agon(dir: &Path) -> Result<Vec<Built>, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let write = |name: &str, data: &[u8]| {
        let path = dir.join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        std::fs::write(&path, data).map_err(|e| format!("{}: {e}", path.display()))
    };
    for (name, data) in selfhost_support_files_agon() {
        write(&name, &data)?;
    }
    for (name, src) in SELFHOST_SOURCES {
        write(&format!("src/{name}"), src.as_bytes())?;
    }
    write("chain.on", b"1")?;
    write("lib/help.txt", help_text(&helptext::for_the_next(include_str!("../../docs/manual-en.md"))).as_bytes())?;
    write("lib/version.txt", format!("{}\n", env!("CARGO_PKG_VERSION")).as_bytes())?;
    let mut built = vec![];
    for stage in ["lexer", "codegen", "assets", "asm", "ide"] {
        let file = format!("{stage}.lz80n");
        let src = SELFHOST_SOURCES.iter().find(|(n, _)| *n == file).unwrap().1;
        let bin_name = format!("{stage}.bin");
        let src_dir = dir.join("src");
        let asm = compile_for(src, Some(&src_dir.join(&file)), &bin_name, true, &src_dir, false, codegen::Target::Agon)
            .map_err(|errs| errs.iter().map(|d| format!("{file}:{d}")).collect::<Vec<_>>().join("\n"))?;
        let out = asm::assemble(&asm, dir).map_err(|e| format!("{file}: {}", e[0]))?;
        let bin = out.bin.ok_or("no DEVICE AGON image")?;
        write(&bin_name, &bin)?;
        built.push((bin_name, bin, out.symbols));
    }
    Ok(built)
}

pub fn export_selfhost(dir: &Path) -> Result<Vec<Built>, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let write = |name: &str, data: &[u8]| {
        let path = dir.join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        std::fs::write(&path, data).map_err(|e| format!("{}: {e}", path.display()))
    };
    for (name, data) in selfhost_support_files() {
        write(&name, &data)?;
    }
    // the compiler's own sources (it can compile itself on the Next too)
    for (name, src) in SELFHOST_SOURCES {
        write(&format!("src/{name}"), src.as_bytes())?;
    }
    write("chain.on", b"1")?;
    // the language manuals for the IDE's help (plain ASCII: the font has no
    // accented letters)
    write("lib/help.txt", help_text(&helptext::for_the_next(include_str!("../../docs/manual-en.md"))).as_bytes())?;
    // the IDE shows it (Help -> About, the splash screen)
    write("lib/version.txt", format!("{}\n", env!("CARGO_PKG_VERSION")).as_bytes())?;
    let mut built = vec![];
    for stage in ["lexer", "codegen", "assets", "asm", "ide"] {
        let file = format!("{stage}.lz80n");
        let src = SELFHOST_SOURCES.iter().find(|(n, _)| *n == file).unwrap().1;
        let nex_name = format!("{stage}.nex");
        let src_dir = dir.join("src");
        let asm = compile_main(src, Some(&src_dir.join(&file)), &nex_name, true, &src_dir, false).map_err(|errs| {
            errs.iter().map(|d| format!("{file}:{d}")).collect::<Vec<_>>().join("\n")
        })?;
        let out = asm::assemble(&asm, dir).map_err(|e| format!("{file}: {}", e[0]))?;
        let nex = out.nex.ok_or("no SAVENEX")?.1;
        write(&nex_name, &nex)?;
        built.push((nex_name, nex, out.symbols));
    }
    write(
        "README.txt",
        b"LZ80N self-hosted compiler (needs a 2 MB ZX Spectrum Next)\r\n\r\n\
Copy this folder to the SD card, then in NextBASIC:\r\n\
  .cd /lz80n                (the folder you copied)\r\n\
  put your program into in.lz80n (e.g. COPY \"prog.lz80n\" TO \"in.lz80n\")\r\n\
  .nexload lexer.nex\r\n\r\n\
Or start the LZ80N IDE: .nexload ide.nex (Build -> Compile / Compile & run\r\n\
runs the stages below and comes back to the IDE; EXTEND+B / EXTEND+R).\r\n\
File -> Open examples/hello.lz80n (or any example) to try it.\r\n\r\n\
The folders: lib/ the runtime, the modules, the manuals; examples/ the\r\n\
example programs (with their pictures, sounds and include files); src/ the\r\n\
compiler's own sources. The compiler's work files stay here.\r\n\r\n\
lexer.nex -> tokens.bin, then (when the program has assets) assets.nex ->\r\n\
a_*.bin, then codegen.nex -> out.asm, then asm.nex -> out.nex. Create a file named run.on to start out.nex at the end. Errors:\r\n\
on the screen, and in codegen.err / asm.err. Delete chain.on to run the\r\n\
stages one by one. Supported language: see selfhost/README.md.\r\n",
    )?;
    Ok(built)
}

pub use helptext::help_text;

/// `--sjasmplus auto`: $SJASMPLUS, next to lz80nc, tools/sjasmplus, the PATH.
fn find_sjasmplus(explicit: PathBuf) -> PathBuf {
    if explicit.as_os_str() != "auto" {
        return explicit;
    }
    if let Ok(p) = std::env::var("SJASMPLUS") {
        return p.into();
    }
    let name = if cfg!(windows) { "sjasmplus.exe" } else { "sjasmplus" };
    if let Ok(exe) = std::env::current_exe() {
        // release packages: sjasmplus next to lz80nc
        if let Some(dir) = exe.parent() {
            let cand = dir.join(name);
            if cand.exists() {
                return cand;
            }
        }
        // tools/ folder next to the compiler workspace
        for dir in exe.ancestors() {
            let cand = dir.join("tools/sjasmplus/sjasmplus-1.24.0.win/sjasmplus.exe");
            if cand.exists() {
                return cand;
            }
        }
    }
    PathBuf::from(name)
}

/// Assemble with the built-in assembler and write the NEX (and `.sym`).
fn assemble_builtin(asm: &str, asm_path: &Path, nex: &Path, base_dir: &Path, sym: bool) -> ExitCode {
    let out = match asm::assemble(asm, base_dir) {
        Ok(o) => o,
        Err(errs) => {
            for e in &errs {
                eprintln!("{}:{e}", asm_path.display());
            }
            eprintln!("{} assembler error(s)", errs.len());
            return ExitCode::FAILURE;
        }
    };
    let bytes = match (&out.nex, &out.bin) {
        (Some((_, b)), _) | (None, Some(b)) => b,
        (None, None) => {
            eprintln!("{}: no SAVENEX (or DEVICE AGON) in the assembly", asm_path.display());
            return ExitCode::FAILURE;
        }
    };
    if let Err(e) = std::fs::write(nex, bytes) {
        eprintln!("{}: {e}", nex.display());
        return ExitCode::FAILURE;
    }
    if sym {
        let p = nex.with_extension("sym");
        if let Err(e) = std::fs::write(&p, out.sym_file()) {
            eprintln!("{}: {e}", p.display());
            return ExitCode::FAILURE;
        }
        println!("wrote {}", p.display());
    }
    println!("wrote {}", nex.display());
    ExitCode::SUCCESS
}

const USAGE: &str = "usage: lz80nc <input.lz80n> [-o out.nex] [--target next|agon] [-S] [-O0] [--bank-all] [--sym] [--sjasmplus PATH|auto]
       lz80nc --export-selfhost DIR
       lz80nc --help | --version";

const HELP: &str = "lz80nc — the LZ80N compiler: a Lua-like language for the ZX Spectrum Next

usage:
  lz80nc <input.lz80n> [options]
  lz80nc --help | -h
  lz80nc --version | -V

options:
  -o FILE           the NEX to write (default: the input with a .nex extension);
                    the assembly (.asm) goes next to it
  --target next|agon
                    the machine: the ZX Spectrum Next (default) or the Agon
                    Light / Console8 (eZ80 ADL code in a MOS executable, .bin;
                    text, keys, files and the language; no Next hardware)
  -S                stop after writing the assembly (.asm), no NEX
  -O0               no peephole optimisation of the generated assembly
  --bank-all        every function in its own 8K code page (to try code banking;
                    normally only when the program does not fit in the 31K area)
  --sym             also write a symbol file (.sym, sjasmplus format)
  --export-selfhost DIR
                    write the self-hosted compiler (lexer.nex, codegen.nex,
                    asm.nex, runtime files, sources) into DIR, for the Next
  --sjasmplus PATH  assemble with an external SjASMPlus instead of the built-in
                    assembler (writes a .lst listing too); `auto` = $SJASMPLUS,
                    then the one next to lz80nc, then tools/sjasmplus, then the PATH

An input file ending in .asm is assembled as it is (DEVICE ZXSPECTRUMNEXT or
DEVICE AGON).

`include` and `asset` paths (.png .bmp .wav .pt3 ...) are relative to the source
file that names them.

exit status: 0 = built, 1 = compile error (FILE:LINE:COL: error: message on stderr)
             or the assembler failed, 2 = bad usage";

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    if args.len() == 0 {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    }
    let mut input = None;
    let mut output = None;
    let mut asm_only = false;
    let mut sjasm = None;
    let mut optimize = true;
    let mut bank_all = false;
    let mut sym = false;
    let mut target = codegen::Target::Next;
    while let Some(a) = args.next() {
        match a.as_str() {
            "-o" | "--sjasmplus" => {
                let Some(v) = args.next() else {
                    eprintln!("`{a}` needs a value
{USAGE}");
                    return ExitCode::from(2);
                };
                if a == "-o" {
                    output = Some(PathBuf::from(v));
                } else {
                    sjasm = Some(PathBuf::from(v));
                }
            }
            "--export-selfhost" => {
                let Some(dir) = args.next() else {
                    eprintln!("`--export-selfhost` needs a directory\n{USAGE}");
                    return ExitCode::from(2);
                };
                let export = if target == codegen::Target::Agon { export_selfhost_agon } else { export_selfhost };
                return match export(Path::new(&dir)) {
                    Ok(built) => {
                        for (name, nex, _) in &built {
                            println!("wrote {}/{name} ({} bytes)", dir, nex.len());
                        }
                        println!("the self-hosted compiler is in {dir}: see README.txt there");
                        ExitCode::SUCCESS
                    }
                    Err(e) => {
                        eprintln!("{e}");
                        ExitCode::FAILURE
                    }
                };
            }
            "-S" => asm_only = true,
            "--target" => match args.next().as_deref() {
                Some("next") => target = codegen::Target::Next,
                Some("agon") => target = codegen::Target::Agon,
                v => {
                    eprintln!("`--target` needs `next` or `agon`, not {v:?}\n{USAGE}");
                    return ExitCode::from(2);
                }
            },
            "-O0" => optimize = false,
            "--bank-all" => bank_all = true,
            "--sym" => sym = true,
            "-V" | "--version" => {
                println!("lz80nc {}", env!("CARGO_PKG_VERSION"));
                return ExitCode::SUCCESS;
            }
            "-h" | "--help" => {
                println!("{HELP}");
                return ExitCode::SUCCESS;
            }
            _ if a.starts_with('-') && a.len() > 1 => {
                eprintln!("unknown option `{a}`
{USAGE}");
                return ExitCode::from(2);
            }
            _ if input.is_none() => input = Some(PathBuf::from(a)),
            _ => {
                eprintln!("unexpected argument `{a}` (one input file)
{USAGE}");
                return ExitCode::from(2);
            }
        }
    }
    let Some(input) = input else {
        eprintln!("no input file
{USAGE}");
        return ExitCode::from(2);
    };
    let src = match std::fs::read_to_string(&input) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{}: {e}", input.display());
            return ExitCode::FAILURE;
        }
    };
    let ext = if target == codegen::Target::Agon { "bin" } else { "nex" };
    let nex = output.unwrap_or_else(|| input.with_extension(ext));
    let base_dir = input.parent().map(Path::to_path_buf).unwrap_or_default();
    // an assembly source: assemble it as it is
    if input.extension().is_some_and(|e| e.eq_ignore_ascii_case("asm")) && sjasm.is_none() {
        return assemble_builtin(&src, &input, &nex, &base_dir, sym);
    }
    let asm_path = nex.with_extension("asm");
    let nex_file = nex.file_name().unwrap().to_string_lossy().to_string();
    if target == codegen::Target::Agon && sjasm.is_some() {
        eprintln!("--sjasmplus cannot build for the Agon (eZ80): the built-in assembler does");
        return ExitCode::from(2);
    }
    let asm = match compile_for(&src, Some(&input), &nex_file, optimize, &base_dir, bank_all, target) {
        Ok(a) => a,
        Err(errs) => {
            for d in &errs {
                match &d.file {
                    Some(f) => eprintln!("{f}:{d}"),
                    None => eprintln!("{}:{d}", input.display()),
                }
            }
            eprintln!("{} error(s)", errs.len());
            return ExitCode::FAILURE;
        }
    };
    if let Err(e) = std::fs::write(&asm_path, &asm) {
        eprintln!("{}: {e}", asm_path.display());
        return ExitCode::FAILURE;
    }
    println!("wrote {}", asm_path.display());
    if asm_only {
        return ExitCode::SUCCESS;
    }
    let Some(sjasm) = sjasm else {
        return assemble_builtin(&asm, &asm_path, &nex, &base_dir, sym);
    };
    let sj = find_sjasmplus(sjasm);
    let dir = asm_path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let status = Command::new(&sj)
        .current_dir(dir)
        .arg("--nologo")
        .arg("--msg=war")
        .arg(format!("--lst={}", asm_path.with_extension("lst").file_name().unwrap().to_string_lossy()))
        .arg(asm_path.file_name().unwrap())
        .status();
    match status {
        Ok(s) if s.success() => {
            println!("wrote {}", nex.display());
            ExitCode::SUCCESS
        }
        Ok(_) => {
            eprintln!("sjasmplus failed (see messages above)");
            ExitCode::FAILURE
        }
        Err(e) => {
            eprintln!("could not run sjasmplus ({}): {e}\nset SJASMPLUS or use --sjasmplus PATH", sj.display());
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod tests_agon;

#[cfg(test)]
mod emu;

#[cfg(test)]
mod agon_emu;

#[cfg(test)]
mod tests_ez80;

#[cfg(test)]
mod tests_lang;
