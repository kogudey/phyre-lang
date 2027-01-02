//! `pplc fmt`: formats source files in place (spec 15.7).
//!
//! `pplc fmt [paths…]` rewrites every `.ppl` file under the paths (the
//! current folder by default) that is not formatted, and names each one.
//! `pplc fmt --check [paths…]` changes nothing, names the files that are not
//! formatted and fails when there is one, for use in CI. `pplc fmt -` reads
//! one file from standard input and writes it formatted to standard output,
//! for editors. Files are formatted on several threads.

use ppl_syntax::diag::Diagnostic;
use ppl_syntax::format::{format_source, FormatError};
use ppl_syntax::span::{FileId, SourceMap};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

fn usage() -> ExitCode {
    eprintln!("usage: pplc fmt [--check] [-j <n>] [<file or folder>…]");
    eprintln!("       pplc fmt -        (standard input to standard output)");
    ExitCode::from(2)
}

/// What became of one file.
enum Outcome {
    Same,
    /// The text that was read, and the formatted text.
    Changed(String, String),
    /// The message is already rendered.
    Failed(String),
}

fn render(name: &str, src: &str, diags: &[Diagnostic]) -> String {
    let mut map = SourceMap::new();
    map.add(name, src);
    diags.iter().map(|d| d.render(&map)).collect()
}

/// Formats one file's text; `name` is used in messages.
pub(crate) fn format_text(name: &str, src: &str) -> Result<String, String> {
    match format_source(FileId(0), src, crate::lex_options()) {
        Ok(s) => Ok(s),
        Err(FormatError::Syntax(d)) => Err(render(name, src, &d)),
        Err(e) => Err(format!("{}: not formatted, because {}\n", name, e.reason())),
    }
}

fn one(path: &Path) -> Outcome {
    let name = path.display().to_string();
    let src = match std::fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) => return Outcome::Failed(format!("{}: {}\n", name, e)),
    };
    match format_text(&name, &src) {
        Ok(out) if out == src => Outcome::Same,
        Ok(out) => Outcome::Changed(src, out),
        Err(e) => Outcome::Failed(e),
    }
}

/// The `.ppl` files under a path, in name order, skipping hidden ones.
fn collect(path: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    if path.is_file() {
        out.push(path.to_path_buf());
        return Ok(());
    }
    crate::project::find_files(path, out)
}

/// Puts the formatted text in the file, unless someone changed it since
/// it was read.
fn write_back(path: &Path, src: &str, text: &str) -> Result<(), String> {
    match std::fs::read(path) {
        Ok(now) if now == src.as_bytes() => {}
        Ok(_) => return Err("it changed while it was being formatted; nothing was written".into()),
        Err(e) => return Err(e.to_string()),
    }
    crate::files::replace_file(path, text.as_bytes())
        .map_err(|e| format!("cannot write it, so it was left as it was: {}", e))
}

pub fn main(args: &[String]) -> ExitCode {
    let mut check = false;
    let mut jobs = crate::project::default_jobs();
    let mut paths: Vec<PathBuf> = vec![];
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--check" => check = true,
            "-j" => match it.next().and_then(|n| n.parse::<usize>().ok()) {
                Some(n) if n > 0 => jobs = n,
                _ => {
                    eprintln!("pplc fmt: -j needs a number above 0");
                    return usage();
                }
            },
            "-" => {
                if args.len() != 1 {
                    return usage();
                }
                return stdin();
            }
            s if s.starts_with('-') => return usage(),
            s => paths.push(PathBuf::from(s)),
        }
    }
    if paths.is_empty() {
        paths.push(PathBuf::from("."));
    }
    let mut files = vec![];
    for p in &paths {
        if let Err(e) = collect(p, &mut files) {
            eprintln!("pplc fmt: {}", e);
            return ExitCode::from(2);
        }
    }

    // One file under two names, such as a link to it, is formatted once.
    let mut seen = std::collections::HashSet::new();
    files.retain(|f| seen.insert(crate::project::file_key(f)));

    // Format on several threads; report in file order.
    let outcomes = crate::project::par_map(&files, jobs, |f| one(f));

    let mut failed = false;
    let mut unformatted = false;
    for (f, o) in files.iter().zip(outcomes) {
        match o {
            Outcome::Same => {}
            Outcome::Changed(src, text) => {
                if check {
                    println!("not formatted: {}", f.display());
                    unformatted = true;
                } else if let Err(e) = write_back(f, &src, &text) {
                    eprintln!("pplc fmt: {}: {}", f.display(), e);
                    failed = true;
                } else {
                    println!("formatted {}", f.display());
                }
            }
            Outcome::Failed(msg) => {
                eprint!("{}", msg);
                failed = true;
            }
        }
    }
    if failed || unformatted {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}

fn stdin() -> ExitCode {
    let mut src = String::new();
    if let Err(e) = std::io::stdin().read_to_string(&mut src) {
        eprintln!("pplc fmt: {}", e);
        return ExitCode::from(2);
    }
    match format_text("<stdin>", &src) {
        Ok(out) => {
            let _ = std::io::stdout().write_all(out.as_bytes());
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprint!("{}", e);
            ExitCode::from(1)
        }
    }
}
