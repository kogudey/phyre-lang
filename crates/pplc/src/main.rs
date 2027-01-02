//! pplc: the PPL compiler command line (section 15.4).
//!
//!   pplc -c <start file> <project dir or project.ini> [options]
//!   pplc -c <project dir or project.ini> [options]   start file from project.ini
//!   pplc build <file> [options]   compile a start file and the modules it imports
//!   pplc run <file> [args…]       compile, then run it with the arguments
//!   pplc c <file>                 print the generated C as one file
//!   pplc check <file>             parse and type-check, printing only the errors
//!   pplc test [<dir, project.ini or file.ppl>] [--filter <text>] [-j <n>] [--test-timeout <s>]
//!   pplc lsp                      the language server, over standard input and output
//!
//! Options: `-o <output>`, `-j <n>` for parallel jobs (all cores unless
//! set), `--emit-c <dir>` to keep the generated C, `--cc <compiler>`,
//! `--release` and `--debug`. `--lib=static`, `--lib=shared` or
//! `--lib=static,shared` makes a C library of the `export c fn` functions.
//!
//! DSL plugins (section 14.4), before or after the command, for every
//! command that checks a program: `-dsl:<name> <path>`,
//! `--dsl-set <name>.<key>=<value>`, `--dsl-time <seconds>` and `--verbose`,
//! which shows what plugins write to their standard error.
//!
//! Debug commands:
//!   pplc lex <file>     print the tokens
//!   pplc parse <file>   parse and print the program back as PPL
//!   pplc tree <file>    parse and print with every expression in parentheses
//!   pplc tokens <file>  every token, for comparing with the lexer in PPL
//!   pplc ast <file>     the syntax tree, for comparing with the parser in PPL
//!
//! The C compiler is `cc`, or the one `--cc` or the CC environment
//! variable names; it must be GCC or Clang.

mod ast;
mod build;
mod decls;
mod dsl;
mod edition;
mod files;
mod fmt;
mod lsp;
mod project;
mod signals;
mod test;
mod tokens;

use build::{Options, Target};
use ppl_syntax::diag::Diagnostic;
use ppl_syntax::lexer::{lex, LexOptions};
use ppl_syntax::printer::{print_file, PrintOptions};
use ppl_syntax::span::SourceMap;
use project::Scope;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

pub(crate) fn usage() -> ExitCode {
    eprint!("{}", usage_text());
    ExitCode::from(2)
}

fn usage_text() -> &'static str {
    "\
usage: pplc -c <start.ppl> <project dir or project.ini> [options]
       pplc -c <project dir or project.ini> [options]
       pplc build <file.ppl> [options]
       pplc run <file.ppl> [args…]
       pplc test [<project dir, project.ini or file.ppl>] [--filter <text>] [-j <n>] [--test-timeout <s>]
       pplc lsp
       pplc fmt [--check] [<file or folder>…]
       pplc new <dir>
       pplc init
       pplc fix --edition <year> [<project dir or project.ini>]
       pplc <c|check|lex|parse|tree> <file.ppl>
       pplc tokens [--count] <file.ppl>
       pplc ast [--count] <file.ppl>
       pplc decls <file.ppl>
       pplc bodies <file.ppl>
       pplc names <file.ppl>
       pplc --help | --version
options: -o <output>  -j <n>  --emit-c <dir>  --cc <compiler>  --release  --debug  --memory=rc
         --lib=<static|shared|static,shared>
DSL plugins, for every command that checks a program; with `run`, before the file:
         -dsl:<name> <path>  --dsl-set <name>.<key>=<value>  --dsl-time <seconds>  --verbose
"
}

pub(crate) fn lex_options() -> LexOptions {
    // PPL_ALLOW_ELLIPSIS=1 lets `…` stand for left-out code, as in the spec examples.
    LexOptions {
        allow_ellipsis: std::env::var_os("PPL_ALLOW_ELLIPSIS").is_some(),
    }
}

/// Prints the messages; true when one of them is an error.
pub(crate) fn report(diags: &[Diagnostic], map: &SourceMap) -> bool {
    for d in diags {
        eprint!("{}", d.render(map));
    }
    ppl_syntax::diag::has_errors(diags)
}

fn main() -> ExitCode {
    let mut args = vec![];
    for a in std::env::args_os().skip(1) {
        match a.into_string() {
            Ok(a) => args.push(a),
            Err(a) => {
                eprintln!("pplc: the argument {:?} is not valid UTF-8", a);
                return ExitCode::from(2);
            }
        }
    }
    // Checking and C generation recurse over the syntax tree.
    project::with_stack(|| command(&args))
}

fn command(args: &[String]) -> ExitCode {
    let (config, args) = match dsl::Config::take(args) {
        Ok(x) => x,
        Err(e) => {
            eprintln!("pplc: {}", e);
            return usage();
        }
    };
    let Some(cmd) = args.first() else {
        return usage();
    };
    let rest = &args[1..];
    let checks = [
        "-c", "build", "run", "test", "lsp", "c", "check", "decls", "bodies", "names",
    ];
    if config.given && !checks.contains(&cmd.as_str()) {
        eprintln!("pplc: `{}` does not use DSL plugins", cmd);
        return usage();
    }
    match cmd.as_str() {
        "--help" | "-h" | "help" => {
            print!("{}", usage_text());
            ExitCode::SUCCESS
        }
        "--version" | "-V" => {
            println!("pplc {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        "-c" => project_build(rest, config),
        "build" => {
            let Some((file, opts)) = rest.split_first() else {
                return usage();
            };
            let Some(opts) = Options::parse(opts) else {
                return usage();
            };
            let start = PathBuf::from(file);
            let root = folder_of(&start);
            let host = dsl::Host::new(config, &root, false);
            if !opts.lib.is_empty() {
                let stem = start.file_stem().unwrap_or_default().to_string_lossy();
                let files = opts.lib_files(&root, &stem);
                return build::build(
                    &root,
                    &start,
                    Scope::Script,
                    &opts,
                    host,
                    Target::Library(&files),
                );
            }
            let out = opts.out.clone().unwrap_or_else(|| start.with_extension(""));
            build::build(&root, &start, Scope::Script, &opts, host, Target::Program(&out))
        }
        "run" => {
            let Some((file, prog_args)) = rest.split_first() else {
                return usage();
            };
            let start = PathBuf::from(file);
            let root = folder_of(&start);
            let host = dsl::Host::new(config, &root, false);
            build::run(&root, &start, prog_args, host)
        }
        "test" => test::main(rest, config),
        "lsp" => lsp::main(rest, config),
        "fmt" => fmt::main(rest),
        "new" => edition::new_project(rest),
        "init" => edition::init(rest),
        "fix" => edition::fix(rest),
        "c" | "check" => {
            let [file] = rest else {
                return usage();
            };
            let start = PathBuf::from(file);
            let jobs = project::default_jobs();
            let root = folder_of(&start);
            let host = dsl::Host::new(config, &root, false);
            let Some((loaded, program)) =
                build::front(&root, &start, Scope::Script, jobs, host)
            else {
                return ExitCode::from(1);
            };
            if cmd == "c" {
                print!("{}", ppl_codegen_c::generate(&program, &loaded.map));
            }
            ExitCode::SUCCESS
        }
        "tokens" => tokens::main(rest),
        "ast" => ast::main(rest),
        "decls" => decls::main(rest, config),
        "bodies" => decls::bodies(rest, config),
        "names" => decls::names(rest, config),
        "lex" | "parse" | "tree" => {
            let [path] = rest else {
                return usage();
            };
            debug_command(cmd, path)
        }
        _ => usage(),
    }
}

/// The folder a start file is in; `.` for a bare file name.
pub(crate) fn folder_of(file: &Path) -> PathBuf {
    match file.parent() {
        Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
        _ => PathBuf::from("."),
    }
}

/// A project folder or `project.ini`, and what project.ini says.
pub(crate) struct ProjectPlace {
    pub root: PathBuf,
    pub ini_start: Option<PathBuf>,
    pub name: Option<String>,
    /// The plugins, with what the command line said about them.
    pub dsl: dsl::Config,
}

pub(crate) fn project_place(arg: &Path, config: &dsl::Config) -> Result<ProjectPlace, String> {
    let (root, ini) = if arg.is_dir() {
        let ini = arg.join("project.ini");
        (arg.to_path_buf(), ini.is_file().then_some(ini))
    } else if arg.file_name().is_some_and(|n| n == "project.ini") {
        if !arg.is_file() {
            return Err(format!("cannot read {}", arg.display()));
        }
        (folder_of(arg), Some(arg.to_path_buf()))
    } else {
        return Err(format!(
            "{} is neither a project folder nor a project.ini",
            arg.display()
        ));
    };
    let mut place = ProjectPlace {
        root: root.clone(),
        ini_start: None,
        name: None,
        dsl: config.clone(),
    };
    if let Some(ini) = ini {
        let path = ini;
        let ini = project::read_ini(&path)?;
        if ini.language.is_none() {
            eprintln!("{}", edition::missing(&path));
        }
        place.ini_start = ini.start.map(|s| root.join(s));
        place.name = ini.name;
        place.dsl = config.over(&ini.dsl);
    }
    Ok(place)
}

/// `pplc -c <start> <dir or ini>` and `pplc -c <dir or ini>`.
fn project_build(rest: &[String], config: dsl::Config) -> ExitCode {
    let (start_arg, place_arg, opts) = match rest {
        [a, b, opts @ ..] if a.ends_with(".ppl") && !b.starts_with('-') => {
            (Some(PathBuf::from(a)), PathBuf::from(b), opts)
        }
        [a, opts @ ..] if !a.starts_with('-') => (None, PathBuf::from(a), opts),
        _ => return usage(),
    };
    let Some(opts) = Options::parse(opts) else {
        return usage();
    };
    let place = match project_place(&place_arg, &config) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("pplc: {}", e);
            return ExitCode::from(1);
        }
    };
    // The start file on the command line wins over project.ini's; a
    // relative one is taken from the current folder, as a shell would.
    let start = match start_arg.or(place.ini_start.clone()) {
        Some(s) => s,
        None => {
            eprintln!(
                "pplc: no start file: give one, as in `pplc -c main.ppl {}`, or set `start` under `[project]` in project.ini",
                place_arg.display()
            );
            return ExitCode::from(1);
        }
    };
    if !start.is_file() {
        eprintln!("pplc: cannot read the start file {}", start.display());
        return ExitCode::from(1);
    }
    let host = dsl::Host::new(place.dsl.clone(), &place.root, false);
    if !opts.lib.is_empty() {
        let name = match &place.name {
            Some(n) => n.clone(),
            None => start
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| "program".into()),
        };
        let files = opts.lib_files(&place.root, &name);
        return build::build(
            &place.root,
            &start,
            Scope::Project,
            &opts,
            host,
            Target::Library(&files),
        );
    }
    let out = opts.out.clone().unwrap_or_else(|| match &place.name {
        Some(n) => place.root.join(n),
        None => start.with_extension(""),
    });
    build::build(
        &place.root,
        &start,
        Scope::Project,
        &opts,
        host,
        Target::Program(&out),
    )
}

fn debug_command(cmd: &str, path: &str) -> ExitCode {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("pplc: cannot read {}: {}", path, e);
            return ExitCode::from(1);
        }
    };
    let mut map = SourceMap::default();
    let file = map.add(path, text.clone());
    let opts = lex_options();
    if cmd == "lex" {
        let lexed = lex(file, &text, opts);
        for t in &lexed.tokens {
            let (l, c) = map.get(file).line_col(t.span.lo);
            println!("{}:{}\t{}", l, c, t.kind);
        }
        return exit_for(report(&lexed.diagnostics, &map));
    }
    let parsed = ppl_syntax::parse_file(file, &text, opts);
    let out = print_file(
        &parsed.file,
        PrintOptions {
            explicit_parens: cmd == "tree",
        },
    );
    print!("{}", out);
    exit_for(report(&parsed.diagnostics, &map))
}

pub(crate) fn exit_for(failed: bool) -> ExitCode {
    if failed {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}
