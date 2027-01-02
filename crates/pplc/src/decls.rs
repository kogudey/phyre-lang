//! `pplc decls <file.ppl>`: what the checker's first two passes find, in
//! a plain form that the self-hosted checker prints too, so the two can
//! be compared line by line.

use crate::dsl::{Config, Host};
use crate::project::{self, Scope};
use crate::tokens::quote;
use ppl_syntax::diag::{Diagnostic, Severity};
use ppl_syntax::span::SourceMap;
use std::path::PathBuf;
use std::process::ExitCode;

fn diag_lines(out: &mut String, diags: &[Diagnostic], map: &SourceMap) {
    for d in diags {
        let sev = match d.severity {
            Severity::Error => "error",
            Severity::Warning => "warning",
        };
        let mut l = format!("{} ", sev);
        quote(&mut l, &map.get(d.span.file).name);
        l.push_str(&format!(" {} {} ", d.span.lo, d.span.hi));
        quote(&mut l, &d.message);
        out.push_str(&l);
        out.push('\n');
        for n in &d.notes {
            let mut l = String::from("  note ");
            quote(&mut l, n);
            out.push_str(&l);
            out.push('\n');
        }
    }
}

pub fn main(rest: &[String], config: Config) -> ExitCode {
    run(rest, config, ppl_sema::decls)
}

/// `pplc bodies <file.ppl>`: the same, then pass 3.
pub fn bodies(rest: &[String], config: Config) -> ExitCode {
    run(rest, config, ppl_sema::bodies)
}

/// `pplc names <file.ppl>`: the name index that `pplc lsp` uses.
pub fn names(rest: &[String], config: Config) -> ExitCode {
    run(rest, config, ppl_sema::names)
}

type Dump = for<'a> fn(&[ppl_sema::Module<'a>], usize, &'a SourceMap) -> (String, Vec<Diagnostic>);

fn run(rest: &[String], config: Config, dump: Dump) -> ExitCode {
    let [file] = rest else {
        return crate::usage();
    };
    let start = PathBuf::from(file);
    let root = crate::folder_of(&start);
    let loaded = match project::load(
        &root,
        Some(&start),
        Scope::Script,
        1,
        crate::lex_options(),
        &mut Host::new(config, &root, false),
    ) {
        Ok(l) => l,
        Err(errors) => {
            let mut out = String::new();
            for e in errors {
                out.push_str("load ");
                quote(&mut out, &e);
                out.push('\n');
            }
            print!("{}", out);
            return ExitCode::from(1);
        }
    };
    let mut out = String::new();
    for f in &loaded.files {
        out.push_str("file ");
        quote(&mut out, &loaded.map.get(f.id).name);
        out.push_str(&format!(" {}\n", f.module));
    }
    if !loaded.diags.is_empty() {
        diag_lines(&mut out, &loaded.diags, &loaded.map);
        print!("{}", out);
        return ExitCode::from(1);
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
    let (text, diags) = dump(&mods, 0, &loaded.map);
    let diags = loaded.with_dsl(diags);
    out.push_str(&text);
    diag_lines(&mut out, &diags, &loaded.map);
    print!("{}", out);
    if ppl_syntax::diag::has_errors(&diags) {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}
