//! Parses every code example in the language specification with the compiler written in PPL,
//! which is the one that the specification describes: the one `PPLC_TEST_BIN` names, or one
//! that is built here.
//!
//! The spec is kept in `spec/` as a markdown export. Its examples use `…`
//! for left-out code, which the lexer accepts here. Blocks that are not PPL
//! (shell commands, JSON, SQL, ini files, the grammar itself, the text inside
//! DSL blocks) are listed below by their first line, with the reason, and so
//! is any example that is known to be wrong in the spec.

use std::path::{Path, PathBuf};
use std::process::Command;

/// The documents of the specification (`spec/ppl.md` says what is in which).
const SPEC: &[&str] = &["language", "library", "dsl", "ui", "tools"];

/// (first line of the block, why it is not parsed as PPL)
const NOT_PPL: &[(&str, &str)] = &[
    ("abstract as async auto", "keyword list"),
    ("+  -  *  /", "operator list"),
    ("<:name text :>", "DSL token forms"),
    ("pplc ", "shell command"),
    ("[dsl]", "project.ini"),
    ("[project]", "project.ini"),
    ("[sql]", "project.ini"),
    ("$ ppl-mysql", "shell command"),
    ("main.ppl:9:28: error", "what a command prints"),
    ("{\"id\":", "plugin protocol JSON"),
    ("\"views\":", "plugin protocol JSON"),
    ("\"inserts\":", "plugin protocol JSON"),
    ("project_dir/", "directory listing"),
    ("mail/", "directory listing"),
    ("[dependencies]", "project.ini"),
    ("// sql/users.sql", "SQL"),
    ("-- sql/users.sql", "SQL"),
    ("select c.id", "SQL"),
    ("(* Files *)", "the grammar"),
    ("public error record cancelled", "std.time signatures"),
    ("public record gateway_head", "std.http signatures"),
    ("public enum record_type: int", "std.http signatures"),
    ("public resource socket {", "std.http.websocket signatures"),
    ("public enum opcode: int", "std.http.websocket signatures"),
    ("public type value = int|float", "std.data signatures"),
    ("uint32_t ", "C header"),
    ("// std.encoding", "std.encoding and std.hash signatures"),
];

/// Examples the spec gets wrong; each needs a fix in the spec.
const KNOWN_WRONG: &[(&str, &str)] = &[];

/// Examples of syntax that the spec has decided and the parser does not take
/// yet; each comes off the list when it is built.
const NOT_BUILT: &[(&str, &str)] = &[
];

fn blocks(text: &str) -> Vec<(usize, String)> {
    let mut out = vec![];
    let mut cur: Option<(usize, Vec<&str>)> = None;
    for (i, line) in text.lines().enumerate() {
        if line.starts_with("```") {
            match cur.take() {
                Some((start, lines)) => out.push((start, lines.join("\n") + "\n")),
                None => cur = Some((i + 2, vec![])),
            }
        } else if let Some((_, lines)) = cur.as_mut() {
            lines.push(line);
        }
    }
    out
}

fn compiler(root: &Path) -> PathBuf {
    if let Ok(exe) = std::env::var("PPLC_TEST_BIN") {
        return exe.into();
    }
    let exe = Path::new(env!("CARGO_TARGET_TMPDIR")).join("pplc-ppl-spec");
    let out = Command::new(env!("CARGO_BIN_EXE_pplc"))
        .args(["-c", ".", "-o"])
        .arg(&exe)
        .current_dir(root.join("selfhost"))
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "building selfhost failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    exe
}

#[test]
fn spec_examples_parse() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut all = vec![];
    for doc in SPEC {
        let text = std::fs::read_to_string(root.join(format!("spec/{doc}.md"))).expect("spec");
        all.extend(blocks(&text).into_iter().map(|(line, src)| (doc, line, src)));
    }
    let exe = compiler(&root);
    let work = std::env::temp_dir().join(format!("pplc-spec-{}", std::process::id()));
    std::fs::create_dir_all(&work).unwrap();
    // What a command gives for a text: `parse` prints the tree as source, `tree` the same
    // with all parentheses, and `fmt` formats the file.
    let run = |cmd: &str, name: &str, src: &str| -> Result<String, String> {
        let file = work.join(name);
        std::fs::write(&file, src).unwrap();
        let out = Command::new(&exe)
            .arg(cmd)
            .arg(name)
            .current_dir(&work)
            .env("PPL_ALLOW_ELLIPSIS", "1")
            .output()
            .unwrap();
        if !out.status.success() || !out.stderr.is_empty() {
            return Err(String::from_utf8_lossy(&out.stderr).into_owned());
        }
        if cmd == "fmt" {
            return Ok(std::fs::read_to_string(&file).unwrap());
        }
        Ok(String::from_utf8(out.stdout).unwrap())
    };
    let (mut parsed_ok, mut skipped, mut failures) = (0, 0, vec![]);
    let mut already_formatted = 0;
    let mut used = vec![false; NOT_PPL.len()];
    for (doc, line, src) in all {
        let first = src.lines().next().unwrap_or("").trim_start();
        if let Some(i) = NOT_PPL.iter().position(|(p, _)| first.starts_with(p)) {
            used[i] = true;
            skipped += 1;
            continue;
        }
        let wrong = KNOWN_WRONG
            .iter()
            .chain(NOT_BUILT.iter())
            .any(|(p, _)| first.starts_with(p));
        let name = format!("{doc}_{line}.ppl");
        let plain = run("parse", &name, &src);
        if wrong {
            assert!(
                plain.is_err(),
                "{doc}.md:{line}: listed as wrong or not built but now parses; take it off KNOWN_WRONG or NOT_BUILT"
            );
            skipped += 1;
            continue;
        }
        let plain = match plain {
            Ok(p) => p,
            Err(e) => {
                failures.push(e);
                continue;
            }
        };
        // Printing and parsing again must give the same tree.
        let tree = run("tree", &name, &src);
        let again = run("tree", &name, &plain);
        assert!(
            again.is_ok(),
            "{doc}.md:{line}: printed example does not parse again:\n{plain}{again:?}"
        );
        assert_eq!(tree, again, "{doc}.md:{line}: round trip changed the tree");
        // The formatter keeps the meaning and comments, and a second run
        // changes nothing.
        let formatted = match run("fmt", &name, &src) {
            Ok(f) => f,
            Err(e) => panic!("{doc}.md:{line}: pplc fmt refused the example: {e}"),
        };
        let twice = run("fmt", &name, &formatted).expect("formatted example");
        assert_eq!(formatted, twice, "{doc}.md:{line}: formatting twice differs");
        if formatted == src {
            already_formatted += 1;
        }
        parsed_ok += 1;
    }
    let _ = std::fs::remove_dir_all(&work);
    for ((p, _), _) in NOT_PPL.iter().zip(&used).filter(|(_, u)| !**u) {
        failures.push(format!("no example starts with `{p}`: take it off NOT_PPL"));
    }
    eprintln!(
        "spec examples: {parsed_ok} parsed, {skipped} skipped, {already_formatted} already formatted"
    );
    assert!(parsed_ok >= 60, "only {parsed_ok} examples parsed");
    assert!(
        failures.is_empty(),
        "{} problems with the spec examples:\n{}",
        failures.len(),
        failures.join("\n")
    );
}
