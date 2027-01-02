//! Profiles (section 15.12): a program built with `--profile` writes where
//! its time and its memory went when it ends, and `pplc profile` reads it.
//!
//! The programs are in `tests/profile`. The option is in the compiler
//! written in PPL only, so the tests use that compiler: the one that
//! `PPLC_TEST_BIN` names, or one built from `selfhost/` when that is not
//! set.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::OnceLock;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn data() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/profile")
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
        let exe = Path::new(env!("CARGO_TARGET_TMPDIR")).join("pplc-ppl-profile");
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
    let d = std::env::temp_dir().join(format!("pplc-profile-{}-{}", name, std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Builds `<name>.ppl` with `--profile` and more options in a folder of its
/// own, named for the test, and gives the folder.
fn built(name: &str, test: &str, more: &[&str]) -> PathBuf {
    let dir = work_dir(test);
    std::fs::copy(data().join(format!("{name}.ppl")), dir.join(format!("{name}.ppl"))).unwrap();
    let file = format!("{name}.ppl");
    let mut args = vec!["build", file.as_str(), "--profile", "-o", name];
    args.extend_from_slice(more);
    let out = pplc(&dir, &args);
    assert!(out.status.success(), "building {name} failed:\n{}", text(&out.stderr));
    dir
}

/// One line of the profile for a function: its fields, or nothing.
fn row<'a>(profile: &'a str, name: &str) -> Option<Vec<&'a str>> {
    profile.lines().map(|l| l.split('\t').collect::<Vec<_>>()).find(|f| f[0] == "fn" && f.len() == 9 && f[8] == name)
}

fn number(fields: &[&str], at: usize) -> i64 {
    fields[at].parse().unwrap()
}

#[test]
fn a_program_writes_its_profile() {
    let dir = built("work", "writes", &[]);
    let run = Command::new(dir.join("work")).current_dir(&dir).output().unwrap();
    assert!(run.status.success(), "{}", text(&run.stderr));
    assert_eq!(text(&run.stdout), "1351560\n");
    // Without PPL_PROFILE_OUT the file is beside where the program was
    // started, and the program says so.
    assert!(text(&run.stderr).contains("profile: work.pplprof"), "{}", text(&run.stderr));
    let profile = std::fs::read_to_string(dir.join("work.pplprof")).unwrap();
    assert!(profile.starts_with("pplprof\t1\n"), "{profile}");

    // Calls are counted exactly in a program with one thread.
    let fib = row(&profile, "work.fib").expect("fib");
    assert_eq!(number(&fib, 2), 2692537);
    assert_eq!(fib[7], "work.ppl");
    assert_eq!(number(&fib, 6), 7);
    let touch = row(&profile, "work.touch").expect("touch");
    assert_eq!(number(&touch, 2), 20);
    // Each call changed an array that the caller holds too: 20 copies.
    assert_eq!(number(&touch, 5), 20);
    // `chain` asked for its thousand objects itself.
    let chain = row(&profile, "work.chain").expect("chain");
    assert!(number(&chain, 3) >= 1000, "{chain:?}");
    assert!(row(&profile, "work.node.construct").is_some(), "{profile}");
    // Each `new` says how often it ran and how its objects are freed: with
    // `rc`, which a build without `--release` has, that is 0, counted.
    let made: Vec<&str> = profile.lines().find(|l| l.starts_with("new\t")).expect("a new").split('\t').collect();
    assert_eq!(made, vec!["new", "1000", "0", "27", "work.ppl", "node"], "{profile}");
    assert!(row(&profile, "(start)").is_some(), "{profile}");

    // The report, in its three forms.
    let report = pplc(&dir, &["profile", "work.pplprof"]);
    let shown = text(&report.stdout);
    assert!(report.status.success(), "{}", text(&report.stderr));
    assert!(shown.contains("work.touch  work.ppl:19") && shown.contains("Copies:") && shown.contains("Memory:"), "{shown}");
    let json = text(&pplc(&dir, &["profile", "work.pplprof", "--json"]).stdout);
    assert!(json.starts_with("{\"program\": ") && json.contains("\"name\": \"work.fib\", \"file\": \"work.ppl\", \"line\": 7, \"calls\": 2692537"), "{json}");
    let folded = text(&pplc(&dir, &["profile", "work.pplprof", "--folded"]).stdout);
    for line in folded.lines() {
        let (path, count) = line.rsplit_once(' ').unwrap();
        assert!(path.starts_with("(start)") && count.parse::<i64>().unwrap() > 0, "{line}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn looks_find_the_functions_that_take_the_time() {
    // `fib(30)` alone runs long enough for some looks at 10 000 a second.
    let dir = built("work", "looks", &["--release"]);
    let out = dir.join("there.pplprof");
    let run = Command::new(dir.join("work")).current_dir(&dir).env("PPL_PROFILE_OUT", &out).env("PPL_PROFILE_HZ", "10000").output().unwrap();
    assert!(run.status.success() && text(&run.stderr).is_empty(), "{}", text(&run.stderr));
    let profile = std::fs::read_to_string(&out).unwrap();
    assert!(profile.contains("\nhz\t10000\n"), "{profile}");
    // With `--release` the objects have their tiers (section 12.2), from 1 to 5.
    let made: Vec<&str> = profile.lines().find(|l| l.starts_with("new\t")).expect("a new").split('\t').collect();
    assert!(made[1] == "1000" && made[5] == "node" && (1..=5).contains(&made[2].parse::<i32>().unwrap()), "{made:?}");
    let fib = number(&row(&profile, "work.fib").expect("fib"), 1);
    let mut all = 0;
    let mut in_fib = 0;
    for l in profile.lines().filter(|l| l.starts_with("stack\t")) {
        let f: Vec<&str> = l.split('\t').collect();
        let count: i64 = f[1].parse().unwrap();
        all += count;
        if f[2].split(' ').any(|x| x.parse::<i64>().unwrap() == fib) {
            in_fib += count;
        }
    }
    assert!(all >= 5 && in_fib * 2 > all, "{in_fib} of {all} looks were in fib:\n{profile}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn threads_have_lists_of_their_own() {
    let dir = built("threads", "threads", &[]);
    let out = dir.join("t.pplprof");
    let run = Command::new(dir.join("threads")).current_dir(&dir).env("PPL_PROFILE_OUT", &out).output().unwrap();
    assert!(run.status.success(), "{}", text(&run.stderr));
    assert_eq!(text(&run.stdout), "true\n");
    let profile = std::fs::read_to_string(&out).unwrap();
    let job = number(&row(&profile, "threads.job").expect("job"), 1);
    let spin = number(&row(&profile, "threads.spin").expect("spin"), 1);
    // A thread's path starts at the function that it was started with, and
    // never has the functions of the other one in it.
    let mut seen = 0;
    for l in profile.lines().filter(|l| l.starts_with("stack\t")) {
        let f: Vec<&str> = l.split('\t').collect();
        let path: Vec<i64> = f[2].split(' ').map(|x| x.parse().unwrap()).collect();
        if path.contains(&spin) {
            assert_eq!(path, vec![job, spin], "{l}");
            seen += f[1].parse::<i64>().unwrap();
        }
    }
    assert!(seen > 0, "{profile}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn what_cannot_have_a_profile_is_refused() {
    let dir = work_dir("refused");
    std::fs::write(dir.join("a.ppl"), "export c fn one(): int { return 1; }\n").unwrap();
    let lib = pplc(&dir, &["build", "a.ppl", "--lib=static", "--profile"]);
    assert!(!lib.status.success() && text(&lib.stderr).contains("`--profile` is for programs"), "{}", text(&lib.stderr));
    let none = pplc(&dir, &["profile", "a.ppl"]);
    assert_eq!(none.status.code(), Some(1));
    assert!(text(&none.stderr).contains("a.ppl is no profile"), "{}", text(&none.stderr));
    let _ = std::fs::remove_dir_all(&dir);
}
