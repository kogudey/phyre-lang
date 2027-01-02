//! std.ui, the desktop windows of lib/std/ui.ppl and lib/std/ui/: the
//! tests in `tests/ui`, run with `pplc test`, the css plugin
//! (plugins/css.ppl) and SDL's offscreen video driver, so they need no
//! screen; a `<:css` block with a mistake; and the theme compiled from
//! lib/std/ui/theme.css being up to date. `tests/ui_terminal` is a program that
//! shows itself in a terminal, on a pseudo-terminal that `drive.py` opens.
//!
//! The tests build with the compiler written in PPL (the one
//! `PPLC_TEST_BIN` names, or one built from `selfhost/`). The window tests
//! need SDL3 (`pkg-config sdl3`); without it they only
//! say that they were skipped.

#![cfg(target_os = "linux")]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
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
        let exe = Path::new(env!("CARGO_TARGET_TMPDIR")).join("pplc-ppl-ui");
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

fn build_plugin(name: &str) -> PathBuf {
    let exe = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{}-plugin", name));
    let out = Command::new(compiler())
        .arg("build")
        .arg(format!("plugins/{}.ppl", name))
        .arg("-o")
        .arg(&exe)
        .current_dir(root())
        .env_remove("PPL_LIB_DIR")
        .output()
        .unwrap();
    assert!(out.status.success(), "building the {} plugin failed:\n{}", name, text(&out.stderr));
    exe
}

/// The css plugin, built once.
fn plugin() -> &'static Path {
    static EXE: OnceLock<PathBuf> = OnceLock::new();
    EXE.get_or_init(|| build_plugin("css"))
}

/// The ui plugin, built once.
fn ui_plugin() -> &'static Path {
    static EXE: OnceLock<PathBuf> = OnceLock::new();
    EXE.get_or_init(|| build_plugin("ui"))
}

/// The panel of the ui plugin, beside a copy of the plugin, and that copy.
fn ui_with_panel() -> &'static Path {
    static EXE: OnceLock<PathBuf> = OnceLock::new();
    EXE.get_or_init(|| {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("ui-dsl");
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::remove_file(dir.join("ui"));
        std::fs::copy(ui_plugin(), dir.join("ui")).unwrap();
        let out = Command::new(compiler())
            .args(["build", "plugins/ui_view/main.ppl", "-dsl:css"])
            .arg(plugin())
            .arg("-dsl:ui")
            .arg(ui_plugin())
            .arg("-o")
            .arg(dir.join("ui-view"))
            .current_dir(root())
            .env_remove("PPL_LIB_DIR")
            .output()
            .unwrap();
        assert!(out.status.success(), "building ui-view failed:\n{}", text(&out.stderr));
        dir.join("ui")
    })
}

/// The program that the test `dock` shows inside another one.
fn tool() -> PathBuf {
    let exe = Path::new(env!("CARGO_TARGET_TMPDIR")).join("ui-tool");
    let out = Command::new(compiler())
        .args(["build", "crates/pplc/tests/ui_tool/main.ppl", "-o"])
        .arg(&exe)
        .current_dir(root())
        .env_remove("PPL_LIB_DIR")
        .output()
        .unwrap();
    assert!(out.status.success(), "building the docked program failed:\n{}", text(&out.stderr));
    exe
}

fn has_sdl3() -> bool {
    Command::new("pkg-config")
        .args(["--exists", "sdl3"])
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

#[test]
fn ui_tests_pass() {
    if !has_sdl3() {
        eprintln!("skipped: SDL3 is not installed (pkg-config sdl3)");
        return;
    }
    let work = Path::new(env!("CARGO_TARGET_TMPDIR")).join("ui-tests");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).unwrap();
    for f in ["project.ini", "main.ppl", "css_test.ppl", "decimal_test.ppl", "look_test.ppl"] {
        std::fs::copy(root().join("crates/pplc/tests/ui").join(f), work.join(f)).unwrap();
    }
    let out = Command::new(compiler())
        .args(["test", ".", "-dsl:css"])
        .arg(plugin())
        .arg("-dsl:ui")
        .arg(ui_plugin())
        .current_dir(&work)
        .env("PPL_TEST_TOOL", tool())
        .env("SDL_VIDEODRIVER", "offscreen").env("PPL_UI_INI", "")
        .env_remove("PPL_LIB_DIR")
        .output()
        .unwrap();
    let all = text(&out.stdout) + &text(&out.stderr);
    assert!(out.status.success(), "the std.ui tests failed:\n{}", all);
    assert!(all.contains(" 0 failed"), "{}", all);
    assert!(!all.contains("FAIL"), "{}", all);
    // The window test wrote what it showed.
    let shot = std::fs::read(work.join("ui-test.bmp")).unwrap();
    assert_eq!(&shot[..2], b"BM");
}

#[test]
fn css_blocks_report_mistakes_at_their_place() {
    let work = Path::new(env!("CARGO_TARGET_TMPDIR")).join("ui-css-mistake");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).unwrap();
    std::fs::write(
        work.join("main.ppl"),
        "import std.ui.css;\n\ncss.sheet s = <:css\n    button {\n        colr: red;\n    }\n:>;\necho s.rules.length, \"\\n\";\ncss.sheet t = <:css a { color: #12; } :>;\n",
    )
    .unwrap();
    let out = Command::new(compiler())
        .arg("-dsl:css")
        .arg(plugin())
        .args(["build", "main.ppl", "-o", "main"])
        .current_dir(&work)
        .env_remove("PPL_LIB_DIR")
        .output()
        .unwrap();
    assert!(!out.status.success());
    let err = text(&out.stderr);
    assert!(err.contains("main.ppl:5:9: error: `colr` is not a supported property"), "{}", err);
    assert!(err.contains("main.ppl:9:32: error: `#12` is not a color"), "{}", err);
}

#[test]
fn ui_blocks_report_mistakes_at_their_place() {
    let work = Path::new(env!("CARGO_TARGET_TMPDIR")).join("ui-dsl-mistake");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).unwrap();
    let errors = |program: &str| -> Vec<String> {
        std::fs::write(work.join("main.ppl"), program).unwrap();
        let out = Command::new(compiler())
            .args(["check", "main.ppl", "-dsl:ui"])
            .arg(ui_plugin())
            .current_dir(&work)
            .env_remove("PPL_LIB_DIR")
            .output()
            .unwrap();
        text(&out.stderr).lines().filter(|l| l.contains(": error: ")).map(String::from).collect()
    };
    // What the plugin finds.
    assert_eq!(
        errors("import std.ui.dom.{element};\nclass s extends element {\n    use <:ui\n        tab x [ ]\n        input a [] input a []\n        label [ label [] ]\n        autocomplete b [ ]\n        button c [ click: \"x\" ]\n        dialog [ ]\n    :>;\n    fn f() { this.nothing.x = 1; }\n}\n"),
        [
            "main.ppl:4:9: error: a `tab` goes into `tabs`",
            "main.ppl:5:26: error: there are two components called `a` here; give one of them another name",
            "main.ppl:6:17: error: a `label` cannot hold other components",
            "main.ppl:7:9: error: an `autocomplete` needs `options`",
            "main.ppl:9:9: error: a `dialog` here needs a name, so that the program can show it",
        ]
    );
    // What the mode for std.ui was called at first.
    assert_eq!(
        errors("import std.ui.dom.{element};\nelement e = <:ui:desktop label a [] :>;\n"),
        ["main.ppl:2:26: error: write `<:ui`: the mode `desktop` is gone, since a screen of std.ui is not only for desktops (section 14.18)"]
    );
    // What the compiler finds in the plugin's code: a property and a
    // handler that do not exist, a value of another type, and a member.
    assert_eq!(
        errors("import std.ui.dom.{element};\nclass s extends element {\n    int n = 1;\n    use <:ui\n        input a [ valeu: \"x\" ]\n        button b [ click: nothing ]\n        checkbox c [ checked: $n ]\n    :>;\n    fn f() { this.a.value = 1; this.d.text = \"\"; }\n}\n"),
        [
            "main.ppl:5:19: error: class `input` has no field `valeu`; did you mean `value`?",
            "main.ppl:6:27: error: class `s` has no method `nothing`",
            "main.ppl:7:32: error: expected `bool`, found `int`",
            "main.ppl:9:29: error: expected `string`, found `int`",
            "main.ppl:9:37: error: class `s` has no field `d`",
        ]
    );
}

#[test]
fn events_are_typed() {
    // A handler for the wrong kind of event, a field its event lacks and a
    // kind that does not exist are compile errors. They come before any C
    // is compiled, so this needs no SDL.
    let work = Path::new(env!("CARGO_TARGET_TMPDIR")).join("ui-typed-events");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).unwrap();
    std::fs::write(
        work.join("main.ppl"),
        "import std.ui;\nimport std.ui.widget.{button, input};\n\nbutton ok = new button(\"OK\");\nok.on(ui.event.click, fn(ui.key_event e) { echo e.key; });\ninput name = new input();\nname.on(ui.event.change, fn(ui.change_event e) { echo e.x; });\nok.on(ui.event.clik, fn(ui.mouse_event e) {});\n",
    )
    .unwrap();
    let out = Command::new(compiler())
        .args(["build", "main.ppl", "-o", "main"])
        .current_dir(&work)
        .env_remove("PPL_LIB_DIR")
        .output()
        .unwrap();
    assert!(!out.status.success());
    let err = text(&out.stderr);
    assert!(err.contains("main.ppl:5:23: error: expected `fn(mouse_event): void`, found `fn(key_event): void`"), "{}", err);
    assert!(err.contains("main.ppl:7:57: error: class `change_event` has no field `x`"), "{}", err);
    assert!(err.contains("main.ppl:8:16: error: class `event` has no static property or constant `clik`"), "{}", err);
}

#[test]
fn css_blocks_compile_without_windows() {
    // std.ui.css alone needs no SDL, so a program that only reads styles
    // builds anywhere.
    let work = Path::new(env!("CARGO_TARGET_TMPDIR")).join("ui-css-only");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).unwrap();
    std::fs::write(
        work.join("main.ppl"),
        "import std.ui.css;\n\ncss.value c = css.rgb(1, 2, 3);\ncss.sheet s = <:css .a > b:hover { color: $c; margin: 1px 2px; } --x: 4px; :>;\necho s.rules.length, \" \", s.own.length, \" \", (s.rules.get(0) ?? css.rule(selectors: [], declarations: [])).declarations.length, \"\\n\";\nif (p = css.parse('a { width: 10 }') is) {\n    error: echo p.message, \"\\n\";\n    default: echo \"parsed\\n\";\n}\n",
    )
    .unwrap();
    let out = Command::new(compiler())
        .arg("-dsl:css")
        .arg(plugin())
        .args(["run", "main.ppl"])
        .current_dir(&work)
        .env_remove("PPL_LIB_DIR")
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(text(&out.stdout), "1 1 5\na length needs a unit, as `10px`\n");
}

#[test]
fn theme_is_up_to_date() {
    let out = Command::new(compiler())
        .args(["run", "tools/gen_ui_theme.ppl", "--check"])
        .current_dir(root())
        .env_remove("PPL_LIB_DIR")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}{}",
        text(&out.stdout),
        text(&out.stderr)
    );
}

/// The code editor knows PPL's keywords from a list of its own, since the
/// standard library cannot use the compiler: the same as the lexer's, and
/// `parent`, which is a name to the lexer.
#[test]
fn the_editor_knows_every_keyword() {
    let words = |file: &str| -> Vec<String> {
        let t = std::fs::read_to_string(root().join(file)).unwrap();
        let from = t.find("static readonly set<string> keywords = set(").unwrap();
        let list = &t[from..from + t[from..].find(");").unwrap()];
        list.split('"').skip(1).step_by(2).map(String::from).collect()
    };
    let mut lexer = words("selfhost/syntax/lexer.ppl");
    lexer.push("parent".to_string());
    lexer.sort();
    let mut editor = words("lib/std/ui/code_colors.ppl");
    editor.sort();
    assert_eq!(editor, lexer);
}

/// pide, the IDE in `../pide/`, beside this repository: its own tests, with projects in new folders
/// that they build with the compiler under test.
#[test]
fn pide_tests_pass() {
    if !has_sdl3() {
        eprintln!("skipped: SDL3 is not installed (pkg-config sdl3)");
        return;
    }
    // pide itself, which is the server of the web project that a test runs.
    let program = Path::new(env!("CARGO_TARGET_TMPDIR")).join("ui-pide");
    let built = Command::new(compiler())
        .args(["-c", "../pide", "-o"])
        .arg(&program)
        .arg("-dsl:css")
        .arg(plugin())
        .arg("-dsl:ui")
        .arg(ui_plugin())
        .current_dir(root())
        .env_remove("PPL_LIB_DIR")
        .output()
        .unwrap();
    assert!(built.status.success(), "building pide failed:\n{}{}", text(&built.stdout), text(&built.stderr));
    let out = Command::new(compiler())
        .args(["test", "../pide", "-dsl:css"])
        .arg(plugin())
        .arg("-dsl:ui")
        .arg(ui_plugin())
        .current_dir(root())
        .env("PIDE_PPLC", std::fs::canonicalize(compiler()).unwrap())
        .env("PIDE_UI", ui_with_panel())
        .env("PIDE_PROGRAM", &program)
        .env("SDL_VIDEODRIVER", "offscreen").env("PPL_UI_INI", "")
        .env_remove("PPL_LIB_DIR")
        .output()
        .unwrap();
    let all = text(&out.stdout) + &text(&out.stderr);
    assert!(out.status.success() && all.contains(" 0 failed"), "the tests of pide failed:\n{}", all);
}

/// The other programs of the repository that have a window and tests of their
/// own: mdview, whose page draws itself, and pwm, which needs Xvfb for most.
#[test]
fn mdview_and_pwm_tests_pass() {
    if !has_sdl3() {
        eprintln!("skipped: SDL3 is not installed (pkg-config sdl3)");
        return;
    }
    for program in ["../mdview", "../pwm"] {
        let out = Command::new(compiler())
            .args(["test", program, "-dsl:css"])
            .arg(plugin())
            .arg("-dsl:ui")
            .arg(ui_plugin())
            .current_dir(root())
            .env("SDL_VIDEODRIVER", "offscreen").env("PPL_UI_INI", "")
            .env_remove("PPL_LIB_DIR")
            .output()
            .unwrap();
        let all = text(&out.stdout) + &text(&out.stderr);
        assert!(out.status.success() && all.contains(" 0 failed"), "the tests of {program} failed:\n{all}");
    }
}

/// What `pplc new` makes can be built as it is, and is in the style of
/// `pplc fmt`.
#[test]
fn new_projects_build() {
    let work = Path::new(env!("CARGO_TARGET_TMPDIR")).join("ui-new");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).unwrap();
    let html = build_plugin("html");
    let run = |dir: &Path, args: &[&str]| {
        let out = Command::new(std::fs::canonicalize(compiler()).unwrap())
            .args(args)
            .current_dir(dir)
            .env_remove("PPL_LIB_DIR")
            .output()
            .unwrap();
        assert!(out.status.success(), "{:?}:\n{}{}", args, text(&out.stdout), text(&out.stderr));
        assert_eq!(text(&out.stderr), "", "{:?}", args);
        text(&out.stdout)
    };
    for (kind, name) in [("console", "one"), ("desktop", "two 2"), ("web", "three")] {
        run(&work, &["new", kind, name]);
        let dir = work.join(name);
        run(&dir, &["fmt", "--check", "."]);
        for f in std::fs::read_dir(&dir).unwrap() {
            let p = f.unwrap().path();
            if p.is_file() {
                let t = std::fs::read_to_string(&p).unwrap();
                assert!(!t.contains("__"), "{}:\n{}", p.display(), t);
            }
        }
        let mut args = vec!["-c", ".", "-o", "out"];
        if kind == "web" {
            args.extend(["--site", "-dsl:html", html.to_str().unwrap()]);
        } else if kind == "desktop" {
            if !has_sdl3() {
                continue;
            }
            args.extend(["-dsl:css", plugin().to_str().unwrap(), "-dsl:ui", ui_plugin().to_str().unwrap()]);
        }
        run(&dir, &args);
    }
    let out = Command::new(work.join("one/out")).output().unwrap();
    assert_eq!(text(&out.stdout), "Hello from one!\n");
}

/// The UI designer in `plugins/ui_view`, the panel of the ui plugin.
#[test]
fn ui_view_tests_pass() {
    if !has_sdl3() {
        eprintln!("skipped: SDL3 is not installed (pkg-config sdl3)");
        return;
    }
    let out = Command::new(compiler())
        .args(["test", "plugins/ui_view", "-dsl:css"])
        .arg(plugin())
        .arg("-dsl:ui")
        .arg(ui_plugin())
        .current_dir(root())
        .env("PIDE_PPLC", std::fs::canonicalize(compiler()).unwrap())
        .env("PIDE_UI", ui_plugin())
        .env("SDL_VIDEODRIVER", "offscreen").env("PPL_UI_INI", "")
        .env_remove("PPL_LIB_DIR")
        .output()
        .unwrap();
    let all = text(&out.stdout) + &text(&out.stderr);
    assert!(out.status.success() && all.contains(" 0 failed"), "the tests of ui_view failed:\n{}", all);
}

/// The HTML designer in `plugins/html_view`, the panel of the html plugin. It draws with the
/// engine of the browser, a project of its own beside this one.
#[test]
fn html_view_tests_pass() {
    if !has_sdl3() || !root().join("../phyre-wolf/engine/project.ini").exists() {
        eprintln!("skipped: SDL3 is not installed, or the browser's sources are not there");
        return;
    }
    let out = Command::new(compiler())
        .args(["test", "plugins/html_view", "-dsl:css"])
        .arg(plugin())
        .arg("-dsl:ui")
        .arg(ui_plugin())
        .current_dir(root())
        .env("SDL_VIDEODRIVER", "offscreen")
        .env("PPL_UI_INI", "")
        .env_remove("PPL_LIB_DIR")
        .output()
        .unwrap();
    let all = text(&out.stdout) + &text(&out.stderr);
    assert!(out.status.success() && all.contains(" 0 failed"), "the tests of html_view failed:\n{}", all);
}

/// A program may have worker threads beside docks, menus and pictures: std.ui
/// keeps nothing in static properties that a handler changes.
#[test]
fn threads_beside_docks() {
    let work = Path::new(env!("CARGO_TARGET_TMPDIR")).join("ui-threads");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).unwrap();
    std::fs::write(
        work.join("main.ppl"),
        r#"import std.time;
import std.ui;
import std.ui.dock.{dock};
import std.ui.widget.{menu, menubar};

class jobs {
    public static readonly channel<string> done = channel<string>(capacity: 4);
}

fn work() {
    array<string> a = ["x"].map(fn(string s) => s + "y");
    jobs.done.send(a.join(""));
    ui.wake();
}

ui.app app = new ui.app();
ui.window w = try app.open("threads", 100, 100);
dock d = new dock(["true"]);
w.body.append(d);
menubar b = new menubar();
menu m = b.add("Program");
m.add("Again", fn() {
    d.stop();
    d.start();
    discard app.open("other", 10, 10);
} using (d, app));
w.menu_bar = b;
app.on_wake(fn() {
    d.close();
    app.quit();
} using (app, d));
thread<void> h = spawn work();
!void ended = app.run();
wait h;
"#,
    )
    .unwrap();
    let out = Command::new(compiler())
        .args(["check", "main.ppl"])
        .current_dir(&work)
        .env_remove("PPL_LIB_DIR")
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
}

/// What std.ui declares of SDL3 itself, against SDL3's own headers.
#[test]
fn sdl3_is_as_it_is_declared() {
    if !has_sdl3() {
        eprintln!("skipped: SDL3 is not installed (pkg-config sdl3)");
        return;
    }
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let flags = Command::new("pkg-config").args(["--cflags", "--libs", "sdl3"]).output().unwrap();
    let flags = text(&flags.stdout);
    let said = |real: bool| {
        let exe = dir.join(if real { "sdl-real" } else { "sdl-own" });
        let mut cc = Command::new("cc");
        cc.args(["-std=gnu11", "-Werror=incompatible-pointer-types", "-Wno-unused", "-I"])
            .arg(root().join("lib/std/ui"))
            .arg(root().join("crates/pplc/tests/ui_sdl/check.c"))
            .arg("-o")
            .arg(&exe);
        if real {
            cc.arg("-DUI_SDL_HEADERS").args(flags.split_whitespace());
        }
        let out = cc.output().unwrap();
        assert!(out.status.success(), "{}", text(&out.stderr));
        text(&Command::new(&exe).output().unwrap().stdout)
    };
    assert_eq!(said(false), said(true));
}

/// The same components in a terminal: what shows is compared, as text.
#[test]
fn ui_shows_in_a_terminal() {
    let from = root().join("crates/pplc/tests/ui_terminal");
    let build = |screen: &str| {
        let work = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("ui-terminal-{}", screen));
        let _ = std::fs::remove_dir_all(&work);
        std::fs::create_dir_all(&work).unwrap();
        std::fs::copy(from.join("main.ppl"), work.join("main.ppl")).unwrap();
        let ini = format!("[project]\nname = parts\nstart = main.ppl\nlanguage = 2027\nscreen = {}\n", screen);
        std::fs::write(work.join("project.ini"), ini).unwrap();
        let out = Command::new(compiler()).args(["-c", "."]).current_dir(&work).env_remove("PPL_LIB_DIR").output().unwrap();
        assert_eq!(out.status.success(), screen != "x11", "{}", text(&out.stderr));
        (work.join("parts"), text(&out.stderr))
    };
    let (_, said) = build("x11");
    assert!(said.contains("project.ini:5: `screen` is `desktop`, `terminal` or `both`, found `x11`"), "{}", said);
    let out = Command::new("python3").arg(from.join("drive.py")).arg(build("both").0).arg(build("terminal").0).output().unwrap();
    let want = std::fs::read_to_string(from.join("screen.out")).unwrap();
    let got = text(&out.stdout);
    assert!(out.status.success() && got == want, "--- want\n{}\n--- got\n{}\n{}", want, got, text(&out.stderr));
}
