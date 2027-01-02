//! The `html` DSL (section 14.17): `plugins/html.ppl` and `std.html`.
//!
//! - `tests/html/dom.ppl`, `string.ppl` and `same.ppl` run with each memory
//!   manager and must print their `.out` file;
//! - `tests/html/js.ppl` prints JavaScript, which node runs with
//!   `document.js`, a small stand-in for a page; without node on this
//!   machine that part is skipped, with a note;
//! - `tests/html/errors.ppl` must give the messages in `errors.txt`;
//! - the project in `examples/html` must build and run.
//!
//! The plugin needs the compiler written in PPL: it uses the one that
//! `PPLC_TEST_BIN` names, and builds it from `selfhost/` when that is not
//! set.

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::OnceLock;

/// The memory managers (section 12.7).
const MANAGERS: [&str; 3] = ["rc", "check", "tiered"];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn data() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/html")
}

fn work_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("pplc-html-{}-{}", name, std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

/// The compiler written in PPL.
fn compiler() -> &'static Path {
    static EXE: OnceLock<PathBuf> = OnceLock::new();
    EXE.get_or_init(|| {
        if let Ok(exe) = std::env::var("PPLC_TEST_BIN") {
            return exe.into();
        }
        let exe = Path::new(env!("CARGO_TARGET_TMPDIR")).join("pplc-ppl-html");
        let out = Command::new(env!("CARGO_BIN_EXE_pplc"))
            .args(["-c", ".", "-o"])
            .arg(&exe)
            .current_dir(root().join("selfhost"))
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "building selfhost failed:\n{}",
            text(&out.stderr)
        );
        exe
    })
}

/// The plugin, built once.
fn plugin() -> &'static str {
    static BUILT: OnceLock<String> = OnceLock::new();
    BUILT.get_or_init(|| {
        let exe = Path::new(env!("CARGO_TARGET_TMPDIR")).join("html-plugin");
        let out = Command::new(compiler())
            .args(["build", "html.ppl", "-o"])
            .arg(&exe)
            .current_dir(root().join("plugins"))
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", text(&out.stderr));
        exe.display().to_string()
    })
}

fn pplc(dir: &Path, args: &[&str]) -> Output {
    Command::new(compiler())
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap()
}

/// Builds a test program with a memory manager and runs it: what it
/// printed. Nothing may stay in memory at its end.
fn run(name: &str, memory: &str) -> String {
    let work = work_dir(&format!("{}-{}", name, memory));
    let exe = work.join(name);
    let built = pplc(
        &data(),
        &[
            "build",
            &format!("{}.ppl", name),
            "-dsl:html",
            plugin(),
            &format!("--memory={}", memory),
            "-o",
            exe.to_str().unwrap(),
        ],
    );
    assert!(built.status.success(), "{} with {}:\n{}", name, memory, text(&built.stderr));
    let out = Command::new(&exe).env("PPL_LEAKCHECK", "1").output().unwrap();
    let _ = std::fs::remove_dir_all(&work);
    let err = text(&out.stderr);
    assert!(out.status.success(), "{} with {}: {}\n{}", name, memory, out.status, err);
    assert!(err.contains("ppl leak check: 0 live"), "{} with {}:\n{}", name, memory, err);
    text(&out.stdout)
}

fn expected(name: &str) -> String {
    std::fs::read_to_string(data().join(name)).unwrap()
}

fn same_with_each_manager(name: &str) {
    for memory in MANAGERS {
        let got = run(name, memory);
        let want = expected(&format!("{}.out", name));
        assert!(got == want, "{} with {}\n--- want\n{}\n--- got\n{}", name, memory, want, got);
    }
}

#[test]
fn dom_mode() {
    same_with_each_manager("dom");
}

#[test]
fn string_mode() {
    same_with_each_manager("string");
}

/// Classes that extend `html.custom_element`, shown by their name in other blocks.
#[test]
fn elements_of_the_program() {
    same_with_each_manager("own");
    for name in ["own_errors", "own_misuse"] {
        let out = pplc(&data(), &["check", "-dsl:html", plugin(), &format!("{}.ppl", name)]);
        assert_eq!(out.status.code(), Some(1));
        let got = text(&out.stderr);
        let want = expected(&format!("{}.txt", name));
        assert!(got == want, "--- want\n{}\n--- got\n{}", want, got);
    }
}

#[test]
fn dom_and_string_mode_agree() {
    same_with_each_manager("same");
}

#[test]
fn js_modes() {
    let js = run("js", "rc");
    assert!(js.contains("customElements.define(\"product-card\""), "{}", js);
    let node = Command::new("node")
        .arg("-")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    let Ok(mut node) = node else {
        eprintln!("js_modes: node is not installed; the JavaScript was not run");
        return;
    };
    let all = expected("document.js") + &js;
    let mut stdin = node.stdin.take().unwrap();
    let writer = std::thread::spawn(move || {
        use std::io::Write;
        let _ = stdin.write_all(all.as_bytes());
    });
    let out = node.wait_with_output().unwrap();
    writer.join().unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
    let got = text(&out.stdout);
    let want = expected("js.out");
    assert!(got == want, "--- want\n{}\n--- got\n{}", want, got);
}

/// A `{name}` that a variable answers has a value; one without is told, so a typing mistake shows.
#[test]
fn values_without_a_variable_are_told() {
    let d = work_dir("unset");
    std::fs::write(d.join("main.ppl"), "fn a(string title): string {\n    auto out = <:html <p>{title}</p> :>;\n    return out.to_string();\n}\n\nfn b(string title): string {\n    auto out = <:html <p>{titel}</p> :>;\n    return out.to_string() + title;\n}\n\necho a(\"1\"), b(\"2\"), \"\\n\";\n").unwrap();
    let out = pplc(&d, &["check", "main.ppl", "-dsl:html", plugin()]);
    let said = text(&out.stdout) + &text(&out.stderr);
    assert!(said.contains("nothing in the program sets `titel`"), "{said}");
    assert!(!said.contains("sets `title`"), "{said}");
}

#[test]
fn mistakes_are_told_at_their_place() {
    let out = pplc(&data(), &["check", "-dsl:html", plugin(), "errors.ppl"]);
    assert_eq!(out.status.code(), Some(1));
    let got = text(&out.stderr);
    let want = expected("errors.txt");
    assert!(got == want, "--- want\n{}\n--- got\n{}", want, got);
}

#[test]
fn the_example_project() {
    let dir = work_dir("example");
    let source = root().join("examples/html");
    for f in ["project.ini", "main.ppl"] {
        std::fs::copy(source.join(f), dir.join(f)).unwrap();
    }
    std::fs::create_dir(dir.join("plugins")).unwrap();
    std::fs::copy(plugin(), dir.join("plugins/html")).unwrap();
    let built = pplc(&dir, &["-c", "."]);
    assert!(built.status.success(), "{}", text(&built.stderr));
    let out = Command::new(dir.join("shop_page")).output().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let got = text(&out.stdout);
    for part in [
        "<h1>Ada's shop</h1>",
        "<tr id=\"p2\">",
        "<td>Notebook &lt;A5&gt;</td><td>4.0</td>",
        "<td><i>last one</i></td>",
        "<form action=\"/order/2\" method=\"post\">",
        "<p class=\"error\">Only 1 left</p>",
        "<input name=\"count\" type=\"number\" value=\"1\">",
        "<button>Order for 4.0</button>",
    ] {
        assert!(got.contains(part), "no {:?} in:\n{}", part, got);
    }
    assert!(!got.contains("Nothing for sale"), "{}", got);
}
