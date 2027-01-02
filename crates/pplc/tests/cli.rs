//! The command line's care for the user's files, and its limits.

mod common;

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn work_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("pplc-cli-{}-{}", name, std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn pplc(dir: &Path, args: &[&str]) -> Output {
    Command::new(common::pplc_bin())
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap()
}

/// `pplc` with the processor time that it and the C compiler took, in seconds: unlike
/// the time on the clock, it does not grow when other tests run beside it.
fn pplc_timed(dir: &Path, args: &[&str]) -> (Output, f64) {
    let o = Command::new("sh")
        .args(["-c", "\"$@\"; r=$?; times >&2; exit $r", "sh"])
        .arg(common::pplc_bin())
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    // The last line has the children's: `0m5.120000s 0m0.310000s`.
    let text = String::from_utf8_lossy(&o.stderr).to_string();
    let last = text.lines().last().unwrap().split_whitespace();
    let seconds = last.map(|t| {
        let (m, s) = t.trim_end_matches('s').split_once('m').unwrap();
        m.parse::<f64>().unwrap() * 60.0 + s.parse::<f64>().unwrap()
    });
    let all = seconds.sum();
    (o, all)
}

fn err(o: &Output) -> String {
    common::without_unused(&String::from_utf8_lossy(&o.stderr))
}

const HELLO: &str = "echo \"hi\\n\";\n";

#[test]
fn a_build_never_overwrites_a_source_file() {
    let d = work_dir("source");
    for f in ["prog", "a.ppl", "main.ppl"] {
        std::fs::write(d.join(f), HELLO).unwrap();
    }
    for args in [
        &["build", "prog"][..],
        &["build", "prog", "-o", "./prog"],
        &["build", "a.ppl", "-o", "a.ppl"],
        &["build", "a.ppl", "-o", "new.c"],
    ] {
        let o = pplc(&d, args);
        assert_eq!(o.status.code(), Some(1), "{:?}", args);
        assert!(err(&o).contains("over the source file"), "{}", err(&o));
    }
    // The same through the name in project.ini, and a name that leaves
    // the folder.
    for name in ["main.ppl", "../evil", ""] {
        let ini = format!("[project]\nname = {}\nstart = main.ppl\n", name);
        std::fs::write(d.join("project.ini"), ini).unwrap();
        let o = pplc(&d, &["-c", "."]);
        assert_eq!(o.status.code(), Some(1));
        assert!(err(&o).contains("cannot be a project name"), "{}", err(&o));
    }
    for f in ["prog", "a.ppl", "main.ppl"] {
        assert_eq!(std::fs::read_to_string(d.join(f)).unwrap(), HELLO);
    }
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_bad_output_place_is_named() {
    let d = work_dir("place");
    std::fs::write(d.join("a.ppl"), HELLO).unwrap();
    std::fs::create_dir(d.join("a")).unwrap();
    let o = pplc(&d, &["build", "a.ppl"]);
    assert!(err(&o).contains("which is a folder"), "{}", err(&o));
    let o = pplc(&d, &["build", "a.ppl", "-o", "none/x"]);
    assert!(err(&o).contains("there is no folder none"), "{}", err(&o));
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn emit_c_removes_only_its_own_files() {
    let d = work_dir("emit");
    std::fs::write(d.join("a.ppl"), HELLO).unwrap();
    std::fs::create_dir(d.join("csrc")).unwrap();
    std::fs::write(d.join("csrc/mine.c"), "int important;\n").unwrap();
    let o = pplc(&d, &["build", "a.ppl", "-o", "x", "--emit-c", "csrc"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(err(&o).contains("did not write"), "{}", err(&o));
    assert!(d.join("csrc/mine.c").is_file());
    // A folder it made can be used again, until something else is in it.
    for _ in 0..2 {
        let o = pplc(&d, &["build", "a.ppl", "-o", "x", "--emit-c", "gen"]);
        assert!(o.status.success(), "{}", err(&o));
    }
    std::fs::write(d.join("gen/mine.h"), "\n").unwrap();
    let o = pplc(&d, &["build", "a.ppl", "-o", "x", "--emit-c", "gen"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(d.join("gen/mine.h").is_file() && d.join("gen/a.c").is_file());
    let _ = std::fs::remove_dir_all(&d);
}

/// A method that only reads a collection in a field takes no reference to it,
/// so a write in the same statement does not copy it.
#[test]
fn reading_a_field_takes_no_reference() {
    let d = work_dir("fieldref");
    std::fs::write(
        d.join("a.ppl"),
        "class c {
    public array<float> px = [1.0, 2.0];
    public map<int, int> m = [];
    fn once(int i) {
        discard this.px[i] = (this.px.get(i) ?? 0.0) * 0.5;
        this.m[i] = this.m.get(i, 0) + (this.m.has(i) ? 1 : 2);
        discard this.px[this.px.length - 1] = this.px.contains(1.0) ? 3.0 : 4.0;
    }
}
c x = new c();
x.once(0);
echo x.px.get(0) ?? 0.0, x.m.get(0, 0), \"\\n\";
",
    )
    .unwrap();
    let o = pplc(&d, &["build", "a.ppl", "-o", "x", "--emit-c", "gen"]);
    assert!(o.status.success(), "{}", err(&o));
    let code = std::fs::read_to_string(d.join("gen/a.c")).unwrap();
    let at = code.rfind("_once_b(ppl_obj").expect("the function is there");
    let body = code[at..].split("\n}\n").next().unwrap();
    assert!(body.contains("ppl_vec_own") && !body.contains("_shared("), "{}", body);
    let _ = std::fs::remove_dir_all(&d);
}

#[cfg(unix)]
#[test]
fn links_to_folders_do_not_go_on_for_ever() {
    let d = work_dir("links");
    std::fs::write(d.join("a.ppl"), HELLO).unwrap();
    for l in ["l1", "l2", "l3"] {
        std::os::unix::fs::symlink(".", d.join(l)).unwrap();
    }
    let o = pplc(&d, &["-c", "a.ppl", ".", "-o", "x"]);
    assert!(o.status.success(), "{}", err(&o));
    let o = pplc(&d, &["fmt", "--check"]);
    assert!(o.status.success(), "{}", err(&o));
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn absolute_start_file_with_relative_project() {
    let d = work_dir("absolute");
    std::fs::write(d.join("main.ppl"), HELLO).unwrap();
    let start = d.join("main.ppl");
    let o = pplc(&d, &["-c", start.to_str().unwrap(), ".", "-o", "x"]);
    assert!(o.status.success(), "{}", err(&o));
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn byte_order_marks_are_skipped() {
    let d = work_dir("bom");
    std::fs::write(d.join("main.ppl"), format!("\u{feff}{}", HELLO)).unwrap();
    std::fs::write(
        d.join("project.ini"),
        "\u{feff}[project]\nstart = main.ppl\n",
    )
    .unwrap();
    let o = pplc(&d, &["-c", ".", "-o", "x"]);
    assert!(o.status.success(), "{}", err(&o));
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn deep_programs_give_an_error_not_a_crash() {
    let d = work_dir("deep");
    let check = |src: String| {
        std::fs::write(d.join("a.ppl"), src).unwrap();
        pplc(&d, &["check", "a.ppl"])
    };
    let parens = |n: usize| format!("int x = {}1{};\n", "(".repeat(n), ")".repeat(n));
    let sum = |n: usize| format!("int x = {};\n", vec!["1"; n].join(" + "));
    for ok in [parens(900), sum(5000)] {
        let o = check(ok);
        assert!(o.status.success(), "{}", err(&o));
    }
    for (src, want) in [
        (parens(100_000), "nested more than"),
        ("-".repeat(50_000) + "1;\n", "nested more than"),
        (
            "if (true) {".repeat(20_000) + &"}".repeat(20_000),
            "nested more than",
        ),
        (sum(100_000), "chains more than"),
        (
            format!("echo \"a\"{};\n", ".lower()".repeat(50_000)),
            "chains more than",
        ),
    ] {
        let o = check(src);
        assert_eq!(o.status.code(), Some(1));
        let e = err(&o);
        assert!(e.contains(want) && e.matches("error:").count() == 1, "{}", want);
    }
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_signal_ends_run_as_it_would_end_the_program() {
    let d = work_dir("signal");
    std::fs::write(
        d.join("a.ppl"),
        "unsafe;\nextern c { fn abort(); }\nabort();\n",
    )
    .unwrap();
    let o = pplc(&d, &["run", "a.ppl"]);
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        assert!(o.status.signal() == Some(6) || o.status.code() == Some(134));
    }
    assert!(!o.status.success());
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn test_runner_limits_the_start_and_keeps_output() {
    let d = work_dir("tests");
    std::fs::write(
        d.join("a.ppl"),
        "fn f(): int { int i = 0; while (i < 1) { i = 0; } return 1; }\n\
         static int x = f();\ntest \"t\" { assert(x == 1); }\n",
    )
    .unwrap();
    let o = pplc(&d, &["test", "a.ppl", "--test-timeout", "0.5"]);
    let out = String::from_utf8_lossy(&o.stdout).into_owned();
    assert_eq!(o.status.code(), Some(1));
    assert!(out.contains("statics took longer than 0.5 seconds"), "{}", out);
    std::fs::write(
        d.join("b.ppl"),
        "test \"a\" { echo \"no line break\"; }\n\
         test \"b\" { echo \"seen\\n\"; assert(1 == 2); }\n",
    )
    .unwrap();
    let o = pplc(&d, &["test", "b.ppl"]);
    let out = String::from_utf8_lossy(&o.stdout).into_owned();
    assert!(out.contains("output:\n        seen\n"), "{}", out);
    let o = pplc(&d, &["test", "b.ppl", "--test-timeout", "1e300"]);
    assert_eq!(o.status.code(), Some(2));
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn integer_overflow_panics_in_every_build() {
    let d = work_dir("overflow");
    let src = "int n = 9223372036854775807;\nn += 1;\necho n;\n";
    std::fs::write(d.join("main.ppl"), src).unwrap();
    let ini = |overflow: &str| {
        let text = format!("[project]\nstart = main.ppl\n[build]\noverflow = {}\n", overflow);
        std::fs::write(d.join("project.ini"), text).unwrap();
    };
    // A setting that would have no effect is refused, not ignored.
    ini("wrap");
    let o = pplc(&d, &["-c", ".", "-o", "x"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(err(&o).contains("there is no setting `overflow`"), "{}", err(&o));
    assert!(err(&o).contains("project.ini:4"), "{}", err(&o));
    assert!(!d.join("x").exists());
    std::fs::write(d.join("project.ini"), "[project]\nstart = main.ppl\n").unwrap();
    for kind in ["--debug", "--release"] {
        let o = pplc(&d, &["-c", ".", "-o", "x", kind]);
        assert!(o.status.success(), "{}", err(&o));
        let o = Command::new(d.join("x")).output().unwrap();
        assert_eq!(o.status.code(), Some(101), "{}", kind);
        assert!(o.stdout.is_empty(), "{}", kind);
        assert!(err(&o).contains("integer overflow"), "{}", err(&o));
        std::fs::remove_file(d.join("x")).unwrap();
    }
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn messages_name_the_real_cause() {
    let d = work_dir("causes");
    std::fs::write(d.join("main.ppl"), HELLO).unwrap();
    for (args, want) in [
        (&["-j", "0"][..], "`-j` needs a number above 0, not `0`"),
        (&["-j"], "`-j` needs a number"),
        (&["-o"], "`-o` needs the name of the file to make"),
        (&["--cc"], "`--cc` needs a C compiler"),
    ] {
        let o = pplc(&d, &[&["build", "main.ppl"], args].concat());
        assert_eq!(o.status.code(), Some(2), "{:?}", args);
        assert!(err(&o).contains(want), "{}", err(&o));
    }
    // A C compiler that says nothing is not always Clang without stack.
    let o = pplc(&d, &["build", "main.ppl", "--cc", "false"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(err(&o).contains("without a message"), "{}", err(&o));
    assert!(!err(&o).contains("Clang"), "{}", err(&o));

    // A folder that cannot be written to; root may write to any.
    use std::os::unix::fs::PermissionsExt;
    let ro = d.join("ro");
    std::fs::create_dir(&ro).unwrap();
    std::fs::write(ro.join("main.ppl"), HELLO).unwrap();
    std::fs::set_permissions(&ro, PermissionsExt::from_mode(0o555)).unwrap();
    if std::fs::write(ro.join("probe"), "").is_err() {
        let o = pplc(&d, &["build", "ro/main.ppl"]);
        assert_eq!(o.status.code(), Some(1));
        assert!(err(&o).contains("cannot write the result to ro/main: Permission denied"), "{}", err(&o));
        assert!(!err(&o).contains("bug in pplc"), "{}", err(&o));
    }
    std::fs::set_permissions(&ro, PermissionsExt::from_mode(0o755)).unwrap();
    // Nothing is left behind by the test of the folder.
    let o = pplc(&d, &["build", "main.ppl"]);
    assert!(o.status.success(), "{}", err(&o));
    let mut names: Vec<_> = std::fs::read_dir(&d)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    assert_eq!(names, ["main", "main.ppl", "ro"]);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_full_stack_fails_its_test_only() {
    let d = work_dir("stack");
    let src = "import std.test;\nfn f(int n): int { if (n < 0) { return 0; } return n + f(n + 1) % 7; }\ntest \"deep\" { echo \"seen\"; test.equal(f(1), 2); }\ntest \"next\" { }\n";
    std::fs::write(d.join("a.ppl"), src).unwrap();
    let o = pplc(&d, &["test", "a.ppl"]);
    let out = String::from_utf8_lossy(&o.stdout).into_owned() + &err(&o);
    assert_eq!(o.status.code(), Some(1), "{}", out);
    assert!(out.contains("panic: stack overflow"), "{}", out);
    assert!(out.contains("seen"), "{}", out);
    assert!(out.contains("1 passed, 1 failed"), "{}", out);
    let _ = std::fs::remove_dir_all(&d);
}

/// Editions (section 1.4): `pplc new`, `pplc init` and `pplc fix` write
/// `language`, and a project without it is built as the newest edition,
/// with a warning.
#[test]
fn editions() {
    let d = work_dir("editions");
    let out = |o: &Output| String::from_utf8_lossy(&o.stdout).into_owned();
    let o = pplc(&d, &["new", "hello"]);
    assert!(o.status.success(), "{}", err(&o));
    assert_eq!(out(&o), "made the project `hello` in hello, for edition 2027\n");
    assert_eq!(
        std::fs::read_to_string(d.join("hello/project.ini")).unwrap(),
        "[project]\nname = hello\nstart = main.ppl\nlanguage = 2027\n"
    );
    let o = pplc(&d.join("hello"), &["-c", ".", "-o", "x"]);
    assert!(o.status.success(), "{}", err(&o));
    assert_eq!(err(&o), "");
    let o = pplc(&d, &["new", "hello"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(err(&o).contains("hello is there already"), "{}", err(&o));
    // A kind without a folder, and one that there is not.
    let o = pplc(&d, &["new", "web"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(err(&o).contains("where should the web project go?"), "{}", err(&o));
    let o = pplc(&d, &["new", "phone", "x"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(err(&o).contains("`phone` is no kind of project; there are `console`, `desktop`, `web`"), "{}", err(&o));
    assert!(!d.join("web").exists() && !d.join("x").exists());

    let w = d.join("w");
    std::fs::create_dir_all(&w).unwrap();
    std::fs::write(w.join("main.ppl"), "import std.reflect;\necho reflect.edition(), \"\\n\";\n").unwrap();
    let o = pplc(&w, &["init"]);
    assert!(o.status.success(), "{}", err(&o));
    assert_eq!(
        std::fs::read_to_string(w.join("project.ini")).unwrap(),
        "[project]\nname = w\nstart = main.ppl\nlanguage = 2027\n"
    );
    assert_eq!(pplc(&w, &["init"]).status.code(), Some(1));
    let o = pplc(&w, &["-c", ".", "-o", "x"]);
    assert!(o.status.success(), "{}", err(&o));
    let run = Command::new(w.join("x")).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&run.stdout), "2027\n");

    std::fs::write(w.join("project.ini"), "[project]\nstart = main.ppl\n").unwrap();
    let o = pplc(&w, &["-c", ".", "-o", "x"]);
    assert!(o.status.success(), "{}", err(&o));
    assert_eq!(err(&o), "pplc: warning: ./project.ini: no `language` under `[project]`, so this compiler builds the project as edition 2027; add `language = 2027` there (section 1.4)\n");
    let o = pplc(&w, &["fix", "--edition", "2027"]);
    assert!(o.status.success(), "{}", err(&o));
    assert_eq!(
        std::fs::read_to_string(w.join("project.ini")).unwrap(),
        "[project]\nlanguage = 2027\nstart = main.ppl\n"
    );
    let o = pplc(&w, &["fix", "--edition", "2031"]);
    assert_eq!(o.status.code(), Some(1));
    assert_eq!(err(&o), "pplc: `2031` is not an edition this compiler knows; it knows 2027 (section 1.4)\n");
    std::fs::write(w.join("project.ini"), "[project]\nstart = main.ppl\nlanguage = 2026\n").unwrap();
    let o = pplc(&w, &["-c", ".", "-o", "x"]);
    assert_eq!(o.status.code(), Some(1));
    assert_eq!(err(&o), "pplc: ./project.ini:3: `2026` is not an edition this compiler knows; it knows 2027 (section 1.4)\n");
    let _ = std::fs::remove_dir_all(&d);
}

/// `embed_max` in bytes and with a unit (section 15.5). The units are in the
/// compiler written in PPL only, so without `PPLC_TEST_BIN` this tests
/// nothing.
#[test]
fn embed_max_takes_a_unit() {
    if std::env::var("PPLC_TEST_BIN").is_err() {
        return;
    }
    let d = work_dir("embed-max");
    std::fs::write(d.join("data.bin"), vec![b'x'; 2000]).unwrap();
    std::fs::write(
        d.join("main.ppl"),
        "@embed(\"/data.bin\")\nconst bytes data;\necho data.length;\n",
    )
    .unwrap();
    for (size, want) in [
        ("2000", ""),
        ("2kb", ""),
        ("256mb ; a comment", ""),
        ("1gb", ""),
        ("1999", "more than the 1999 that `embed_max`"),
        ("1kb", "more than the 1024 that `embed_max`"),
        ("-1", "is a number of bytes"),
        ("1tb", "is a number of bytes"),
        ("mb", "is a number of bytes"),
        ("9007199254740992gb", "is a number of bytes"),
    ] {
        let ini = format!(
            "[project]\nname = e\nlanguage = 2027\nstart = main.ppl\n[build]\nembed_max = {}\n",
            size
        );
        std::fs::write(d.join("project.ini"), ini).unwrap();
        let o = pplc(&d, &["-c", "."]);
        assert_eq!(o.status.success(), want.is_empty(), "{}: {}", size, err(&o));
        assert!(err(&o).contains(want), "{}: {}", size, err(&o));
    }
    let _ = std::fs::remove_dir_all(&d);
}

/// `@embed` of files large enough to be linked in as they are (section
/// 13.1): every byte is there, equal data only once, and a folder with a
/// space and a comma in its name is no trouble. With `PPLC_TEST_BIN` the
/// build folder has the data beside the C, not in it.
#[test]
fn large_embedded_files_are_linked_in() {
    let d = work_dir("embed large, too");
    let data: Vec<u8> = (0..300_000u32).map(|i| (i.wrapping_mul(2654435761) >> 13) as u8).collect();
    let line = "çok \"güzel\" {x} \\ ??\n";
    std::fs::write(d.join("data.bin"), &data).unwrap();
    std::fs::write(d.join("text.txt"), line.repeat(5000)).unwrap();
    std::fs::write(d.join("project.ini"), "[project]\nname = e\nlanguage = 2027\nstart = main.ppl\n").unwrap();
    std::fs::write(d.join("other.ppl"), "@embed(\"data.bin\")\npublic const bytes AGAIN;\n").unwrap();
    std::fs::write(
        d.join("main.ppl"),
        "import std.fs;\nimport other;\n@embed(\"data.bin\")\nconst bytes DATA;\n@embed(\"text.txt\")\nconst string TEXT;\n\
         try fs.write_bytes(\"out.bin\", DATA);\ntry fs.write_text(\"out.txt\", TEXT);\necho other.AGAIN == DATA;\n",
    )
    .unwrap();
    let o = pplc(&d, &["-c", ".", "-o", "e", "--emit-c", "the c"]);
    assert!(o.status.success(), "{}", err(&o));
    let ran = Command::new(d.join("e")).current_dir(&d).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&ran.stdout).trim(), "true");
    assert!(std::fs::read(d.join("out.bin")).unwrap() == data);
    assert_eq!(std::fs::read_to_string(d.join("out.txt")).unwrap(), line.repeat(5000));
    if std::env::var("PPLC_TEST_BIN").is_ok() {
        assert!(std::fs::read(d.join("the c/0_data_0.bin")).unwrap() == data);
        assert!(d.join("the c/0_data_1.bin").exists());
        assert!(!d.join("the c/0_data_2.bin").exists());
    }
    let _ = std::fs::remove_dir_all(&d);
}

/// A second build takes the compiled C of the first (section 15.9): only
/// what changed is compiled, and a changed C header is noticed. Only with
/// the compiler in `PPLC_TEST_BIN`.
#[test]
fn compiled_files_are_kept_for_the_next_build() {
    let Ok(bin) = std::env::var("PPLC_TEST_BIN") else { return };
    let d = work_dir("build cache");
    let kept = d.join("the cache");
    // A copy that is in no installation, and another home: so the compiled
    // library that comes with an installed pplc is not taken instead.
    let own = d.join("pplc-alone");
    std::fs::copy(&bin, &own).unwrap();
    let bin = own;
    let run = |cache: &str, more: &[&str]| -> String {
        let mut args = vec!["build", "main.ppl", "-o", "p"];
        args.extend(more);
        let o = Command::new(&bin).args(&args).current_dir(&d).env("PPLC_CACHE", cache).env("HOME", &d).output().unwrap();
        assert!(o.status.success(), "{}", err(&o));
        let ran = Command::new(d.join("p")).output().unwrap();
        String::from_utf8_lossy(&ran.stdout).trim().to_string()
    };
    let count = || std::fs::read_dir(&kept).map_or(0, |x| x.filter(|e| e.as_ref().unwrap().path().extension().is_some_and(|x| x == "o")).count());
    let main = |more: &str, value: &str| {
        let s = format!("import std.format.{{date_format}};\nimport std.json;\nextern c library \"./k.c\" header \"k.h\" {{ noresource fn kk(): int32; }}\n{more}\necho try json.encode([1, 2]), int(kk()), {value};\n");
        std::fs::write(d.join("main.ppl"), s).unwrap();
    };
    let dir = kept.to_str().unwrap();
    std::fs::write(d.join("k.h"), "int kk(void);\n#define K 1\n").unwrap();
    std::fs::write(d.join("k.c"), "#include \"k.h\"\nint kk(void) { return K; }\n").unwrap();
    // A header that is as new as the build is not trusted.
    std::thread::sleep(std::time::Duration::from_millis(20));
    main("", "\"a\"");
    assert_eq!(run("off", &[]), "[1,2]1a");
    assert_eq!(run(dir, &["--no-cache"]), "[1,2]1a");
    assert_eq!(run(dir, &["--debug"]), "[1,2]1a");
    assert_eq!(count(), 0);
    assert_eq!(run(dir, &[]), "[1,2]1a");
    let first = count();
    assert!(first >= 4, "{first}");
    assert_eq!(run(dir, &[]), "[1,2]1a");
    assert_eq!(count(), first);
    // A text, a function, and types of the program change its own file only.
    main("", "\"b\"");
    assert_eq!(run(dir, &[]), "[1,2]1b");
    assert_eq!(count(), first + 1);
    main("fn f(int x): string { return \"f{x}\"; }", "f(2)");
    assert_eq!(run(dir, &[]), "[1,2]1f2");
    assert_eq!(count(), first + 2);
    main("record r { int a; string s; }\nclass c { public array<r> all = [r(a: 3, s: \"z\")]; fn go(): fn(int): int { return fn(int n) => n + this.all.length; } }", "(new c()).go()(4)");
    assert_eq!(run(dir, &[]), "[1,2]15");
    assert_eq!(count(), first + 3);
    // The C library's header, which its own file and the program's read.
    std::fs::write(d.join("k.h"), "int kk(void);\n#define K 22\n").unwrap();
    std::thread::sleep(std::time::Duration::from_millis(20));
    assert_eq!(run(dir, &[]), "[1,2]225");
    // An entry that lost its end is not used.
    for e in std::fs::read_dir(&kept).unwrap() {
        let p = e.unwrap().path();
        if p.extension().is_some_and(|x| x == "o") {
            std::fs::write(&p, "").unwrap();
        }
    }
    assert_eq!(run(dir, &[]), "[1,2]225");
    // The same program with the cache as without it.
    let with = std::fs::read(d.join("p")).unwrap();
    run(dir, &["--no-cache"]);
    assert!(with == std::fs::read(d.join("p")).unwrap());
    let _ = std::fs::remove_dir_all(&d);
}

/// The names in a C function are counted from 1, so nothing kept by name for
/// one function may reach the next: here, the captured values of the
/// closures that `filter` and `map` call.
/// `pplc doc`: a search over the library, and that its two lists fit what there is: the
/// methods of the language's types, and the names of other languages.
#[test]
fn the_library_can_be_searched() {
    if std::env::var("PPLC_TEST_BIN").is_err() {
        eprintln!("skipped: only the compiler written in PPL has `doc`");
        return;
    }
    let doc = |words: &[&str]| {
        let o = Command::new(common::pplc_bin()).arg("doc").args(words).output().unwrap();
        (o.status.success(), String::from_utf8_lossy(&o.stdout).into_owned())
    };
    for (words, first) in [
        (vec!["rand"], "std.random.between\n"),
        (vec!["explode"], "string.split\n"),
        (vec!["read", "text", "fs"], "std.fs.read_text\n"),
        (vec!["Between", "random"], "std.random.between\n"),
    ] {
        let (ok, out) = doc(&words);
        assert!(ok && out.starts_with(first), "{words:?}: {out}");
    }
    assert_eq!(doc(&["random", "explode"]), (false, "nothing has all of these words\n".into()));
    assert!(doc(&["--source", "std.hash"]).1.contains("public fn sha256"));
    let (ok, all) = doc(&["--json"]);
    assert!(ok && all.contains(r#""kind":"function","line":"#) && all.contains(r#""module":"std.fs","name":"read_text""#));

    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let read = |p: &str| std::fs::read_to_string(root.join(p)).unwrap();
    let mut wrong = vec![];
    for line in read("lib/doc/names.txt").lines().filter(|l| !l.is_empty() && !l.starts_with('#')) {
        let mut words = line.split(' ');
        let name = words.next().unwrap();
        for place in words {
            let (home, last) = place.rsplit_once('.').unwrap();
            let there = if home.starts_with("std.") {
                all.contains(&format!(r#""module":"{home}","name":"{last}""#))
            } else {
                all.contains(&format!(r#""module":"","name":"{last}","of":"{home}""#))
            };
            if !there {
                wrong.push(format!("lib/doc/names.txt: `{name}` leads to {place}, which is not there"));
            }
        }
    }
    let builtin = read("lib/doc/builtin.ppl");
    for line in read("selfhost/sema/extensions.ppl").lines() {
        let Some((head, list)) = line.split_once("_methods = [") else { continue };
        let ty = head.rsplit(' ').next().unwrap();
        let body = builtin.split(&format!("interface {ty}")).nth(1).unwrap_or("").split("\n}").next().unwrap();
        for m in list.trim_end_matches("];").split(", ").map(|m| m.trim_matches('"')) {
            if !body.contains(&format!(" {m}(")) && !body.contains(&format!(" {m}<")) {
                wrong.push(format!("lib/doc/builtin.ppl: `{ty}` has no `{m}`"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// An unknown name that the library has, or that another language uses.
#[test]
fn unknown_names_lead_to_the_library() {
    if std::env::var("PPLC_TEST_BIN").is_err() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("pplc-unknown-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("a.ppl");
    for (code, says) in [
        ("string s = read_text(\"a\");", "unknown function `read_text`; `std.fs` has one: `import std.fs.{read_text};`"),
        ("int x = rand();", "unknown function `rand`; in PPL it is `random.between` of `std.random`"),
        ("int x = random.between(1, 2);", "unknown name `random`; it is a module of the library: `import std.random;`"),
        ("int n = strlen(\"a\");", "unknown function `strlen`; in PPL it is the method `length` of `string`"),
        ("auto b = new button(\"x\");", "unknown class `button`; `std.ui.widget` has one: `import std.ui.widget.{button};`"),
        ("int count = 1; echo cuont;", "unknown name `cuont`; did you mean `count`?"),
        ("echo nothing_like_it();", "unknown function `nothing_like_it`\n"),
    ] {
        std::fs::write(&file, code).unwrap();
        let o = Command::new(common::pplc_bin()).arg("check").arg(&file).output().unwrap();
        let err = String::from_utf8_lossy(&o.stderr);
        assert!(err.contains(says), "{code}\n{err}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn names_of_one_function_do_not_reach_the_next() {
    let d = work_dir("names");
    let s = r#"fn first(array<string> xs, string s): array<string> {
    return xs.filter(fn(string x) => x != s);
}
fn m0(map<string, int> m, string s): map<string, int> {
    return m.filter(fn(string k, int v) => k != s && v > 0);
}
fn m1(map<string, int> m, string s): map<string, int> {
    s = s + "";
    return m.filter(fn(string k, int v) => k != s && v > 0);
}
fn m2(map<string, int> m, string s): map<string, int> {
    s = s + "";
    s = s.trim();
    return m.filter(fn(string k, int v) => k != s && v > 0);
}
fn m3(map<string, int> m, string s): map<string, int> {
    s = s + "";
    s = s.trim();
    s = s + "";
    return m.filter(fn(string k, int v) => k != s && v > 0);
}
fn m4(map<string, int> m, string s): map<string, int> {
    s = s + "";
    s = s.trim();
    s = s + "";
    s = s.trim();
    return m.filter(fn(string k, int v) => k != s && v > 0);
}
fn m5(map<string, int> m, string s): map<string, int> {
    s = s + "";
    s = s.trim();
    s = s + "";
    s = s.trim();
    s = s + "";
    return m.filter(fn(string k, int v) => k != s && v > 0);
}
fn m6(map<string, int> m, string s): map<string, int> {
    s = s + "";
    s = s.trim();
    s = s + "";
    s = s.trim();
    s = s + "";
    s = s.trim();
    return m.filter(fn(string k, int v) => k != s && v > 0);
}
fn m7(map<string, int> m, string s): map<string, int> {
    s = s + "";
    s = s.trim();
    s = s + "";
    s = s.trim();
    s = s + "";
    s = s.trim();
    s = s + "";
    return m.filter(fn(string k, int v) => k != s && v > 0);
}
map<string, int> all = ["a" => 1, "b" => 2, "c" => 0];
echo first(["a", "b"], "a").join(","), m0(all, "a").length, m1(all, "a").length, m2(all, "a").length, m3(all, "a").length, m4(all, "a").length, m5(all, "a").length, m6(all, "a").length, m7(all, "a").length, "\n";
"#;
    std::fs::write(d.join("main.ppl"), s).unwrap();
    let o = pplc(&d, &["build", "main.ppl", "-o", "p"]);
    assert!(o.status.success(), "{}", err(&o));
    let ran = Command::new(d.join("p")).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&ran.stdout), "b11111111\n");
    let _ = std::fs::remove_dir_all(&d);
}

/// Two classes of one name in two modules each have their static
/// properties, set up in the order of the files where nothing asks for
/// another. The compiler in Rust takes them for one another.
#[test]
fn classes_of_one_name_have_their_own_statics() {
    if std::env::var("PPLC_TEST_BIN").is_err() {
        return;
    }
    let d = work_dir("same-names");
    let say = "fn say(string s): int { echo s, \" \"; return 1; }\npublic fn go(): int { return state.z; }\n";
    std::fs::write(d.join("a.ppl"), format!("class state {{ public static int z = say(\"a\"); }}\n{say}")).unwrap();
    std::fs::write(d.join("b.ppl"), format!("import a;\nclass state {{ public static int z = a.go() + say(\"b\"); }}\n{say}")).unwrap();
    std::fs::write(d.join("main.ppl"), format!("import b;\nimport a;\nclass state {{ public static int z = say(\"main\"); }}\n{say}echo state.z + a.go() + b.go(), \"\\n\";\n")).unwrap();
    let o = pplc(&d, &["build", "main.ppl", "-o", "p"]);
    assert!(o.status.success(), "{}", err(&o));
    let ran = Command::new(d.join("p")).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&ran.stdout), "main a b 4\n");
    let _ = std::fs::remove_dir_all(&d);
}

/// The items of a large array literal are made by C functions of their own,
/// in their order and with the locals they read; as one function, GCC took
/// minutes for it.
#[test]
fn large_array_literals_compile_in_time() {
    let d = work_dir("large-literal");
    let mut s = String::from("record part { string name; int n; array<string> tags = []; ?rest more = null; }\nrecord rest { int a; string b = \"b\"; }\nclass log { public static array<int> seen = []; }\nfn note(int i): int {\n    log.seen.push(i);\n    return i;\n}\nfn all(string pre, int k): array<part> {\n    return [\n");
    for i in 0..1500 {
        s += &format!("        part(name: \"{{pre}}{i}\", n: note({i}) + k, tags: [pre, \"t\" + k], more: rest(a: {i})),\n");
    }
    s += "    ];\n}\nfor (int k = 0; k < 2; k++) {\n    log.seen = [];\n    int sum = 0;\n    int chars = 0;\n    foreach (all(\"p\", k) as p) {\n        sum += p.n + (p.more?.a ?? 0);\n        chars += p.name.length + p.tags.join(\",\").length;\n    }\n    bool ordered = true;\n    foreach (log.seen as i => x) {\n        ordered = ordered && i == x;\n    }\n    echo sum, \" \", chars, \" \", ordered, \"\\n\";\n}\n";
    std::fs::write(d.join("main.ppl"), s).unwrap();
    if std::env::var("PPLC_TEST_BIN").is_err() {
        return;
    }
    let (o, seconds) = pplc_timed(&d, &["build", "main.ppl", "-o", "p", "--no-cache"]);
    assert!(o.status.success(), "{}", err(&o));
    assert!(seconds < 60.0, "{seconds}");
    let ran = Command::new(d.join("p")).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&ran.stdout), "2248500 12390 true\n2250000 12390 true\n");
    let _ = std::fs::remove_dir_all(&d);
}

/// The memory manager of `--release` looks at each type once. Following
/// every way through the closures' types took for ever from about 14 types
/// of closures on.
#[test]
fn many_types_of_closures_compile_in_time() {
    let d = work_dir("closures");
    let n = 24;
    let mut s = String::from("fn all(): int {\n");
    for i in 0..n {
        let types = "int, ".repeat(i) + "string";
        let params: String = (0..i).map(|k| format!("int a{k}, ")).collect();
        s += &format!("    fn({types}): int f{i} = fn({params}string s): int {{\n");
        if i == 0 {
            s += "        return s.length;\n    };\n";
        } else {
            let args: String = (0..i - 1).map(|k| format!("{k}, ")).collect();
            let p = i - 1;
            s += &format!("        return f{p}({args}s) + a{p};\n    }} using (f{p});\n");
        }
    }
    let args: String = (0..n - 1).map(|k| format!("{k}, ")).collect();
    s += &format!("    return f{}({args}\"abc\");\n}}\necho all(), \"\\n\";\n", n - 1);
    std::fs::write(d.join("a.ppl"), s).unwrap();
    let start = std::time::Instant::now();
    let o = pplc(&d, &["build", "a.ppl", "--release", "-o", "a"]);
    assert!(o.status.success(), "{}", err(&o));
    assert!(start.elapsed().as_secs() < 60);
    let o = Command::new(d.join("a")).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&o.stdout), "256\n");
    let _ = std::fs::remove_dir_all(&d);
}

/// Types with rules (spec 3.12, 5.4 and 9.6): what the checker refuses, and
/// that a proven result has no overflow test in the C. They are in the
/// compiler written in PPL only, so this needs `PPLC_TEST_BIN`.
#[test]
fn types_with_rules_are_checked() {
    if std::env::var("PPLC_TEST_BIN").is_err() {
        return;
    }
    let d = work_dir("rules");
    let head = "@rule.range(1000, 100000)\ntype salary = int;\n\n@rule.range(12000, 1200000)\ntype yearly_salary = int;\n\n\
        @rule.length(7, 20)\ntype phone = string;\n\n@rule.length(1, 3)\ntype few = array<int>;\n\n\
        @rule.range(0.0, 1.0)\ntype ratio = float;\n\n@rule.resource_only\ntype file_descriptor = int;\n\n\
        fn number(): int {\n    return 3;\n}\n\n\
        fn wrong(string s): ?string {\n    return null;\n}\n\nfn none_of(int n, string s): ?string {\n    return null;\n}\n\nfn any<T>(T x): ?string {\n    return null;\n}\n\nfn yes(string s): int {\n    return 1;\n}\n\nsalary a = 10000;\n";
    for (code, want) in [
        ("salary b = 99999999;", "99999999 is out of range 1000..100000 for `salary`"),
        ("salary b = a + 1;", "the value may be 1001..100001, outside 1000..100000 for `salary`"),
        ("salary b = number();", "write `salary(…)` to test it here, or `salary.checked(…)` for an error"),
        ("yearly_salary b = a;", "two types with a rule do not mix; write `yearly_salary(…)` to convert"),
        ("salary b = salary(5);", "this conversion can never pass: the value is 5"),
        ("@rule.range(-5, -1)\ntype below = int;\nbelow b = 0;", "0 is out of range -5..-1 for `below`"),
        ("phone p = \"123456\";", "the length 6 is out of range 7..20 for `phone`"),
        ("few w = [];", "the length 0 is out of range 1..3 for `few`"),
        ("ratio r = 1.5;", "1.5 is out of range 0.0..1.0 for `ratio`"),
        ("array<salary> m = [1000, 2000];\narray<yearly_salary> y = m * 13;", "an element may be 13000..1300000, outside 12000..1200000 for `yearly_salary`"),
        ("int[4] x = [1, 2, 3, 4];\nint[3] y = [1, 2, 3];\nint[4] z = x + y;", "needs two arrays of one length, but these have 4 and 3 elements"),
        ("int[3] x = [1, 2, 3];\narray<int> y = [1, 2, 3];\nint[3] z = x + y;", "a fixed-size array and an `array<T>` do not mix"),
        ("@rule.range(5, 1)\ntype bad = int;", "`min` is at most `max` in `@rule.range(min, max)`"),
        ("@rule.range(0, 300)\ntype bad = int8;", "the ends of `@rule.range(min, max)` must fit `int8`"),
        ("@rule.length(1, 2)\ntype bad = int;", "`@rule.length` goes on `string`, `bytes` or an `array<T>`, not on `int`"),
        ("@rule.resource_only\ntype bad = string;", "`@rule.resource_only` goes on an integer type or `cpointer`, not on `string`"),
        ("@rule.range(1, 2)\ntype bad = salary;", "the base of a type with a rule is a built-in type"),
        ("@rule.range(1, 2)\nfn bad() {}", "`@rule.range` goes on a `type` declaration"),
        ("attribute record rule {\n    int n = 0;\n}", "`rule` is a compiler annotation, so no attribute may use the name"),
        ("@rule.pattern\ntype bad = string;", "unknown rule `@rule.pattern`; the rules are `@rule.range`, `@rule.length`, `@rule.check` and `@rule.resource_only`"),
        // The plain names stay free for a program's own attributes.
        ("attribute record length {\n    int max = 0;\n}\n\n@length(max: 1)\nfn free(int handle): int {\n    return handle;\n}\n\nsalary b = 1;", "1 is out of range 1000..100000 for `salary`"),
        ("class abc {\n    file_descriptor fd;\n    construct() {}\n}", "class field `fd` cannot hold `file_descriptor`: only a resource may hold a type marked `@rule.resource_only`"),
        ("fn take(file_descriptor x): int {\n    return 0;\n}", "which only the private methods of a resource may"),
        ("resource file {\n    file_descriptor fd;\n    construct() {\n        this.fd = file_descriptor(1);\n    }\n    fn leak(): file_descriptor {\n        return this.fd;\n    }\n    destruct {}\n}", "so it must be `private`"),
        ("@rule.check(nothing)\ntype bad = string;", "`@rule.check` takes the name of a function first; there is no function `nothing`"),
        ("@rule.check\ntype bad = string;", "`@rule.check(function, …)` takes a function"),
        ("@rule.check(any)\ntype bad = string;", "which cannot be generic"),
        ("@rule.check(yes)\ntype bad = string;", "`yes` must take a `string`, and give a `?string`"),
        ("@rule.check(wrong)\ntype bad = int;", "`wrong` must take an `int`, and give a `?string`"),
        ("@rule.check(none_of)\ntype bad = string;", "`none_of` must take a `string`"),
        ("@rule.check(none_of, \"a\")\ntype bad = string;", "expected `int`, found `string`"),
        ("@rule.check(none_of, number())\ntype bad = string;", "a function cannot be called in a constant expression"),
        ("@rule.check(wrong)\ntype bad = array<string>;", "`@rule.check` goes on `string`, an integer type, `float`, `float32`, `decimal` or a record, not on `array<string>`"),
        ("@rule.range(1, 2)\n@rule.length(1, 2)\ntype bad = int;", "a type carries one of `@rule.range`, `@rule.length` and `@rule.resource_only`"),
        ("@rule.check(wrong)\ntype mail = string;\nmail m = \"a\";", "expected `mail`, found `string`, which is not tested"),
        ("@rule.check(wrong)\ntype mail = string;\nconst mail M = mail(\"a\");", "`mail` has a rule that is a function, which cannot be called in a constant expression"),
        ("@rule.length(1, 2)\n@rule.check(wrong)\ntype mail = string;\nmail m = mail(\"abc\");", "this conversion can never pass: the length is 3"),
        ("int n = int(file_descriptor(1));", "a value of it is made only in a resource's own code"),
    ] {
        std::fs::write(d.join("main.ppl"), format!("{}{}\n", head, code)).unwrap();
        let o = pplc(&d, &["check", "main.ppl"]);
        assert_eq!(o.status.code(), Some(1), "{}", code);
        assert!(err(&o).contains(want), "{}\n{}", code, err(&o));
        if code.starts_with("attribute record length") {
            assert_eq!(err(&o).matches("error:").count(), 1, "{}\n{}", code, err(&o));
        }
    }
    // `s * 12` is proven to fit an `int`, so the C has no test for it;
    // `n * 12` is not.
    let src = "@rule.range(1000, 100000)\ntype salary = int;\n\nfn year(salary s, int n): int {\n    int a = s * 12;\n    int b = n * 12;\n    return a + b;\n}\n\necho year(2000, 1);\n";
    std::fs::write(d.join("main.ppl"), src).unwrap();
    let o = pplc(&d, &["c", "main.ppl"]);
    assert!(o.status.success(), "{}", err(&o));
    let c = String::from_utf8_lossy(&o.stdout).into_owned();
    assert!(c.contains("v2_a = ((int64_t)((v0_s) * ((INT64_C(12)))));"), "the proven product is tested");
    // The place is the number of the file, which comes from its name, and
    // line 6 below it.
    let tested = "v3_b = ppl_mul_i64(v1_n, (INT64_C(12)), ";
    let at = c.find(tested).expect("the other product is not tested") + tested.len();
    let place: u64 = c[at..].split(')').next().unwrap().parse().unwrap();
    assert!(place >> 32 != 0 && place & 0xffff_ffff == 6, "{}", place);
    let _ = std::fs::remove_dir_all(&d);
}

/// Which indexes the range of an expression proves (section 7.8), in the
/// compiler written in PPL. What they give is in `run_ppl/index_ranges.ppl`.
#[test]
fn indexes_that_ranges_prove() {
    if std::env::var("PPLC_TEST_BIN").is_err() {
        eprintln!("note: indexes_that_ranges_prove skipped");
        return;
    }
    let dir = work_dir("index-ranges");
    for (index, proven) in [
        ("h & 15u32", true),
        ("h >> 28", true),
        ("int(h % 16u32)", true),
        ("k & 15", true),
        ("u >> 60", true),
        ("u % 16u64", true),
        // One more than there are, and what may be below 0.
        ("h & 16u32", false),
        ("h >> 27", false),
        ("k % 16", false),
        ("k >> 60", false),
        ("u >> 59", false),
        ("k & m", false),
        ("k | 15", false),
    ] {
        let program = format!("@rule.length(16, 100)\ntype table = array<int>;\nfn f(table t, uint32 h, int k, int m, uint64 u): int {{\n    return t[{index}];\n}}\necho \"ok\\n\";\n");
        std::fs::write(dir.join("i.ppl"), program).unwrap();
        let r = pplc(&dir, &["run", "i.ppl"]);
        assert_eq!(r.status.success(), proven, "{}: {}", index, err(&r));
        assert!(proven || err(&r).contains("expected `int`, found `int|index_error`"), "{}: {}", index, err(&r));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// `-static`: a program that needs no shared library, in the compiler
/// written in PPL.
#[test]
fn static_programs() {
    if std::env::var("PPLC_TEST_BIN").is_err() || !cfg!(target_os = "linux") {
        eprintln!("note: static_programs skipped");
        return;
    }
    let dir = work_dir("static");
    std::fs::write(
        dir.join("a.ppl"),
        "import std.net;\nfn f(int n): int { return n * 2; }\nthread<int> t = spawn f(21);\nnet.listener l = try net.listen_tcp(\"localhost\", 0);\nnet.connection c = try net.connect_tcp(\"localhost\", l.port());\ntry c.write(\"x\");\necho wait t, \"\\n\";\n",
    )
    .unwrap();
    let linked = |file: &str| {
        // The program interpreter is the loader of shared libraries.
        let b = std::fs::read(dir.join(file)).unwrap();
        b.windows(9).any(|w| w == b"ld-linux-") && Command::new("ldd").arg(dir.join(file)).output().unwrap().status.success()
    };
    let r = pplc(&dir, &["build", "a.ppl", "-o", "a"]);
    assert!(r.status.success() && linked("a"), "{}", err(&r));
    // Nothing of the linker's warnings about host names shows.
    let r = pplc(&dir, &["build", "a.ppl", "-static", "-o", "b"]);
    assert_eq!(err(&r), "");
    assert!(!linked("b"));
    let r = Command::new(dir.join("b")).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&r.stdout), "42\n", "{}", err(&r));

    // C of the program's own that loads a library: the warning stays.
    std::fs::write(dir.join("d.c"), "#include <dlfcn.h>\nint d_load(void) { return dlopen(\"libm.so.6\", RTLD_NOW) != 0; }\n").unwrap();
    std::fs::write(dir.join("d.ppl"), "extern c library \"./d.c\" {\n    fn d_load(): cint;\n}\necho int(d_load()) >= 0, \"\\n\";\n").unwrap();
    let r = pplc(&dir, &["build", "d.ppl", "-static", "-o", "d"]);
    assert!(r.status.success() && err(&r).contains("Using 'dlopen' in statically linked"), "{}", err(&r));

    std::fs::write(dir.join("w.ppl"), "import std.ui;\nui.app a = new ui.app();\n").unwrap();
    std::fs::write(dir.join("s.ppl"), "extern c library \"./x.so\" {\n    fn d_load(): cint;\n}\necho int(d_load());\n").unwrap();
    for (args, want) in [
        (&["build", "a.ppl", "-static", "--lib"][..], "for a C library there is `--lib=static`"),
        (&["build", "a.ppl", "--site", "-static"], "a site is always a shared library"),
        (&["build", "s.ppl", "-static"], "`./x.so` is a shared library"),
    ] {
        let r = pplc(&dir, args);
        assert!(!r.status.success() && err(&r).contains(want), "{:?}: {}", args, err(&r));
    }
    // Windows need the SDL3 of tools/linux_sdl.sh, and then no library either.
    std::fs::write(dir.join("v.ppl"), "import std.ui;\nui.app a = new ui.app();\nui.window w = try a.open(\"v\", 60, 40);\nw.render();\necho a.is_terminal(), \"\\n\";\n").unwrap();
    let r = pplc(&dir, &["build", "v.ppl", "-static", "-o", "v"]);
    if r.status.success() {
        assert_eq!(err(&r), "");
        assert!(!linked("v"));
        let r = Command::new(dir.join("v")).env("SDL_VIDEODRIVER", "offscreen").env("PPL_SCREEN", "desktop").output().unwrap();
        assert_eq!(String::from_utf8_lossy(&r.stdout), "false\n", "{}", err(&r));
    } else {
        assert!(err(&r).contains("tools/linux_sdl.sh"), "{}", err(&r));
        eprintln!("note: a static program with windows is not tried; tools/linux_sdl.sh was not run");
    }
    // In the terminal it can.
    let project = dir.join("project");
    std::fs::create_dir(&project).unwrap();
    std::fs::rename(dir.join("w.ppl"), project.join("w.ppl")).unwrap();
    std::fs::write(project.join("project.ini"), "[project]\nname = w\nstart = w.ppl\nlanguage = 2027\nscreen = terminal\n").unwrap();
    let r = pplc(&dir, &["-c", "project", "-static", "-o", "w"]);
    assert!(r.status.success() && !linked("w"), "{}", err(&r));
    let _ = std::fs::remove_dir_all(&dir);
}

/// `--target=windows`, in the compiler written in PPL. Where Wine is there
/// too, the programs run and print what they do here.
#[test]
fn programs_for_windows() {
    let there = |name: &str| std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(name).is_file()));
    if std::env::var("PPLC_TEST_BIN").is_err() || !there("x86_64-w64-mingw32-gcc") {
        eprintln!("note: programs_for_windows skipped; it needs PPLC_TEST_BIN and mingw-w64");
        return;
    }
    let dir = work_dir("windows");
    let tests = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/projects");
    let mut made = vec![];
    for name in ["std_portable", "std_net_portable", "std_net_adopt", "threads", "records_fast"] {
        let out = dir.join(name);
        let r = pplc(&dir, &["build", tests.join(name).join("main.ppl").to_str().unwrap(), "--target=windows", "-o", out.to_str().unwrap()]);
        assert_eq!(err(&r), "", "{}", name);
        let exe = dir.join(format!("{}.exe", name));
        assert!(std::fs::read(&exe).unwrap().starts_with(b"MZ"));
        let want = std::fs::read_to_string(tests.join(name).join("expected.txt")).unwrap();
        made.push((name, exe, want.split_once('\n').unwrap().1.to_string()));
    }
    // A module with a form for Windows (`part/sys_windows.ppl`) is read
    // from it, from the start file and for a whole project.
    let form = tests.join("windows_form");
    for (out, args) in [("form", vec!["build", "main.ppl"]), ("form_all", vec!["-c", "."])] {
        let d = dir.join(out);
        std::fs::create_dir_all(d.join("part")).unwrap();
        for f in ["main.ppl", "part/sys.ppl", "part/sys_windows.ppl"] {
            std::fs::copy(form.join(f), d.join(f)).unwrap();
        }
        std::fs::write(d.join("project.ini"), "[project]\nname = form\nstart = main.ppl\nlanguage = 2027\n").unwrap();
        // Elsewhere the form is no module at all.
        let r = pplc(&d, &[&args[..], &["-o", "here"]].concat());
        assert_eq!(err(&r), "", "{}", out);
        let ran = Command::new(d.join("here")).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&ran.stdout), "here: other\n4\n", "{}", out);
        let exe = dir.join(format!("{}.exe", out));
        let r = pplc(&d, &[&args[..], &["--target=windows", "-o", exe.to_str().unwrap()]].concat());
        assert_eq!(err(&r), "", "{}", out);
        made.push((out, exe, "here: windows\n4\n".to_string()));
    }
    std::fs::write(dir.join("n.ppl"), "import std.shm;\nshm.block b = try shm.create(8);\ntry b.seal();\n").unwrap();
    std::fs::write(dir.join("u.ppl"), "import std.os.unix;\nunix.close_fd(9);\n").unwrap();
    std::fs::write(dir.join("a.ppl"), "echo 1;\n").unwrap();
    assert!(pplc(&dir, &["new", "web", "web"]).status.success());
    assert!(std::fs::read_to_string(dir.join("web/home.ppl")).unwrap().contains("early_hints = ['</style.css>; rel=preload; as=style']"));
    // The compiler itself, which also has the mark that `pplc plugins` reads.
    let own = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../selfhost/main.ppl");
    let r = pplc(&dir, &["build", own.to_str().unwrap(), "--target=windows", "-o", "own"]);
    assert_eq!(err(&r), "");
    let mark = b"PPL: pplc build ";
    let exe = std::fs::read(dir.join("own.exe")).unwrap();
    assert!(exe.windows(mark.len() + 8).any(|w| w.starts_with(mark) && w[mark.len()..].iter().all(u8::is_ascii_hexdigit)));
    for (args, want) in [
        (&["build", "n.ppl", "--target=windows"][..], "`block.seal` is not there on Windows"),
        (&["build", "u.ppl", "--target=windows"], "`std.os.unix` works on Linux, macOS and BSD only, and this program is for Windows"),
        (&["build", "a.ppl", "--target=linux"], "`--target=` needs `windows`, not `linux`"),
        (&["build", "a.ppl", "--target=windows", "--lib"], "`--target=windows` makes programs only"),
        (&["-c", "web", "--target=windows"], "is not there for Windows"),
    ] {
        let r = pplc(&dir, args);
        assert!(!r.status.success() && err(&r).contains(want), "{:?}: {}", args, err(&r));
    }
    // SDL3 and SQLite are in a folder of their own; none here.
    std::fs::write(dir.join("w.ppl"), "import std.ui;\necho 1;\n").unwrap();
    let r = Command::new(std::env::var("PPLC_TEST_BIN").unwrap())
        .args(["build", "w.ppl", "--target=windows"])
        .current_dir(&dir)
        .env("HOME", &dir)
        .output()
        .unwrap();
    if !r.status.success() {
        assert!(err(&r).contains("tools/windows_sdl.sh"), "{}", err(&r));
    }
    std::fs::write(dir.join("s.ppl"), "import std.sql.sqlite;\necho sqlite.version();\n").unwrap();
    let r = Command::new(std::env::var("PPLC_TEST_BIN").unwrap())
        .args(["build", "s.ppl", "--target=windows"])
        .current_dir(&dir)
        .env("HOME", &dir)
        .output()
        .unwrap();
    if !r.status.success() {
        assert!(err(&r).contains("tools/windows_sqlite.sh"), "{}", err(&r));
    }
    if there("wine") {
        made.push(("pplc.exe", dir.join("own.exe"), String::new()));
        // A path in project.ini as Windows writes it.
        std::fs::create_dir_all(dir.join("ini/src")).unwrap();
        std::fs::write(dir.join("ini/project.ini"), "[project]\nname = ini\nstart = src\\main.ppl\nlanguage = 2027\n").unwrap();
        std::fs::write(dir.join("ini/src/main.ppl"), "echo 1;\n").unwrap();
        made.push(("ini", dir.join("own.exe"), String::new()));
        for (name, exe, want) in made {
            let r = Command::new("wine")
                .arg(&exe)
                .args(match name {
                    "pplc.exe" => &["check", ".\\a.ppl"][..],
                    "ini" => &["check", "ini"],
                    _ => &[],
                })
                .current_dir(&dir)
                .env_clear()
                .envs([("PATH", "/usr/local/bin:/usr/bin:/bin"), ("LANG", "C.UTF-8"), ("LC_ALL", "C.UTF-8"), ("WINEDEBUG", "-all")])
                .env("HOME", &dir)
                .env("WINEPREFIX", dir.join("wine"))
                .output()
                .unwrap();
            assert_eq!(String::from_utf8_lossy(&r.stdout), want, "{}: {}", name, err(&r));
            assert!(r.status.success(), "{}", name);
        }
    } else {
        eprintln!("note: wine not found, so the programs for Windows did not run");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// `ppl-tester` runs the tests that a change can touch, and no others.
#[test]
fn tests_that_changed() {
    if std::env::var("PPLC_TEST_BIN").is_err() {
        eprintln!("note: tests_that_changed skipped; it needs PPLC_TEST_BIN");
        return;
    }
    let dir = work_dir("tester");
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/ppl_tester.ppl");
    let r = pplc(&dir, &["build", source.to_str().unwrap(), "-o", "ppl-tester"]);
    assert_eq!(err(&r), "");
    let p = dir.join("p");
    std::fs::create_dir_all(&p).unwrap();
    let write = |name: &str, text: &str| std::fs::write(p.join(name), text).unwrap();
    let lib = "record pair {\n    int a;\n}\n\nstatic readonly array<int> table = [LAST, 2];\nconst int LAST = 300000;\n\nfn f1(): int {\n    return 1;\n}\n\nfn f2(): int {\n    return f1() + 1;\n}\n\nfn f3(int|string x): string {\n    return x is int ? \"n{x}\" : x;\n}\n\nfn first(): int {\n    return table.first() ?? 0;\n}\n\nclass base {\n    construct() {}\n\n    fn size(): int {\n        return 5;\n    }\n}\n\nclass sub extends base {\n    construct() {\n        parent.construct();\n    }\n\n    fn size(): int {\n        return 6;\n    }\n}\n\nfn size_of(base b): int {\n    return b.size();\n}\n";
    let tests = "import lib;\nimport std.env;\nimport std.fs;\nimport std.net;\nimport std.process;\nimport std.test;\n\ntest \"one\" {\n    test.equal(lib.f1(), 1);\n}\n\ntest \"two\" {\n    test.equal(lib.f2(), 2);\n}\n\ntest \"three\" {\n    test.equal(lib.f3(5), \"n5\");\n}\n\ntest \"table\" {\n    test.equal(lib.first() > 1, true);\n}\n\ntest \"method\" {\n    test.equal(lib.size_of(new lib.sub()) > 0, true);\n}\n\ntest \"file\" {\n    test.equal((try fs.read_text(\"data.txt\")).length > 0, true);\n}\n\ntest \"variable\" {\n    test.equal((env.get(\"PPL_TESTED\") ?? \"\") == \"-\", false);\n}\n\ntest \"network\" {\n    net.listener l = try net.listen_tcp(\"127.0.0.1\", 0);\n    net.connection c = try net.connect_tcp(\"127.0.0.1\", l.port());\n}\n";
    write("project.ini", "[project]\nname = p\nlanguage = 2027\n");
    write("data.txt", "a");
    write("lib.ppl", lib);
    write("p_test.ppl", tests);
    // What ran, by the names of the tests.
    let run = |more: &[&str], value: &str| -> (Vec<String>, String) {
        let r = Command::new(dir.join("ppl-tester"))
            .arg(&p)
            .args(["--pplc", common::pplc_bin().as_str()])
            .args(more)
            .env("XDG_CACHE_HOME", dir.join("cache"))
            .env("PPL_TESTED", value)
            .output()
            .unwrap();
        let out = String::from_utf8_lossy(&r.stdout).into_owned();
        assert_eq!(err(&r), "", "{}", out);
        let ran = out.lines().filter(|l| l.starts_with("ok  ") || l.starts_with("FAIL")).map(|l| l.rsplit(": ").next().unwrap().to_string()).collect();
        (ran, out)
    };
    let all = ["one", "two", "three", "table", "method", "file", "variable", "network"];
    assert_eq!(run(&[], "").0, all);
    let (ran, out) = run(&[], "");
    assert!(ran.is_empty() && out.contains("8 unchanged, none run"), "{}", out);
    let change = |from: &str, to: &str, want: &[&str]| {
        assert!(lib.contains(from), "{}", from);
        write("lib.ppl", &lib.replace(from, to));
        let (ran, out) = run(&[], "");
        assert_eq!(ran, want, "{} -> {}: {}", from, to, out);
        write("lib.ppl", lib);
        // As it was: what passed then is still known.
        let (ran, out) = run(&[], "");
        assert!(ran.is_empty(), "back from {}: {}", to, out);
    };
    change("return 1;", "return 2 - 1;", &["one", "two"]);
    change("\"n{x}\" :", "\"n{x}\" + \"\" :", &["three"]);
    change("300000", "300001", &["table"]);
    change("return 6;", "return 7;", &["method"]);
    // Places, comments, and other functions, types, constants and statics
    // before what a test uses are nothing to it.
    change("record pair {", "// A comment.\n\nerror record bad {\n    int why;\n}\n\nconst int EARLY = 1;\n\nfn early(bad|int x): int {\n    return x is int ? x : EARLY;\n}\n\nrecord pair {", &[]);
    write("aa.ppl", "fn other(string s): map<string, int> {\n    return [s => 1];\n}\n");
    assert!(run(&[], "").0.is_empty());
    // What the tests look at outside of the program.
    write("data.txt", "b");
    assert_eq!(run(&[], "").0, ["file"]);
    let (ran, out) = run(&["--why"], "+");
    assert_eq!(ran, ["variable"]);
    assert!(out.contains("another value of $PPL_TESTED"), "{}", out);
    // One that fails runs again until it passes.
    write("lib.ppl", &lib.replace("\"n{x}\"", "\"m{x}\""));
    assert_eq!(run(&[], "+").0, ["three"]);
    let (ran, out) = run(&[], "+");
    assert_eq!(ran, ["three"], "{}", out);
    assert!(out.contains("7 unchanged, not run"), "{}", out);
    assert_eq!(run(&["--all"], "+").0, all);
    // A test that starts a program always runs, unless its file is to count.
    write("lib.ppl", lib);
    write("p_test.ppl", &tests.replace("test.equal(lib.f1(), 1);", "test.equal((try process.output([\"echo\", \"1\"])).trim(), \"1\");"));
    run(&[], "+");
    assert_eq!(run(&[], "+").0, ["one"]);
    run(&["--programs=file"], "+");
    assert!(run(&["--programs=file"], "+").0.is_empty());
    // C of the program's own counts, and a header that only that C names.
    let q = dir.join("q");
    std::fs::create_dir_all(&q).unwrap();
    let write = |name: &str, text: &str| std::fs::write(q.join(name), text).unwrap();
    write("project.ini", "[project]\nname = q\nlanguage = 2027\n");
    write("factor.h", "#define FACTOR 2\n");
    write("twice.h", "#include <stdint.h>\nint64_t twice(int64_t n);\n");
    write("twice.c", "#include \"twice.h\"\n#  include \"factor.h\"\nint64_t twice(int64_t n) { return n * FACTOR; }\n");
    write("q_test.ppl", "import std.test;\n\nextern c library \"twice.c\" header \"twice.h\" {\n    fn twice(int64 n): int64;\n}\n\ntest \"c\" {\n    test.equal(int(twice(21)), 42);\n}\n\ntest \"plain\" {\n    test.equal(40 + 2, 42);\n}\n");
    let run = || -> (Vec<String>, String) {
        let r = Command::new(dir.join("ppl-tester")).arg(&q).args(["--pplc", common::pplc_bin().as_str()]).env("XDG_CACHE_HOME", dir.join("cache")).output().unwrap();
        let out = String::from_utf8_lossy(&r.stdout).into_owned();
        let ran = out.lines().filter(|l| l.starts_with("ok  ") || l.starts_with("FAIL")).map(|l| l.rsplit(": ").next().unwrap().to_string()).collect();
        (ran, out)
    };
    assert_eq!(run().0, ["c", "plain"]);
    assert!(run().0.is_empty());
    write("twice.c", "#include \"twice.h\"\n#  include \"factor.h\"\nint64_t twice(int64_t n) { return FACTOR * n; }\n");
    assert_eq!(run().0, ["c"]);
    write("factor.h", "#define FACTOR 3\n");
    let (ran, out) = run();
    assert_eq!(ran, ["c"], "{}", out);
    assert!(out.contains("FAIL") && out.contains("1 unchanged, not run"), "{}", out);
    write("factor.h", "#define FACTOR 2\n");
    assert!(run().0.is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

/// Libraries as folders (section 15.13): `pplc new library`, a program that
/// uses it, and what is said when a dependency is not right.
#[test]
fn libraries_are_folders() {
    if std::env::var("PPLC_TEST_BIN").is_err() {
        return; // only the compiler written in PPL has libraries
    }
    let d = work_dir("libraries");
    let o = pplc(&d, &["new", "library", "mail"]);
    assert_eq!(o.status.code(), Some(0), "{}", err(&o));
    let o = pplc(&d, &["new", "library", "two-words"]);
    assert!(err(&o).contains("cannot be the name of a library"), "{}", err(&o));
    assert_eq!(pplc(&d, &["check", "mail"]).status.code(), Some(0));
    let o = pplc(&d, &["test", "mail"]);
    assert!(String::from_utf8_lossy(&o.stdout).contains("1 passed"));
    // Its compiled files, which programs take from its folder.
    let compiled = || std::fs::read_dir(d.join("mail/compiled")).map_or(0, |all| all.count());
    let o = pplc(&d, &["build", "mail"]);
    assert_eq!(o.status.code(), Some(0), "{}", err(&o));
    assert_eq!(compiled(), 2);

    let write = |path: &str, text: &str| {
        let p = d.join(path);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    };
    let app = |dependencies: &str| {
        write(
            "app/project.ini",
            &format!("[project]\nname = app\nlanguage = 2027\nstart = main.ppl\n[dependencies]\n{}", dependencies),
        );
    };
    write("app/main.ppl", "import mail.greeting;\necho greeting.hello(\"Bo\"), \"\\n\";\n");
    app("mail = ../mail\n");
    let o = pplc(&d, &["-c", "app"]);
    assert_eq!(o.status.code(), Some(0), "{}", err(&o));
    let ran = Command::new(d.join("app/app")).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&ran.stdout), "Hello, Bo!\n");
    let o = pplc(&d, &["doc", "--json", "app"]);
    let doc = String::from_utf8_lossy(&o.stdout).to_string();
    assert!(doc.contains("mail.greeting") && !doc.contains("trimmed"));

    // A program with an empty cache takes the library's compiled file while it
    // is from the same C, and compiles what changed.
    let cache = d.join("cache");
    let compiles = || {
        let _ = std::fs::remove_dir_all(&cache);
        let o = Command::new(common::pplc_bin()).args(["-c", "app"]).current_dir(&d).env("PPLC_CACHE", &cache).output().unwrap();
        assert_eq!(o.status.code(), Some(0), "{}", err(&o));
        std::fs::read_dir(&cache).unwrap().flatten().filter(|e| e.path().extension().is_some_and(|x| x == "o")).count()
    };
    assert_eq!(compiles(), 1);
    let text = std::fs::read_to_string(d.join("mail/greeting.ppl")).unwrap();
    write("mail/greeting.ppl", &text.replace("Hello, ", "Hi, "));
    assert_eq!(compiles(), 2);
    let ran = Command::new(d.join("app/app")).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&ran.stdout), "Hi, Bo!\n");
    assert_eq!(pplc(&d, &["build", "mail"]).status.code(), Some(0));
    assert_eq!((compiled(), compiles()), (2, 1));
    // A folder with something else in it is not touched.
    write("mail/compiled/notes.txt", "mine");
    let o = pplc(&d, &["build", "mail"]);
    assert!(err(&o).contains("is no compiled file"), "{}", err(&o));
    std::fs::remove_file(d.join("mail/compiled/notes.txt")).unwrap();

    // Tests of the library run in its own folder, and not with the program.
    let o = pplc(&d, &["test", "app"]);
    assert!(String::from_utf8_lossy(&o.stdout).contains("no tests found"));

    // A build for a site host takes nothing from outside of the project.
    let o = pplc(&d, &["-c", "app", "--restricted"]);
    assert!(err(&o).contains("only libraries inside the project's own folder"), "{}", err(&o));

    write("plain/main.ppl", HELLO);
    write("other/project.ini", "[project]\nname = mail\nkind = library\nversion = 2.0\nlanguage = 2027\n");
    write("cards/project.ini", "[project]\nname = cards\nkind = library\nlanguage = 2027\n[dependencies]\nmail = ../other\n");
    write("program/project.ini", "[project]\nname = program\nlanguage = 2027\n");
    for (dependencies, said) in [
        ("mail = 1.2\n", "a library is the path of its folder, with a `/` in it"),
        ("mail = ../mail\nmail = ../mail\n", "`mail` is there twice"),
        ("my-mail = ../mail\n", "`my-mail` cannot be the name of a library"),
        ("std = ../mail\n", "`std` cannot be the name of a library"),
        ("mail = ../nowhere\n", "there is no folder"),
        ("mail = ../plain\n", "has no project.ini, so it is no library"),
        ("mail = ../program\n", "does not say `kind = library`"),
        (
            "mail = ../mail\ncards = ../cards\n",
            "two libraries have the name `mail`: app/../mail (version 0.1), which app/project.ini:6 asks for, and app/../cards/../other (version 2.0)",
        ),
    ] {
        app(dependencies);
        let o = pplc(&d, &["-c", "app"]);
        assert_eq!(o.status.code(), Some(1), "{}", dependencies);
        assert!(err(&o).contains(said), "{}\n{}", dependencies, err(&o));
    }
    // A folder of the program with the name of a library.
    app("mail = ../mail\n");
    write("app/mail/own.ppl", "fn f() {}\n");
    let o = pplc(&d, &["-c", "app"]);
    assert!(err(&o).contains("`mail` is a library of this project too"), "{}", err(&o));
    let _ = std::fs::remove_dir_all(&d);
}
