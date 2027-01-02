//! From source files to a program: the steps of section 15.9 that this
//! compiler has. Reading and parsing run in parallel per file, and so does
//! the C compiler, one C file per module; checking and C generation run on
//! one core.

use crate::dsl::Host;
use crate::project::{self, par_map, Loaded, Scope};
use crate::files::temp_dir;
use crate::{lex_options, report, signals};
use ppl_sema::hir::Program;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

/// The build options of section 15.4 that this compiler has.
pub struct Options {
    pub out: Option<PathBuf>,
    pub jobs: usize,
    pub emit_c: Option<PathBuf>,
    pub cc: String,
    pub opt: &'static [&'static str],
    /// `--lib`: build a C library of the `export c fn` functions (section
    /// 15.6), of each kind listed. Empty for a program.
    pub lib: Vec<LibKind>,
}

/// The two kinds of C library.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LibKind {
    Static,
    Shared,
}

impl LibKind {
    fn extension(self) -> &'static str {
        match self {
            LibKind::Static => "a",
            LibKind::Shared => "so",
        }
    }

    /// The kind that the name of a library file says it is.
    fn of(file: &Path) -> Option<LibKind> {
        let name = file.file_name()?.to_str()?;
        if name.ends_with(".a") {
            Some(LibKind::Static)
        } else if name.ends_with(".so") || name.contains(".so.") {
            Some(LibKind::Shared)
        } else {
            None
        }
    }
}

/// What a build makes.
#[derive(Clone, Copy)]
pub enum Target<'a> {
    Program(&'a Path),
    /// The files of a C library, one for each kind.
    Library(&'a [(LibKind, PathBuf)]),
}

impl Default for Options {
    fn default() -> Options {
        Options {
            out: None,
            jobs: project::default_jobs(),
            emit_c: None,
            cc: std::env::var("CC").unwrap_or_else(|_| "cc".into()),
            opt: &["-O1"],
            lib: vec![],
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum CcKind {
    Gcc,
    Clang,
    Other,
}

/// Which C compiler `cc` is, asked once per run.
fn cc_kind(cc: &str) -> CcKind {
    static SEEN: std::sync::Mutex<Vec<(String, CcKind)>> = std::sync::Mutex::new(Vec::new());
    let mut seen = SEEN.lock().unwrap();
    if let Some((_, k)) = seen.iter().find(|(c, _)| c == cc) {
        return *k;
    }
    let text = Command::new(cc)
        .arg("--version")
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default();
    let k = if text.contains("Free Software Foundation") {
        CcKind::Gcc
    } else if text.contains("clang") {
        CcKind::Clang
    } else {
        CcKind::Other
    };
    seen.push((cc.to_string(), k));
    k
}

impl Options {
    /// `None`, with the reason printed, when an option is unknown or misses
    /// its value.
    pub fn parse(args: &[String]) -> Option<Options> {
        let needs = |option: &str, what: &str| eprintln!("pplc: `{}` needs {}", option, what);
        let mut o = Options::default();
        // `--lib` without a kind: the name after `-o` says which.
        let mut plain_lib = false;
        let mut it = args.iter();
        while let Some(a) = it.next() {
            match a.as_str() {
                "-o" | "--emit-c" | "--cc" => {
                    let Some(v) = it.next() else {
                        let what = match a.as_str() {
                            "-o" => "the name of the file to make",
                            "--emit-c" => "a folder",
                            _ => "a C compiler",
                        };
                        needs(a, what);
                        return None;
                    };
                    match a.as_str() {
                        "-o" => o.out = Some(PathBuf::from(v)),
                        "--emit-c" => o.emit_c = Some(PathBuf::from(v)),
                        _ => o.cc = v.clone(),
                    }
                }
                "-j" => {
                    let Some(v) = it.next() else {
                        needs(a, "a number");
                        return None;
                    };
                    match v.parse() {
                        Ok(n) if n > 0 => o.jobs = n,
                        _ => {
                            needs(a, &format!("a number above 0, not `{}`", v));
                            return None;
                        }
                    }
                }
                "--release" => o.opt = &["-O2"],
                "--debug" => o.opt = &["-O0", "-g"],
                "--lib" => plain_lib = true,
                k if k.starts_with("--lib=") => {
                    for word in k["--lib=".len()..].split(',') {
                        let kind = match word {
                            "static" => LibKind::Static,
                            "shared" => LibKind::Shared,
                            _ => {
                                needs("--lib=", &format!("`static`, `shared` or `static,shared`, not `{}`", &k["--lib=".len()..]));
                                return None;
                            }
                        };
                        if !o.lib.contains(&kind) {
                            o.lib.push(kind);
                        }
                    }
                }
                // Section 12.7: only plain counting is built so far.
                "--memory=rc" => {}
                m if m.starts_with("--memory=") => {
                    eprintln!(
                        "pplc: memory manager `{}` is not built yet; only `rc` is available",
                        &m["--memory=".len()..]
                    );
                    return None;
                }
                _ => {
                    eprintln!("pplc: unknown option `{}`", a);
                    return None;
                }
            }
        }
        if plain_lib && o.lib.is_empty() {
            let named = o.out.as_deref().and_then(LibKind::of);
            o.lib.push(named.unwrap_or(LibKind::Static));
        }
        if let (&[kind], Some(out)) = (o.lib.as_slice(), o.out.as_deref()) {
            if LibKind::of(out).is_some_and(|k| k != kind) {
                let (asked, other) = match kind {
                    LibKind::Static => ("static", "shared"),
                    LibKind::Shared => ("shared", "static"),
                };
                eprintln!(
                    "pplc: `--lib={}` makes a {} library, but {} is the name of a {} one",
                    asked,
                    asked,
                    out.display(),
                    other
                );
                return None;
            }
        }
        Some(o)
    }

    /// The files of the library. `-o` names the file or, when both kinds
    /// are made, both of them, with `.a` and `.so` in place of its own
    /// ending. Without `-o` it is `lib<name>` in `dir`.
    pub fn lib_files(&self, dir: &Path, name: &str) -> Vec<(LibKind, PathBuf)> {
        if let (&[kind], Some(out)) = (self.lib.as_slice(), &self.out) {
            return vec![(kind, out.clone())];
        }
        let base = match &self.out {
            Some(out) if LibKind::of(out).is_some() => {
                let file = out.file_name().unwrap_or_default().to_string_lossy();
                let base = file
                    .strip_suffix(".a")
                    .or(file.strip_suffix(".so"))
                    .or(file.split_once(".so.").map(|(b, _)| b))
                    .unwrap_or(&file);
                out.with_file_name(base)
            }
            Some(out) => out.clone(),
            None => dir.join(format!("lib{}", name)),
        };
        self.lib
            .iter()
            .map(|&kind| {
                let mut file = base.clone().into_os_string();
                file.push(".");
                file.push(kind.extension());
                (kind, PathBuf::from(file))
            })
            .collect()
    }
}

/// Reads, parses and checks the program. Prints the messages; `None` when
/// there were errors.
pub fn front(
    root: &Path,
    start: &Path,
    scope: Scope,
    jobs: usize,
    host: Host,
) -> Option<(Loaded, Program)> {
    front_for(root, Some(start), scope, jobs, host, false)
}

/// Reads, parses and checks the program; for `pplc test` when `tests`,
/// where the start file is optional.
pub fn front_for(
    root: &Path,
    start: Option<&Path>,
    scope: Scope,
    jobs: usize,
    mut host: Host,
    tests: bool,
) -> Option<(Loaded, Program)> {
    let loaded = match project::load(root, start, scope, jobs, lex_options(), &mut host) {
        Ok(l) => l,
        Err(errors) => {
            for e in errors {
                eprintln!("pplc: {}", e);
            }
            return None;
        }
    };
    if report(&loaded.diags, &loaded.map) {
        return None;
    }
    let mods: Vec<ppl_sema::Module> = loaded
        .files
        .iter()
        .map(|f| ppl_sema::Module {
            name: f.module.clone(),
            file: &f.ast,
            id: f.id,
        })
        .collect();
    let start = start.map(|_| 0);
    let (program, diags) = if tests {
        ppl_sema::check_tests(&mods, start, &loaded.map)
    } else {
        ppl_sema::check_program(&mods, start.unwrap_or(0), &loaded.map)
    };
    if report(&loaded.with_dsl(diags), &loaded.map) {
        return None;
    }
    Some((loaded, program))
}

/// The C file name for each module: its name with `__` for the dots.
fn c_units(loaded: &Loaded) -> Vec<(ppl_syntax::span::FileId, String)> {
    let mut used = std::collections::HashSet::new();
    loaded
        .files
        .iter()
        .map(|f| {
            let base = f.module.replace('.', "__");
            let mut name = base.clone();
            let mut n = 1;
            while !used.insert(name.clone()) {
                n += 1;
                name = format!("{}_{}", base, n);
            }
            (f.id, name)
        })
        .collect()
}

/// The list, kept in an `--emit-c` folder, of the files pplc wrote there.
const WRITTEN: &str = ".pplc-files";

/// The one object a static library's PPL code is joined into. No module
/// can have this name, because of the `-`.
const LIB_OBJECT: &str = "ppl-library.o";

/// Makes `dir` hold only what this build writes: removes the files an
/// earlier build wrote and lists `names`, the ones this build will write.
/// A folder that holds anything else is left alone, so a mistyped
/// `--emit-c` cannot delete someone's work.
fn fresh_dir(dir: &Path, names: &[String]) -> Result<(), String> {
    if dir.exists() {
        let list = std::fs::read_to_string(dir.join(WRITTEN)).unwrap_or_default();
        let ours: Vec<&str> = list.lines().collect();
        let entries =
            std::fs::read_dir(dir).map_err(|e| format!("cannot read {}: {}", dir.display(), e))?;
        let mut old = vec![];
        for e in entries.flatten() {
            let p = e.path();
            let name = e.file_name();
            if name == WRITTEN {
                continue;
            }
            if !p.is_file() || !name.to_str().is_some_and(|n| ours.contains(&n)) {
                return Err(format!(
                    "{} holds files that pplc did not write ({}); give --emit-c an empty folder or one it wrote before",
                    dir.display(),
                    p.display()
                ));
            }
            old.push(p);
        }
        for p in old {
            std::fs::remove_file(&p)
                .map_err(|e| format!("cannot remove {}: {}", p.display(), e))?;
        }
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("cannot make {}: {}", dir.display(), e))?;
    let list = dir.join(WRITTEN);
    std::fs::write(&list, names.join("\n") + "\n")
        .map_err(|e| format!("cannot write {}: {}", list.display(), e))
}

/// Whether the build may write its result to `out`: not over a source file,
/// and only where a file can be made.
fn check_out(loaded: &Loaded, out: &Path) -> Result<(), String> {
    if out.is_dir() {
        return Err(format!(
            "cannot write the result to {}, which is a folder; give another name with `-o`",
            out.display()
        ));
    }
    let Some(name) = out.file_name() else {
        return Err("`-o` needs the name of the file to make".into());
    };
    let dir = crate::folder_of(out);
    if !dir.is_dir() {
        return Err(format!(
            "cannot write the result to {}: there is no folder {}",
            out.display(),
            dir.display()
        ));
    }
    let source = Path::new(name)
        .extension()
        .is_some_and(|x| x == "ppl" || x == "c" || x == "h");
    let key = project::file_key(out);
    if source || (out.exists() && loaded.paths.iter().any(|p| project::file_key(p) == key)) {
        return Err(format!(
            "the result would be written over the source file {}; give another name with `-o`",
            out.display()
        ));
    }
    if let Err(e) = can_write(out, &dir) {
        return Err(format!("cannot write the result to {}: {}", out.display(), e));
    }
    Ok(())
}

/// Whether the linker can make `out` in `dir`: as a new file or, when that
/// is not allowed, over the one that is there.
fn can_write(out: &Path, dir: &Path) -> std::io::Result<()> {
    let mut options = std::fs::OpenOptions::new();
    if options.append(true).open(out).is_ok() {
        return Ok(());
    }
    let probe = dir.join(format!(".pplc-{}", std::process::id()));
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)?;
    std::fs::remove_file(&probe)
}

/// Writes the C files into `dir` (all of them, every time), compiles them
/// in parallel and links what `target` says.
pub fn compile(
    loaded: &Loaded,
    program: &Program,
    dir: &Path,
    opts: &Options,
    target: Target,
) -> Result<(), String> {
    let files = ppl_codegen_c::generate_split(program, &loaded.map, &c_units(loaded));
    // The exported functions' declarations, for the program's own C files
    // (`#include "ppl_exports.h"`) and next to a library.
    let header = ppl_codegen_c::exports_header(program, "PPL_EXPORTS_H");
    let mut names: Vec<String> = vec!["ppl_exports.h".into()];
    for f in &files {
        names.push(f.name.clone());
        if let Some(stem) = f.name.strip_suffix(".c") {
            names.push(format!("{}.o", stem));
        }
    }
    names.extend((0..program.c_libraries.len()).map(|n| format!("ppl_clib{}.o", n)));
    if program.lib_mode {
        names.push(LIB_OBJECT.into());
    }
    fresh_dir(dir, &names)?;
    for f in &files {
        let p = dir.join(&f.name);
        std::fs::write(&p, &f.text).map_err(|e| format!("cannot write {}: {}", p.display(), e))?;
    }
    if let Some(h) = &header {
        let p = dir.join("ppl_exports.h");
        std::fs::write(&p, h).map_err(|e| format!("cannot write {}: {}", p.display(), e))?;
    }
    let shared = matches!(target, Target::Library(l) if l.iter().any(|(k, _)| *k == LibKind::Shared));
    // The first `own` sources are PPL's; the rest are C files that
    // `extern c` blocks name.
    let mut sources: Vec<(PathBuf, PathBuf)> = files
        .iter()
        .filter(|f| f.name.ends_with(".c"))
        .map(|f| (dir.join(&f.name), dir.join(&f.name).with_extension("o")))
        .collect();
    let own = sources.len();
    // C headers are looked for next to the file whose `extern c` block
    // names them (section 15.6).
    let folder = |f: ppl_syntax::span::FileId| -> PathBuf {
        let p = loaded.paths.get(f.0 as usize).cloned().unwrap_or_default();
        match p.parent() {
            Some(d) if !d.as_os_str().is_empty() => d.to_path_buf(),
            _ => PathBuf::from("."),
        }
    };
    let mut includes: Vec<PathBuf> = vec![];
    for (_, f) in &program.c_headers {
        let d = folder(*f);
        if !includes.contains(&d) {
            includes.push(d);
        }
    }
    let uses_c = !program.c_imports.is_empty();
    // The libraries of `extern c` blocks: a name links `-l<name>`; a path
    // (with `/`, or ending in `.c`, `.a` or `.so`) is from the naming
    // file's folder, and a `.c` file is compiled with the program.
    let mut libs: Vec<std::ffi::OsString> = vec![];
    for (n, (l, f)) in program.c_libraries.iter().enumerate() {
        let is_path = l.contains('/')
            || l.ends_with(".c")
            || l.ends_with(".a")
            || l.ends_with(".so")
            || l.contains(".so.");
        if !is_path {
            libs.push(format!("-l{}", l).into());
            continue;
        }
        let p = Path::new(l);
        let p = if p.is_absolute() {
            p.to_path_buf()
        } else {
            folder(*f).join(p)
        };
        if l.ends_with(".c") {
            if let Some(d) = p.parent() {
                if !includes.contains(&d.to_path_buf()) {
                    includes.push(d.to_path_buf());
                }
            }
            sources.push((p, dir.join(format!("ppl_clib{}.o", n))));
        } else {
            libs.push(p.into_os_string());
        }
    }
    let sources: Vec<(usize, (PathBuf, PathBuf))> = sources.into_iter().enumerate().collect();
    let results = par_map(&sources, opts.jobs, |(n, (src, obj))| {
        if let Some(sig) = signals::caught() {
            return Err(format!("stopped by signal {}", sig));
        }
        let obj = obj.clone();
        let mut cmd = Command::new(&opts.cc);
        cmd.args(["-std=gnu11", "-pthread", "-w", "-c"])
            .args(opts.opt)
            .arg("-I")
            .arg(dir);
        let kind = cc_kind(&opts.cc);
        if kind == CcKind::Clang {
            // Clang stops at 256 nested brackets unless told otherwise; an
            // expression with many operators gives more.
            cmd.arg("-fbracket-depth=100000");
        }
        if kind == CcKind::Gcc {
            // GCC may test the parts of `a && b` in either order when both
            // are cheap and safe, which can put a test that rarely decides
            // anything first, and one whose outcome is hard to guess, in
            // a loop over many items. PPL keeps the order in which `&&` and
            // `||` are written.
            cmd.args(["--param", "logical-op-non-short-circuit=0"]);
        }
        if cfg!(target_os = "linux") && kind != CcKind::Other {
            // A function with large locals touches its stack page by page,
            // so it cannot step over the guard page at the stack's end
            // into other memory (`ppl_stack_hit` in the runtime).
            cmd.arg("-fstack-clash-protection");
        }
        if shared {
            cmd.arg("-fPIC");
        }
        if program.lib_mode && *n < own {
            // Only the exported functions are seen outside the library:
            // the runtime and its data are in every library, and two of
            // them in one program must not share or clash.
            cmd.arg("-fvisibility=hidden");
        }
        for d in &includes {
            cmd.arg("-I").arg(d);
        }
        let output = cmd.arg("-o").arg(&obj).arg(src).output();
        match output {
            Err(e) => Err(format!("cannot run the C compiler `{}`: {}", opts.cc, e)),
            Ok(o) if o.status.success() => Ok(obj),
            Ok(o) if o.stderr.trim_ascii().is_empty() => Err(format!(
                "the C compiler `{}` stopped on {} without a message ({}); {}",
                opts.cc,
                src.display(),
                o.status,
                if kind == CcKind::Clang {
                    "Clang does this when a very long expression needs more stack: run `ulimit -s unlimited` first, split the expression, or use GCC"
                } else {
                    "check that it can compile a C file"
                }
            )),
            Ok(o) if uses_c => Err(format!(
                "the C compiler `{}` failed on {}; check the `extern c` declarations and that their headers can be found:\n{}",
                opts.cc,
                src.display(),
                String::from_utf8_lossy(&o.stderr)
            )),
            Ok(o) => Err(format!(
                "the C compiler `{}` failed on {}; this is a bug in pplc:\n{}",
                opts.cc,
                src.display(),
                String::from_utf8_lossy(&o.stderr)
            )),
        }
    });
    let mut objs = vec![];
    for r in results {
        objs.push(r?);
    }
    if let Some(sig) = signals::caught() {
        return Err(format!("stopped by signal {}", sig));
    }
    let out = match target {
        Target::Program(out) => out,
        Target::Library(files) => {
            return make_library(opts, dir, &objs, own, &libs, files, header.as_deref());
        }
    };
    let status = Command::new(&opts.cc)
        .arg("-o")
        .arg(out)
        .args(&objs)
        .args(&libs)
        .arg("-pthread")
        .arg("-lm")
        .status()
        .map_err(|e| format!("cannot run the C compiler `{}`: {}", opts.cc, e))?;
    if !status.success() && !program.c_libraries.is_empty() {
        return Err(format!(
            "linking with `{}` failed; check that the C libraries of the `extern c` blocks are installed",
            opts.cc
        ));
    }
    if !status.success() {
        return Err(format!(
            "linking with `{}` failed for the reason above; a missing or repeated symbol there is a bug in pplc",
            opts.cc
        ));
    }
    Ok(())
}

/// Makes the C library's files from the compiled objects and writes the
/// header next to them, named like them with `.h` (section 15.6). The first
/// `own` objects are PPL's.
fn make_library(
    opts: &Options,
    dir: &Path,
    objs: &[PathBuf],
    own: usize,
    libs: &[std::ffi::OsString],
    files: &[(LibKind, PathBuf)],
    header: Option<&str>,
) -> Result<(), String> {
    let Some((_, first)) = files.first() else {
        return Ok(());
    };
    // The header goes next to the library: not over one someone wrote.
    let stem = first
        .file_name()
        .and_then(|n| n.to_str())
        .and_then(|n| n.split('.').next())
        .unwrap_or("ppl");
    let hp = first.with_file_name(format!("{}.h", stem));
    if header.is_some() && hp.exists() {
        let ours = std::fs::read(&hp).is_ok_and(|t| t.starts_with(b"/* Generated by pplc"));
        if !ours {
            return Err(format!(
                "the library's header would be written over {}, which pplc did not make; give another name with `-o`",
                hp.display()
            ));
        }
    }
    for (kind, out) in files {
        let _ = std::fs::remove_file(out);
        let made = match kind {
            LibKind::Shared => Command::new(&opts.cc)
                .arg("-shared")
                .arg("-o")
                .arg(out)
                .args(objs)
                .args(libs)
                .arg("-pthread")
                .arg("-lm")
                .status()
                .map_err(|e| format!("cannot run the C compiler `{}`: {}", opts.cc, e))?
                .success(),
            LibKind::Static => {
                let one = one_object(opts, dir, &objs[..own])?;
                let ar = std::env::var("AR").unwrap_or_else(|_| "ar".into());
                Command::new(&ar)
                    .arg("rcs")
                    .arg(out)
                    .arg(&one)
                    .args(&objs[own..])
                    .status()
                    .map_err(|e| format!("cannot run `{}` to make the library: {}", ar, e))?
                    .success()
            }
        };
        if !made {
            return Err(format!("making the library {} failed", out.display()));
        }
    }
    if let Some(h) = header {
        let guard: String = stem
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() {
                    c.to_ascii_uppercase()
                } else {
                    '_'
                }
            })
            .collect();
        let text = h.replace("PPL_EXPORTS_H", &format!("{}_H", guard));
        std::fs::write(&hp, text).map_err(|e| format!("cannot write {}: {}", hp.display(), e))?;
    }
    Ok(())
}

/// PPL's objects as one, in which every name but those of the exported
/// functions is local, so that two static libraries fit in one program.
fn one_object(opts: &Options, dir: &Path, objs: &[PathBuf]) -> Result<PathBuf, String> {
    let one = dir.join(LIB_OBJECT);
    let status = Command::new(&opts.cc)
        .args(["-r", "-nostdlib", "-o"])
        .arg(&one)
        .args(objs)
        .status()
        .map_err(|e| format!("cannot run the C compiler `{}`: {}", opts.cc, e))?;
    if !status.success() {
        return Err(format!(
            "joining the library's objects with `{}` failed",
            opts.cc
        ));
    }
    // On macOS the step above makes hidden names local by itself.
    if cfg!(target_os = "macos") {
        return Ok(one);
    }
    let tool = std::env::var("OBJCOPY").unwrap_or_else(|_| "objcopy".into());
    let status = Command::new(&tool)
        .arg("--localize-hidden")
        .arg(&one)
        .status()
        .map_err(|e| {
            format!(
                "cannot run `{}`, which a static library needs (it comes with `ar`; OBJCOPY names another): {}",
                tool, e
            )
        })?;
    if !status.success() {
        return Err(format!("`{}` failed on the library's objects", tool));
    }
    Ok(one)
}

/// Compiles the program, or the C library, to what `target` says.
pub fn build(
    root: &Path,
    start: &Path,
    scope: Scope,
    opts: &Options,
    host: Host,
    target: Target,
) -> ExitCode {
    let Some((loaded, mut program)) = front(root, start, scope, opts.jobs, host) else {
        return ExitCode::from(1);
    };
    let outs: Vec<&Path> = match target {
        Target::Program(out) => vec![out],
        Target::Library(files) => files.iter().map(|(_, f)| f.as_path()).collect(),
    };
    for out in outs {
        if let Err(e) = check_out(&loaded, out) {
            eprintln!("pplc: {}", e);
            return ExitCode::from(1);
        }
    }
    signals::watch();
    if matches!(target, Target::Library(_)) {
        if program.c_exports.is_empty() {
            eprintln!(
                "pplc: a library needs at least one `export c fn` for C to call (section 15.6)"
            );
            return ExitCode::from(1);
        }
        program.lib_mode = true;
    }
    let (dir, temp) = match &opts.emit_c {
        Some(d) => (d.clone(), false),
        None => match temp_dir() {
            Ok(d) => (d, true),
            Err(e) => {
                eprintln!("pplc: {}", e);
                return ExitCode::from(1);
            }
        },
    };
    let r = compile(&loaded, &program, &dir, opts, target);
    if temp {
        let _ = std::fs::remove_dir_all(&dir);
    }
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("pplc: {}", e);
            ExitCode::from(1)
        }
    }
}

/// Compiles the start file and runs it; runs nothing if compiling fails.
pub fn run(root: &Path, start: &Path, args: &[String], host: Host) -> ExitCode {
    let opts = Options::default();
    let Some((loaded, program)) = front(root, start, Scope::Script, opts.jobs, host) else {
        return ExitCode::from(1);
    };
    signals::watch();
    let dir = match temp_dir() {
        Ok(d) => d,
        Err(e) => {
            eprintln!("pplc: {}", e);
            return ExitCode::from(1);
        }
    };
    let exe = dir.join("program");
    let r = compile(&loaded, &program, &dir.join("c"), &opts, Target::Program(&exe));
    let code = match r {
        Err(e) => {
            eprintln!("pplc: {}", e);
            1
        }
        Ok(()) => start_program(&exe, args, &dir),
    };
    let _ = std::fs::remove_dir_all(&dir);
    ExitCode::from(code)
}

/// Turns pplc into the program, so signals, the terminal and the exit code
/// are the program's own. Its folder is removed first, since nothing is
/// left to do that afterwards; the open file keeps the program itself.
#[cfg(target_os = "linux")]
fn start_program(exe: &Path, args: &[String], dir: &Path) -> u8 {
    use std::os::fd::AsRawFd;
    use std::os::unix::process::CommandExt;
    if Path::new("/proc/self/fd").is_dir() {
        if let Ok(f) = std::fs::File::open(exe) {
            let _ = std::fs::remove_dir_all(dir);
            let e = Command::new(format!("/proc/self/fd/{}", f.as_raw_fd()))
                .arg0(exe)
                .args(args)
                .exec();
            eprintln!("pplc: cannot run the program: {}", e);
            return 1;
        }
    }
    wait_for_program(exe, args)
}

#[cfg(not(target_os = "linux"))]
fn start_program(exe: &Path, args: &[String], _dir: &Path) -> u8 {
    wait_for_program(exe, args)
}

/// Runs the program and gives its exit code; 128 and the signal's number
/// when a signal ended it, as shells do.
fn wait_for_program(exe: &Path, args: &[String]) -> u8 {
    let status = match Command::new(exe).args(args).status() {
        Ok(s) => s,
        Err(e) => {
            eprintln!("pplc: cannot run the program: {}", e);
            return 1;
        }
    };
    #[cfg(unix)]
    if let Some(sig) = std::os::unix::process::ExitStatusExt::signal(&status) {
        eprintln!("pplc: the program was stopped by signal {}", sig);
        return 128 + sig as u8;
    }
    status.code().unwrap_or(1) as u8
}
