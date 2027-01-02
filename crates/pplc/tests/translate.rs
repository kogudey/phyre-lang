//! Texts in other languages (section 19.26): `__()`, the .pot file that a
//! build writes, the .po files that it reads, and the language a program
//! picks when it runs.
//!
//! The files are in `tests/translate`. `shop` is a project; `shop.pot` and
//! `shop.txt` are what must come out of it, and `shop.tr.po` its Turkish.
//!
//! `__()` is in the compiler written in PPL only, so the tests use that
//! compiler: the one that `PPLC_TEST_BIN` names, or one built from
//! `selfhost/` when that is not set.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::OnceLock;

fn data() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/translate")
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

fn read(p: impl AsRef<Path>) -> String {
    std::fs::read_to_string(p.as_ref()).unwrap_or_else(|e| panic!("{}: {}", p.as_ref().display(), e))
}

/// The compiler written in PPL.
fn compiler() -> &'static Path {
    static EXE: OnceLock<PathBuf> = OnceLock::new();
    EXE.get_or_init(|| {
        if let Ok(exe) = std::env::var("PPLC_TEST_BIN") {
            return exe.into();
        }
        let exe = Path::new(env!("CARGO_TARGET_TMPDIR")).join("pplc-ppl-translate");
        let out = Command::new(env!("CARGO_BIN_EXE_pplc"))
            .args(["-c", ".", "-o"])
            .arg(&exe)
            .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../selfhost"))
            .output()
            .unwrap();
        assert!(out.status.success(), "building selfhost failed:\n{}", text(&out.stderr));
        exe
    })
}

fn pplc(dir: &Path, args: &[&str]) -> Output {
    Command::new(compiler()).args(args).current_dir(dir).output().unwrap()
}

fn build(dir: &Path, args: &[&str]) -> Output {
    let out = pplc(dir, args);
    assert!(out.status.success(), "{:?} failed:\n{}", args, text(&out.stderr));
    out
}

/// What the program prints in a language: `set` is the whole of its
/// environment that says something about one.
fn run(exe: &Path, set: &[(&str, &str)]) -> String {
    let mut c = Command::new(exe);
    for v in ["LANGUAGE", "LC_ALL", "LC_MESSAGES", "LANG"] {
        c.env_remove(v);
    }
    let out = c.envs(set.iter().copied()).output().unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
    text(&out.stdout)
}

fn work_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("pplc-translate-{}-{}", name, std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Copies a folder of the test data into a new folder of its own.
fn copy_of(name: &str, to: &str) -> PathBuf {
    fn copy(from: &Path, to: &Path) {
        std::fs::create_dir_all(to).unwrap();
        for e in std::fs::read_dir(from).unwrap().map(Result::unwrap) {
            let at = to.join(e.file_name());
            if e.path().is_dir() {
                copy(&e.path(), &at);
            } else {
                std::fs::copy(e.path(), at).unwrap();
            }
        }
    }
    let d = work_dir(to);
    copy(&data().join(name), &d);
    d
}

const TURKISH: &[(&str, &str)] = &[("LANG", "tr_TR.UTF-8")];

#[test]
fn without_a_po_folder_nothing_is_written() {
    let d = copy_of("shop", "none");
    build(&d, &["-c", ".", "-o", "shop"]);
    assert!(!d.join("po").exists());
    assert_eq!(run(&d.join("shop"), TURKISH), read(data().join("shop.txt")));
}

#[test]
fn a_build_writes_the_pot_file_when_a_text_changed() {
    let d = copy_of("shop", "pot");
    let pot = d.join("po/greet.pot");
    std::fs::create_dir(d.join("po")).unwrap();
    // Not by looking at it or running it.
    build(&d, &["check", "main.ppl"]);
    build(&d, &["run", "main.ppl"]);
    assert!(!pot.exists());
    let out = build(&d, &["-c", ".", "-o", "shop"]);
    assert!(text(&out.stderr).contains("po/greet.pot: 16 new texts\n"), "{}", text(&out.stderr));
    assert_eq!(read(&pot), read(data().join("shop.pot")));

    // The same texts: the file is left alone, also when they have moved.
    let marked = read(&pot) + "# still the old file\n";
    std::fs::write(&pot, &marked).unwrap();
    let main = read(d.join("main.ppl"));
    std::fs::write(d.join("main.ppl"), format!("// A line more.\n\n{}", main)).unwrap();
    let out = build(&d, &["-c", ".", "-o", "shop"]);
    assert_eq!(text(&out.stderr), "");
    assert_eq!(read(&pot), marked);

    // Another text: written, and said.
    std::fs::write(d.join("main.ppl"), main.replace("__(\"Save\")", "__(\"Store\")")).unwrap();
    let out = build(&d, &["-c", ".", "-o", "shop"]);
    assert!(text(&out.stderr).contains("po/greet.pot: 1 new text, 1 gone\n"), "{}", text(&out.stderr));
    let now = read(&pot);
    assert!(now.contains("msgid \"Store\"\n") && !now.contains("msgid \"Save\"\n"));

    // And without a build, which needs no folder.
    std::fs::write(d.join("main.ppl"), &main).unwrap();
    std::fs::remove_dir_all(d.join("po")).unwrap();
    build(&d, &["pot"]);
    assert_eq!(read(&pot), read(data().join("shop.pot")));
}

#[test]
fn a_program_picks_the_language_as_gettext_does() {
    let d = copy_of("shop", "language");
    std::fs::create_dir(d.join("po")).unwrap();
    std::fs::copy(data().join("shop.tr.po"), d.join("po/tr.po")).unwrap();
    std::fs::write(d.join("po/de.po"), "msgid \"\"\nmsgstr \"Language: de\\n\"\n\nmsgid \"Save\"\nmsgstr \"Speichern\"\n").unwrap();
    build(&d, &["-c", ".", "-o", "shop"]);
    let exe = d.join("shop");
    let turkish = read(data().join("shop.tr.txt"));
    let written = read(data().join("shop.txt"));
    let german = written.replace("Save", "Speichern");
    // Its first language, then what that one lacks.
    let both = turkish.replace("Kaydet", "Speichern");
    let cases: &[(&[(&str, &str)], &str)] = &[
        (&[], &written),
        (&[("LANG", "C")], &written),
        (&[("LANG", "tr_TR.UTF-8")], &turkish),
        (&[("LANG", "tr")], &turkish),
        (&[("LANG", "tr_CY@euro")], &turkish),
        (&[("LANG", "de_AT.UTF-8")], &german),
        (&[("LANG", "fr_FR.UTF-8")], &written),
        (&[("LANG", "de_DE.UTF-8"), ("LC_MESSAGES", "tr_TR.UTF-8")], &turkish),
        (&[("LC_MESSAGES", "de_DE.UTF-8"), ("LC_ALL", "tr_TR.UTF-8")], &turkish),
        (&[("LC_ALL", ""), ("LANG", "tr_TR.UTF-8")], &turkish),
        (&[("LANG", "en_US.UTF-8"), ("LANGUAGE", "de:tr")], &both),
        (&[("LANG", "en_US.UTF-8"), ("LANGUAGE", "fr:tr")], &turkish),
        // What stands in the program is English.
        (&[("LANG", "en_US.UTF-8"), ("LANGUAGE", "en:tr")], &written),
        // `C` is no language, whatever LANGUAGE says.
        (&[("LANG", "C"), ("LANGUAGE", "tr")], &written),
        (&[("LANGUAGE", "tr")], &written),
    ];
    for (set, want) in cases {
        assert_eq!(run(&exe, set), *want, "with {:?}", set);
    }

    // The files are in the program.
    std::fs::remove_dir_all(d.join("po")).unwrap();
    assert_eq!(run(&exe, TURKISH), turkish);
}

#[test]
fn a_po_file_is_checked() {
    let d = copy_of("wrong", "wrong");
    let out = pplc(&d, &["-c", ".", "-o", "wrong"]);
    assert!(!out.status.success());
    assert_eq!(text(&out.stderr), read(data().join("wrong.txt")));
    // Without the files that cannot be read, warnings alone.
    for bad in ["de", "es", "fr"] {
        std::fs::remove_file(d.join(format!("po/{}.po", bad))).unwrap();
    }
    let out = build(&d, &["-c", ".", "-o", "wrong"]);
    let said = text(&out.stderr);
    assert_eq!(said.split("po/wrong.pot").next().unwrap(), read(data().join("warned.txt")));
}

#[test]
fn what_cannot_be_translated_is_refused() {
    let out = pplc(&data(), &["check", "misuse.ppl"]);
    assert!(!out.status.success());
    assert_eq!(text(&out.stderr), read(data().join("misuse.txt")));
}

#[test]
fn a_program_may_have_its_own_function_of_that_name() {
    let out = build(&data(), &["run", "own.ppl"]);
    assert_eq!(text(&out.stdout), "[a]\n");
}

#[test]
fn a_restricted_build_reads_po_files_and_writes_nothing() {
    let d = copy_of("shop", "restricted");
    std::fs::create_dir(d.join("po")).unwrap();
    std::fs::copy(data().join("shop.tr.po"), d.join("po/tr.po")).unwrap();
    let out = build(&d, &["-c", ".", "--restricted", "-o", "shop"]);
    assert_eq!(text(&out.stderr), "");
    assert!(!d.join("po/greet.pot").exists());
    assert_eq!(run(&d.join("shop"), TURKISH), read(data().join("shop.tr.txt")));
}

/// The same project as a script for browsers, run by node, whose language
/// comes from the same variables.
#[test]
#[cfg(unix)]
fn a_script_is_translated_too() {
    if !Command::new("node").arg("--version").output().is_ok_and(|o| o.status.success()) {
        eprintln!("skipped: there is no node");
        return;
    }
    let d = copy_of("shop", "script");
    std::fs::create_dir(d.join("po")).unwrap();
    std::fs::copy(data().join("shop.tr.po"), d.join("po/tr.po")).unwrap();
    let ppljs = d.join("ppljs");
    std::os::unix::fs::symlink(compiler(), &ppljs).unwrap();
    let out = Command::new(&ppljs).args(["-c", ".", "-o", "shop.js"]).current_dir(&d).output().unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(read(d.join("po/greet.pot")), read(data().join("shop.pot")));
    for (language, want) in [("tr_TR.UTF-8", "shop.tr.txt"), ("en_US.UTF-8", "shop.txt")] {
        let out = Command::new("node")
            .arg("shop.js")
            .current_dir(&d)
            .env_remove("LANGUAGE")
            .env_remove("LC_MESSAGES")
            .env("LC_ALL", language)
            .output()
            .unwrap();
        assert_eq!(text(&out.stdout), read(data().join(want)));
    }
}

/// A plugin, built once for these tests.
fn plugin(name: &str) -> String {
    let exe = work_dir(&format!("plugin-{}", name)).join(name);
    build(&data().join("../../../../plugins"), &["build", &format!("{}.ppl", name), "-o", exe.to_str().unwrap()]);
    exe.display().to_string()
}

/// The texts of `html` and `ui` blocks are for translators by themselves, `translate` leaves some
/// out, and a library with a folder `po` brings its own translations.
#[test]
fn blocks_and_libraries_are_translated() {
    let d = work_dir("blocks");
    for f in ["app/project.ini", "app/main.ppl", "app/screen.ppl", "app/po/tr.po", "words/project.ini", "words/card.ppl", "words/plain.ppl", "words/po/tr.po"] {
        let to = d.join(f);
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::copy(data().join("blocks").join(f), to).unwrap();
    }
    let app = d.join("app");
    let (html, ui) = (plugin("html"), plugin("ui"));
    let args = ["-c", ".", "-o", "app", "-dsl:html", &html, "-dsl:ui", &ui];
    let out = build(&app, &args);
    assert!(!text(&out.stderr).contains("warning"), "{}", text(&out.stderr));
    let got = format!("{}=====\n{}", run(&app.join("app"), &[("LC_ALL", "tr_TR.UTF-8")]), run(&app.join("app"), &[]));
    let want = read(data().join("blocks/expected.txt"));
    assert!(got == want, "--- want\n{}\n--- got\n{}", want, got);
    // The list has the texts of the blocks, and none of the library.
    let pot = read(app.join("po/app.pot"));
    assert!(pot.contains("msgid \"Only {left} of {name} left\"") && pot.contains("msgid \"Send it\""), "{}", pot);
    assert!(!pot.contains("says hello") && !pot.contains("Phyre Wolf"), "{}", pot);
    // A translation that loses a value is told.
    let po = read(app.join("po/tr.po"));
    std::fs::write(app.join("po/tr.po"), po.replace("için yalnızca {left} kaldı", "kaldı")).unwrap();
    let out = build(&app, &args);
    assert!(text(&out.stderr).contains("the translation has lost `{left}`"), "{}", text(&out.stderr));
    // Without the folder the blocks are as they were written.
    std::fs::remove_dir_all(app.join("po")).unwrap();
    build(&app, &args);
    // In the JavaScript block the texts stand in the code then, and in no list.
    let page = |t: &str| t.lines().filter(|l| !l.starts_with("var I")).collect::<Vec<_>>().join("\n");
    let plain = want.split("=====\n").nth(1).unwrap().replace("lines of one", "lines of\n               one");
    assert_eq!(page(&run(&app.join("app"), &[("LC_ALL", "tr_TR.UTF-8")])), page(&plain));
    let _ = std::fs::remove_dir_all(&d);
}

/// `std.language`: a program chooses the language itself, also for the plural forms, and goes back.
#[test]
fn a_program_chooses_its_language() {
    let d = work_dir("chosen");
    std::fs::create_dir_all(d.join("po")).unwrap();
    for f in ["main.ppl", "project.ini", "po/tr.po", "po/ga.po"] {
        std::fs::copy(data().join("chosen").join(f), d.join(f)).unwrap();
    }
    build(&d, &["-c", ".", "-o", "chosen"]);
    let middle = "[tr] Merhaba 1 dosya 2 dosya 8 dosya\n[ga] Dia duit 1 chomhad 2 chomhad 8 gcomhad\n[en] Hello 1 file 2 files 8 files\n[de] Hello 1 file 2 files 8 files\n";
    let turkish = "[] Merhaba 1 dosya 2 dosya 8 dosya\n";
    let plain = "[] Hello 1 file 2 files 8 files\n";
    assert_eq!(run(&d.join("chosen"), &[("LANG", "tr_TR.UTF-8")]), format!("{turkish}{middle}{turkish}"));
    assert_eq!(run(&d.join("chosen"), &[]), format!("{plain}{middle}{plain}"));
    let _ = std::fs::remove_dir_all(&d);
}
