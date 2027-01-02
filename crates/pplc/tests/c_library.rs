//! `pplc -c --lib`: a PPL program built as a C library (section 15.6),
//! then used from the C program in tests/c_library/app.c, as a static and
//! as a shared library, and two such libraries in one C program.

mod common;

use std::path::Path;
use std::process::Command;

fn work_dir(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("pplc-clib-{}-{}", name, std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn build_and_run(lib_name: &str) {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/c_library");
    let work = work_dir(lib_name);
    let lib = work.join(lib_name);
    let out = Command::new(common::pplc_bin())
        .args(["-c", "main.ppl", ".", "--lib", "-o"])
        .arg(&lib)
        .current_dir(&src)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "pplc failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let header = std::fs::read_to_string(work.join("libgreet.h")).expect("the header is written");
    assert!(header.contains("int32_t twice(int32_t x);"), "{}", header);
    assert!(header.contains("int32_t vowels(char * s);"), "{}", header);
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".into());
    let app = work.join("app");
    let mut cmd = Command::new(&cc);
    cmd.args(["-Wall", "-Wextra", "-Werror", "-o"])
        .arg(&app)
        .arg(src.join("app.c"))
        .arg("-I")
        .arg(&work);
    if lib_name.ends_with(".so") {
        cmd.arg("-L").arg(&work).arg("-lgreet");
        cmd.arg(format!("-Wl,-rpath,{}", work.display()));
    } else {
        cmd.arg(&lib);
    }
    let o = cmd.args(["-pthread", "-lm"]).output().unwrap();
    assert!(
        o.status.success(),
        "the C program did not build:\n{}",
        String::from_utf8_lossy(&o.stderr)
    );
    let run = Command::new(&app).output().unwrap();
    assert!(run.status.success());
    let want = std::fs::read_to_string(src.join("expected.txt")).unwrap();
    assert_eq!(String::from_utf8_lossy(&run.stdout), want);
    let _ = std::fs::remove_dir_all(&work);
}

#[test]
fn static_library() {
    build_and_run("libgreet.a");
}

#[test]
fn shared_library() {
    build_and_run("libgreet.so");
}

#[test]
fn library_needs_an_export() {
    let work = work_dir("none");
    std::fs::write(work.join("main.ppl"), "echo \"no exports\\n\";\n").unwrap();
    let out = Command::new(common::pplc_bin())
        .args(["-c", "main.ppl", ".", "--lib"])
        .current_dir(&work)
        .output()
        .unwrap();
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("a library needs at least one `export c fn`"),
        "{}",
        err
    );
    let _ = std::fs::remove_dir_all(&work);
}

fn pplc(dir: &Path, args: &[&str]) -> std::process::Output {
    Command::new(common::pplc_bin())
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap()
}

/// Every library holds its own runtime and data, so two of them in one
/// program neither clash nor share anything, whatever their kinds.
#[test]
fn two_libraries_in_one_program() {
    let work = work_dir("two");
    for (name, start) in [("a", 10), ("b", 500)] {
        let d = work.join(name);
        std::fs::create_dir_all(&d).unwrap();
        // The same names in both, on purpose.
        let text = format!(
            "echo \"{n} ready\\n\";\nstatic int total = {s};\nfn add(int x): int {{ total += x; return total; }}\nexport c fn {n}_add(int32 x): int32 {{ return int32(add(x)); }}\n",
            n = name,
            s = start
        );
        std::fs::write(d.join("main.ppl"), text).unwrap();
        let out = format!("../lib{}", name);
        let o = pplc(&d, &["build", "main.ppl", "--lib=static,shared", "-o", &out]);
        assert!(
            o.status.success(),
            "pplc failed:\n{}",
            String::from_utf8_lossy(&o.stderr)
        );
    }
    std::fs::write(
        work.join("app.c"),
        "#include <stdio.h>\n#include \"liba.h\"\n#include \"libb.h\"\nint main(void) {\n    printf(\"%d\\n\", a_add(1));\n    printf(\"%d\\n\", b_add(1));\n    printf(\"%d\\n\", a_add(1));\n    return 0;\n}\n",
    )
    .unwrap();
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".into());
    for (a, b) in [("a", "a"), ("so", "so"), ("a", "so"), ("so", "a")] {
        let app = work.join(format!("app-{}-{}", a, b));
        let o = Command::new(&cc)
            .args(["-Wall", "-Wextra", "-Werror", "app.c", "-I.", "-o"])
            .arg(&app)
            .arg(work.join(format!("liba.{}", a)))
            .arg(work.join(format!("libb.{}", b)))
            .args(["-pthread", "-lm"])
            .current_dir(&work)
            .output()
            .unwrap();
        assert!(
            o.status.success(),
            "{} and {} do not link:\n{}",
            a,
            b,
            String::from_utf8_lossy(&o.stderr)
        );
        let run = Command::new(&app).output().unwrap();
        assert!(run.status.success());
        let mut lines: Vec<String> = String::from_utf8_lossy(&run.stdout)
            .lines()
            .map(String::from)
            .collect();
        lines.sort();
        assert_eq!(
            lines,
            ["11", "12", "501", "a ready", "b ready"],
            "{} and {}",
            a,
            b
        );
    }
    let _ = std::fs::remove_dir_all(&work);
}

/// The files that `--lib` makes, by its kinds and by `-o`.
#[test]
fn library_files() {
    let work = work_dir("files");
    std::fs::write(
        work.join("geo.ppl"),
        "export c fn one(): int32 { return 1; }\n",
    )
    .unwrap();
    let cases: [(&[&str], &[&str]); 8] = [
        (&["--lib"], &["libgeo.a", "libgeo.h"]),
        (&["--lib=static"], &["libgeo.a", "libgeo.h"]),
        (&["--lib=shared"], &["libgeo.h", "libgeo.so"]),
        (
            &["--lib=shared,static"],
            &["libgeo.a", "libgeo.h", "libgeo.so"],
        ),
        (&["--lib", "-o", "x.so"], &["x.h", "x.so"]),
        (&["-o", "x.so.2", "--lib=shared"], &["x.h", "x.so.2"]),
        (
            &["--lib=static,shared", "-o", "x.sound.a"],
            &["x.h", "x.sound.a", "x.sound.so"],
        ),
        (&["--lib=static", "-o", "plain"], &["plain", "plain.h"]),
    ];
    for (args, want) in cases {
        let mut all = vec!["build", "geo.ppl"];
        all.extend(args);
        let o = pplc(&work, &all);
        assert!(
            o.status.success(),
            "{:?}:\n{}",
            args,
            String::from_utf8_lossy(&o.stderr)
        );
        let mut made: Vec<String> = std::fs::read_dir(&work)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .filter(|n| n != "geo.ppl")
            .collect();
        made.sort();
        assert_eq!(made, want, "{:?}", args);
        for n in made {
            std::fs::remove_file(work.join(n)).unwrap();
        }
    }
    for (args, want) in [
        (
            &["--lib=dynamic"][..],
            "`--lib=` needs `static`, `shared` or `static,shared`, not `dynamic`",
        ),
        (&["--lib="], "`--lib=` needs"),
        (
            &["--lib=shared", "-o", "x.a"],
            "`--lib=shared` makes a shared library, but x.a is the name of a static one",
        ),
        (
            &["--lib=static", "-o", "x.so"],
            "`--lib=static` makes a static library, but x.so is the name of a shared one",
        ),
    ] {
        let mut all = vec!["build", "geo.ppl"];
        all.extend(args);
        let o = pplc(&work, &all);
        assert_eq!(o.status.code(), Some(2), "{:?}", args);
        let err = String::from_utf8_lossy(&o.stderr);
        assert!(err.contains(want), "{:?}: {}", args, err);
    }
    let _ = std::fs::remove_dir_all(&work);
}
