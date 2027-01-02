//! Editions (section 1.4): `language` in `project.ini`, and `pplc new`,
//! `pplc init` and `pplc fix --edition`, which write it.

use crate::project::plain_name;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

/// The editions this compiler knows, oldest first.
pub const EDITIONS: [&str; 1] = ["2027"];

/// The edition a project without `language` is built as.
pub const NEWEST: &str = "2027";

/// The editions, as an error lists them.
pub fn known() -> String {
    EDITIONS.join(", ")
}

/// The error for a `language` value this compiler does not know.
pub fn unknown(value: &str) -> String {
    format!(
        "`{}` is not an edition this compiler knows; it knows {} (section 1.4)",
        value,
        known()
    )
}

/// What a project without `language` is told.
pub fn missing(ini: &Path) -> String {
    format!(
        "pplc: warning: {}: no `language` under `[project]`, so this compiler builds the project as edition {}; add `language = {}` there (section 1.4)",
        ini.display(),
        NEWEST,
        NEWEST
    )
}

fn fail(text: String) -> ExitCode {
    eprintln!("pplc: {}", text);
    ExitCode::from(1)
}

/// The name a project in `dir` gets from the folder, when it can be one.
fn name_of(dir: &Path) -> Option<String> {
    let full = std::path::absolute(dir).ok()?;
    let name = full.file_name()?.to_string_lossy().into_owned();
    plain_name(&name).then_some(name)
}

/// `pplc new <dir>`: a new folder with a `project.ini` and a `main.ppl`.
pub fn new_project(rest: &[String]) -> ExitCode {
    let [dir] = rest else {
        return crate::usage();
    };
    let dir = PathBuf::from(dir);
    if dir.exists() {
        return fail(format!(
            "{} is there already; `pplc new` makes a new folder, and `pplc init` makes a project.ini in the current one",
            dir.display()
        ));
    }
    let Some(name) = name_of(&dir) else {
        return fail(format!(
            "`{}` cannot be a project name; use letters, digits, `_`, `-` and `.`, without `.` at the start or `.ppl` at the end",
            dir.file_name().unwrap_or_default().to_string_lossy()
        ));
    };
    let ini = format!(
        "[project]\nname = {}\nstart = main.ppl\nlanguage = {}\n",
        name, NEWEST
    );
    let main = format!("echo \"Hello from {}!\\n\";\n", name);
    let made = std::fs::create_dir_all(&dir)
        .and_then(|_| std::fs::write(dir.join("project.ini"), ini))
        .and_then(|_| std::fs::write(dir.join("main.ppl"), main));
    if let Err(e) = made {
        return fail(format!("cannot make {}: {}", dir.display(), e));
    }
    println!(
        "made the project `{}` in {}, for edition {}",
        name,
        dir.display(),
        NEWEST
    );
    ExitCode::SUCCESS
}

/// `pplc init`: a `project.ini` in the current folder.
pub fn init(rest: &[String]) -> ExitCode {
    if !rest.is_empty() {
        return crate::usage();
    }
    let here = Path::new(".");
    if here.join("project.ini").exists() {
        return fail(format!(
            "there is a project.ini here already; `pplc fix --edition {}` changes its edition",
            NEWEST
        ));
    }
    let mut ini = String::from("[project]\n");
    if let Some(name) = name_of(here) {
        ini.push_str(&format!("name = {}\n", name));
    }
    if here.join("main.ppl").is_file() {
        ini.push_str("start = main.ppl\n");
    }
    ini.push_str(&format!("language = {}\n", NEWEST));
    if let Err(e) = std::fs::write("project.ini", ini) {
        return fail(format!("cannot write project.ini: {}", e));
    }
    println!("made project.ini, for edition {}", NEWEST);
    ExitCode::SUCCESS
}

/// `pplc fix --edition <year> [<project dir or project.ini>]`: rewrites a
/// project for an edition. With one edition there is no code to rewrite,
/// so only `language` changes.
pub fn fix(rest: &[String]) -> ExitCode {
    let (year, place) = match rest {
        [flag, year] if flag == "--edition" => (year, "."),
        [flag, year, place] if flag == "--edition" => (year, place.as_str()),
        _ => return crate::usage(),
    };
    if !EDITIONS.contains(&year.as_str()) {
        return fail(unknown(year));
    }
    let place = Path::new(place);
    let ini = if place.is_dir() {
        place.join("project.ini")
    } else {
        place.to_path_buf()
    };
    let text = match std::fs::read_to_string(&ini) {
        Ok(t) => t,
        Err(_) => {
            return fail(format!(
                "cannot read {}; `pplc init` makes a project.ini",
                ini.display()
            ))
        }
    };
    let out = with_language(&text, year);
    if let Err(e) = std::fs::write(&ini, out) {
        return fail(format!("cannot write {}: {}", ini.display(), e));
    }
    println!(
        "{} now names edition {}; no code needed a change",
        ini.display(),
        year
    );
    ExitCode::SUCCESS
}

/// The text of a `project.ini` with `language = year` under `[project]`:
/// the line that is there changed, or a new one after the section's
/// header, or a new section first.
pub fn with_language(text: &str, year: &str) -> String {
    let bom = text.starts_with('\u{feff}');
    let body = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut lines: Vec<String> = body.lines().map(String::from).collect();
    let line = format!("language = {}", year);
    let mut section = String::new();
    let mut header = None;
    let mut done = false;
    for (i, l) in lines.iter_mut().enumerate() {
        let t = l.trim();
        if let Some(rest) = t.strip_prefix('[') {
            section = rest.trim_end_matches(']').trim().to_string();
            if section == "project" && header.is_none() {
                header = Some(i);
            }
            continue;
        }
        if section == "project" {
            if let Some((k, _)) = t.split_once('=') {
                if k.trim() == "language" {
                    *l = line.clone();
                    done = true;
                }
            }
        }
    }
    if !done {
        match header {
            Some(h) => lines.insert(h + 1, line),
            None => {
                lines.insert(0, String::new());
                lines.insert(0, line);
                lines.insert(0, "[project]".into());
            }
        }
    }
    let mut out = if bom { "\u{feff}".to_string() } else { String::new() };
    out.push_str(&lines.join("\n"));
    out.push('\n');
    out
}
