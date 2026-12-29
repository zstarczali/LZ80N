//! Debug information (`--debug`): `game.dbg.json` next to `game.nex`.
//!
//! The code generator knows the source, the assembler the addresses. In
//! between there is assembly text, so with `--debug` the code generator puts
//! marker lines into it, and the assembler notes the address and the 8K page
//! of each (`Assembled::marks`):
//!
//! ```text
//! ;@dbg s F L C   a statement: file, line, column
//! ;@dbg a F L C   a line of an `asm` block
//! ;@dbg f N       function N of `Info::functions` begins (after its label)
//! ;@dbg c N       behind a `call` of function `Info::callees[N]`
//! ;@dbg x         the end of a function or of the main program
//! ```
//!
//! They are comments, and the peephole pass does not see them: the program is
//! the same with and without them. The format of the file: docs/debug.md.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use crate::asm::{Assembled, Mark};
use crate::diag::Pos;

pub const MARK: &str = ";@dbg ";
/// `Pos::file` of the first library module (its number in `Sources` is above
/// every included file).
pub const LIBRARY: u16 = 0x8000;

pub fn is_mark(line: &str) -> bool {
    line.starts_with(MARK)
}

/// What the code generator knows about the program.
#[derive(Debug, Clone, Default)]
pub struct Info {
    pub functions: Vec<Function>,
    pub callees: Vec<String>,
    pub variables: Vec<Variable>,
    pub constants: Vec<Constant>,
    pub structs: Vec<Struct>,
}

#[derive(Debug, Clone)]
pub struct Function {
    pub name: String,
    pub pos: Pos,
    pub end: Pos,
    pub returns: Option<String>,
    /// a hidden part of the main program
    pub main_part: bool,
    pub interrupt: bool,
}

#[derive(Debug, Clone)]
pub struct Variable {
    pub name: String,
    pub kind: &'static str,
    /// None: the main program
    pub function: Option<String>,
    pub ty: String,
    pub dims: Vec<u32>,
    pub by_ref: bool,
    pub pos: Pos,
    pub at: At,
}

#[derive(Debug, Clone)]
pub enum At {
    Label(String),
    /// a `far` array: its first 8K page
    Page(u32),
}

#[derive(Debug, Clone)]
pub struct Constant {
    pub name: String,
    pub function: Option<String>,
    /// as it stands in JSON
    pub value: String,
    pub pos: Pos,
}

#[derive(Debug, Clone)]
pub struct Struct {
    pub name: String,
    pub parent: Option<String>,
    pub size: u32,
    /// name, type, dimensions, offset
    pub fields: Vec<(String, String, Vec<u32>, u32)>,
}

/// The source files: the main file, the included ones, the library modules.
#[derive(Debug, Clone, Default)]
pub struct Files {
    pub paths: Vec<PathBuf>,
    pub libraries: Vec<&'static str>,
}

impl Files {
    fn index(&self, file: u16) -> usize {
        if file >= LIBRARY { self.paths.len() + (file - LIBRARY) as usize } else { file as usize }
    }
}

pub fn quote(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 32 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn opt(s: &Option<String>) -> String {
    s.as_ref().map_or("null".into(), |s| quote(s))
}

/// The absolute path, in the form the user knows (no `\\?\` on Windows).
fn absolute(p: &Path) -> String {
    let full = p.canonicalize().unwrap_or_else(|_| p.to_path_buf()).display().to_string();
    match full.strip_prefix(r"\\?\UNC\") {
        Some(rest) => format!(r"\\{rest}"),
        None => full.strip_prefix(r"\\?\").unwrap_or(&full).to_string(),
    }
}

fn fnv1a(bytes: &[u8]) -> u32 {
    bytes.iter().fold(0x811C_9DC5u32, |h, b| (h ^ *b as u32).wrapping_mul(0x0100_0193))
}

/// A marker: its letter and its numbers.
fn parse(text: &str) -> (char, Vec<u32>) {
    let mut w = text[MARK.len()..].split_whitespace();
    let kind = w.next().and_then(|k| k.chars().next()).unwrap_or(' ');
    (kind, w.filter_map(|n| n.parse().ok()).collect())
}

/// The source position of line `line` (from 1) of the assembly `asm`, which
/// was made with markers. None: no statement of the program made this line.
pub fn source_of(asm: &str, line: usize) -> Option<Pos> {
    let lines: Vec<&str> = asm.lines().take(line).collect();
    for l in lines.iter().rev().filter(|l| is_mark(l)) {
        match parse(l) {
            ('c' | 'f', _) => continue,
            ('s' | 'a', n) if n.len() == 3 && n[0] < LIBRARY as u32 => {
                return Some(Pos { file: n[0] as u16, line: n[1], col: n[2] });
            }
            _ => return None,
        }
    }
    None
}

/// Lists of JSON objects, one object a line.
fn list(out: &mut String, name: &str, items: &[String], last: bool) {
    let _ = write!(out, "  {}: [", quote(name));
    for (i, it) in items.iter().enumerate() {
        let _ = write!(out, "{}\n    {{ {it} }}", if i > 0 { "," } else { "" });
    }
    out.push_str(if items.is_empty() { "]" } else { "\n  ]" });
    out.push_str(if last { "\n" } else { ",\n" });
}

/// The debug file.
pub fn json(info: &Info, files: &Files, out: &Assembled, nex: &[u8], optimized: bool) -> String {
    let place = |p: &Pos| format!("\"file\": {}, \"line\": {}", files.index(p.file), p.line);
    let mut statements = Vec::new();
    let mut functions: Vec<Option<&Mark>> = vec![None; info.functions.len()];
    let mut calls = Vec::new();
    for (k, m) in out.marks.iter().enumerate() {
        match parse(&m.text) {
            (kind @ ('s' | 'a'), n) => {
                // up to the next marker that is not in the middle of a statement
                let next = out.marks[k + 1..].iter().find(|x| !x.text[MARK.len()..].starts_with('c'));
                let Some(end) = next.map(|x| x.addr) else { continue };
                // (nothing left of it: optimised away, a declaration ...)
                if end <= m.addr {
                    continue;
                }
                statements.push(format!(
                    "{}, \"col\": {}, \"start\": {}, \"end\": {end}, \"page\": {}, \"asm\": {}",
                    place(&Pos { file: n[0] as u16, line: n[1], col: n[2] }),
                    n[2],
                    m.addr,
                    m.page,
                    kind == 'a'
                ));
            }
            ('f', n) => functions[n[0] as usize] = Some(m),
            ('c', n) => calls.push(format!(
                "\"return\": {}, \"page\": {}, \"to\": {}",
                m.addr,
                m.page,
                quote(&info.callees[n[0] as usize])
            )),
            _ => {}
        }
    }
    let functions: Vec<String> = info
        .functions
        .iter()
        .zip(functions)
        .filter_map(|(f, m)| {
            let m = m?;
            Some(format!(
                "\"name\": {}, {}, \"endLine\": {}, \"address\": {}, \"page\": {}, \"banked\": {}, \"mainPart\": {}, \"interrupt\": {}, \"returns\": {}",
                quote(&f.name),
                place(&f.pos),
                f.end.line,
                m.addr,
                m.page,
                m.addr < 0x8000,
                f.main_part,
                f.interrupt,
                opt(&f.returns)
            ))
        })
        .collect();
    let dims = |d: &[u32]| format!("[{}]", d.iter().map(u32::to_string).collect::<Vec<_>>().join(", "));
    let variables: Vec<String> = info
        .variables
        .iter()
        .filter_map(|v| {
            let at = match &v.at {
                At::Label(l) => format!("\"address\": {}", out.symbols.get(l)?),
                At::Page(p) => format!("\"page\": {p}"),
            };
            Some(format!(
                "\"name\": {}, \"kind\": \"{}\", \"function\": {}, \"type\": {}, \"dims\": {}, \"byRef\": {}, {}, {at}",
                quote(&v.name),
                v.kind,
                opt(&v.function),
                quote(&v.ty),
                dims(&v.dims),
                v.by_ref,
                place(&v.pos)
            ))
        })
        .collect();
    let constants: Vec<String> = info
        .constants
        .iter()
        .map(|c| format!("\"name\": {}, \"function\": {}, \"value\": {}, {}", quote(&c.name), opt(&c.function), c.value, place(&c.pos)))
        .collect();
    let structs: Vec<String> = info
        .structs
        .iter()
        .map(|s| {
            let fields: Vec<String> = s
                .fields
                .iter()
                .map(|(n, t, d, o)| format!("{{ \"name\": {}, \"type\": {}, \"dims\": {}, \"offset\": {o} }}", quote(n), quote(t), dims(d)))
                .collect();
            format!(
                "\"name\": {}, \"extends\": {}, \"size\": {}, \"fields\": [{}]",
                quote(&s.name),
                opt(&s.parent),
                s.size,
                fields.join(", ")
            )
        })
        .collect();
    let mut sources: Vec<String> = files.paths.iter().map(|p| format!("\"path\": {}", quote(&absolute(p)))).collect();
    sources.extend(files.libraries.iter().map(|l| format!("\"library\": {}", quote(l))));
    let mut s = String::from("{\n");
    let _ = write!(
        s,
        "  \"format\": \"lz80n-debug\", \"version\": 1, \"compiler\": \"{}\", \"optimized\": {optimized},\n  \"nexSize\": {}, \"nexFnv1a\": {},\n",
        env!("CARGO_PKG_VERSION"),
        nex.len(),
        fnv1a(nex)
    );
    list(&mut s, "files", &sources, false);
    list(&mut s, "statements", &statements, false);
    list(&mut s, "functions", &functions, false);
    list(&mut s, "variables", &variables, false);
    list(&mut s, "constants", &constants, false);
    list(&mut s, "structs", &structs, false);
    list(&mut s, "calls", &calls, true);
    s.push_str("}\n");
    s
}

/// The errors of the assembler for the user: at the source position when a
/// statement of the program (an `asm` line) made the line. `marked`: the same
/// program with markers. The errors of both runs are the same, in the same
/// order.
pub fn located(
    errs: &[crate::asm::AsmError],
    marked: &str,
    base_dir: &Path,
    name: impl Fn(u16) -> Option<String>,
) -> HashMap<usize, String> {
    let mut out = HashMap::new();
    let Err(again) = crate::asm::assemble(marked, base_dir) else { return out };
    if again.len() != errs.len() {
        return out;
    }
    for (i, (e, m)) in errs.iter().zip(&again).enumerate() {
        if e.msg != m.msg {
            continue;
        }
        let Some(p) = source_of(marked, m.line) else { continue };
        if let Some(file) = name(p.file) {
            out.insert(i, format!("{file}:{}:{}: error: {}", p.line, p.col, e.msg));
        }
    }
    out
}
