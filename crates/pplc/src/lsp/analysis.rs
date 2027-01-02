//! Checking a program for the language server: the same steps as
//! `pplc check`, reading open files from the editor and going on past
//! parse errors, so every file gets its messages.

use crate::dsl::{Config, Hosts};
use crate::lex_options;
use crate::project::{self, file_key, Loaded, Scope};
use ppl_sema::hir::Program;
use ppl_syntax::diag::{Diagnostic, Severity};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// A program the server checks as one: a project (a folder with a
/// `project.ini` and every file under it) or a start file and what it imports.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct Unit {
    pub root: PathBuf,
    pub start: Option<PathBuf>,
    pub scope: Scope,
}

/// An open file: what the editor has, which may not be saved.
#[derive(Clone)]
pub struct Doc {
    pub uri: String,
    pub text: String,
    pub version: i64,
}

/// The result of checking a unit.
pub struct Analysis {
    pub unit: Unit,
    /// `None` when the files could not be read; `errors` says why.
    pub loaded: Option<Loaded>,
    pub program: Option<Program>,
    /// Parse and type errors, with parse errors first. A file with parse
    /// errors keeps only those, since later errors there are mostly echoes.
    pub diags: Vec<Diagnostic>,
    /// Errors without a place in a file, such as an unreadable folder.
    pub errors: Vec<String>,
    /// The files this took from the editor.
    pub open: HashSet<PathBuf>,
    /// When each file this read from the disk was changed last, and its
    /// size; `None` if that is too recent to tell a later change by.
    pub stamps: HashMap<PathBuf, Option<(SystemTime, u64)>>,
}

fn stamp(path: &Path) -> Option<(SystemTime, u64)> {
    let m = std::fs::metadata(path).ok()?;
    Some((m.modified().ok()?, m.len()))
}

impl Analysis {
    /// The file id of a path in this analysis.
    pub fn file_of(&self, key: &Path) -> Option<ppl_syntax::span::FileId> {
        let loaded = self.loaded.as_ref()?;
        loaded
            .paths
            .iter()
            .position(|p| file_key(p) == key)
            .map(|i| ppl_syntax::span::FileId(i as u32))
    }

    /// Whether a file is a module of the standard library, which is inside
    /// the compiler and not on disk.
    pub fn is_std(&self, file: ppl_syntax::span::FileId) -> bool {
        self.loaded.as_ref().is_some_and(|l| {
            l.files
                .iter()
                .any(|f| f.id == file && f.module.starts_with("std."))
        })
    }

    /// Every file this read, as keys.
    pub fn keys(&self) -> Vec<PathBuf> {
        match &self.loaded {
            Some(l) => l.paths.iter().map(|p| file_key(p)).collect(),
            None => vec![],
        }
    }

    /// True when it was made from the file's current text.
    pub fn fresh_for(&self, key: &Path, docs: &HashMap<PathBuf, Doc>) -> bool {
        match docs.get(key) {
            Some(d) => {
                self.open.contains(key)
                    && self.file_of(key).is_some_and(|f| {
                        self.loaded.as_ref().unwrap().map.get(f).text == d.text
                    })
            }
            None => match self.stamps.get(key) {
                Some(s) => s.is_some() && *s == stamp(key),
                None => !self.open.contains(key),
            },
        }
    }
}

/// The folder holding `project.ini` above a file, if there is one.
fn project_root(path: &Path) -> Option<PathBuf> {
    let mut dir = path.parent();
    while let Some(d) = dir {
        if d.join("project.ini").is_file() {
            return Some(d.to_path_buf());
        }
        dir = d.parent();
    }
    None
}

/// The unit a file belongs to. A file under a project folder belongs to
/// the project; any other file is a start file, unless a start file the
/// server already checks imports it. Also gives an error in project.ini.
pub fn unit_of(
    path: &Path,
    known: &[Unit],
    files_of: impl Fn(&Unit) -> Vec<PathBuf>,
) -> (Unit, Option<String>) {
    if let Some(root) = project_root(path) {
        match project::read_ini(&root.join("project.ini")) {
            Ok(ini) => {
                return (
                    Unit {
                        start: ini.start.map(|s| root.join(s)),
                        root,
                        scope: Scope::Project,
                    },
                    None,
                )
            }
            Err(e) => {
                let unit = script_unit(path);
                return (unit, Some(e));
            }
        }
    }
    let key = file_key(path);
    for u in known {
        if u.scope == Scope::Script && files_of(u).contains(&key) {
            return (u.clone(), None);
        }
    }
    (script_unit(path), None)
}

fn script_unit(path: &Path) -> Unit {
    Unit {
        root: crate::folder_of(path),
        start: Some(path.to_path_buf()),
        scope: Scope::Script,
    }
}

fn panic_text(p: &(dyn std::any::Any + Send)) -> String {
    if let Some(s) = p.downcast_ref::<&str>() {
        s.to_string()
    } else if let Some(s) = p.downcast_ref::<String>() {
        s.clone()
    } else {
        "unknown".into()
    }
}

/// Reads, parses and checks a unit, taking open files from `docs`.
pub fn analyze(unit: &Unit, docs: &HashMap<PathBuf, Doc>, hosts: &Hosts) -> Analysis {
    let overlay: HashMap<PathBuf, String> = docs
        .iter()
        .map(|(k, d)| (k.clone(), d.text.clone()))
        .collect();
    let mut a = Analysis {
        unit: unit.clone(),
        loaded: None,
        program: None,
        diags: vec![],
        errors: vec![],
        open: HashSet::new(),
        stamps: HashMap::new(),
    };
    // Disks keep times in steps; a file changed within this long before
    // the check may change again without its time showing it.
    let settled = SystemTime::now() - Duration::from_millis(50);
    let jobs = project::default_jobs();
    let ini = match unit.scope {
        // One with an error in it makes no unit, see `unit_of`.
        Scope::Project => project::read_ini(&unit.root.join("project.ini"))
            .map(|i| i.dsl)
            .unwrap_or_default(),
        Scope::Script => Config::default(),
    };
    let loaded = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        hosts.with(&unit.root, &ini, |host| {
            project::load_with(
                &unit.root,
                unit.start.as_deref(),
                unit.scope,
                jobs,
                lex_options(),
                host,
                &overlay,
            )
        })
    }));
    let loaded = match loaded {
        Ok(Ok(l)) => l,
        Ok(Err(errors)) => {
            a.errors = errors;
            return a;
        }
        Err(p) => {
            a.errors = vec![format!(
                "the compiler stopped while reading the files: {}",
                panic_text(&*p)
            )];
            return a;
        }
    };
    let std: HashSet<u32> = loaded
        .files
        .iter()
        .filter(|f| f.module.starts_with("std."))
        .map(|f| f.id.0)
        .collect();
    for (i, p) in loaded.paths.iter().enumerate() {
        if std.contains(&(i as u32)) {
            continue;
        }
        let k = file_key(p);
        if docs.contains_key(&k) {
            a.open.insert(k);
        } else {
            let s = stamp(&k).filter(|(t, _)| *t < settled);
            a.stamps.insert(k, s);
        }
    }
    let checked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mods: Vec<ppl_sema::Module> = loaded
            .files
            .iter()
            .map(|f| ppl_sema::Module {
                name: f.module.clone(),
                file: &f.ast,
                id: f.id,
            })
            .collect();
        // The start file is first when there is one.
        let start = unit
            .start
            .as_ref()
            .filter(|_| !loaded.files.is_empty())
            .map(|_| 0);
        ppl_sema::check_tests(&mods, start, &loaded.map)
    }));
    let broken: HashSet<_> = loaded
        .diags
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .map(|d| d.span.file)
        .collect();
    a.diags = loaded.diags.clone();
    match checked {
        Ok((program, diags)) => {
            let diags = loaded.with_dsl(diags);
            a.diags
                .extend(diags.into_iter().filter(|d| !broken.contains(&d.span.file)));
            a.program = Some(program);
        }
        Err(p) => a.errors.push(format!(
            "the type checker stopped on an internal error: {}",
            panic_text(&*p)
        )),
    }
    a.loaded = Some(loaded);
    a
}
