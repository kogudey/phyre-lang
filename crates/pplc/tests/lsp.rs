//! Talks to `pplc lsp` the way an editor does and checks its answers.

mod common;

use common::client::{json_str, pos, uri, workdir, Client};
use std::io::Write;
use std::path::Path;

const MAIN: &str = r#"import shapes;

record point {
    int x;
    int y = 0;
}

/// Counts things.
class counter {
    int n = 0;
    construct(int start) { this.n = start; }
    fn add(int by): int { this.n += by; return this.n; }
}

fn twice(int x): int {
    return x * 2;
}

fn show(?string s) {
    if (s is string) {
        echo s.length;
    }
}

point p = point(x: 1, y: 2);
counter c = new counter(start: 3);
echo c.add(by: 2), twice(p.x), shapes.area(4);
"#;

const SHAPES: &str = "fn area(int side): int {\n    return side * side;\n}\n";

#[test]
fn language_server() {
    let dir = workdir("main");
    let main = dir.join("main.ppl");
    std::fs::write(&main, MAIN).unwrap();
    std::fs::write(dir.join("shapes.ppl"), SHAPES).unwrap();
    let mu = uri(&main);
    let td = format!(r#"{{"uri":"{}"}}"#, mu);

    let mut c = Client::start();
    let init = c.request(
        "initialize",
        r#"{"capabilities":{"general":{"positionEncodings":["utf-16"]}}}"#,
    );
    assert!(init.contains(r#""positionEncoding":"utf-16""#), "{}", init);
    assert!(init.contains(r#""hoverProvider":true"#), "{}", init);
    c.notify("initialized", "{}");
    c.notify(
        "textDocument/didOpen",
        &format!(
            r#"{{"textDocument":{{"uri":"{}","languageId":"ppl","version":1,"text":{}}}}}"#,
            mu,
            json_str(MAIN)
        ),
    );
    let d = c.diagnostics(&mu, |_| true);
    assert!(
        d.contains(r#""diagnostics":[]"#),
        "a correct program has no errors: {}",
        d
    );

    // Hover: the narrowed type of a local, a function's head, a doc comment.
    let h = c.request(
        "textDocument/hover",
        &format!(
            r#"{{"textDocument":{},"position":{}}}"#,
            td,
            pos(MAIN, "s.length", 0)
        ),
    );
    assert!(h.contains("s: string"), "{}", h);
    let h = c.request(
        "textDocument/hover",
        &format!(
            r#"{{"textDocument":{},"position":{}}}"#,
            td,
            pos(MAIN, "twice(p", 1)
        ),
    );
    assert!(h.contains("fn twice(int x): int"), "{}", h);
    let h = c.request(
        "textDocument/hover",
        &format!(
            r#"{{"textDocument":{},"position":{}}}"#,
            td,
            pos(MAIN, "counter(start", 1)
        ),
    );
    assert!(h.contains("Counts things."), "{}", h);

    // Definition: a field through a value, a named argument, another file.
    let def = |c: &mut Client, needle: &str, delta: usize| {
        c.request(
            "textDocument/definition",
            &format!(
                r#"{{"textDocument":{},"position":{}}}"#,
                td,
                pos(MAIN, needle, delta)
            ),
        )
    };
    let r = def(&mut c, "p.x)", 2);
    assert!(r.contains(r#""start":{"character":8,"line":3}"#), "{}", r);
    let r = def(&mut c, "start: 3", 0);
    assert!(r.contains(r#""start":{"character":18,"line":10}"#), "{}", r);
    let r = def(&mut c, "area(4", 1);
    assert!(
        r.contains("shapes.ppl") && r.contains(r#""start":{"character":3,"line":0}"#),
        "{}",
        r
    );

    // References and rename of a record field, including the named argument.
    let r = c.request(
        "textDocument/references",
        &format!(
            r#"{{"textDocument":{},"position":{},"context":{{"includeDeclaration":true}}}}"#,
            td,
            pos(MAIN, "int x;", 4)
        ),
    );
    assert_eq!(r.matches(r#""uri""#).count(), 3, "{}", r);
    let r = c.request(
        "textDocument/rename",
        &format!(
            r#"{{"textDocument":{},"position":{},"newName":"left"}}"#,
            td,
            pos(MAIN, "int x;", 4)
        ),
    );
    assert_eq!(r.matches(r#""newText":"left""#).count(), 3, "{}", r);
    let r = c.request(
        "textDocument/rename",
        &format!(
            r#"{{"textDocument":{},"position":{},"newName":"y"}}"#,
            td,
            pos(MAIN, "int x;", 4)
        ),
    );
    assert!(r.contains("would make the program wrong"), "{}", r);

    // Outline.
    let r = c.request(
        "textDocument/documentSymbol",
        &format!(r#"{{"textDocument":{}}}"#, td),
    );
    for name in ["point", "counter", "add", "twice", "show"] {
        assert!(
            r.contains(&format!(r#""name":"{}""#, name)),
            "{} in {}",
            name,
            r
        );
    }

    // An error as it is typed, then completion after a dot with nothing after it.
    let broken = format!("{}echo twice(\"a\");\necho c.\n", MAIN);
    c.notify(
        "textDocument/didChange",
        &format!(
            r#"{{"textDocument":{{"uri":"{}","version":2}},"contentChanges":[{{"text":{}}}]}}"#,
            mu,
            json_str(&broken)
        ),
    );
    let r = c.request(
        "textDocument/completion",
        &format!(
            r#"{{"textDocument":{},"position":{}}}"#,
            td,
            pos(&broken, "echo c.\n", 7)
        ),
    );
    assert!(
        r.contains(r#""label":"add""#) && r.contains(r#""label":"n""#),
        "{}",
        r
    );
    let fixed = format!("{}echo twice(\"a\");\n", MAIN);
    c.notify(
        "textDocument/didChange",
        &format!(
            r#"{{"textDocument":{{"uri":"{}","version":3}},"contentChanges":[{{"text":{}}}]}}"#,
            mu,
            json_str(&fixed)
        ),
    );
    let d = c.diagnostics(&mu, |m| m.contains(r#""version":3"#));
    assert!(d.contains("expected `int`, found `string`"), "{}", d);

    let r = c.request("shutdown", "null");
    assert!(r.contains(r#""result":null"#), "{}", r);
    c.notify("exit", "null");
    let status = c.child.wait().unwrap();
    assert!(status.success());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn utf8_positions_and_projects() {
    let dir = workdir("proj");
    std::fs::write(
        dir.join("project.ini"),
        "[project]\nname = demo\nstart = main.ppl\n",
    )
    .unwrap();
    std::fs::create_dir_all(dir.join("app")).unwrap();
    std::fs::write(
        dir.join("app/util.ppl"),
        "fn twice(int x): int { return x * 2; }\n",
    )
    .unwrap();
    let text = "import app.util;\nstring s = \"ğüş\"; echo util.twice(s);\n";
    std::fs::write(dir.join("main.ppl"), text).unwrap();
    let mu = uri(&dir.join("main.ppl"));

    let mut c = Client::start();
    let init = c.request(
        "initialize",
        r#"{"capabilities":{"general":{"positionEncodings":["utf-8","utf-16"]}}}"#,
    );
    assert!(init.contains(r#""positionEncoding":"utf-8""#), "{}", init);
    c.notify("initialized", "{}");
    c.notify(
        "textDocument/didOpen",
        &format!(
            r#"{{"textDocument":{{"uri":"{}","languageId":"ppl","version":1,"text":{}}}}}"#,
            mu,
            json_str(text)
        ),
    );
    let d = c.diagnostics(&mu, |m| !m.contains(r#""diagnostics":[]"#));
    // `s` in `twice(s)` is at byte 37 of line 1; in UTF-16 it would be 34.
    assert!(d.contains(r#""start":{"character":37,"line":1}"#), "{}", d);
    assert!(d.contains("expected `int`, found `string`"), "{}", d);
    let r = c.request("shutdown", "null");
    assert!(r.contains("result"));
    c.notify("exit", "null");
    assert!(c.child.wait().unwrap().success());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn formatting() {
    let dir = workdir("fmt");
    let text = "// keep me\nfn f(int a): int { return a+1; }   // and me\n";
    std::fs::write(dir.join("f.ppl"), text).unwrap();
    let fu = uri(&dir.join("f.ppl"));
    let mut c = Client::start();
    let init = c.request("initialize", r#"{"capabilities":{}}"#);
    assert!(
        init.contains(r#""documentFormattingProvider":true"#),
        "{}",
        init
    );
    c.notify("initialized", "{}");
    c.notify(
        "textDocument/didOpen",
        &format!(
            r#"{{"textDocument":{{"uri":"{}","languageId":"ppl","version":1,"text":{}}}}}"#,
            fu,
            json_str(text)
        ),
    );
    let params = format!(
        r#"{{"textDocument":{{"uri":"{}"}},"options":{{"tabSize":2,"insertSpaces":true}}}}"#,
        fu
    );
    // One edit, over the changed part only: from just after `{` to the
    // spaces before the comment.
    let r = c.request("textDocument/formatting", &params);
    assert!(r.contains(r#""newText":"\n    return a + 1;\n}""#), "{}", r);
    assert!(r.contains(r#""start":{"character":18,"line":1}"#), "{}", r);
    assert!(r.contains(r#""end":{"character":34,"line":1}"#), "{}", r);

    // Formatted text needs no edits; a file with errors gets none.
    let done = "// keep me\nfn f(int a): int {\n    return a + 1;\n} // and me\n";
    for (v, t, want) in [
        (2, done, r#""result":[]"#),
        (3, "int x = ;\n", r#""result":null"#),
    ] {
        c.notify(
            "textDocument/didChange",
            &format!(
                r#"{{"textDocument":{{"uri":"{}","version":{}}},"contentChanges":[{{"text":{}}}]}}"#,
                fu,
                v,
                json_str(t)
            ),
        );
        let r = c.request("textDocument/formatting", &params);
        assert!(r.contains(want), "{}", r);
    }
    let r = c.request("shutdown", "null");
    assert!(r.contains("result"));
    c.notify("exit", "null");
    assert!(c.child.wait().unwrap().success());
    let _ = std::fs::remove_dir_all(&dir);
}

/// Opens `text` as the only file of a server and gives what changes it.
struct Session {
    c: Client,
    uri: String,
    text: String,
}

impl Session {
    fn open(dir: &Path, name: &str, text: &str) -> Session {
        std::fs::write(dir.join(name), text).unwrap();
        let mut c = Client::start();
        c.request("initialize", "{}");
        c.notify("initialized", "{}");
        let mut s = Session {
            c,
            uri: uri(&dir.join(name)),
            text: text.into(),
        };
        s.reopen(text);
        s
    }

    fn reopen(&mut self, text: &str) {
        self.text = text.into();
        let open = format!(
            r#"{{"textDocument":{{"uri":"{}","languageId":"ppl","version":1,"text":{}}}}}"#,
            self.uri,
            json_str(text)
        );
        self.c.notify("textDocument/didOpen", &open);
    }

    fn ask(&mut self, what: &str, needle: &str, delta: usize, more: &str) -> String {
        let params = format!(
            r#"{{"textDocument":{{"uri":"{}"}},"position":{}{}}}"#,
            self.uri,
            pos(&self.text, needle, delta),
            more
        );
        self.c.request(&format!("textDocument/{}", what), &params)
    }

    fn rename(&mut self, needle: &str, delta: usize, new: &str) -> String {
        self.ask(
            "rename",
            needle,
            delta,
            &format!(r#","newName":"{}""#, new),
        )
    }
}

fn edits(r: &str) -> usize {
    r.matches(r#""newText""#).count()
}

#[test]
fn rename_keeps_the_meaning() {
    let d = workdir("meaning");
    // `x` as `y` would give a valid program in which `y` is the local.
    let text = "const int y = 10;\nfn f(): int {\n    int x = 1;\n    return x + y;\n}\necho f();\n";
    let mut s = Session::open(&d, "main.ppl", text);
    let r = s.rename("int x", 4, "y");
    assert!(r.contains("would change what the program does"), "{}", r);
    let r = s.rename("int y", 4, "x");
    assert!(r.contains("would change what the program does"), "{}", r);
    let r = s.rename("int x", 4, "z");
    assert_eq!(edits(&r), 2, "{}", r);

    // Methods that override one another change together, with the
    // interface's; a method that would start to override is refused.
    s.reopen(
        "interface shape { fn area(): int; }\n\
         class a implements shape { fn area(): int { return 1; } fn other(): int { return 3; } }\n\
         class b extends a { fn area(): int { return 2; } fn mine(): int { return 4; } }\n\
         shape x = new b();\necho x.area();\n",
    );
    let r = s.rename("x.area", 2, "size");
    assert_eq!(edits(&r), 4, "{}", r);
    let r = s.rename("fn mine", 3, "other");
    assert!(r.contains(r#""error""#), "{}", r);

    // Names inside strings, fields made by the constructor and attributes.
    s.reopen(
        "attribute record tag { int level; }\n\
         record p { int aa; }\n\
         class q { construct(public int bb) {} fn get(): int { return this.bb; } }\n\
         @tag(level: 1)\nfn f() {}\n\
         p y = p(aa: 1);\nq z = new q(bb: 2);\necho \"{y.aa} {z.bb}\";\n",
    );
    let r = s.rename("int aa", 4, "cc");
    assert_eq!(edits(&r), 3, "{}", r);
    let r = s.rename("int bb", 4, "cc");
    assert_eq!(edits(&r), 4, "{}", r);
    let r = s.rename("int level", 4, "cc");
    assert_eq!(edits(&r), 2, "{}", r);

    // Every use of a generic record has the same fields and methods.
    s.reopen(
        "record pair<A, B> { A aa; B bb; fn left(): A { return this.aa; } }\n\
         auto p = pair(aa: 1, bb: \"x\");\nauto q = pair<string, int>(aa: \"y\", bb: 2);\n\
         echo p.aa, q.aa, q.left(), p.left();\n",
    );
    let r = s.rename("A aa", 2, "cc");
    assert_eq!(edits(&r), 6, "{}", r);
    let r = s.rename("fn left", 3, "first");
    assert_eq!(edits(&r), 3, "{}", r);
    let r = s.rename("record pair", 7, "couple");
    assert_eq!(edits(&r), 3, "{}", r);

    // The standard library is inside the compiler.
    s.reopen("import std.math;\necho math.sqrt(4.0);\n");
    let r = s.ask("definition", "sqrt", 1, "");
    assert!(r.contains(r#""result":null"#), "{}", r);
    let r = s.rename("sqrt", 1, "root");
    assert!(r.contains("standard library"), "{}", r);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn completion_at_the_top_level_offers_its_variables() {
    let d = workdir("toplevel");
    // A function of another file that spans the same bytes hides nothing.
    let long = format!("public fn one(): int {{\n    // {}\n    return 1;\n}}\n", "x".repeat(200));
    std::fs::write(d.join("lib.ppl"), long).unwrap();
    let text = "import lib;\nint amount = lib.one();\necho amount;\n";
    let mut s = Session::open(&d, "main.ppl", text);
    let r = s.ask("completion", "echo amount", 5, "");
    assert!(r.contains(r#""label":"amount""#), "{}", r);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn rename_works_with_code_the_compiler_writes() {
    // The code for `json.encode` and `reflect.classes` names these fields
    // and classes, so it is longer or shorter after the rename.
    let d = workdir("made");
    let mut s = Session::open(
        &d,
        "main.ppl",
        "import std.json;\n\
         import std.reflect;\n\
         record point { int aa; string b; }\n\
         class shape { public int size = 1; }\n\
         point y = point(aa: 1, b: \"x\");\n\
         echo json.encode(y);\n\
         ?point z = json.decode<point>(\"{}\") default null;\n\
         foreach (reflect.classes() as c) { echo c.name; }\n",
    );
    for (needle, delta, new, n) in [
        ("int aa", 4, "longer", 2),
        ("record point", 7, "p", 5),
        ("class shape", 6, "much_longer", 1),
        ("int size", 4, "n", 1),
    ] {
        let r = s.rename(needle, delta, new);
        assert_eq!(edits(&r), n, "{}: {}", needle, r);
    }
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn files_changed_outside_the_editor_are_read_again() {
    let d = workdir("outside");
    std::fs::write(d.join("lib.ppl"), "public fn one(): int { return 1; }\n").unwrap();
    let text = "import lib.{one};\necho one();\n";
    let mut s = Session::open(&d, "main.ppl", text);
    let r = s.ask("definition", "one()", 1, "");
    assert!(r.contains(r#""line":0}"#), "{}", r);
    std::fs::write(
        d.join("lib.ppl"),
        "// more\n\n\npublic fn one(): int { return 1; }\n",
    )
    .unwrap();
    let r = s.ask("definition", "one()", 1, "");
    assert!(r.contains(r#""line":3}"#), "{}", r);
    let r = s.rename("one()", 1, "two");
    assert_eq!(edits(&r), 3, "{}", r);
    assert!(r.contains(r#""line":3}"#), "{}", r);
    // Opened again with another text and the same version number.
    s.reopen("import lib.{one};\n\n\nint k = one();\necho k;\n");
    let r = s.ask("definition", "echo k", 5, "");
    assert!(r.contains(r#""line":3}"#), "{}", r);
    let _ = std::fs::remove_dir_all(&d);
}

/// A project leaves files in hidden folders out, but an editor hears that
/// nothing is wrong in one, as it does for every file that it opened. Only
/// the compiler written in PPL does this.
#[test]
fn a_file_that_the_check_leaves_out() {
    if std::env::var("PPLC_TEST_BIN").is_err() {
        return;
    }
    let d = workdir("hidden");
    std::fs::create_dir(d.join(".old")).unwrap();
    std::fs::write(d.join("project.ini"), "[project]\nname = a\nstart = main.ppl\n").unwrap();
    std::fs::write(d.join("main.ppl"), "echo 1;\n").unwrap();
    let of = uri(&d.join(".old/x.ppl"));
    let mut c = Client::start();
    c.request("initialize", "{}");
    c.notify("initialized", "{}");
    c.notify("textDocument/didOpen", &format!(r#"{{"textDocument":{{"uri":"{of}","languageId":"ppl","version":1,"text":"fn a() {{}}\n"}}}}"#));
    assert!(c.diagnostics(&of, |_| true).contains(r#""diagnostics":[]"#));
    let _ = std::fs::remove_dir_all(&d);
}

/// What takes long is told to an editor that takes progress messages: a check,
/// and a plugin that is asked something meanwhile. A token is used once the
/// editor said that it takes it, and never when it did not. Only the compiler
/// written in PPL does this.
#[test]
fn work_that_takes_long_is_told() {
    if std::env::var("PPLC_TEST_BIN").is_err() {
        return;
    }
    let d = workdir("work");
    let tool = d.join("slow");
    std::fs::write(
        &tool,
        "#!/bin/sh\nn=0\nwhile read -r l; do\n  n=$((n + 1))\n  if [ $n = 1 ]; then echo '{\"id\":1,\"protocol\":1,\"modes\":[{\"mode\":\"\",\"type\":\"int\"}],\"positions\":[\"value\"]}'\n  else case $l in *'\"bye\"'*) exit 0;; esac; sleep 2.6; echo \"{\\\"id\\\":$n,\\\"code\\\":\\\"1\\\"}\"; fi\ndone\n",
    )
    .unwrap();
    std::fs::set_permissions(&tool, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let main = d.join("main.ppl");
    let of = uri(&main);
    let text = |n: u32| format!("int a = <:slow {n} :>;\necho a;\n");
    std::fs::write(&main, text(0)).unwrap();
    let open = |caps: &str| {
        let mut c = Client::start_with(&["-dsl:slow", tool.to_str().unwrap()]);
        c.request("initialize", &format!(r#"{{"capabilities":{caps}}}"#));
        c.notify("initialized", "{}");
        let about = format!(r#"{{"textDocument":{{"uri":"{of}","languageId":"ppl","version":1,"text":{}}}}}"#, json_str(&text(0)));
        c.notify("textDocument/didOpen", &about);
        c
    };
    let change = |c: &mut Client, n: u32| {
        let about = format!(r#"{{"textDocument":{{"uri":"{of}","version":{n}}},"contentChanges":[{{"text":{}}}]}}"#, json_str(&text(n)));
        c.notify("textDocument/didChange", &about);
    };
    let hover = format!(r#"{{"textDocument":{{"uri":"{of}"}},"position":{}}}"#, pos(&text(0), "a;", 0));

    // An editor that does not say so gets none.
    let mut c = open(r#"{"window":{"workDoneProgress":false}}"#);
    c.diagnostics(&of, |_| true);
    assert!(!c.has("rogress"));

    let mut c = open(r#"{"window":{"workDoneProgress":true}}"#);
    // Two tokens; the second is refused. What else the editor asks meanwhile is
    // answered after.
    let first = c.message("workDoneProgress/create");
    assert!(first.contains(r#""token":"work-1""#), "{first}");
    assert!(c.message("workDoneProgress/create").contains(r#""token":"work-2""#));
    c.send(r#"{"jsonrpc":"2.0","id":"work-1","result":null}"#);
    c.send(r#"{"jsonrpc":"2.0","id":"work-2","error":{"code":-32603,"message":"no"}}"#);
    assert!(c.message(r#""kind":"begin""#).contains(r#""title":"Checking main.ppl""#));
    let h = c.request("textDocument/hover", &hover);
    assert!(h.contains("int"), "{h}");
    // The editor hears of it about every second.
    assert!(c.message(r#""kind":"report""#).contains(r#""token":"work-1""#));
    assert!(c.message(r#""kind":"end""#).contains(r#""token":"work-1""#));
    assert!(!c.has(r#""token":"work-2""#));

    // An answer that comes when the work is over begins and ends it.
    c.forget();
    change(&mut c, 2);
    c.diagnostics(&of, |_| true);
    assert!(!c.has("$/progress"));
    c.send(r#"{"jsonrpc":"2.0","id":"work-4","result":null}"#);
    assert!(c.message(r#""kind":"begin""#).contains(r#""title":"Running the slow plugin""#));
    assert!(c.message(r#""kind":"end""#).contains(r#""token":"work-4""#));

    // A text that is checked at once has nothing to tell: the plugin is not
    // asked the same again.
    c.forget();
    change(&mut c, 0);
    c.diagnostics(&of, |_| true);
    assert!(!c.has("rogress"));
    let _ = std::fs::remove_dir_all(&d);
}

/// After an edit inside a function the server checks only the bodies in that
/// file. What it says of every file must be what a server says that starts
/// with the text as it is then.
#[test]
fn an_edit_gives_the_messages_of_a_whole_check() {
    const STORE: &str = r#"public interface priced { fn price(): int; }
public class item implements priced {
    public array<string> tags = [];
    construct(public string name, public int cost) {}
    fn price(): int { return this.cost; }
    fn tag(string t) { this.tags.push(t); }
}
public resource door {
    construct() {}
    fn close(): !void { return; }
    destruct {}
}
public fn first<T>(array<T> xs, T other): T { return xs.get(0) ?? other; }
public fn sum(array<item> all): int {
    int n = 0;
    foreach (all as x) { n += x.price(); }
    return n;
}
public fn each(array<item> all, fn(item): void f) { foreach (all as x) { f(x); } }
public fn note(item x): int { return x.cost; }
public record pair<A, B> { A a; B b; fn left(): A { return this.a; } }
public fn both<T>(T x): pair<T, T> { return pair(a: x, b: x); }
"#;
    const USE: &str = r#"import store.{item, door, first, sum, each, note, pair, both};
class shop { static readonly item best = new item("c", 3); }
fn total(): int {
    array<item> all = [new item("a", 1), new item("b", 2)];
    each(all, fn(item x) { x.tag("new"); });
    return sum(all) + first([1, 2], 3) + note(shop.best);
}
fn paired(): int { return both(4).left() + pair(a: 1, b: "x").a; }
discard paired();
echo total();
"#;
    // Changes in `store.ppl` and `main.ppl`, each made after the ones before
    // it: an old text and what takes its place.
    let steps: &[(&str, &str, &str)] = &[
        ("store.ppl", "int n = 0;", "int n = \"x\";"),
        ("store.ppl", "int n = \"x\";", "int n = 0; int m = 1;"),
        ("store.ppl", "int m = 1;", "string m = first([\"a\"], \"b\");"),
        ("main.ppl", "first([1, 2], 3)", "first([1, 2], \"3\")"),
        ("main.ppl", "first([1, 2], \"3\")", "(first([true], false) ? 1 : 0)"),
        ("store.ppl", "return x.cost;", "return x.cots;"),
        // Now `note` changes what a `static readonly` property holds.
        ("store.ppl", "return x.cots;", "x.tag(\"b\"); return 1;"),
        ("store.ppl", "x.tag(\"b\"); return 1;", "door d = new door(); return 1;"),
        ("store.ppl", "door d = new door(); return 1;", "return (fn(int a) => a + n)(1);"),
        ("store.ppl", "(fn(int a) => a + n)(1)", "(fn(int a) => a + 1)(1)"),
        ("main.ppl", "x.tag(\"new\");", "x.tag(1); all = [];"),
        ("main.ppl", "x.tag(1); all = [];", "door e = new door(); discard e.close();"),
        // Not only a body: the whole program is checked.
        ("store.ppl", "fn tag(string t)", "fn tag(string t, int n)"),
        ("main.ppl", "door e = new door(); discard e.close();", "x.tag(\"a\");"),
        ("store.ppl", "fn tag(string t, int n)", "fn tag(string t)"),
        // Without its end the text does not parse.
        ("store.ppl", "return n;\n}", "return n;\n"),
        ("store.ppl", "return n;\n", "return n + 1;\n}"),
        ("store.ppl", "return (fn(int a) => a + 1)(1);", "x.cost = 2; return 1;"),
        ("store.ppl", "x.cost = 2; return 1;", "return 1;"),
        // Uses of a generic record that come, go and are wrong.
        ("main.ppl", "both(4).left()", "both(\"s\").left()"),
        ("main.ppl", "both(\"s\").left()", "pair(a: 2.5, b: true).c"),
        ("main.ppl", "pair(a: 2.5, b: true).c", "pair(a: 2, b: [1]).left()"),
        ("store.ppl", "return this.a;", "return this.b;"),
        ("store.ppl", "return this.b;", "return this.a;"),
        ("main.ppl", "pair(a: 2, b: [1]).left()", "pair(a: 2, b: new item(\"d\", 1)).left()"),
        ("main.ppl", "pair(a: 2, b: new item(\"d\", 1)).left()", "1"),
    ];
    let d = workdir("edits");
    std::fs::write(d.join("project.ini"), "[project]\nname = shop\nstart = main.ppl\n").unwrap();
    let mut texts = [("store.ppl", STORE.to_string()), ("main.ppl", USE.to_string())];
    // Without the version of the text.
    let bare = |m: &str| m.split(r#""uri""#).next().unwrap_or("").to_string();
    let open = |texts: &[(&str, String)]| {
        for (name, text) in texts {
            std::fs::write(d.join(name), text).unwrap();
        }
        let mut c = Client::start();
        c.request("initialize", "{}");
        c.notify("initialized", "{}");
        for (name, text) in texts {
            let of = uri(&d.join(name));
            let about = format!(r#"{{"textDocument":{{"uri":"{of}","languageId":"ppl","version":1,"text":{}}}}}"#, json_str(text));
            c.notify("textDocument/didOpen", &about);
        }
        c
    };
    let mut c = open(&texts);
    let mut wrong = 0;
    for (i, (name, old, new)) in steps.iter().enumerate() {
        let text = &mut texts.iter_mut().find(|t| t.0 == *name).unwrap().1;
        assert_eq!(text.matches(old).count(), 1, "{old} in\n{text}");
        *text = text.replace(old, new);
        let change = format!(
            r#"{{"textDocument":{{"uri":"{}","version":{}}},"contentChanges":[{{"text":{}}}]}}"#,
            uri(&d.join(name)),
            i + 2,
            json_str(text)
        );
        let mut fresh = open(&texts);
        c.forget();
        c.notify("textDocument/didChange", &change);
        println!("{i}: {new}");
        for (f, _) in &texts {
            let of = uri(&d.join(f));
            // Every check says something about each open file.
            let want = bare(&fresh.diagnostics(&of, |_| true));
            println!("{f}: {want}");
            c.diagnostics(&of, |m| bare(m) == want);
            wrong += want.contains(r#""message""#) as usize;
        }
    }
    assert!(wrong > 5, "{wrong} of the texts have mistakes");
    let _ = std::fs::remove_dir_all(&d);
}

#[cfg(unix)]
#[test]
fn a_linked_folder_and_a_removed_file_keep_working() {
    let d = workdir("linked");
    std::fs::create_dir(d.join("real")).unwrap();
    std::os::unix::fs::symlink("real", d.join("link")).unwrap();
    let mut s = Session::open(&d.join("link"), "main.ppl", "int a = 1;\necho a;\n");
    s.ask("hover", "echo a", 5, "");
    std::fs::remove_file(d.join("real/main.ppl")).unwrap();
    let text = "string a = \"x\";\necho a;\n";
    let change = format!(
        r#"{{"textDocument":{{"uri":"{}","version":2}},"contentChanges":[{{"text":{}}}]}}"#,
        s.uri,
        json_str(text)
    );
    s.c.notify("textDocument/didChange", &change);
    s.text = text.into();
    let r = s.ask("hover", "echo a", 5, "");
    assert!(r.contains("a: string"), "{}", r);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_broken_length_ends_the_server_in_order() {
    let mut c = Client::start();
    write!(c.input, "Content-Length: 99999999999999999\r\n\r\n{{}}").unwrap();
    c.input.flush().unwrap();
    assert_eq!(c.child.wait().unwrap().code(), Some(1));
}

/// The changes that put a mistake right: a name that is close, and the
/// import that an extension method needs.
#[test]
fn quick_fixes() {
    let dir = workdir("fixes");
    std::fs::write(dir.join("more.ppl"), "extend string {\n    fn shout(): string { return this.upper(); }\n}\n").unwrap();
    std::fs::write(dir.join("uses.ppl"), "import more;\nfn x(): string { return \"a\".shout(); }\n").unwrap();
    let text = "// é\nimport std.fs;\nimport uses;\n\nint count = 1;\necho \"é\", coutn;\necho \"a\".shout();\necho nothing_like_it;\necho [1].psuh(2), \"a\".lenght;\n";
    let mut s = Session::open(&dir, "main.ppl", text);
    let line = |s: &mut Session, n: usize, from: usize, to: usize| {
        let params = format!(
            r#"{{"textDocument":{{"uri":"{}"}},"range":{{"start":{{"line":{n},"character":{from}}},"end":{{"line":{n},"character":{to}}}}},"context":{{"diagnostics":[]}}}}"#,
            s.uri
        );
        s.c.request("textDocument/codeAction", &params)
    };
    let r = line(&mut s, 5, 0, 99);
    assert_eq!(edits(&r), 1, "{}", r);
    assert!(r.contains(r#""newText":"count""#) && r.contains(r#""title":"Change to `count`""#), "{}", r);
    assert!(r.contains(r#""end":{"character":15,"line":5},"start":{"character":10,"line":5}"#), "{}", r);
    // The import goes after the others.
    let r = line(&mut s, 6, 0, 99);
    assert!(r.contains(r#""newText":"import more;\n""#) && r.contains(r#""start":{"character":0,"line":3}"#), "{}", r);
    let r = line(&mut s, 7, 0, 99);
    assert!(r.contains(r#""result":[]"#), "{}", r);
    // Both on a line, or the one in the range.
    let r = line(&mut s, 8, 0, 99);
    assert!(r.contains(r#""newText":"push""#) && r.contains(r#""newText":"length""#), "{}", r);
    let r = line(&mut s, 8, 10, 10);
    assert_eq!(edits(&r), 1, "{}", r);
    // An empty `destruct` that is not needed goes, with the blank line before it.
    let text = "abstract resource base {\n    destruct {}\n}\nresource child extends base {\n    int n = 1;\n\n    destruct {}\n}\nchild c = new child();\n";
    let mut s = Session::open(&dir, "ends.ppl", text);
    let params = format!(r#"{{"textDocument":{{"uri":"{}"}},"range":{{"start":{{"line":6,"character":4}},"end":{{"line":6,"character":4}}}},"context":{{"diagnostics":[]}}}}"#, s.uri);
    let r = s.c.request("textDocument/codeAction", &params);
    assert!(r.contains(r#""newText":"""#) && r.contains(r#""end":{"character":15,"line":6},"start":{"character":14,"line":4}"#), "{}", r);
    let _ = std::fs::remove_dir_all(&dir);
}
