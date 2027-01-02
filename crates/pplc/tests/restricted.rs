//! Restricted builds (section 15.11): what `--restricted`, `--no-threads`
//! and `--reflect-allow` refuse, and that a program within the rules is
//! built as before.
//!
//! The files are in `tests/restricted`. Each `.txt` file holds the
//! messages that the `.ppl` file of the same name must give.
//!
//! These options are in the compiler written in PPL only, so the tests use
//! that compiler: the one that `PPLC_TEST_BIN` names, or one built from
//! `selfhost/` when that is not set.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::OnceLock;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn data() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/restricted")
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
        let exe = Path::new(env!("CARGO_TARGET_TMPDIR")).join("pplc-ppl-restricted");
        let out = Command::new(env!("CARGO_BIN_EXE_pplc"))
            .args(["-c", ".", "-o"])
            .arg(&exe)
            .current_dir(root().join("selfhost"))
            .output()
            .unwrap();
        assert!(out.status.success(), "building selfhost failed:\n{}", text(&out.stderr));
        exe
    })
}

fn pplc(dir: &Path, args: &[&str]) -> Output {
    Command::new(compiler()).args(args).current_dir(dir).output().unwrap()
}

fn work_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("pplc-restricted-{}-{}", name, std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Copies a folder of the test data into a new folder of its own.
fn copy_of(name: &str, to: &str) -> PathBuf {
    fn copy(from: &Path, to: &Path) {
        std::fs::create_dir_all(to).unwrap();
        for entry in std::fs::read_dir(from).unwrap() {
            let entry = entry.unwrap();
            let target = to.join(entry.file_name());
            if entry.file_type().unwrap().is_dir() {
                copy(&entry.path(), &target);
            } else {
                std::fs::copy(entry.path(), &target).unwrap();
            }
        }
    }
    let dir = work_dir(to);
    copy(&data().join(name), &dir);
    dir
}

/// The messages of a failed check must be those of the `.txt` file.
fn told(out: &Output, name: &str) {
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    let got = text(&out.stderr);
    let want = std::fs::read_to_string(data().join(name)).unwrap();
    assert!(got == want, "--- want\n{}\n--- got\n{}", want, got);
}

/// Builds the project in `dir` with `args` and runs it: what it prints.
fn built_and_run(dir: &Path, args: &[&str]) -> String {
    let exe = dir.join("built-program");
    let mut all: Vec<&str> = args.to_vec();
    all.extend(["-o", exe.to_str().unwrap()]);
    let built = pplc(dir, &all);
    assert!(built.status.success(), "{:?}\n{}", args, text(&built.stderr));
    let out = Command::new(&exe).output().unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
    text(&out.stdout)
}

#[test]
fn c_and_unmarked_modules_are_refused() {
    told(&pplc(&data(), &["check", "refused.ppl", "--restricted"]), "refused.txt");
    // Without the option the same file is a program like any other.
    let plain = pplc(&data(), &["check", "refused.ppl"]);
    assert!(plain.status.success(), "{}", text(&plain.stderr));
}

#[test]
fn a_site_librarys_entry_points_are_refused() {
    told(&pplc(&data(), &["check", "entry.ppl", "--restricted"]), "entry.txt");
}

#[test]
fn listening_is_refused() {
    told(&pplc(&data(), &["check", "listening.ppl", "--restricted"]), "listening.txt");
    let plain = pplc(&data(), &["check", "listening.ppl"]);
    assert!(plain.status.success(), "{}", text(&plain.stderr));
}

#[test]
fn threads_are_refused() {
    told(&pplc(&data(), &["check", "threads.ppl", "--no-threads"]), "threads.txt");
    // `--restricted` alone leaves threads to the program.
    let plain = pplc(&data(), &["check", "threads.ppl", "--restricted"]);
    assert!(plain.status.success(), "{}", text(&plain.stderr));
}

#[test]
fn the_mark_is_for_the_standard_library() {
    told(&pplc(&data(), &["check", "marked.ppl"]), "marked.txt");
}

#[test]
fn a_program_within_the_rules_is_built() {
    let dir = work_dir("allowed");
    let exe = dir.join("allowed");
    let built = pplc(
        &data(),
        &["build", "allowed.ppl", "--restricted", "--no-threads", "-o", exe.to_str().unwrap()],
    );
    assert!(built.status.success(), "{}", text(&built.stderr));
    let out = Command::new(&exe).output().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(text(&out.stdout), "false\ntrue txt 1\n");
}

#[test]
fn only_plugins_the_host_names_run() {
    let dir = copy_of("site", "plugins");
    // project.ini names a program for `html`, and the command line none.
    let out = pplc(&dir, &["-c", ".", "--restricted"]);
    assert_eq!(out.status.code(), Some(1));
    let said = text(&out.stderr);
    assert!(said.contains("`html` of project.ini is not one of them"), "{}", said);
    // The same project is built without the option, and with a program
    // for `html` on the command line.
    let all = "class admin.users.user\nclass shop.cart.basket\nrecord main.local\nrecord shop.cart.line\n\
               fn admin.users.everyone\nfn shop.cart.total\nshop.cart.basket 0 root 1\n";
    assert_eq!(built_and_run(&dir, &["-c", "."]), all);
    assert_eq!(built_and_run(&dir, &["-dsl:html", "/bin/true", "-c", ".", "--restricted"]), all);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn files_that_are_not_ppl_are_refused() {
    // The project has `public/demo.c`, which is a static file of the site
    // and is not looked at.
    let dir = copy_of("site", "files");
    std::fs::create_dir(dir.join("native")).unwrap();
    std::fs::write(dir.join("native/glue.c"), "int g;\n").unwrap();
    std::fs::write(dir.join("libfast.so.1"), "").unwrap();
    let out = pplc(&dir, &["-dsl:html", "/bin/true", "-c", ".", "--restricted"]);
    assert_eq!(out.status.code(), Some(1));
    let said = text(&out.stderr);
    assert!(said.contains("the project holds libfast.so.1 and 1 more"), "{}", said);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn reflection_lists_the_allowed_namespaces() {
    let dir = copy_of("site", "reflect");
    let got = built_and_run(&dir, &["-c", ".", "--reflect-allow", "shop.*"]);
    assert_eq!(
        got,
        "class shop.cart.basket\nrecord shop.cart.line\nfn shop.cart.total\nshop.cart.basket 0 root 1\n"
    );
    let got = built_and_run(&dir, &["-c", ".", "--reflect-allow=shop.cart", "--reflect-allow", "main"]);
    assert_eq!(
        got,
        "class shop.cart.basket\nrecord main.local\nrecord shop.cart.line\nfn shop.cart.total\nshop.cart.basket 0 root 1\n"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_type_outside_them_is_told_at_the_build() {
    let dir = copy_of("outside", "outside");
    told(&pplc(&dir, &["-c", ".", "--reflect-allow", "shop.*", "-o", "built-program"]), "outside.txt");
    assert_eq!(built_and_run(&dir, &["-c", ".", "--reflect-allow", "admin.*"]), "admin.users.user\n");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_pattern_that_is_no_namespace_is_refused() {
    let out = pplc(&data(), &["check", "allowed.ppl", "--reflect-allow", "Shop..x"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(
        text(&out.stderr).contains("`--reflect-allow` needs a namespace, as in `shop.*`, not `Shop..x`"),
        "{}",
        text(&out.stderr)
    );
}
