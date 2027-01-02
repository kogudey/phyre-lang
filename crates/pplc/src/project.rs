//! Finding, reading and parsing the files of a program (sections 15.1,
//! 15.3, 15.5 and 15.9).
//!
//! A file is a module and a folder is a namespace. A module's name is its
//! folder path from the project root and its file name without `.ppl`,
//! joined with dots, unless the file declares `namespace`; then it is that
//! namespace and the file name.

use crate::dsl::{self, Host};
use ppl_syntax::ast;
use ppl_syntax::diag::Diagnostic;
use ppl_syntax::lexer::LexOptions;
use ppl_syntax::made::{self, Block};
use ppl_syntax::span::{FileId, SourceMap};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

/// Which files make up the program.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Scope {
    /// Every `.ppl` file under the project folder (`pplc -c`).
    Project,
    /// The start file and the modules it imports, found by their folder
    /// paths from the start file's folder (`pplc build`, `ppl`).
    Script,
}

pub struct LoadedFile {
    pub id: FileId,
    pub module: String,
    pub ast: ast::File,
}

pub struct Loaded {
    pub map: SourceMap,
    /// The start file first, when there is one.
    pub files: Vec<LoadedFile>,
    /// Lexing and parsing errors.
    pub diags: Vec<Diagnostic>,
    /// What plugins said about DSL blocks, and what went wrong with them.
    dsl_diags: Vec<Diagnostic>,
    /// The path each file was read from, by its id in `map`.
    pub paths: Vec<PathBuf>,
}

impl Loaded {
    /// The checker's messages and those about DSL blocks, in order.
    pub fn with_dsl(&self, mut diags: Vec<Diagnostic>) -> Vec<Diagnostic> {
        if !self.dsl_diags.is_empty() {
            diags.splice(0..0, self.dsl_diags.iter().cloned());
            diags.sort_by_key(|d| (d.span.file.0, d.span.lo, d.span.hi));
        }
        diags
    }
}

/// The stack of every thread that walks a syntax tree. The steps recurse
/// once per level, and the parser allows many (`MAX_NEST`, `MAX_CHAIN`).
/// Only the part that is used takes memory.
pub const STACK: usize = 1 << 30;

/// Runs `f` on a thread with a large stack; on this one when the system
/// refuses to make it, as under a tight `ulimit -v`.
pub fn with_stack<R: Send>(f: impl Fn() -> R + Sync) -> R {
    std::thread::scope(|s| {
        match std::thread::Builder::new()
            .stack_size(STACK)
            .spawn_scoped(s, &f)
        {
            Ok(t) => match t.join() {
                Ok(r) => r,
                Err(p) => std::panic::resume_unwind(p),
            },
            Err(_) => f(),
        }
    })
}

/// Runs `f` on every item with up to `jobs` threads, keeping the order.
pub fn par_map<T: Sync, R: Send>(items: &[T], jobs: usize, f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let jobs = jobs.max(1).min(items.len().max(1));
    if jobs == 1 {
        return items.iter().map(f).collect();
    }
    let next = AtomicUsize::new(0);
    let results: Vec<Mutex<Option<R>>> = items.iter().map(|_| Mutex::new(None)).collect();
    let work = || loop {
        let i = next.fetch_add(1, Ordering::SeqCst);
        if i >= items.len() {
            break;
        }
        let r = f(&items[i]);
        *results[i].lock().unwrap() = Some(r);
    };
    std::thread::scope(|s| {
        let started = (0..jobs)
            .filter(|_| {
                std::thread::Builder::new()
                    .stack_size(STACK)
                    .spawn_scoped(s, work)
                    .is_ok()
            })
            .count();
        if started == 0 {
            work();
        }
    });
    results
        .into_iter()
        .map(|m| m.into_inner().unwrap().expect("every item is done"))
        .collect()
}

/// The number of jobs to run at once when none is given: every core.
pub fn default_jobs() -> usize {
    std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
}

fn is_ident(s: &str) -> bool {
    let mut cs = s.chars();
    matches!(cs.next(), Some(c) if c.is_ascii_alphabetic() || c == '_')
        && cs.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// The module name a file gets from its place under `root`.
fn path_module(root: &Path, path: &Path) -> Result<Vec<String>, String> {
    // One may be absolute and the other not, or one may go through a link.
    let (full_root, full_path) = (file_key(root), file_key(path));
    let rel = path
        .strip_prefix(root)
        .or_else(|_| full_path.strip_prefix(&full_root))
        .unwrap_or(path);
    let mut parts = vec![];
    for c in rel.parent().into_iter().flat_map(|p| p.components()) {
        parts.push(c.as_os_str().to_string_lossy().into_owned());
    }
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    parts.push(stem);
    for p in &parts {
        if !is_ident(p) {
            return Err(format!(
                "{}: `{}` cannot be part of a module name; folder and file names use letters, digits and `_`, and do not start with a digit",
                path.display(),
                p
            ));
        }
    }
    Ok(parts)
}

/// Every `.ppl` file under `dir`, in a fixed order. Files and folders whose
/// names start with `.` are left out. A link to a folder is followed, but
/// each folder is read once, so links that lead back up do not go on for
/// ever.
pub fn find_files(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    find_in(dir, &mut HashSet::new(), out)
}

fn find_in(
    dir: &Path,
    seen: &mut HashSet<PathBuf>,
    out: &mut Vec<PathBuf>,
) -> Result<(), String> {
    if !seen.insert(file_key(dir)) {
        return Ok(());
    }
    let mut entries: Vec<PathBuf> = std::fs::read_dir(dir)
        .map_err(|e| format!("cannot read the folder {}: {}", dir.display(), e))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .collect();
    entries.sort();
    for p in entries {
        let name = p
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if name.starts_with('.') {
            continue;
        }
        if p.is_dir() {
            find_in(&p, seen, out)?;
        } else if p.extension().is_some_and(|e| e == "ppl") {
            out.push(p);
        }
    }
    Ok(())
}

/// The source of a standard library module that is written in PPL
/// (section 19). `std.test` is built into the checker instead.
pub fn std_source(module: &str) -> Option<&'static str> {
    Some(match module {
        "std.env" => include_str!("../std/env.ppl"),
        "std.fs" => include_str!("../std/fs.ppl"),
        "std.io" => include_str!("../std/io.ppl"),
        "std.iter" => include_str!("../std/iter.ppl"),
        "std.math" => include_str!("../std/math.ppl"),
        "std.net" => include_str!("../std/net.ppl"),
        "std.path" => include_str!("../std/path.ppl"),
        "std.process" => include_str!("../std/process.ppl"),
        "std.random" => include_str!("../std/random.ppl"),
        "std.time" => include_str!("../std/time.ppl"),
        "std.json" => include_str!("../std/json.ppl"),
        "std.reflect" => include_str!("../std/reflect.ppl"),
        "std.regex" => include_str!("../std/regex.ppl"),
        "std.regex.tables" => include_str!("../std/regex/tables.ppl"),
        "std.shell" => include_str!("../std/shell.ppl"),
        "std.shm" => include_str!("../std/shm.ppl"),
        "std.sql" => include_str!("../std/sql.ppl"),
        "std.sql.sqlite" => include_str!("../std/sql/sqlite.ppl"),
        _ => return None,
    })
}

/// Adds the standard library modules a file imports to `out`.
fn want_std(file: &ast::File, out: &mut Vec<String>) {
    for im in &file.imports {
        let path = im.path.to_string();
        if path.starts_with("std.") && path != "std.test" {
            out.push(path);
        }
    }
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(x), Ok(y)) => x == y,
        _ => a == b,
    }
}

/// Reads and parses the program's files. Errors that stop the build
/// before checking, such as an unreadable file, come back as `Err`.
pub fn load(
    root: &Path,
    start: Option<&Path>,
    scope: Scope,
    jobs: usize,
    opts: LexOptions,
    host: &mut Host,
) -> Result<Loaded, Vec<String>> {
    load_with(root, start, scope, jobs, opts, host, &HashMap::new())
}

/// The key a file has in an overlay: its full path with links resolved,
/// or the path itself for a file that is not on disk yet.
pub fn file_key(path: &Path) -> PathBuf {
    if let Ok(p) = path.canonicalize() {
        return p;
    }
    // Not on disk yet, or no more: the same key as when it is there.
    match (
        crate::folder_of(path).canonicalize(),
        path.file_name(),
    ) {
        (Ok(dir), Some(name)) => dir.join(name),
        _ => path.to_path_buf(),
    }
}

/// Like [`load`], but a file whose key ([`file_key`]) is in `overlay` is
/// read from there, as the language server does for files open in an
/// editor that may not be saved.
pub fn load_with(
    root: &Path,
    start: Option<&Path>,
    scope: Scope,
    jobs: usize,
    opts: LexOptions,
    host: &mut Host,
    overlay: &HashMap<PathBuf, String>,
) -> Result<Loaded, Vec<String>> {
    let mut map = SourceMap::default();
    let mut files: Vec<LoadedFile> = vec![];
    // The messages of each file, by its id.
    let mut diags: Vec<Vec<Diagnostic>> = vec![];
    // The DSL blocks of each file in `files`.
    let mut blocks: Vec<Vec<Block>> = vec![];
    let mut errors = vec![];
    let mut paths = vec![];
    let mut seen: HashSet<PathBuf> = HashSet::new();
    let mut by_module: HashMap<String, PathBuf> = HashMap::new();
    let mut std_wanted: Vec<String> = vec![];

    let mut frontier: Vec<PathBuf> = start.into_iter().map(Path::to_path_buf).collect();
    if scope == Scope::Project {
        let mut all = vec![];
        find_files(root, &mut all).map_err(|e| vec![e])?;
        frontier.extend(
            all.into_iter()
                .filter(|p| start.is_none_or(|s| !same_file(p, s))),
        );
    }
    while !frontier.is_empty() {
        // Read the files one after another, then lex and parse them in parallel.
        let mut batch: Vec<(FileId, PathBuf)> = vec![];
        for path in frontier.drain(..) {
            let key = file_key(&path);
            if !seen.insert(key.clone()) {
                continue;
            }
            let text = match overlay.get(&key) {
                Some(t) => Ok(t.clone()),
                None => std::fs::read_to_string(&path),
            };
            match text {
                Ok(text) => {
                    let shown = path.strip_prefix(".").unwrap_or(&path);
                    let id = map.add(shown.display().to_string(), text);
                    paths.push(path.clone());
                    batch.push((id, path));
                }
                Err(e) => errors.push(format!("cannot read {}: {}", path.display(), e)),
            }
        }
        let parsed = par_map(&batch, jobs, |(id, _)| {
            ppl_syntax::parse_file(*id, &map.get(*id).text, opts)
        });
        for ((id, path), p) in batch.into_iter().zip(parsed) {
            diags.push(p.diagnostics);
            let mut parts = match path_module(root, &path) {
                Ok(parts) => parts,
                Err(e) => {
                    errors.push(e);
                    continue;
                }
            };
            if let Some(ns) = &p.file.namespace {
                let declared = ns.to_string();
                let from_path = parts[..parts.len() - 1].join(".");
                if declared != from_path && scope == Scope::Script {
                    errors.push(format!(
                        "{}: the file declares `namespace {};`, but it was found as part of `{}`; build it as a project with `pplc -c` so it is found by its namespace",
                        path.display(),
                        declared,
                        if from_path.is_empty() { "the start folder".to_string() } else { from_path }
                    ));
                    continue;
                }
                let stem = parts.pop().unwrap();
                parts = ns.parts.iter().map(|p| p.name.clone()).collect();
                parts.push(stem);
            }
            let module = parts.join(".");
            if let Some(other) = by_module.get(&module) {
                errors.push(format!(
                    "{} and {} are both module `{}`",
                    other.display(),
                    path.display(),
                    module
                ));
                continue;
            }
            by_module.insert(module.clone(), path.clone());
            want_std(&p.file, &mut std_wanted);
            if scope == Scope::Script {
                for im in &p.file.imports {
                    let parts: Vec<&str> = im.path.parts.iter().map(|p| p.name.as_str()).collect();
                    if parts.first() == Some(&"std") {
                        continue;
                    }
                    let mut f = root.to_path_buf();
                    for part in &parts {
                        f.push(part);
                    }
                    f.set_extension("ppl");
                    if f.is_file() || overlay.contains_key(&file_key(&f)) {
                        frontier.push(f);
                    }
                }
            }
            blocks.push(p.blocks);
            files.push(LoadedFile {
                id,
                module,
                ast: p.file,
            });
        }
    }
    // A program with errors in its syntax is not built, so nothing is asked;
    // an editor shows what it can.
    let broken = diags.iter().any(|d| ppl_syntax::diag::has_errors(d));
    let mut dsl_diags = vec![];
    if errors.is_empty() && (!broken || host.editor) {
        host.begin();
        let is_module = |m: &str| by_module.contains_key(m) || std_source(m).is_some();
        for (f, blocks) in files.iter_mut().zip(&blocks) {
            let path = &paths[f.id.0 as usize];
            let Some((parsed, said)) =
                expand_blocks(&mut map, f.id, path, blocks, host, &is_module, opts)
            else {
                continue;
            };
            dsl_diags.extend(said);
            diags[f.id.0 as usize] = parsed.diagnostics;
            f.ast = parsed.file;
            want_std(&f.ast, &mut std_wanted);
        }
        if !host.editor {
            host.finish();
        }
    }
    // The standard library modules the program imports, and the ones
    // those import, from the copies built into the compiler.
    let mut std_loaded: HashSet<String> = HashSet::new();
    while let Some(module) = std_wanted.pop() {
        if !std_loaded.insert(module.clone()) || by_module.contains_key(&module) {
            continue;
        }
        let Some(text) = std_source(&module) else {
            // Reported by the checker at the import.
            continue;
        };
        let shown = format!("{}.ppl", module.replace('.', "/"));
        let id = map.add(shown.clone(), text.to_string());
        paths.push(PathBuf::from(&shown));
        let p = ppl_syntax::parse_file(id, text, opts);
        diags.push(p.diagnostics);
        want_std(&p.file, &mut std_wanted);
        files.push(LoadedFile {
            id,
            module,
            ast: p.file,
        });
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    Ok(Loaded {
        map,
        files,
        diags: diags.into_iter().flatten().collect(),
        dsl_diags,
        paths,
    })
}

/// Asks the plugins for the code of a file's blocks and parses the file
/// again with it; also what there is to say about the blocks. Nothing when
/// no block has a plugin.
fn expand_blocks(
    map: &mut SourceMap,
    file: FileId,
    path: &Path,
    blocks: &[Block],
    host: &mut Host,
    is_module: &dyn Fn(&str) -> bool,
    opts: LexOptions,
) -> Option<(ppl_syntax::Parsed, Vec<Diagnostic>)> {
    let blocks: Vec<Block> = blocks
        .iter()
        .filter(|b| host.knows(&b.token.name))
        .cloned()
        .collect();
    if blocks.is_empty() {
        return None;
    }
    let mut said = vec![];
    let mut answers = vec![];
    for b in &blocks {
        let at = map.get(file).line_col(b.token.text_span.lo);
        let (answer, diags) = host.expand(b, path, at);
        answers.push(answer);
        said.extend(diags);
    }
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let (made, mut wrong) =
        made::lex_answers(map, file, &stem, &blocks, answers, is_module, opts);
    let mut parsed = ppl_syntax::parse_made(file, &map.get(file).text, opts, made);
    wrong.append(&mut parsed.diagnostics);
    for d in &mut wrong {
        d.to_real(map);
    }
    wrong.sort_by_key(|d| (d.span.lo, d.span.hi));
    parsed.diagnostics = wrong;
    Some((parsed, said))
}

/// What a `project.ini` says (section 15.5).
pub struct ProjectIni {
    pub name: Option<String>,
    pub start: Option<String>,
    /// The edition `language` names (section 1.4).
    pub language: Option<String>,
    /// The `[dsl]` section.
    pub dsl: dsl::Config,
}

/// Whether a project may have this name, which is also the name of the
/// file the build makes.
pub fn plain_name(value: &str) -> bool {
    let plain = value
        .chars()
        .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | ' '));
    !value.is_empty() && plain && !value.starts_with('.') && !value.ends_with(".ppl")
}

/// The value of a setting without the comment after it, which starts with a
/// `;` that has a space before it.
fn without_comment(value: &str) -> &str {
    match value.find(" ;").into_iter().chain(value.find("\t;")).min() {
        Some(i) => &value[..i],
        None => value,
    }
}

/// Reads the keys this compiler uses; sections it cannot build yet are
/// errors rather than being left out quietly.
pub fn read_ini(path: &Path) -> Result<ProjectIni, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("cannot read {}: {}", path.display(), e))?;
    let mut section = String::new();
    let mut ini = ProjectIni {
        name: None,
        start: None,
        language: None,
        dsl: dsl::Config::default(),
    };
    let root = crate::folder_of(path);
    // Some editors on Windows start a file with a byte order mark.
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    for (n, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
            continue;
        }
        let at = format!("{}:{}", path.display(), n + 1);
        if let Some(rest) = line.strip_prefix('[') {
            let Some(name) = rest.strip_suffix(']') else {
                return Err(format!("{}: a section line looks like `[project]`", at));
            };
            section = name.trim().to_string();
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            return Err(format!("{}: expected `key = value`", at));
        };
        // A `;` after a space starts a comment.
        let value = without_comment(value);
        let (key, value) = (key.trim(), value.trim().to_string());
        match (section.as_str(), key) {
            ("project", "name") => {
                // The name is also the name of the file the build makes.
                if !plain_name(&value) {
                    return Err(format!(
                        "{}: `{}` cannot be a project name; use letters, digits, `_`, `-` and `.`, without `.` at the start or `.ppl` at the end",
                        at, value
                    ));
                }
                ini.name = Some(value)
            }
            ("project", "start") => ini.start = Some(value),
            ("project", "language") => {
                if !crate::edition::EDITIONS.contains(&value.as_str()) {
                    return Err(format!("{}: {}", at, crate::edition::unknown(&value)));
                }
                ini.language = Some(value)
            }
            ("project", "version") => {}
            ("dependencies", _) => {
                return Err(format!(
                    "{}: dependencies on other projects are not supported by this compiler yet",
                    at
                ))
            }
            ("dsl", _) => ini
                .dsl
                .ini_line(&root, key, &value)
                .map_err(|e| format!("{}: {}", at, e))?,
            // Overflow panics in every build (section 5.4).
            ("build", "overflow") if value == "panic" => {}
            ("build", "overflow") if value == "wrap" => {
                return Err(format!(
                    "{}: `overflow = wrap` is not supported by this compiler yet; integer overflow panics in every build, so remove this line or write `overflow = panic`",
                    at
                ))
            }
            ("build", "overflow") => {
                return Err(format!(
                    "{}: `overflow` must be `panic`, found `{}`",
                    at, value
                ))
            }
            ("build", "memory") if value == "rc" => {}
            // The checker reads it when `@embed` reads files (section 13.1).
            ("build", "embed_max") if value.parse::<u64>().is_ok() => {}
            ("build", "embed_max") => {
                return Err(format!(
                    "{}: `embed_max` is a whole number of bytes, found `{}`",
                    at, value
                ))
            }
            ("build", _) => {
                return Err(format!(
                    "{}: the build setting `{} = {}` is not supported by this compiler yet",
                    at, key, value
                ))
            }
            (name, _) if name != "project" && !name.is_empty() => ini
                .dsl
                .setting_line(name, key, &value)
                .map_err(|e| format!("{}: {}", at, e))?,
            _ => {
                return Err(format!(
                    "{}: unknown setting `{}` in section `[{}]`",
                    at, key, section
                ))
            }
        }
    }
    Ok(ini)
}
