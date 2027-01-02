//! DSL plugins (sections 14.4 and 14.7 to 14.14): the `regex` and `shell`
//! plugins in `plugins/`, and how the compiler gets on with plugins that
//! misbehave, which are small shell scripts here.

#![cfg(unix)]

mod common;

use common::client::{json_str, uri, workdir, Client};
use std::io::Write as _;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// A folder of its own for one test.
fn folder(name: &str) -> PathBuf {
    workdir(&format!("dsl-{}", name))
}

fn pplc(dir: &Path, args: &[&str]) -> Output {
    Command::new(common::pplc_bin())
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .output()
        .expect("pplc runs")
}

fn text(b: &[u8]) -> String {
    common::without_unused(&String::from_utf8_lossy(b))
}

/// The two plugins, built once, with the compiler under test.
fn plugins() -> &'static (String, String) {
    static BUILT: OnceLock<(String, String)> = OnceLock::new();
    BUILT.get_or_init(|| {
        let dir = folder("plugins");
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins");
        let one = |name: &str| {
            let out = dir.join(name).display().to_string();
            let file = source.join(format!("{}.ppl", name)).display().to_string();
            let r = pplc(&dir, &["build", &file, "-o", &out]);
            assert!(r.status.success(), "{}", text(&r.stderr));
            out
        };
        (one("regex"), one("shell"))
    })
}

/// Runs a program that uses both plugins; what it printed.
fn run(name: &str, program: &str) -> String {
    let dir = folder(name);
    std::fs::write(dir.join("main.ppl"), program).unwrap();
    let (regex, shell) = plugins();
    let r = pplc(
        &dir,
        &["run", "-dsl:regex", regex, "-dsl:shell", shell, "main.ppl"],
    );
    let _ = std::fs::remove_dir_all(&dir);
    assert!(r.status.success(), "{}{}", text(&r.stdout), text(&r.stderr));
    assert_eq!(text(&r.stderr), "");
    text(&r.stdout)
}

/// The messages for a program that uses both plugins, without the source
/// lines under them.
fn messages(name: &str, program: &str) -> Vec<String> {
    let dir = folder(name);
    std::fs::write(dir.join("main.ppl"), program).unwrap();
    let (regex, shell) = plugins();
    let r = pplc(
        &dir,
        &["check", "main.ppl", "-dsl:regex", regex, "-dsl:shell", shell],
    );
    let _ = std::fs::remove_dir_all(&dir);
    heads(&text(&r.stderr))
}

fn heads(stderr: &str) -> Vec<String> {
    stderr
        .lines()
        .filter(|l| !l.starts_with("    ") || l.starts_with("    note: "))
        .map(|l| l.trim().to_string())
        .collect()
}

#[test]
fn regex_blocks() {
    let out = run(
        "regex",
        r##"import std.regex.{regex, regex_match};

regex digits = <:regex \d+:>;
regex word = <:regex:i \bppl\b:>;
regex heading = <:regex:im ^#+ (?<title>.*)$:>;

class dates {
    static readonly regex form = <:regex (\d{4})-(\d\d):>;
    fn year(string s): ?string {
        ?regex_match m = dates.form.find(s);
        return m is regex_match ? m.group(1) : null;
    }
}

fn letters(string s): int {
    regex one = <:regex [ğüşıöç]:>;
    regex two = <:regex [:] +[^ ]:>;
    return one.find_all(s).length + two.find_all(s).length;
}

echo digits.matches("ab12"), word.matches("a PPL b"), word.matches("apple"), "\n";
if (m = heading.find("x\n## Son\ny") is) {
    null: echo "none\n";
    regex_match: echo m.start, "-", m.end, " ", m.named("title") ?? "?", "\n";
}
echo new dates().year("on 2026-12-17") ?? "?", letters("ağb : ş"), "\n";
echo (<:regex {{(a):>b}}:>).matches("x a:>b"), "\n";
int n = 0;
for (int i = 0; i < 3; i++) {
    if ((<:regex ^[02]$:>).matches("{i}")) { n++; }
}
echo n, "\n";
echo (<:regex \s*,\s*:>).split("a , b,c").join("|"), digits.replace("a1b22", "<$0>"), "\n";
"##,
    );
    assert_eq!(
        out,
        "truetruefalse\n2-8 Son\n20263\ntrue\n2\na|b|ca<1>b<22>\n"
    );
}

#[test]
fn shell_blocks() {
    // The example of section 14.14 first.
    let out = run(
        "shell",
        r#"string user = "root";
string path = "sample.sql";
string password = '"something';
string command = <:shell mysql -u $user -p$password < $path:>;
echo command, "\n";

record database { string user = "o'neil"; int port = 3306; }
record config { database db = database(); }
config cfg = config();
array<string> files = ["a b", "$(rm x)"];
array<string> none = [];
string base = "log";
echo <:shell run -u $cfg.db.user -P${cfg.db.port}. ${base}_backup.sql $files[$none] "$$HOME" {x} \n:>, "\n";
echo <:shell
    cat $path |
    wc -l:>, "\n";
bool yes = true;
float half = 0.5;
echo <:shell $yes:>, <:shell :>, (<:shell $half:>).length, "\n";
"#,
    );
    assert_eq!(
        out,
        "mysql -u 'root' -p'\"something' < 'sample.sql'\n\
         run -u 'o'\\''neil' -P'3306'. 'log'_backup.sql 'a b' '$(rm x)'[] \"$HOME\" {x} \\n\n\
         \x20   cat 'sample.sql' |\n    wc -l\n'true'5\n"
    );
}

/// The quoted words reach a program through a real shell as they were.
#[test]
fn shell_round_trip() {
    let out = run(
        "round",
        r#"import std.process;
array<string> words = ["", "a b", "it's", "\\", "$HOME `id` \"x\"", "line\nbreak", "*", "-n", "ğ€😀"];
string command = <:shell for w in $words; do printf '[%s]' "$$w"; done:>;
echo try process.shell_output(command), "\n";
"#,
    );
    assert_eq!(
        out,
        "[][a b][it's][\\][$HOME `id` \"x\"][line\nbreak][*][-n][ğ€😀]\n"
    );
}

/// Places where a value's own quotes would not protect it are refused, and
/// the others of the same kind still work.
#[test]
fn shell_values_stay_values() {
    let got = messages(
        "unsafe",
        r##"string v = "$(id)";
array<string> all = [
    <:shell echo "$v":>,
    <:shell echo 'a $v':>,
    <:shell echo \$v:>,
    <:shell echo $$$v:>,
    <:shell echo $$'a\'$v':>,
    <:shell echo a # $v:>,
    <:shell echo `ls $v`:>,
    <:shell echo $$(($v + 1)):>,
    <:shell cat <<$v:>,
    <:shell cat <<end
$v
end:>,
    <:shell cat <<end
a\
end
$v
end:>,
];
"##,
    );
    let quotes = "this variable is between quotes, where the shell would read its value as a part of the command; take it out of the quotes, since every value is quoted already";
    let document = "a value in a here-document is not quoted; give the text to the command as its input";
    let want = [
        ("3:19", quotes),
        ("4:21", quotes),
        ("5:19", "the `\\` before this variable would take away the quote that its value starts with; take the `\\` away, or write `\\\\`"),
        ("6:20", "the `$` before this variable would change what the quotes around its value mean; put a `\\` before the `$`"),
        ("7:24", quotes),
        ("8:22", "a value in a comment is not safe, since a new line in it would end the comment"),
        ("9:22", "a value between backquotes is not safe; write `$$(…)` for them"),
        ("10:22", "a value in `$$((…))` is not safe; work the number out in the program"),
        ("11:19", "a here-document's end is a plain word, not a value"),
        ("13:1", document),
        ("18:1", document),
    ]
    .map(|(at, text)| format!("main.ppl:{}: error: {}", at, text));
    assert_eq!(got, want, "{:#?}", got);

    let out = run(
        "safe",
        r##"import std.process;
string v = "$(id) `id` 'x' \"y\" \\";
string command = <:shell
    echo "it's a \"$$(echo $v)\""; echo 'a "'$v"'"; echo a\\$v
    cat <<end | tr a-z A-Z; echo a#$v
don't $$((1 + 2)) #
end
    # a comment isn't a place for "quotes
    echo $$(echo $v) \
        $v; (echo $v); echo $${none:-$v}; tr -d '\n' <<<$v; echo
    echo $$'\'' $v:>;
echo try process.output(["bash", "-c", command]);
"##,
    );
    let v = r#"$(id) `id` 'x' "y" \"#;
    let want = [
        format!("it's a \"{}\"", v),
        format!("a \"{}'", v),
        format!("a\\{}", v),
        "DON'T 3 #".to_string(),
        format!("a#{}", v),
        format!("{} {}", v, v),
        v.to_string(),
        v.to_string(),
        v.to_string(),
        format!("' {}", v),
    ]
    .join("\n");
    assert_eq!(out.trim_end(), want);
}

#[test]
fn messages_are_at_their_place() {
    let got = messages(
        "places",
        r#"import std.regex.{regex};
regex a = <:regex (\d+:>;
regex b = <:regex:x a:>;
regex c = <:regex:i:m a:>;
int d = <:regex a:>;
regex e = <:regex a :>;
regex f = <:regex
ab
ğc{2,1}:>;
?string x = <:shell ls:>;
string s = <:shell echo $yok $1:>;
string t = <:shell
    echo $yok
    ls ğ $x && $a:>;
string u = <:shell echo ${s:>;
string v = <:shell:q echo:>;
string w = <:sqlx select:>;
"#,
    );
    let want = [
        "main.ppl:2:19: error: this `(` has no `)`; write `\\(` for the character itself",
        "main.ppl:3:11: error: the `regex` DSL has no mode `x`; it has `i`, `m`, `s`, `im`, `is`, `ms`, `ims`",
        "main.ppl:4:11: error: the modes `i` and `m` cannot be used together on one block (section 14.9)",
        "main.ppl:5:9: error: expected `int`, found `regex`",
        "main.ppl:6:20: warning: the pattern ends in a space or a newline, which is part of it; take it away, or write `\\x20` or `\\n` if it is meant",
        "main.ppl:9:3: error: the first count is larger than the second",
        "main.ppl:11:30: error: `$` starts a variable; write `$$` for the character itself",
        "main.ppl:13:11: error: unknown name `yok`",
        "main.ppl:14:17: error: expected `bool|int|float|string|array<string>`, found `regex`",
        "main.ppl:15:25: error: this `${` has no `}` after the name",
        "main.ppl:16:12: error: the `shell` DSL has no mode `q`; it has none",
        "main.ppl:17:12: error: the `sqlx` DSL needs a plugin: name one with `-dsl:sqlx <path>`, or under `[dsl]` in project.ini (section 14.4)",
    ];
    assert_eq!(got, want, "{:#?}", got);
}

// ------------------------------------------------------------ bad plugins

const HELLO: &str = r#"{"id":1,"protocol":1,"modes":[{"mode":"","type":"string"},{"mode":"n","type":"int"},{"mode":"big","combine":true},{"mode":"use","type":null},{"mode":"r","type":"std.sql.query<record>"}],"positions":["value"]}"#;

/// `pplc trust` with the answers of a test, in its own folder.
fn trust(dir: &Path, args: &[&str]) -> Output {
    Command::new(common::pplc_bin())
        .arg("trust")
        .args(args)
        .current_dir(dir)
        .env("XDG_CONFIG_HOME", dir.join("config"))
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

/// An editor whose user trusts the plugins of the project in `dir`.
fn trusting(dir: &Path) -> Client {
    let r = trust(dir, &["--yes"]);
    assert!(r.status.success(), "{}", text(&r.stderr));
    Client::start_in(&dir.join("config"))
}

/// A shell script as a plugin. `each` runs for every request, whose line is
/// in `$l`; the requests are also written to `log` next to it.
fn script(dir: &Path, name: &str, each: &str) {
    let path = dir.join(name);
    let body = format!(
        "#!/bin/sh\necho start >>\"$0.log\"\necho to-stderr >&2\nn=0\nwhile IFS= read -r l; do\n  n=$((n + 1))\n  printf '%s\\n' \"$l\" >>\"$0.log\"\n  case $l in *'\"type\":\"bye\"'*) printf '{{\"id\":%s}}\\n' \"$n\"; exit 0;; esac\n{}\ndone\n",
        each
    );
    std::fs::write(&path, body).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// A plugin that answers `hello` well and every block with `answer`, a JSON
/// object without its `id`.
fn answering(dir: &Path, name: &str, answer: &str) {
    script(
        dir,
        name,
        &format!(
            "  if [ $n = 1 ]; then printf '%s\\n' '{}'; else printf '{{\"id\":%s,%s\\n' $n '{}'; fi",
            HELLO,
            answer.trim_start_matches('{').replace('\'', "'\\''")
        ),
    );
}

fn check_with(dir: &Path, program: &str, more: &[&str]) -> Vec<String> {
    std::fs::write(dir.join("main.ppl"), program).unwrap();
    let mut args = vec!["check", "-dsl:x", "x", "main.ppl"];
    args.extend(more);
    let r = pplc(dir, &args);
    heads(&text(&r.stderr))
}

const THREE: &str = "string a = <:x 1:>;\nstring b = <:x 2:>;\nstring c = <:x 3:>;\n";

#[test]
fn a_plugin_that_stops() {
    let dir = folder("stops");
    script(
        &dir,
        "x",
        &format!("  [ $n = 1 ] || exit 3\n  printf '%s\\n' '{}'", HELLO),
    );
    assert_eq!(
        check_with(&dir, THREE, &[]),
        [
            "main.ppl:1:12: error: the plugin `x` stopped without an answer",
            "main.ppl:2:12: error: the plugin `x` stopped without an answer; this was its second failure, so it gets no more blocks",
        ]
    );
    let log = std::fs::read_to_string(dir.join("x.log")).unwrap();
    assert_eq!(log.matches("start\n").count(), 2, "{}", log);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Only the block it failed at is lost when a new session does better.
#[test]
fn a_plugin_that_recovers() {
    let dir = folder("recovers");
    script(
        &dir,
        "x",
        &format!(
            "  case $n$l in 1*) printf '%s\\n' '{}';; *'\"text\":\"2\"'*) exit 1;; *) printf '{{\"id\":%s,\"code\":\"1\"}}\\n' $n;; esac",
            HELLO
        ),
    );
    let three = THREE.replace("<:x", "<:x:n").replace("string", "int");
    assert_eq!(
        check_with(&dir, &three, &[]),
        ["main.ppl:2:9: error: the plugin `x` stopped without an answer"]
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_plugin_that_hangs() {
    let dir = folder("hangs");
    script(
        &dir,
        "x",
        &format!(
            "  [ $n = 1 ] || exec sleep 60\n  printf '%s\\n' '{}'",
            HELLO
        ),
    );
    let start = Instant::now();
    let got = check_with(&dir, "string a = <:x 1:>;\n", &["--dsl-time", "0.5"]);
    assert_eq!(
        got,
        ["main.ppl:1:12: error: the plugin `x` gave no answer in 0.5 seconds"]
    );
    assert!(start.elapsed() < Duration::from_secs(20));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A plugin that does not end after `bye` is stopped after 5 seconds.
#[test]
fn a_plugin_that_stays() {
    let dir = folder("stays");
    let body = format!(
        "#!/bin/sh\nread -r l\nprintf '%s\\n' '{}'\nread -r l\nprintf '{{\"id\":2,\"code\":\"\\\\\"a\\\\\"\"}}\\n'\nexec sleep 60\n",
        HELLO
    );
    std::fs::write(dir.join("x"), body).unwrap();
    std::fs::set_permissions(dir.join("x"), std::fs::Permissions::from_mode(0o755)).unwrap();
    let start = Instant::now();
    assert_eq!(
        check_with(&dir, "string a = <:x 1:>;\n", &[]),
        [] as [&str; 0]
    );
    let took = start.elapsed();
    assert!(
        took > Duration::from_secs(4) && took < Duration::from_secs(30),
        "{:?}",
        took
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn wrong_answers() {
    let dir = folder("wrong");
    let one = "string a = <:x 1:>;\n";
    for (answer, want) in [
        ("{nonsense", "the plugin `x` sent a line that is not a JSON object"),
        (r#"{"code":1}"#, "the plugin `x` answered without `code` or an error"),
        (r#"{"errors":[{"line":1}]}"#, "the plugin `x` sent an error without a `message`"),
        (r#"{"code":"1 + 1"}"#, "the plugin `x` returned code of type `int` for a block of type `string`; this is a mistake in the plugin (section 14.9)"),
        (r#"{"code":"\"a\"","type":"int"}"#, "the plugin `x` gave this block the type `int`, which is not the `string` of its mode; this is a mistake in the plugin (section 14.9)"),
        (r#"{"code":"\"a\"","declares":"record user { int id; }"}"#, "the plugin `x` declared the type `user`; this compiler takes only declarations whose names start with `_` yet (section 14.8)"),
        (r#"{"errors":[{"line":7,"column":1,"length":1,"severity":"error","message":"no"}]}"#, "no"),
    ] {
        answering(&dir, "x", answer);
        assert_eq!(
            check_with(&dir, one, &[]),
            [format!("main.ppl:1:12: error: {}", want)],
            "{}",
            answer
        );
    }
    // Code that is not an expression, with the code in a note.
    answering(&dir, "x", r##"{"code":"#line 2\n\"a\" +\n\"b\" +"}"##);
    assert_eq!(
        check_with(&dir, "string a = <:x\n  one\n  two:>;\n", &[]),
        [
            "main.ppl:3:3: error: expected an expression, found end of file",
            "note: in the code from the plugin `x`: `\"b\" +`"
        ]
    );
    // An answer to another request, and text that nobody asked for.
    script(
        &dir,
        "x",
        &format!(
            "  if [ $n = 1 ]; then printf '%s\\n' '{}'; else printf '{{\"id\":9,\"code\":\"1\"}}\\n'; fi",
            HELLO
        ),
    );
    assert_eq!(
        check_with(&dir, one, &[]),
        ["main.ppl:1:12: error: the plugin `x` sent an answer without the `id` 2"]
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn modes_and_types() {
    let dir = folder("modes");
    answering(&dir, "x", r#"{"code":"7"}"#);
    let program = "int a = <:x:n 1:>;\nint b = <:x:big:n 1:>;\nint c = <:x:n:big 1:>;\nint d = <:x:use 1:>;\nint e = <:x:r 1:>;\nclass k { use <:x 1:>; }\n";
    assert_eq!(
        check_with(&dir, program, &[]),
        [
                "main.ppl:4:9: error: a `x` block with this mode is only for use after `use` (section 14.5)",
            "main.ppl:5:9: error: this `x` block has the type `std.sql.query<record>`, with a record that the plugin declares; this compiler does not support such blocks yet (section 14.9)",
            "main.ppl:6:15: error: a `x` block cannot come after `use`; it is only a value (section 14.5)",
        ]
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Blocks after `use`: the plugin's members stand beside the written ones.
#[test]
fn blocks_that_make_members() {
    let dir = folder("members");
    // The answer is the text of the block, which has nothing to escape.
    script(
        &dir,
        "x",
        r##"  if [ $n = 1 ]; then printf '%s\n' '{"id":1,"protocol":1,"modes":[{"mode":""}],"positions":["members"]}'; else t=${l#*\"text\":\"}; t=${t%\"*}; printf '{"id":%s,"declares":"record _part { int n; }","code":"#line 1 1\\n%s"}\n' $n "$t"; fi"##,
    );
    let good = "class k {\n    use <:x int a = 2; _part p = _part(n: 3); init { this.a += 1; }:>;\n    fn sum(): int { return this.a + this.p.n; }\n}\nrecord r { int x; use <:x int y = 4;:>; }\nk one = new k();\necho one.sum(), r(x: 1).y, \"\\n\";\n";
    std::fs::write(dir.join("main.ppl"), good).unwrap();
    let r = pplc(&dir, &["run", "-dsl:x", "x", "main.ppl"]);
    assert_eq!(text(&r.stdout), "64\n", "{}", text(&r.stderr));
    let log = std::fs::read_to_string(dir.join("x.log")).unwrap();
    assert!(log.contains(r#""position":"members""#) && log.contains(r#""class":"k""#), "{}", log);
    // Mistakes are at their place in the block, and a name that the class
    // has already is one.
    assert_eq!(
        check_with(&dir, "class k {\n    int a = 1;\n    use <:x int a = 2; int b = c;:>;\n}\n", &[]),
        [
            "main.ppl:3:17: error: `a` is already a member of class `k`",
            "main.ppl:3:32: error: unknown name `c`"
        ]
    );
    // A class whose block failed may have any member: only the plugin's
    // error is said.
    answering(&dir, "x", r#"{"errors":[{"line":1,"column":1,"length":1,"severity":"error","message":"no"}]}"#);
    let hello = std::fs::read_to_string(dir.join("x")).unwrap().replace(r#""positions":["value"]"#, r#""positions":["value","members"]"#);
    std::fs::write(dir.join("x"), hello).unwrap();
    assert_eq!(
        check_with(&dir, "class k {\n    use <:x a:>;\n    fn f() { this.b.c(); this.d = 1; }\n}\nclass m extends k { fn g() { this.e(); } }\n", &[]),
        ["main.ppl:2:13: error: no"]
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn plugins_that_cannot_start() {
    let dir = folder("start");
    let got = check_with(&dir, THREE, &[]);
    assert_eq!(got.len(), 1, "{:?}", got);
    assert_eq!(
        got[0],
        "main.ppl:1:12: error: cannot start the plugin `x`, x: there is no such file"
    );
    std::fs::write(dir.join("x"), "#!/bin/sh\n").unwrap();
    let got = check_with(&dir, THREE, &[]);
    assert_eq!(
        got,
        ["main.ppl:1:12: error: cannot start the plugin `x`, x: Permission denied (os error 13)"]
    );
    script(&dir, "x", "  printf '{\"id\":1,\"protocol\":2}\\n'");
    assert_eq!(
        check_with(&dir, THREE, &[]),
        ["main.ppl:1:12: error: the plugin `x` speaks version 2 of the plugin protocol, and this compiler speaks version 1"]
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

/// `src` gives a block the text of a project file, which the plugin gets
/// as if it were written in the block (section 14.1).
#[test]
fn text_from_a_file() {
    let dir = folder("src");
    answering(&dir, "x", r#"{"code":"7"}"#);
    std::fs::write(dir.join("project.ini"), "[project]\nname = s\n").unwrap();
    std::fs::create_dir_all(dir.join("q")).unwrap();
    std::fs::write(dir.join("q/n.txt"), "40 + 2").unwrap();
    std::fs::write(dir.join("q/bad.txt"), [0xffu8]).unwrap();
    let program = "int a = <:x:n:src /q/n.txt :>;\nint b = <:x:n:src q/none.txt :>;\nint c = <:x:src q/n.txt q/n.txt :>;\nint d = <:x:src q/bad.txt :>;\nint e = <:x:src ../out.txt :>;\nint f = <:x:src q :>;\nstring g = <:txt:src q/n.txt :>;\nstring h = <:txt:src q/none.txt :>;\n";
    assert_eq!(
        check_with(&dir, program, &[]),
        [
            "main.ppl:2:9: error: `src` finds no file `q/none.txt` (section 13.1)",
            "main.ppl:3:9: error: a block with `src` holds only the path of a file, with no other text (section 14.1)",
            "main.ppl:4:9: error: `q/bad.txt` is not UTF-8 text: the byte at offset 0 is not valid (section 14.1)",
            "main.ppl:5:9: error: `../out.txt` is outside the project directory; `src` takes only the project's own files (section 13.1)",
            "main.ppl:6:9: error: `q` names a folder; `src` takes one file, and a folder of static files belongs to the web server (section 13.1)",
            "main.ppl:8:12: error: `src` finds no file `q/none.txt` (section 13.1)",
        ]
    );
    let log = std::fs::read_to_string(dir.join("x.log")).unwrap();
    assert!(log.contains(r#""mode":"n""#) && log.contains(r#""text":"40 + 2""#), "{}", log);
    script(
        &dir,
        "x",
        r#"  printf '{"id":1,"protocol":1,"modes":[{"mode":"src","type":"int"}],"positions":["value"]}\n'"#,
    );
    assert_eq!(
        check_with(&dir, "int a = <:x 1:>;\n", &[]),
        ["main.ppl:1:9: error: the plugin `x` lists a mode `src`, which the compiler keeps for itself: it reads a block's text from a file (section 14.8)"]
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The types a plugin declares get a name from where the block is, and two
/// blocks never share one.
#[test]
fn names_of_declared_types() {
    let dir = folder("names");
    answering(
        &dir,
        "x",
        r#"{"code":"new _(new _part()).name()","declares":"namespace any;\n\nclass _ { construct(_part p) {} fn name(): string { _ me = this; return \"{me.say}\"; } string say = \"hi\"; }\nclass _part {}\n"}"#,
    );
    let program = "string a = <:x 1:>;\nfn f(): string {\n    string b = <:x 2:>;\n    if (true) { string b2 = \"\"; b2 = <:x 2:>; }\n    if (true) { string b = \"\"; }\n    return <:x 2:>;\n}\nclass k {\n    string v = <:x 2:>;\n    fn m(): string { g(<:x 2:>); return g(<:x 3:>); }\n}\nfn g(string s): string { return s; }\necho a, f(), new k().m(), new k().v;\n"
        .replace("    if (true) { string b = \"\"; }\n", "");
    std::fs::write(dir.join("main.ppl"), program).unwrap();
    let r = pplc(&dir, &["run", "-dsl:x", "x", "main.ppl"]);
    assert_eq!(
        (text(&r.stdout).as_str(), text(&r.stderr).as_str()),
        ("hihihihi", "")
    );
    let r = pplc(&dir, &["decls", "-dsl:x", "x", "main.ppl"]);
    let out = text(&r.stdout);
    for name in [
        "main_a",
        "main_a_part",
        "main_f_b",
        "main_f_b2",
        "main_f_block",
        "main_k_v",
        "main_k_m_block",
        "main_k_m_block_2",
        "main_k_m_block_2_part",
    ] {
        assert!(out.contains(&format!(" {}", name)), "{}: {}", name, out);
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// An object that the code of a plugin makes is at its place in the block, also
/// in the memory report.
#[test]
fn objects_of_a_block_in_the_memory_report() {
    let dir = folder("report");
    answering(
        &dir,
        "x",
        r##"{"code":"#line 2\nnew _().name()","declares":"class _ { construct() {} fn name(): string { return \"hi\"; } }"}"##,
    );
    let program = "string a = \"\";\na = <:x one\n    two:>;\necho a;\n";
    std::fs::write(dir.join("main.ppl"), program).unwrap();
    let r = pplc(&dir, &["check", "main.ppl", "-dsl:x", "x", "--memory-report=all"]);
    let out = text(&r.stdout);
    assert!(out.starts_with("main.ppl:3:5: `new main_a`: "), "{}{}", out, text(&r.stderr));
    std::fs::remove_dir_all(&dir).unwrap();
}

// ------------------------------------------------------------ setting up

#[test]
fn plugins_of_a_project() {
    let dir = folder("project");
    std::fs::create_dir(dir.join("tools")).unwrap();
    std::fs::create_dir(dir.join("src")).unwrap();
    answering(&dir.join("tools"), "x", r#"{"code":"\"ok\""}"#);
    std::fs::write(
        dir.join("project.ini"),
        "[project]\nname = shop\nstart = src/main.ppl ; the start\nlanguage = 2027\n\n[dsl]\nx = tools/x      ; the plugin\n\n[x]\ndialect = my sql ; a setting\nlevel = 1\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("src/main.ppl"),
        "fn f() {\n    echo <:x:big\n  ğ <:a\n:>;\n}\nf();\n",
    )
    .unwrap();
    let r = pplc(&dir, &["-c", ".", "--dsl-set", "x.level=2=3"]);
    assert_eq!(text(&r.stderr), "");
    let r = Command::new(dir.join("shop")).output().unwrap();
    assert_eq!(text(&r.stdout), "ok");

    let log = std::fs::read_to_string(dir.join("tools/x.log")).unwrap();
    let lines: Vec<&str> = log.lines().collect();
    assert_eq!(lines.len(), 4, "{}", log);
    for part in [
        r#""protocol":1"#,
        r#""name":"x""#,
        r#""purpose":"build""#,
        r#""settings":{"dialect":"my sql","level":"2=3"}"#,
        &format!(r#""project_dir":"{}""#, dir.display()),
    ] {
        assert!(lines[1].contains(part), "{}: {}", part, lines[1]);
    }
    for part in [
        r#""type":"expand""#,
        r#""file":"src/main.ppl""#,
        r#""line":3,"#,
        r#""column":1,"#,
        r#""mode":"big""#,
        r#""position":"value""#,
        r#""text":"  ğ <:a\n""#,
    ] {
        assert!(lines[2].contains(part), "{}: {}", part, lines[2]);
    }
    assert!(lines[3].contains(r#""type":"bye""#), "{}", log);

    // `pplc test` uses it too, and the command line wins.
    let r = pplc(&dir, &["test", "-dsl:x", "none"]);
    assert!(
        text(&r.stderr).contains("cannot start the plugin `x`, none: there is no such file"),
        "{}",
        text(&r.stderr)
    );
    // A program without blocks starts no plugin that has no settings.
    std::fs::write(dir.join("src/main.ppl"), "echo 1;\n").unwrap();
    std::fs::write(dir.join("project.ini"), "[project]\nname = shop\nstart = src/main.ppl\nlanguage = 2027\n[dsl]\nx = tools/x\n").unwrap();
    let r = pplc(&dir, &["-c", "."]);
    assert_eq!(text(&r.stderr), "");
    let now = std::fs::read_to_string(dir.join("tools/x.log")).unwrap();
    assert_eq!(now, log);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn wrong_options() {
    let dir = folder("options");
    std::fs::write(dir.join("main.ppl"), "echo 1;\n").unwrap();
    for (args, want) in [
        (&["check", "main.ppl", "-dsl:x"][..], "`-dsl:x` needs the path of the plugin"),
        (&["check", "main.ppl", "-dsl:X", "y"], "`X` cannot be the name of a DSL; a name has lowercase letters, digits and `_`, and starts with a letter"),
        (&["check", "main.ppl", "-dsl:txt", "y"], "the `txt` DSL is part of the compiler and takes no plugin"),
        (&["check", "main.ppl", "--dsl-set", "x=1"], "`--dsl-set` needs a setting, as in `sql.dialect=mysql`, not `x=1`"),
        (&["check", "main.ppl", "--dsl-set"], "`--dsl-set` needs a setting, as in `sql.dialect=mysql`"),
        (&["check", "main.ppl", "--dsl-time", "0"], "`--dsl-time` needs a number of seconds, not `0`"),
        (&["check", "main.ppl", "--dsl-time"], "`--dsl-time` needs a number of seconds"),
        (&["fmt", "-dsl:x", "y"], "`fmt` does not use DSL plugins"),
    ] {
        let r = pplc(&dir, args);
        let err = text(&r.stderr);
        assert_eq!(err.lines().next(), Some(format!("pplc: {}", want).as_str()));
        assert_eq!(r.status.code(), Some(2), "{:?}", args);
    }
    for (line, want) in [
        ("[dsl]\nX = y", "`X` cannot be the name of a DSL"),
        ("[dsl]\nx =", "`x` needs the path of the plugin"),
        ("[dsl]\nx.a = 1", "`x.a` cannot be the name of a DSL"),
        ("[dsl]\nbuild = 1", "`build` cannot be the name of a DSL, because `[build]` in project.ini is for the compiler"),
        ("[My x]\na = 1", "`My x` cannot be the name of a DSL"),
        ("[x]\n= 1", "a setting needs a name before its `=`"),
    ] {
        std::fs::write(
            dir.join("project.ini"),
            format!("[project]\nstart = main.ppl\n{}\n", line),
        )
        .unwrap();
        let r = pplc(&dir, &["-c", "."]);
        let err = text(&r.stderr);
        assert!(
            err.starts_with(&format!("pplc: ./project.ini:4: {}", want)),
            "{}",
            err
        );
    }
    // After the file of `run` every argument is the program's own.
    std::fs::write(
        dir.join("main.ppl"),
        "import std.process;\necho process.args().slice(1).join(\" \");\n",
    )
    .unwrap();
    let r = pplc(
        &dir,
        &["run", "--verbose", "main.ppl", "-dsl:x", "--verbose"],
    );
    assert_eq!(text(&r.stdout), "-dsl:x --verbose", "{}", text(&r.stderr));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// What a plugin writes to its standard error shows only with `--verbose`.
#[test]
fn verbose() {
    let dir = folder("verbose");
    answering(&dir, "x", r#"{"code":"\"a\""}"#);
    let one = "string a = <:x 1:>;\n";
    assert_eq!(check_with(&dir, one, &[]), [] as [&str; 0]);
    assert_eq!(check_with(&dir, one, &["--verbose"]), ["to-stderr"]);
    std::fs::remove_dir_all(&dir).unwrap();
}

// ------------------------------------------------------------ the editor

#[test]
fn language_server() {
    let dir = folder("lsp");
    let (_, shell) = plugins();
    std::fs::write(
        dir.join("project.ini"),
        format!("[project]\nstart = main.ppl\n[dsl]\nshell = {}\n", shell),
    )
    .unwrap();
    let main = dir.join("main.ppl");
    let good = "string path = \"a\";\necho <:shell cat $path ${path}:>;\necho path;\n";
    std::fs::write(&main, good).unwrap();
    let mut c = trusting(&dir);
    c.request("initialize", r#"{"capabilities":{}}"#);
    c.notify("initialized", "{}");
    let mu = uri(&main);
    let open = |text: &str, version: u32| {
        format!(
            r#"{{"textDocument":{{"uri":"{}","languageId":"ppl","version":{},"text":{}}}}}"#,
            mu,
            version,
            json_str(text)
        )
    };
    c.notify("textDocument/didOpen", &open(good, 1));
    c.diagnostics(&mu, |m| m.contains(r#""diagnostics":[]"#));

    // The plugin says what the parts of the block are: a variable in line 2
    // at 18, five long, and another one 6 further on, seven long.
    let doc = format!(r#"{{"textDocument":{{"uri":"{}"}}}}"#, mu);
    let t = c.request("textDocument/semanticTokens/full", &doc);
    assert!(t.contains(r#""data":[1,17,5,7,0,0,6,7,7,0]"#), "{}", t);

    // The variables in the block are links to the declaration, and a
    // rename changes them too.
    let at = |line: u32, ch: u32| {
        format!(
            r#"{{"textDocument":{{"uri":"{}"}},"position":{{"line":{},"character":{}}}"#,
            mu, line, ch
        )
    };
    let d = c.request("textDocument/definition", &(at(1, 19) + "}"));
    assert!(
        d.contains(r#""start":{"character":7,"line":0}"#),
        "{}",
        d
    );
    let h = c.request("textDocument/hover", &(at(1, 19) + "}"));
    assert!(h.contains("string"), "{}", h);
    let r = c.request("textDocument/rename", &(at(0, 8) + r#","newName":"file"}"#));
    assert_eq!(r.matches("\"newText\":\"file\"").count(), 4, "{}", r);

    // A mistake in the block shows at its place while it is written.
    let bad = good.replace("$path $", "$pat $");
    c.notify(
        "textDocument/didChange",
        &format!(
            r#"{{"textDocument":{{"uri":"{}","version":2}},"contentChanges":[{{"text":{}}}]}}"#,
            mu,
            json_str(&bad)
        ),
    );
    let m = c.diagnostics(&mu, |m| m.contains("unknown name `pat`"));
    assert!(m.contains(r#""start":{"character":18,"line":1}"#), "{}", m);
    c.request("shutdown", "null");
    c.notify("exit", "null");
    assert!(c.child.wait().unwrap().success());
    std::fs::remove_dir_all(&dir).unwrap();
}

/// What the plugins offer at a place of a block, and say about it, through
/// the language server (section 14.10); also while the block is not finished.
#[test]
fn lists_and_tips() {
    let dir = folder("help");
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins");
    let (regex, shell) = plugins();
    let mut ini = format!("[project]\nstart = main.ppl\n[dsl]\nshell = {}\nregex = {}\n", shell, regex);
    for name in ["css", "html"] {
        let out = dir.join(name).display().to_string();
        let r = pplc(&dir, &["build", &source.join(format!("{}.ppl", name)).display().to_string(), "-o", &out]);
        assert!(r.status.success(), "{}", text(&r.stderr));
        ini += &format!("{} = {}\n", name, out);
    }
    std::fs::write(dir.join("project.ini"), ini).unwrap();
    std::fs::create_dir(dir.join("logs")).unwrap();
    let main = dir.join("main.ppl");
    std::fs::write(&main, "").unwrap();
    let mu = uri(&main);
    let mut c = trusting(&dir);
    c.request("initialize", r#"{"capabilities":{}}"#);
    c.notify("initialized", "{}");
    c.notify("textDocument/didOpen", &format!(r#"{{"textDocument":{{"uri":"{}","languageId":"ppl","version":1,"text":""}}}}"#, mu));
    let mut version = 1;
    // The caret is at the `¦`; a list has `yes` and not `no`.
    for (mode, block, sign, yes, no) in [
        ("css", "button { background-co¦ }", "", "\"newText\":\"background-color: \"", "\"label\":\"hover\""),
        ("css", "button { color: ¦ }", " ", "\"label\":\"red\"", "\"label\":\"flex\""),
        ("css", "a { display: ¦ }", " ", "\"label\":\"flex\"", "\"label\":\"red\""),
        ("css", "button:¦ { }", ":", "\"label\":\"hover\"", "\"label\":\"color\""),
        ("css", "a { --big: 2px; width: var(--b¦ }", "", "\"newText\":\"--big)\"", "\"label\":\"auto\""),
        ("css", "a { color: $¦ }", "$", "\"label\":\"accent\"", "\"label\":\"user\""),
        ("css", "a { /* co¦ */ }", "", "\"items\":[]", "label"),
        ("regex", "a\\¦", "\\", "\"newText\":\"\\\\d\"", "(?:"),
        ("regex", "[[:¦", ":", "[:alpha:]", "(?:"),
        ("regex", "a(?¦", "?", "\"newText\":\"(?:\"", "[:alpha:]"),
        ("regex", "ab¦", "", "\"items\":[]", "label"),
        ("shell", "cat x | gre¦", "", "\"label\":\"grep\"", "\"label\":\"cat\""),
        ("shell", "a=$$(gre¦", "", "\"label\":\"grep\"", "\"label\":\"cat\""),
        ("shell", "sudo grep --co¦", "", "\"label\":\"--color\"", "\"label\":\"grep\""),
        ("shell", "git che¦", "", "\"label\":\"checkout\"", "\"label\":\"grep\""),
        ("shell", "cat lo¦", "", "\"label\":\"logs/\"", "\"label\":\"grep\""),
        ("shell", "echo $¦", "$", "\"label\":\"user\"", "\"label\":\"accent\""),
        ("shell", "echo \"$¦\"", "$", "\"items\":[]", "label"),
        ("shell", "# gre¦", "", "\"items\":[]", "label"),
        ("html", "<p>a</p><in¦", "", "\"label\":\"input\"", "\"label\":\"type\""),
        ("html", "<div><br><p>x</¦", "/", "\"newText\":\"p>\"", "div"),
        ("html", "<div><a title='<b>'></a></¦>", "/", "\"newText\":\"div\",", "\"b\""),
        ("html", "<ul><li></¦", "/", "\"pplcAtOnce\":true", "\"ul\""),
        ("html", "<input name=a ¦>", " ", "\"newText\":\"type=\"", "\"label\":\"name\""),
        ("html", "<input type=\"e¦\">", "", "\"label\":\"email\"", "\"label\":\"p\""),
        ("html", "<p>{¦</p>", "{", "\"newText\":\"user}\"", "\"label\":\"p\""),
        ("html", "<!-- <di¦ -->", "", "\"items\":[]", "label"),
    ] {
        version += 1;
        let line = format!("auto x = <:{} {}:>;", mode, block);
        let at = line.chars().position(|c| c == '¦').unwrap();
        let program = format!("import std.ui.css;\nstring user = \"a\";\ncss.value accent = css.px(1.0);\n{}\n", line.replace('¦', ""));
        c.notify("textDocument/didChange", &format!(r#"{{"textDocument":{{"uri":"{}","version":{}}},"contentChanges":[{{"text":{}}}]}}"#, mu, version, json_str(&program)));
        let context = if sign.is_empty() { String::new() } else { format!(r#","context":{{"triggerKind":2,"triggerCharacter":{}}}"#, json_str(sign)) };
        let got = c.request("textDocument/completion", &format!(r#"{{"textDocument":{{"uri":"{}"}},"position":{{"line":3,"character":{}}}{}}}"#, mu, at, context));
        assert!(got.contains(yes) && !got.contains(no), "{} {}: {}", mode, block, got);
    }
    // What is there.
    for (mode, block, says) in [
        ("css", "a { ma¦rgin: 1px; }", "The room around the element"),
        ("css", "a { color: re¦d; }", "#ff0000"),
        ("regex", "a¦+?b", "As few as will do"),
        ("regex", "(a)¦(b)", "Group 2"),
        ("shell", "ls | gr¦ep -i x", "Finds the lines with a pattern"),
        ("shell", "grep -¦i x", "capital and small letters"),
        ("html", "<in¦put type=text>", "A field"),
        ("html", "<li pr¦op=*a></li>", "member that the program can change"),
    ] {
        version += 1;
        let line = format!("auto x = <:{} {}:>;", mode, block);
        // The mouse is on the character after the sign.
        let at = line.chars().position(|c| c == '¦').unwrap();
        let program = format!("{}\n", line.replace('¦', ""));
        c.notify("textDocument/didChange", &format!(r#"{{"textDocument":{{"uri":"{}","version":{}}},"contentChanges":[{{"text":{}}}]}}"#, mu, version, json_str(&program)));
        let got = c.request("textDocument/hover", &format!(r#"{{"textDocument":{{"uri":"{}"}},"position":{{"line":0,"character":{}}}}}"#, mu, at));
        assert!(got.contains(says), "{} {}: {}", mode, block, got);
    }
    c.request("shutdown", "null");
    c.notify("exit", "null");
    assert!(c.child.wait().unwrap().success());
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The plugin at `from` as another pplc would have built it.
fn from_another_pplc(from: &str, to: &Path) {
    let mut all = std::fs::read(from).unwrap();
    let mark = b"PPL: pplc build ";
    let at = all.windows(mark.len()).position(|w| w == mark).expect("a build number") + mark.len();
    all[at..at + 8].copy_from_slice(b"00000000");
    std::fs::write(to, all).unwrap();
    std::fs::set_permissions(to, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// Plugins in `libexec/pplc/dsl` beside `bin/pplc`, and in the user's own
/// folder, need no line in project.ini (section 14.4).
#[test]
fn installed_plugins() {
    let dir = folder("installed").canonicalize().unwrap();
    let (regex, shell) = plugins();
    let system = dir.join("p/libexec/pplc/dsl");
    let own = dir.join("home/.local/libexec/pplc/dsl");
    for d in [dir.join("p/bin"), dir.join("alone"), dir.join("w"), system.clone(), own.clone()] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::fs::copy(common::pplc_bin(), dir.join("p/bin/pplc")).unwrap();
    std::fs::copy(common::pplc_bin(), dir.join("alone/pplc")).unwrap();
    std::os::unix::fs::symlink(dir.join("p/bin/pplc"), dir.join("alone/link")).unwrap();
    std::fs::copy(regex, system.join("regex")).unwrap();
    std::fs::copy(shell, own.join("shell")).unwrap();
    let work = dir.join("w");
    std::fs::write(work.join("r.ppl"), "import std.regex.{regex};\nregex a = <:regex \\d:>;\nregex b = <:regex \\w:>;\necho a.find_all(\"12\").length;\n").unwrap();
    std::fs::write(work.join("s.ppl"), "string a = \"x\";\necho <:shell echo $a:>;\n").unwrap();
    let ask = |exe: &str, args: &[&str]| {
        let r = Command::new(dir.join(exe))
            .args(args)
            .env("HOME", dir.join("home"))
            .current_dir(&work)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        (text(&r.stdout), text(&r.stderr))
    };
    let fine = |out: &str| (out.to_string(), String::new());
    assert_eq!(ask("p/bin/pplc", &["run", "r.ppl"]), fine("2"));
    assert_eq!(ask("p/bin/pplc", &["run", "s.ppl"]), fine("echo 'x'"));
    assert_eq!(ask("alone/link", &["run", "r.ppl"]), fine("2"), "through a link");

    // One that is not in a folder `bin` has only the user's own, and a
    // restricted build has none that the host does not name.
    let missing = "error: the `regex` DSL needs its plugin: install it";
    assert!(ask("alone/pplc", &["check", "r.ppl"]).1.contains(missing));
    assert_eq!(ask("alone/pplc", &["run", "s.ppl"]), fine("echo 'x'"));
    assert!(ask("p/bin/pplc", &["check", "r.ppl", "--restricted"]).1.contains(missing));
    assert_eq!(ask("p/bin/pplc", &["check", "-dsl:regex", regex, "r.ppl", "--restricted"]), fine(""));

    // A named one comes first, also when it is not there.
    let named = ask("p/bin/pplc", &["check", "r.ppl", "-dsl:regex", "none"]).1;
    assert!(named.contains("cannot start the plugin `regex`, none"), "{}", named);

    // The one beside pplc comes before the user's. From another pplc, it
    // says so once, and still works.
    std::fs::copy(regex, own.join("regex")).unwrap();
    let list = ask("p/bin/pplc", &["plugins"]).0;
    assert!(list.contains("(not used: the one above comes first)"), "{}", list);
    from_another_pplc(regex, &system.join("regex"));
    let (out, err) = ask("p/bin/pplc", &["run", "r.ppl"]);
    assert_eq!(out, "2");
    assert_eq!(err.matches("was built with another pplc (build 00000000; this is ").count(), 1, "{}", err);
    assert!(err.starts_with("r.ppl:2:11: warning: "), "{}", err);
    let list = ask("p/bin/pplc", &["plugins"]).0;
    assert!(list.contains("(from another pplc, build 00000000: build it again)"), "{}", list);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The warning about a plugin from another pplc stays in the editor after
/// each change, also where the answers to the blocks are kept.
#[test]
fn an_old_plugin_in_the_editor() {
    let dir = folder("old");
    let (regex, _) = plugins();
    from_another_pplc(regex, &dir.join("regex"));
    std::fs::write(dir.join("project.ini"), "[project]\nstart = main.ppl\n[dsl]\nregex = regex\n").unwrap();
    let main = dir.join("main.ppl");
    let good = "import std.regex.{regex};\nregex a = <:regex \\d:>;\necho a.find_all(\"1\").length;\n";
    std::fs::write(&main, good).unwrap();
    let mut c = trusting(&dir);
    c.request("initialize", r#"{"capabilities":{}}"#);
    c.notify("initialized", "{}");
    let mu = uri(&main);
    c.notify(
        "textDocument/didOpen",
        &format!(r#"{{"textDocument":{{"uri":"{}","languageId":"ppl","version":1,"text":{}}}}}"#, mu, json_str(good)),
    );
    let old = "was built with another pplc";
    c.diagnostics(&mu, |m| m.contains(old));
    c.notify(
        "textDocument/didChange",
        &format!(
            r#"{{"textDocument":{{"uri":"{}","version":2}},"contentChanges":[{{"text":{}}}]}}"#,
            mu,
            json_str(&good.replace("echo a", "echo none"))
        ),
    );
    let m = c.diagnostics(&mu, |m| m.contains("unknown name `none`"));
    assert_eq!(m.matches(old).count(), 1, "{}", m);
    c.request("shutdown", "null");
    c.notify("exit", "null");
    assert!(c.child.wait().unwrap().success());
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A project whose plugin is a script that leaves `x.log` when it runs.
fn with_a_plugin(name: &str) -> (PathBuf, String, String) {
    let dir = folder(name).canonicalize().unwrap();
    answering(&dir, "x", r#"{"code":"\"a\""}"#);
    std::fs::write(dir.join("project.ini"), "[project]\nname = p\nstart = main.ppl\nlanguage = 2027\n[dsl]\nx = x\n").unwrap();
    let main = dir.join("main.ppl");
    std::fs::write(&main, "string a = <:x 1:>;\necho a;\n").unwrap();
    let mu = uri(&main);
    let open = format!(
        r#"{{"textDocument":{{"uri":"{}","languageId":"ppl","version":1,"text":{}}}}}"#,
        mu,
        json_str("string a = <:x 1:>;\necho a;\n")
    );
    (dir, mu, open)
}

fn sums(m: &str) -> Vec<String> {
    m.split(|c: char| !c.is_ascii_hexdigit()).filter(|w| w.len() == 64).map(|w| w.to_string()).collect()
}

/// Opening a project does not run the plugins that it brings, until the
/// user trusts them (section 14.11).
#[test]
fn a_project_does_not_run_its_plugins() {
    let (dir, mu, open) = with_a_plugin("trust");
    let config = dir.join("config");
    let start = |own: bool| {
        let mut c = Client::start_in(&config);
        c.request("initialize", &format!(r#"{{"capabilities":{{"experimental":{{"pplcTrust":{}}}}}}}"#, own));
        c.notify("initialized", "{}");
        c.notify("textDocument/didOpen", &open);
        c
    };
    let end = |mut c: Client| {
        c.request("shutdown", "null");
        c.notify("exit", "null");
        assert!(c.child.wait().unwrap().success());
    };
    let ran = || dir.join("x.log").exists();

    // Any editor gets a message with the file and its SHA-256. After "no" it
    // is not asked again, and the plugin has not run.
    let mut c = start(false);
    let m = c.message("window/showMessageRequest");
    let file = dir.join("x").display().to_string();
    assert!(m.contains(&file) && m.contains("in the folder of the project") && m.contains("a script") && m.contains("not signed"), "{}", m);
    assert_eq!(sums(&m).len(), 1, "{}", m);
    c.diagnostics(&mu, |m| m.contains("did not run: the project brings it"));
    c.send(r#"{"jsonrpc":"2.0","id":"trust-1","result":{"title":"Do not run them"}}"#);
    c.notify("textDocument/didSave", &format!(r#"{{"textDocument":{{"uri":"{}"}}}}"#, mu));
    c.diagnostics(&mu, |m| m.contains("did not run"));
    c.request("textDocument/hover", &format!(r#"{{"textDocument":{{"uri":"{}"}},"position":{{"line":0,"character":15}}}}"#, mu));
    assert!(!c.has("showMessageRequest"), "asked twice");
    // An answer to a question that was not asked trusts nothing.
    c.send(r#"{"jsonrpc":"2.0","id":"trust-2","result":{"title":"Trust and run them"}}"#);
    end(c);
    assert!(!ran() && !config.exists());

    // Neither does a build that takes only trusted ones, nor `pplc trust`
    // without an answer.
    let r = pplc_in(&dir, &["-c", ".", "--trusted-only"]);
    assert!(!r.status.success() && text(&r.stderr).contains("you have not said that you trust it"), "{}", text(&r.stderr));
    let r = trust(&dir, &[]);
    assert!(!r.status.success() && text(&r.stdout).contains(&file), "{}", text(&r.stdout));
    assert!(!ran() && !config.exists());

    // "Yes" runs it at once, and also the next time.
    let mut c = start(false);
    c.message("window/showMessageRequest");
    c.diagnostics(&mu, |m| m.contains("did not run"));
    c.send(r#"{"jsonrpc":"2.0","id":"trust-1","result":{"title":"Trust and run them"}}"#);
    c.diagnostics(&mu, |m| m.contains(r#""diagnostics":[]"#));
    assert!(ran());
    end(c);
    assert!(pplc_in(&dir, &["-c", ".", "--trusted-only"]).status.success());
    let mut c = start(false);
    c.diagnostics(&mu, |m| m.contains(r#""diagnostics":[]"#));
    assert!(!c.has("showMessageRequest"));

    // Another file at the same place, as after `git pull`, is asked about
    // while the editor runs.
    let old = std::fs::read_to_string(dir.join("x")).unwrap();
    std::fs::remove_file(dir.join("x.log")).unwrap();
    std::fs::write(dir.join("x"), old.clone() + "# more\n").unwrap();
    c.notify("textDocument/didSave", &format!(r#"{{"textDocument":{{"uri":"{}"}}}}"#, mu));
    let m = c.message("window/showMessageRequest");
    assert!(m.contains("you trusted another version of it on 20"), "{}", m);
    // The old one may still say goodbye, but nothing starts.
    end(c);
    assert!(!std::fs::read_to_string(dir.join("x.log")).unwrap_or_default().contains("start"));

    // An editor with a window of its own gets a list, and trusts by the
    // SHA-256 it was shown; another one is refused.
    let mut c = start(true);
    let m = c.message("pplc/untrusted");
    let sum = sums(&m).remove(0);
    let ask = |sum: &str| format!(r#"{{"plugins":[{{"file":{},"sha256":"{}","always":true}}]}}"#, json_str(&file), sum);
    let no = c.request("pplc/trust", &ask(&"0".repeat(64)));
    assert!(no.contains("there is no such plugin to trust"), "{}", no);
    assert!(c.request("pplc/trust", &ask(&sum)).contains(r#""result":null"#));
    c.message(r#""plugins":[]"#);
    c.diagnostics(&mu, |m| m.contains(r#""diagnostics":[]"#));
    end(c);
    // `always` holds for the next version too, until it is taken back.
    std::fs::write(dir.join("x"), old + "# again\n").unwrap();
    assert!(pplc_in(&dir, &["-c", ".", "--trusted-only"]).status.success());
    assert!(trust(&dir, &["--forget"]).status.success());
    assert!(!pplc_in(&dir, &["-c", ".", "--trusted-only"]).status.success());
    // A plain build is the user's own decision and asks nothing.
    assert!(pplc_in(&dir, &["-c", "."]).status.success());
    std::fs::remove_dir_all(&dir).unwrap();
}

fn pplc_in(dir: &Path, args: &[&str]) -> Output {
    Command::new(common::pplc_bin())
        .args(args)
        .current_dir(dir)
        .env("XDG_CONFIG_HOME", dir.join("config"))
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

/// A plugin that says it has a panel: an editor is told of it with its full
/// path (section 14.20), and nothing is run.
#[test]
fn a_plugin_with_a_panel() {
    let dir = folder("panel").canonicalize().unwrap();
    let views = |v: &str| HELLO.replace(r#""positions""#, &format!(r#""views":[{}],"positions""#, v));
    let plugin = |v: &str| {
        script(
            &dir,
            "x",
            &format!("  if [ $n = 1 ]; then printf '%s\\n' '{}'; else printf '{{\"id\":%s,\"code\":\"\\\\\"a\\\\\"\"}}\\n' $n; fi", views(v)),
        )
    };
    std::fs::write(dir.join("project.ini"), "[project]\nname = p\nstart = main.ppl\nlanguage = 2027\n[dsl]\nx = x\n").unwrap();
    let main = dir.join("main.ppl");
    let code = "string a = <:x 1:>;\necho a;\n";
    std::fs::write(&main, code).unwrap();
    let mu = uri(&main);
    let start = |capability: &str| {
        let mut c = trusting(&dir);
        c.request("initialize", &format!(r#"{{"capabilities":{{"experimental":{{"{}":true}}}}}}"#, capability));
        c.notify("initialized", "{}");
        c.notify(
            "textDocument/didOpen",
            &format!(r#"{{"textDocument":{{"uri":"{}","languageId":"ppl","version":1,"text":{}}}}}"#, mu, json_str(code)),
        );
        c
    };
    let end = |mut c: Client| {
        c.request("shutdown", "null");
        c.notify("exit", "null");
        assert!(c.child.wait().unwrap().success());
    };
    let one = r#"{"name":"v","kind":"panel","title":"View","program":"x-view","modes":["big"],"file":true},{"name":"w","kind":"later","program":"../y"}"#;
    plugin(one);
    let path = dir.join("x-view").display().to_string();

    // Its program is not there; a kind that is not known is left out.
    let mut c = start("pplcViews");
    let m = c.message("pplc/views");
    assert!(m.contains(&json_str(&path)) && m.contains(r#""there":false"#) && m.contains(r#""modes":["big"]"#), "{}", m);
    assert!(m.contains(r#""file":true"#) && m.contains(r#""files":false"#) && !m.contains(r#""w""#), "{}", m);
    end(c);

    // One that draws a block goes only to an editor that shows such pictures.
    plugin(&format!(r#"{},{{"name":"p","kind":"preview","program":"x-view"}}"#, one));
    let mut c = start("pplcViews");
    assert!(!c.message("pplc/views").contains("preview"));
    end(c);
    let mut c = start(r#"pplcPreviews":true,"pplcViews"#);
    let m = c.message("pplc/views");
    assert!(m.contains(r#""kind":"panel""#) && m.contains(r#""kind":"preview""#), "{}", m);
    end(c);
    plugin(one);

    // The project brings it, so there is something to ask, and the answer
    // is for that file.
    std::fs::write(&path, "#!/bin/sh\ntouch ran\n").unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut c = start("pplcViews");
    let m = c.message("pplc/views");
    assert!(m.contains(r#""there":true"#) && m.contains(r#""ask":{"#) && m.contains("x, View"), "{}", m);
    let sum = sums(&m).remove(0);
    assert!(!c.has("showMessageRequest") && !c.has("pplc/untrusted"));
    let r = c.request("pplc/trust", &format!(r#"{{"plugins":[{{"file":{},"sha256":"{}"}}]}}"#, json_str(&path), sum));
    assert!(r.contains(r#""result":null"#), "{}", r);
    let m = c.message("pplc/views");
    assert!(m.contains(r#""there":true"#) && !m.contains(r#""ask""#), "{}", m);
    end(c);

    // Other editors hear nothing of it, and a build does not either.
    let mut c = start("other");
    c.diagnostics(&mu, |m| m.contains(r#""diagnostics":[]"#));
    assert!(!c.has("pplc/views"));
    end(c);
    let r = pplc_in(&dir, &["-c", "."]);
    assert!(r.status.success(), "{}", text(&r.stderr));
    assert!(!dir.join("ran").exists());

    // A program that is not beside the plugin.
    for bad in ["../y", "a/b", "", ".y"] {
        plugin(&format!(r#"{{"name":"v","kind":"panel","program":"{}"}}"#, bad));
        let r = pplc_in(&dir, &["check", "main.ppl", "-dsl:x", "x"]);
        assert!(text(&r.stderr).contains("without a correct `views`"), "{}: {}", bad, text(&r.stderr));
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The blocks that a plugin offers to an editor (section 14.21): told without a block of it,
/// asked once, and not of a plugin that the user does not trust.
#[test]
fn a_plugin_that_offers_blocks() {
    let dir = folder("offers").canonicalize().unwrap();
    let hello = HELLO.replace(
        r#""positions""#,
        r#""inserts":[{"title":"One","shortcut":"Shift+Alt+X"},{"mode":"none","title":"Two"}],"positions""#,
    );
    script(&dir, "x", &format!("  echo asked >> \"$(dirname \"$0\")/ran\"; printf '%s\\n' '{}'", hello));
    std::fs::write(dir.join("project.ini"), "[project]\nname = p\nstart = main.ppl\nlanguage = 2027\n[dsl]\nx = x\n").unwrap();
    let main = dir.join("main.ppl");
    let code = "echo 1;\n";
    std::fs::write(&main, code).unwrap();
    let mu = uri(&main);
    let open = |c: &mut Client, capability: &str| {
        c.request("initialize", &format!(r#"{{"capabilities":{{"experimental":{{"{}":true}}}}}}"#, capability));
        c.notify("initialized", "{}");
        c.notify(
            "textDocument/didOpen",
            &format!(r#"{{"textDocument":{{"uri":"{}","languageId":"ppl","version":1,"text":{}}}}}"#, mu, json_str(code)),
        );
    };
    let end = |mut c: Client| {
        c.request("shutdown", "null");
        c.notify("exit", "null");
        assert!(c.child.wait().unwrap().success());
    };
    let ran = || std::fs::read_to_string(dir.join("ran")).unwrap_or_default().lines().count();
    let mut c = trusting(&dir);
    open(&mut c, "pplcInserts");
    let m = c.message("pplc/inserts");
    assert!(m.contains(r#""dsl":"x""#) && m.contains(r#""title":"One""#) && m.contains(r#""shortcut":"Shift+Alt+X""#), "{}", m);
    // A mode that it does not have.
    assert!(!m.contains("Two"), "{}", m);
    let once = ran();
    c.notify(
        "textDocument/didChange",
        &format!(r#"{{"textDocument":{{"uri":"{}","version":2}},"contentChanges":[{{"text":"echo ;"}}]}}"#, mu),
    );
    c.diagnostics(&mu, |m| m.contains(r#""version":2"#));
    assert_eq!(ran(), once);
    end(c);
    // Another editor hears nothing of it, and nothing runs for it.
    let mut c = trusting(&dir);
    open(&mut c, "other");
    c.diagnostics(&mu, |m| m.contains(r#""diagnostics":[]"#));
    assert!(!c.has("pplc/inserts"));
    assert_eq!(ran(), once);
    end(c);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A path cannot write to the terminal or into a message by itself.
#[test]
fn names_that_hide_something() {
    let (dir, _, _) = with_a_plugin("odd-names");
    let odd = "x\u{1b}[2K\u{202e}y";
    std::fs::rename(dir.join("x"), dir.join(odd)).unwrap();
    std::fs::write(dir.join("project.ini"), format!("[project]\nname = p\nstart = main.ppl\nlanguage = 2027\n[dsl]\nx = {}\n", odd)).unwrap();
    let out = text(&trust(&dir, &[]).stdout);
    assert!(out.contains("x\u{fffd}[2K\u{fffd}y") && !out.contains('\u{1b}') && !out.contains('\u{202e}'), "{:?}", out);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Files that a plugin writes (section 14.12): only with inputs, only its
/// own ones, and none when it says that something is wrong.
#[test]
fn a_plugin_that_makes_files() {
    let dir = folder("makes").canonicalize().unwrap();
    let reads = std::cell::RefCell::new(String::from("in/*.txt"));
    let plugin = |answer: &str| {
        let hello = format!(r#"{{"id":1,"protocol":1,"modes":[],"positions":["value"],"inputs":["{}"],"generate":["a","b"]}}"#, reads.borrow());
        script(
            &dir,
            "x",
            &format!("  if [ $n = 1 ]; then printf '%s\\n' '{}'; else printf '{{\"id\":%s,%s\\n' $n '{}'; fi", hello, &answer[1..]),
        )
    };
    let ini = |more: &str| {
        std::fs::write(
            dir.join("project.ini"),
            format!("[project]\nname = p\nstart = main.ppl\nlanguage = 2027\n[dsl]\nx = x\n{}\n", more),
        )
        .unwrap()
    };
    let heads_of = |args: &[&str]| {
        let r = pplc(&dir, args);
        (r.status.success(), heads(&text(&r.stderr)))
    };
    let good = r#"{"files":[{"path":"sub/one.ppl","code":"namespace p;\npublic fn one(): int { return 1; }\n"}]}"#;
    std::fs::create_dir(dir.join("in")).unwrap();
    for name in ["b.txt", "a.txt", "c.md"] {
        std::fs::write(dir.join("in").join(name), "first\nsecond line\n").unwrap();
    }
    std::fs::write(dir.join("main.ppl"), "import p.one;\necho one.one(), \"\\n\";\n").unwrap();
    plugin(good);

    // Without settings it is not asked.
    ini("");
    let (ok, m) = heads_of(&["--generate", "."]);
    assert!(!ok && m[0].contains("no plugin of this project has settings"), "{:?}", m);
    assert!(!dir.join("generated").exists() && !dir.join("x.log").exists());

    // A build makes the files and compiles them.
    ini("[x]\nlevel = 1");
    let (ok, m) = heads_of(&["-c", "."]);
    assert!(ok && m.is_empty(), "{:?}", m);
    let r = Command::new(dir.join("p")).output().unwrap();
    assert_eq!(text(&r.stdout), "1\n");
    let one = dir.join("generated/x/sub/one.ppl");
    let made = std::fs::read_to_string(&one).unwrap();
    assert!(made.starts_with("// Made by pplc with the plugin `x`."), "{}", made);
    let log = std::fs::read_to_string(dir.join("x.log")).unwrap();
    assert!(log.contains(r#""project":"p""#), "{}", log);
    assert!(log.contains(r#""inputs":["in/a.txt","in/b.txt"],"parameter":"a""#), "{}", log);

    // Another way, and one that there is not.
    let (ok, m) = heads_of(&["--generate:x:b", "."]);
    assert!(ok, "{:?}", m);
    assert!(std::fs::read_to_string(dir.join("x.log")).unwrap().contains(r#""parameter":"b""#));
    let (ok, m) = heads_of(&["--generate:x:c", "."]);
    assert!(!ok && m[0].contains("cannot make files `c`; it can a, b"), "{:?}", m);

    // A file that is no longer given goes away; one of the user stays, and
    // is not replaced.
    std::fs::write(dir.join("generated/x/mine.ppl"), "namespace p;\n").unwrap();
    plugin(&good.replace("sub/one", "two"));
    let (ok, m) = heads_of(&["--generate", "."]);
    assert!(ok, "{:?}", m);
    assert!(!one.exists() && dir.join("generated/x/two.ppl").exists() && dir.join("generated/x/mine.ppl").exists());
    plugin(&good.replace("sub/one", "mine"));
    let (ok, m) = heads_of(&["--generate", "."]);
    assert!(!ok && m[0].contains("generated/x/mine.ppl was not made by pplc, so it is not replaced"), "{:?}", m);
    assert_eq!(std::fs::read_to_string(dir.join("generated/x/mine.ppl")).unwrap(), "namespace p;\n");

    // Nothing is written or removed through a link.
    plugin(&good.replace("sub/one", "two"));
    let away = dir.join("away");
    std::fs::create_dir(&away).unwrap();
    std::fs::write(away.join("old.ppl"), &made).unwrap();
    std::os::unix::fs::symlink(&away, dir.join("generated/link")).unwrap();
    let (ok, m) = heads_of(&["--generate", "."]);
    assert!(ok && away.join("old.ppl").exists(), "{:?}", m);
    std::fs::remove_dir_all(dir.join("generated")).unwrap();
    std::os::unix::fs::symlink(&away, dir.join("generated")).unwrap();
    let (ok, m) = heads_of(&["--generate", "."]);
    assert!(!ok && m[0].contains("would be written through a link"), "{:?}", m);
    assert!(away.join("old.ppl").exists());
    std::fs::remove_file(dir.join("generated")).unwrap();

    // Paths that leave its folder.
    for bad in ["../one.ppl", "/tmp/one.ppl", "a/../../one.ppl", "one.txt", ""] {
        plugin(&good.replace("sub/one.ppl", bad));
        let (ok, m) = heads_of(&["--generate", "."]);
        assert!(!ok && m[0].contains(&format!("wants to write `{}`", bad)), "{}: {:?}", bad, m);
    }

    // What is wrong stands at its place in the input, and nothing is built.
    plugin(r#"{"files":[],"errors":[{"file":"in/a.txt","line":2,"column":8,"length":4,"severity":"error","message":"no lines here"}]}"#);
    let r = pplc(&dir, &["-c", "."]);
    assert!(!r.status.success());
    assert_eq!(text(&r.stderr), "in/a.txt:2:8: error: no lines here\n    second line\n           ^^^^\n");

    for (pattern, want) in [
        ("in/none.txt", "there is no file `in/none.txt`"),
        ("none/*.txt", "there is no folder `none/`"),
        ("../*.txt", "is outside of the project's folder"),
        ("*/a.txt", "stands in the last part of a path only"),
    ] {
        *reads.borrow_mut() = pattern.into();
        plugin(good);
        let (ok, m) = heads_of(&["--generate", "."]);
        assert!(!ok && m[0].contains(want), "{}: {:?}", pattern, m);
    }
    ini("[y]\nlevel = 1");
    let (ok, m) = heads_of(&["--generate", "."]);
    assert!(!ok && m[0].contains("settings for the plugin `y`, which is not there"), "{:?}", m);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The tables of a project's `.sql` files (section 14.15), and a program
/// that writes rows with them. Its connection only shows what it is asked.
#[test]
fn tables_of_a_project() {
    let dir = folder("tables").canonicalize().unwrap();
    let sql = sql_plugin();
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/tables");
    let copy = |name: &str| {
        let to = dir.join(name);
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::copy(sample.join(name), to).unwrap();
    };
    for f in ["main.ppl", "app/rules.ppl", "sql/01_start.sql", "sql/00_later.sql"] {
        copy(f);
    }
    let ini = |more: &str| {
        std::fs::write(
            dir.join("project.ini"),
            format!("[project]\nname = shop\nstart = main.ppl\nlanguage = 2027\n[dsl]\nsql = {}\n[sql]\ndb = sql\n{}\n", sql, more),
        )
        .unwrap()
    };
    ini("dialect = mysql");
    let r = pplc(&dir, &["-c", "."]);
    assert_eq!(text(&r.stderr), "");
    let r = Command::new(dir.join("shop")).output().unwrap();
    let want = std::fs::read_to_string(sample.join("expected.txt")).unwrap();
    assert_eq!(text(&r.stdout), want, "{}", text(&r.stderr));
    // What it writes is in the form of `pplc fmt`.
    for f in ["ddl.ppl", "rows.ppl"] {
        let r = pplc(&dir, &["fmt", "--check", &format!("generated/sql/{}", f)]);
        assert!(r.status.success(), "{}: {}{}", f, text(&r.stdout), text(&r.stderr));
    }

    // The record must be the table's own.
    std::fs::write(
        dir.join("main.ppl"),
        "import shop.ddl;\nimport shop.rows;\nimport std.sql;\nfn f(sql.connection db): !void {\n    discard try db.insert(ddl.user, rows.order(id: 1));\n    echo ddl.user.nme.name;\n}\n",
    )
    .unwrap();
    let r = pplc(&dir, &["-c", "."]);
    let m = heads(&text(&r.stderr));
    assert!(!r.status.success() && m.iter().any(|l| l.starts_with("main.ppl:5:")) && m.iter().any(|l| l.contains("has no field `nme`")), "{:?}", m);

    // Mistakes in the files, at their place.
    for (code, want) in [
        ("create table a (id int primary key, b_id int references b(id));", "sql/01_start.sql:1:57: error: there is no table `b`"),
        ("create table a (n int comment 'type:email');", "sql/01_start.sql:1:32: error: column `a.n` is `int`, which gives `int`, but `email` is a type of `string`"),
        ("create table a (n text comment 'type:emial');", "sql/01_start.sql:1:33: error: column `a.n`: std.types has no type `emial`; a type of the program is written with its module, as `type:app.types.emial`"),
        ("create table a (n text, `N ` int, `a b` int, a_b int);", "are both `a_b` in PPL"),
        ("create table user (type enum('a'));\ncreate table user_type (id int);", "table `user_type` and the enum of column `user.type` are both `user_type` in PPL"),
        ("create table a (__name int);", "column `a.__name`: names that start with `__`"),
    ] {
        std::fs::remove_file(dir.join("sql/00_later.sql")).ok();
        std::fs::write(dir.join("sql/01_start.sql"), code).unwrap();
        let r = pplc(&dir, &["--generate", "."]);
        assert!(!r.status.success() && text(&r.stderr).contains(want), "{}: {}", want, text(&r.stderr));
    }
    ini("");
    let r = pplc(&dir, &["--generate", "."]);
    assert!(text(&r.stderr).contains("`dialect = sqlite`, `mysql` or `postgres`"), "{}", text(&r.stderr));

    // The language server says it in the `.sql` file, and takes it back.
    ini("dialect = mysql");
    let main = dir.join("main.ppl");
    let code = "import shop.ddl;\necho ddl.a.id.name, \"\\n\";\n";
    std::fs::write(&main, code).unwrap();
    let file = dir.join("sql/01_start.sql");
    std::fs::write(&file, "create table a (id int primary key, id int);\n").unwrap();
    let (mu, su) = (uri(&main), uri(&file));
    let mut c = trusting(&dir);
    c.request("initialize", r#"{"capabilities":{}}"#);
    c.notify("initialized", "{}");
    c.notify(
        "textDocument/didOpen",
        &format!(r#"{{"textDocument":{{"uri":"{}","languageId":"ppl","version":1,"text":{}}}}}"#, mu, json_str(code)),
    );
    let m = c.diagnostics(&su, |m| !m.contains(r#""diagnostics":[]"#));
    assert!(m.contains(r#""character":36,"line":0"#), "{}", m);
    std::fs::write(&file, "create table a (id int primary key, n int);\n").unwrap();
    c.notify(
        "workspace/didChangeWatchedFiles",
        &format!(r#"{{"changes":[{{"uri":"{}","type":2}}]}}"#, su),
    );
    c.diagnostics(&su, |m| m.contains(r#""diagnostics":[]"#));
    c.diagnostics(&mu, |m| m.contains(r#""diagnostics":[]"#));
    c.request("shutdown", "null");
    c.notify("exit", "null");
    assert!(c.child.wait().unwrap().success());
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The sql plugin, built once.
fn sql_plugin() -> &'static String {
    static BUILT: OnceLock<String> = OnceLock::new();
    BUILT.get_or_init(|| {
        let dir = folder("sql-plugin");
        let out = dir.join("sql").display().to_string();
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/sql.ppl");
        let r = pplc(&dir, &["build", &source.display().to_string(), "-o", &out]);
        assert!(r.status.success(), "{}", text(&r.stderr));
        out
    })
}

/// A project with the tables of `tests/tables_blocks`.
fn with_tables(name: &str, dialect: &str) -> PathBuf {
    let dir = folder(name).canonicalize().unwrap();
    std::fs::create_dir(dir.join("sql")).unwrap();
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/tables_blocks/sql/shop.sql"),
        dir.join("sql/shop.sql"),
    )
    .unwrap();
    std::fs::write(
        dir.join("project.ini"),
        format!("[project]\nname = shop\nstart = main.ppl\nlanguage = 2027\n[dsl]\nsql = {}\n[sql]\ndb = sql\ndialect = {}\n", sql_plugin(), dialect),
    )
    .unwrap();
    dir
}

/// Blocks of SQL that run on SQLite: every column's type is right, since
/// reading a row fails otherwise.
#[test]
fn sql_blocks_run() {
    if !Path::new("/usr/include/sqlite3.h").exists() {
        eprintln!("note: sqlite3.h not found, sql_blocks_run skipped");
        return;
    }
    let dir = with_tables("sql-run", "sqlite");
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/tables_blocks");
    std::fs::copy(sample.join("main.ppl"), dir.join("main.ppl")).unwrap();
    let r = pplc(&dir, &["-c", "."]);
    assert_eq!(text(&r.stderr), "");
    let r = Command::new(dir.join("shop")).env("TABLES", dir.join("sql/shop.sql")).output().unwrap();
    let want = std::fs::read_to_string(sample.join("expected.txt")).unwrap();
    assert_eq!(text(&r.stdout), want, "{}", text(&r.stderr));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// `ppl-sqlite check`: a database reads what the blocks of a project give.
#[test]
fn a_real_database_reads_the_blocks() {
    if !Path::new("/usr/include/sqlite3.h").exists() {
        eprintln!("note: sqlite3.h not found, a_real_database_reads_the_blocks skipped");
        return;
    }
    let dir = with_tables("sql-real", "sqlite");
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let tool = dir.join("ppl-sqlite");
    let r = pplc(&dir, &["build", root.join("plugins/ppl_sqlite.ppl").to_str().unwrap(), "-o", tool.to_str().unwrap()]);
    assert_eq!(text(&r.stderr), "");
    let check = |args: &[&str]| {
        let r = Command::new(&tool).current_dir(&dir).arg("check").args(args).env("PPL_TEST_DB", "old.db").output().unwrap();
        (r.status.code(), text(&r.stdout), text(&r.stderr))
    };
    std::fs::copy(root.join("crates/pplc/tests/tables_blocks/main.ppl"), dir.join("main.ppl")).unwrap();
    // One database is as the .sql files say, the other is older.
    std::fs::write(
        dir.join("make.ppl"),
        "import std.fs;\nimport std.sql.sqlite;\nstring all = try fs.read_text(\"sql/shop.sql\");\nsqlite.database a = try sqlite.open(\"shop.db\");\ntry a.exec(all);\nsqlite.database b = try sqlite.open(\"old.db\");\ntry b.exec(all.replace(\"weight\", \"wt\"));\n",
    )
    .unwrap();
    let r = pplc(&dir, &["run", "make.ppl"]);
    assert_eq!(text(&r.stderr), "");
    std::fs::write(dir.join("db.ini"), "[database]\nfile = shop.db\n").unwrap();
    std::fs::write(dir.join("old.ini"), "file = env:PPL_TEST_DB ; it stands there\n").unwrap();
    let before = std::fs::read(dir.join("old.db")).unwrap();

    let (code, out, err) = check(&["db.ini"]);
    assert_eq!((code, err.as_str()), (Some(0), ""), "{}", out);
    assert!(out.ends_with(": no mistakes\n") && !out.contains("error"), "{}", out);

    let (code, out, _) = check(&["old.ini", "."]);
    assert_eq!(code, Some(1), "{}", out);
    let want = "error: no such column: i.weight; when `heavier is float` is true (8 of 16 ways)\n    select i.id, i.title, p.name as owner\n";
    assert!(out.contains(want), "{}", out);
    assert!(out.contains("    and i.weight > :heavier\n"), "{}", out);
    // The mistake is told once, and at the column.
    assert_eq!(out.matches("no such column: i.weight").count(), 1, "{}", out);
    let line = out.lines().find(|l| l.contains("i.weight;")).unwrap();
    let n: usize = line.split(':').nth(1).unwrap().parse().unwrap();
    let main = std::fs::read_to_string(dir.join("main.ppl")).unwrap();
    assert!(main.lines().nth(n - 1).unwrap().contains("i.weight"), "{}", line);
    assert_eq!(before, std::fs::read(dir.join("old.db")).unwrap());

    let (code, out, _) = check(&["db.ini", "--timeout:0s"]);
    assert!(code == Some(1) && out.contains(": not tried\n") && out.contains(" not tried\nThe time of 0s was over"), "{}", out);
    for (args, says) in [
        (vec![], "where is the database?"),
        (vec!["none.ini"], "none.ini"),
        (vec!["db.ini", "--timeout:9"], "`9` is no time"),
        (vec!["db.ini", "--fast"], "I do not know `--fast`"),
    ] {
        let (code, out, err) = check(&args);
        assert!(code == Some(2) && out.is_empty() && err.starts_with("ppl-sqlite: ") && err.contains(says), "{:?}: {}{}", args, out, err);
    }
    // One that is not there is not made.
    std::fs::write(dir.join("gone.ini"), "file = gone.db\n").unwrap();
    let (code, _, err) = check(&["gone.ini"]);
    assert!(code == Some(2) && err.contains("there is no database") && !dir.join("gone.db").exists(), "{}", err);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Several databases in one project (section 14.15): modules, blocks and
/// tools for each.
#[test]
fn several_databases() {
    let dir = folder("sql-several").canonicalize().unwrap();
    std::fs::create_dir_all(dir.join("sql/main")).unwrap();
    std::fs::create_dir(dir.join("sql/log")).unwrap();
    std::fs::write(dir.join("sql/main/a.sql"), "create table user (id integer primary key, name text not null);\n").unwrap();
    std::fs::write(dir.join("sql/log/a.sql"), "create table entry (id int auto_increment primary key, what varchar(20) not null);\n").unwrap();
    let ini = |more: &str| std::fs::write(dir.join("project.ini"), format!("[project]\nname = shop\nstart = main.ppl\nlanguage = 2027\n[dsl]\nsql = {}\n[sql]\n{}\n", sql_plugin(), more)).unwrap();
    let two = "dialect = sqlite\ndb.main = sql/main\ndb.log = sql/log/*.sql\ndialect.log = mysql\n";
    let code = |usual: &str, log: &str| {
        let program = format!("import shop.log.ddl as log_ddl;\nimport shop.log.rows as log_rows;\nimport shop.main.ddl;\nimport shop.main.rows;\nimport std.sql;\nfn f(sql.connection db, sql.connection log, string w): !void {{\n    discard try db.insert(ddl.user, rows.user(name: w));\n    discard try log.insert(log_ddl.entry, log_rows.entry(what: w));\n    foreach (try db.fetch_all({usual}) as r) {{ echo r.name; }}\n    foreach (try log.fetch_all({log}) as r) {{ echo r.what; }}\n}}\n");
        std::fs::write(dir.join("main.ppl"), program).unwrap();
        let r = pplc(&dir, &["-c", "."]);
        heads(&text(&r.stderr))
    };
    let usual = "<:sql select id, name from user :>";
    // Backquotes are only for MySQL.
    let log = "<:sql:prep:log select `what` from entry where what = :w :>";
    ini(&format!("{two}default = main"));
    assert_eq!(code(usual, log), Vec::<String>::new());
    assert!(dir.join("generated/sql/main/ddl.ppl").exists() && dir.join("generated/sql/log/rows.ppl").exists());
    assert_eq!(code("<:sql:main select id, name from user :>", &log.replace(":prep:log", ":log:prep")), Vec::<String>::new());
    let m = code("<:sql:log select id, name from user :>", log);
    assert!(m.len() == 1 && m[0].contains("there is no table `user`") && m[0].contains("`entry`"), "{:#?}", m);
    let m = code("<:sql:logs select id, name from user :>", log);
    assert!(m.len() == 1 && m[0].contains("has no mode `logs`; it has `prep`, `log`, `main`"), "{:#?}", m);
    let m = code("<:sql:main:log select id, name from user :>", log);
    assert!(m.len() == 1 && m[0].contains("a block is for one database, and this one names `main` and `log`"), "{:#?}", m);
    // Without a usual one each block names its own.
    ini(two);
    let m = code(usual, log);
    assert!(m.len() == 1 && m[0].contains("as `<:sql:log …:>`") && m[0].contains("there are `log`, `main`"), "{:#?}", m);
    for (more, want) in [
        ("dialect = sqlite", "`db = sql` for the folder"),
        ("dialect = sqlite\ndb = sql/main\ndb.log = sql/log", "with several each has a name, as `db.main`"),
        ("dialect = sqlite\ndb.main = sql/main\ndefault = mian", "there is no `db.mian`; there is `main`"),
        ("dialect = sqlite\ndb.main = sql/main\ndialect.log = mysql", "`dialect.log`: there is no `db.log`"),
        ("dialect = sqlite\ndb.prep = sql/main", "`prep` cannot be the name of a database"),
        ("dialect = sqlite\ndb.default = sql/main", "`default` cannot be the name of a database"),
        ("db = sql/main\ndialect = sqlite3", "`postgres`, and not `sqlite3`"),
        ("db = sql/main\ndialect = sqlite\ndailect = mysql", "a setting `dailect`, which is not known"),
        ("db.main = sql/main\ndialect = sqlite\nconnect = x.db", "each has its own, as `connect.main`"),
        ("db = sql/none\ndialect = sqlite", "there is no folder `sql/none/`"),
    ] {
        ini(more);
        let r = pplc(&dir, &["--generate", "."]);
        assert!(!r.status.success() && text(&r.stderr).contains(want), "{}: {}", more, text(&r.stderr));
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// `ppl-sqlite from-db`: the `.sql` file of a project from a database.
#[test]
fn tables_from_a_database() {
    if !Path::new("/usr/include/sqlite3.h").exists() {
        eprintln!("note: sqlite3.h not found, tables_from_a_database skipped");
        return;
    }
    let dir = folder("from-db").canonicalize().unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let tool = dir.join("ppl-sqlite");
    let r = pplc(&dir, &["build", root.join("plugins/ppl_sqlite.ppl").to_str().unwrap(), "-o", tool.to_str().unwrap()]);
    assert_eq!(text(&r.stderr), "");
    let made = [
        "CREATE TABLE person (id integer primary key, -- the key; here\n  name text default ('a;b'))",
        "CREATE TABLE note (id integer primary key autoincrement, person_id int references person(id), up text as (upper('x')))",
        "CREATE INDEX note_p on note(person_id) where person_id > 1",
        "CREATE VIEW seen as select * from note",
        "CREATE TRIGGER late after insert on note begin update person set name = 'x;y'; delete from note where id = 5; end",
    ];
    std::fs::write(dir.join("all.sql"), format!("{};\ninsert into person values (1, 'secret row');\n", made.join(";\n"))).unwrap();
    std::fs::write(
        dir.join("make.ppl"),
        "import std.fs;\nimport std.sql.sqlite;\nsqlite.database a = try sqlite.open(\"My shop.db\");\ntry a.exec(try fs.read_text(\"all.sql\"));\n",
    )
    .unwrap();
    assert_eq!(text(&pplc(&dir, &["run", "make.ppl"]).stderr), "");
    std::fs::remove_file(dir.join("make.ppl")).unwrap();
    let before = std::fs::read(dir.join("My shop.db")).unwrap();
    std::fs::write(dir.join("db.ini"), "file = My shop.db\n").unwrap();
    let ini = |inputs: &str| std::fs::write(dir.join("project.ini"), format!("[project]\nname = shop\nstart = main.ppl\nlanguage = 2027\n[dsl]\nsql = {}\n[sql]\ndialect = sqlite\n{}", sql_plugin(), inputs)).unwrap();
    let run = || {
        let r = Command::new(&tool).current_dir(&dir).args(["from-db", "db.ini"]).output().unwrap();
        (r.status.code(), text(&r.stdout), text(&r.stderr))
    };
    ini("");
    let (code, _, err) = run();
    assert!(code == Some(2) && err.contains("in the section [sql], `db = sql`"), "{}", err);
    ini("db = sql\n");
    let (code, out, err) = run();
    assert_eq!((code, err.as_str()), (Some(0), ""), "{}", out);
    assert!(out.ends_with("_my_shop.sql: 2 tables, 1 view\n"), "{}", out);
    let sql = std::fs::read_to_string(dir.join(out.split(':').next().unwrap())).unwrap();
    assert!(sql.starts_with("-- timestamp: 2"), "{}", sql);
    let mut at = 0;
    for m in made {
        at += sql[at..].find(&format!("\n{};\n", m)).unwrap_or_else(|| panic!("{} is not in {}", m, sql));
    }
    assert!(!sql.contains("secret") && !sql.contains("sqlite_sequence"), "{}", sql);
    assert_eq!(before, std::fs::read(dir.join("My shop.db")).unwrap());
    // A build makes the classes of it.
    std::fs::write(dir.join("main.ppl"), "import shop.rows;\nrows.note n = rows.note(person_id: 1);\necho n.person_id is int, \"\\n\";\n").unwrap();
    let r = pplc(&dir, &["-c", "."]);
    assert_eq!(text(&r.stderr), "");
    // The second time there are tables.
    let (code, _, err) = run();
    assert!(code == Some(2) && err.contains("defines tables already, as `person`"), "{}", err);
    assert_eq!(std::fs::read_dir(dir.join("sql")).unwrap().count(), 1);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Migrations (section 19.40): the rules on SQLite, and on servers where `PPL_TEST_MYSQL` and
/// `PPL_TEST_PGSQL` say where they are, as `user:password@host:port/database`.
#[test]
fn migrations_run_once() {
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/migrate");
    let dir = folder("migrate-rules").canonicalize().unwrap();
    for f in ["rules.ppl", "servers.ppl"] {
        std::fs::copy(data.join(f), dir.join(f)).unwrap();
    }
    let r = pplc(&dir, &["test", "rules.ppl"]);
    assert!(r.status.success() && text(&r.stdout).contains("6 passed, 0 failed"), "{}{}", text(&r.stdout), text(&r.stderr));
    for (name, kind, last) in [("PPL_TEST_MYSQL", "my", "x.sql:2 p.sql:2 p.sql:4 p.sql:6\n  | the table `q` is in the database, and not in the files\n"), ("PPL_TEST_PGSQL", "pg", "x.sql:1 x.sql:2 p.sql:2 p.sql:3\n")] {
        let Ok(at) = std::env::var(name) else {
            eprintln!("note: {name} is not set, so there is no server for migrations");
            continue;
        };
        let (who, place) = at.split_once('@').unwrap();
        let (user, password) = who.split_once(':').unwrap();
        let (host, database) = place.split_once('/').unwrap();
        let (host, port) = host.split_once(':').unwrap();
        let r = pplc(&dir, &["run", "servers.ppl", kind, user, password, host, port, database]);
        let out = text(&r.stdout);
        let first = out.lines().next().unwrap_or("");
        assert!(first.starts_with("a.sql:1 a.sql:2 ") && first.contains(" b.sql:2 b.sql:3 ") && out.contains("\nfailed at 2\n"), "{}{}", out, text(&r.stderr));
        // `q` is in the files of the last look, so MySQL has nothing to tell.
        let last = if kind == "my" { last.split("\n  |").next().unwrap().to_string() + "\n" } else { last.to_string() };
        assert!(out.contains(&format!("\n{last}")), "{}", out);
        assert!(!out.lines().take(2).any(|l| l.contains('|')), "{}", out);
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// `ppl-sqlite migrate`, and the module `migrations` of a program.
#[test]
fn a_database_is_brought_up_to_date() {
    if !Path::new("/usr/include/sqlite3.h").exists() {
        eprintln!("note: sqlite3.h not found, a_database_is_brought_up_to_date skipped");
        return;
    }
    let dir = folder("migrate").canonicalize().unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let tool = dir.join("ppl-sqlite");
    let r = pplc(&dir, &["build", root.join("plugins/ppl_sqlite.ppl").to_str().unwrap(), "-o", tool.to_str().unwrap()]);
    assert_eq!(text(&r.stderr), "");
    std::fs::create_dir(dir.join("sql")).unwrap();
    let put = |name: &str, body: &str| std::fs::write(dir.join("sql").join(name), body).unwrap();
    put("a.sql", "-- timestamp: 2026-01-01\ncreate table person (id integer primary key, name text not null);\n");
    put("b.sql", "-- timestamp: 2026-02-01\nalter table person add column age int;\ninsert into person (name) values ('{x} \"q\" \\ ç');\n");
    std::fs::write(dir.join("project.ini"), format!("[project]\nname = shop\nstart = main.ppl\nlanguage = 2027\n[dsl]\nsql = {}\n[sql]\ndialect = sqlite\ndb = sql\nconnect = shop.db\n", sql_plugin())).unwrap();
    std::fs::write(
        dir.join("main.ppl"),
        "import shop.migrations;\nimport std.sql;\nimport std.sql.migrate;\nimport std.sql.sqlite;\n\nsqlite.database db = try sqlite.open(\":memory:\");\nmigrate.report r = try migrate.run(db, migrations.files);\necho r.ran.length, \" \", r.differences.length, \" \", try db.get(<:sql select name from person :>), \"\\n\";\necho try db.get(sql.raw(string, \"select group_concat(file || place) from ppl_migrations\")), \"\\n\";\n",
    )
    .unwrap();
    let r = pplc(&dir, &["-c", ".", "-o", "shop"]);
    assert_eq!(text(&r.stderr), "");
    let r = Command::new(dir.join("shop")).output().unwrap();
    assert_eq!(text(&r.stdout), "3 0 {x} \"q\" \\ ç\nsql/a.sql1,sql/b.sql1,sql/b.sql2\n", "{}", text(&r.stderr));

    let run = |args: &[&str], typed: &str| {
        let mut c = Command::new(&tool).current_dir(&dir).arg("migrate").args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
        c.stdin.take().unwrap().write_all(typed.as_bytes()).unwrap();
        let r = c.wait_with_output().unwrap();
        (r.status.code(), text(&r.stdout) + &text(&r.stderr))
    };
    let all = "sql/a.sql\n    2: create table person (id integer primary key, name text not null)\nsql/b.sql\n    2: alter table person add column age int\n    3: insert into person (name) values ('{x} \"q\" \\ ç')\n";
    assert_eq!(run(&["--dry-run"], ""), (Some(0), format!("{all}3 statements would run\n")));
    assert_eq!(run(&[], ""), (Some(0), format!("{all}3 statements ran\n")));
    assert_eq!(run(&["--strict"], ""), (Some(0), "there is nothing to do\n".into()));
    // A file that has run is not edited, until the database is made anew.
    put("b.sql", "-- timestamp: 2026-02-01\nalter table person add column age integer;\n");
    let (code, said) = run(&[], "");
    assert!(code == Some(2) && said.starts_with("ppl-sqlite: sql/b.sql:2: this statement has run in the database in another form"), "{said}");
    let (code, said) = run(&["--fresh"], "nope\n");
    assert!(code == Some(1) && said.contains("Type its name, shop.db, to go on: ") && said.ends_with("Nothing was changed.\n"), "{said}");
    let (code, said) = run(&["--fresh"], "shop.db\n");
    assert!(code == Some(0) && said.ends_with("2 statements ran\n"), "{said}");
    let (code, said) = run(&["--fresh", "--dry-run"], "shop.db\n");
    assert!(code == Some(2) && said.contains("`--fresh` stands alone"), "{said}");
    // A database from before, and one that differs.
    std::fs::remove_file(dir.join("shop.db")).unwrap();
    let (code, said) = run(&["--mark-done", "--strict"], "");
    assert!(code == Some(1) && said.ends_with("2 statements written down, and none run\ndiffers: there is no table `person` in the database\n"), "{said}");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// `and` and `or` without parentheses: a warning at the part that goes first, and the
/// program is built all the same.
#[test]
fn mixed_and_or_get_a_warning() {
    let dir = with_tables("sql-mixed", "sqlite");
    let says = "`and` and `or` are mixed without parentheses, and `and` goes first";
    let cases = [
        ("select id from person where id = 1 or id = 2 and id > 0", "¦id = 2 and", ""),
        ("select id from person where id = 2 and id > 0 or id = 1", "¦id = 2 and", ""),
        // Its first part may have parentheses of its own.
        ("select id from person where (id = 2) and (id > 0) or id = 1", "¦(id = 2) and", ""),
        // Once for a whole chain.
        ("select id from person where id = 1 and id > 0 or id = 2 and id > 1 or id = 3 and id > 2", "¦id = 1 and", ""),
        ("select id from person where id = 9 and (id = 1 or id = 2 and id > 0)", "¦id = 2 and", ""),
        ("select id from person where 1 = 1 %if (b) { or id = 1 } and id > 0", "¦id = 1 }", "; when `b` is true (1 of 2 ways)"),
        ("select id from person where id = 1 or id = 2 %if (b) { and id > 0 }", "¦id = 2 %if", "; when `b` is true (1 of 2 ways)"),
        ("select p.id from person p join item i on i.person_id = p.id or i.id = 1 and p.id = 2", "¦i.id = 1 and", ""),
        ("select id from person where id in (select item_id from tag where item_id = 1 or item_id = 2 and word = 'a')", "¦item_id = 2 and", ""),
        ("delete from tag where item_id = 1 or item_id = 2 and word = 'a'", "¦item_id = 2 and", ""),
        // These say what they mean.
        ("select id from person where id = 1 or (id = 2 and id > 0)", "", ""),
        ("select id from person where (id = 1 or id = 2) and id > 0", "", ""),
        ("select id from person where id = 1 or id between 2 and 3", "", ""),
        ("select id from person where id = 1 or not (id = 2 and id > 0) or id = 3", "", ""),
        ("select id from person where id = 1 and id > 0 and id < 9", "", ""),
        ("select id from person where id = 1 %if (b) { or id = 2 } %else { and id > 0 }", "", ""),
        ("%nocheck select id from person where id = 1 or id = 2 and id > 0", "", ""),
    ];
    for (block, at, when) in cases {
        let code = format!("import std.sql;\nfn f(sql.connection db, bool b): !void {{\n    auto q = <:sql {block} :>;\n}}\n");
        std::fs::write(dir.join("main.ppl"), &code).unwrap();
        let r = pplc(&dir, &["-c", "."]);
        let said = text(&r.stderr);
        assert!(r.status.success(), "{block}: {said}");
        let found: Vec<String> = heads(&said).into_iter().filter(|l| l.contains(says)).collect();
        if at.is_empty() {
            assert!(!said.contains("mixed"), "{block}: {said}");
            continue;
        }
        let column = code.lines().nth(2).unwrap().find(at.trim_start_matches('¦')).unwrap() + 1;
        assert!(found.len() == 1, "{block}: {said}");
        assert!(found[0].starts_with(&format!("main.ppl:3:{column}: warning: ")) && found[0].ends_with(&format!("around the `or`{when}")), "{block}: {said}");
    }
    // With a mistake in the block, only that is told.
    std::fs::write(dir.join("main.ppl"), "import std.sql;\nauto q = <:sql select nme from person where id = 1 or id = 2 and id > 0 :>;\n").unwrap();
    let said = text(&pplc(&dir, &["-c", "."]).stderr);
    assert!(said.contains("no column `nme`") && !said.contains("mixed"), "{said}");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A library with tables of its own (sections 14.15 and 15.13): a program that uses it has
/// its generated modules made, finds them by the library's name, and so does the library.
#[test]
fn a_library_has_tables() {
    let dir = folder("sql-library").canonicalize().unwrap();
    let lib = dir.join("data");
    std::fs::create_dir_all(lib.join("sql")).unwrap();
    std::fs::write(lib.join("project.ini"), format!("[project]\nname = shop_data\nkind = library\nlanguage = 2027\n[dsl]\nsql = {}\n[sql]\ndb = sql\ndialect = sqlite\n", sql_plugin())).unwrap();
    std::fs::write(lib.join("sql/a.sql"), "create table product (id integer primary key, name text not null);\n").unwrap();
    std::fs::write(lib.join("store.ppl"), "import shop_data.migrations;\nimport std.sql;\npublic fn files(): int { return migrations.files.length; }\npublic fn find(sql.connection db): !array<string> {\n    return (try db.fetch_all(<:sql select name from product :>)).map(fn(store_find_block r) => r.name);\n}\n").unwrap();
    std::fs::write(dir.join("project.ini"), "[project]\nname = desk\nstart = main.ppl\nlanguage = 2027\n[dependencies]\nshop_data = ./data\n").unwrap();
    std::fs::write(dir.join("main.ppl"), "import shop_data.ddl;\nimport shop_data.store;\necho store.files(), \" \", ddl.product.name.name, \"\\n\";\n").unwrap();
    let r = pplc(&dir, &["-c", "."]);
    assert!(r.status.success(), "{}", text(&r.stderr));
    assert_eq!(text(&Command::new(dir.join("desk")).output().unwrap().stdout), "1 name\n");
    // A change of the tables reaches the program, and a mistake in them is told.
    std::fs::write(lib.join("sql/b.sql"), "alter table product rename column name to title;\n").unwrap();
    assert!(text(&pplc(&dir, &["-c", "."]).stderr).contains("`product` has no column `name`"));
    std::fs::write(lib.join("sql/b.sql"), "create table (\n").unwrap();
    assert!(text(&pplc(&dir, &["-c", "."]).stderr).contains("data/sql/b.sql:1:"));
    std::fs::remove_file(lib.join("sql/b.sql")).unwrap();
    // A host names the plugins, for the library as well.
    std::fs::write(lib.join("project.ini"), "[project]\nname = shop_data\nkind = library\nlanguage = 2027\n[sql]\ndb = sql\ndialect = sqlite\n").unwrap();
    std::fs::write(dir.join("project.ini"), "[project]\nname = desk\nkind = site\nlanguage = 2027\n[dependencies]\nshop_data = ./data\n").unwrap();
    std::fs::write(dir.join("main.ppl"), "import shop_data.store;\nimport std.http;\nresource home implements http.controller {\n    const string route = \"/\";\n    fn get(): http.response { return http.response.text(\"\" + store.files()); }\n    destruct {}\n}\n").unwrap();
    let r = pplc(&dir, &["-c", ".", "--site", "--restricted", "--no-threads", "-dsl:sql", sql_plugin(), "-o", "site.so"]);
    assert!(r.status.success(), "{}", text(&r.stderr));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// What is wrong in a block, at its place.
#[test]
fn sql_blocks_are_checked() {
    let dir = with_tables("sql-checked", "sqlite");
    let cases = [
        ("select id, mial from person", "¦mial", "table `person` has no column `mial`; did you mean `mail`? Its columns are `id`, `name`, `mail`, `boss_id`, `born`, `type`"),
        ("select \"nmae\" from person", "¦\"nmae\"", "table `person` has no column `nmae`; did you mean `name`?"),
        ("select id from persom", "¦persom", "there is no table `persom`; did you mean `person`? The tables are `person`, `item`, `tag`"),
        ("select x.id from person p", "¦x.id", "no table here is called `x`; there are `p`"),
        ("select title from item i join tag t on t.item_id = i.id where id = 1 and word = 'a' and i.wrd = 2", "¦wrd", "table `i` has no column `wrd`"),
        ("select i.title from item i join person p on p.id = i.person_id where id = 1", "id where ¦id = 1", "`id` can be `i.id` or `p.id`; write which"),
        ("select id from person where id = :name", ":¦name", "expected `int`, found `string`"),
        ("select id from person where id = :id", ":¦id", "expected `int`, found `?int`"),
        ("select id from person where name in (...:ids)", ":¦ids", ""),
        ("select id from person where id in (:name, 2)", ":¦name", "expected `int`, found `string`"),
        ("select id from person where id between 1 and :name", ":¦name", "expected `int`, found `string`"),
        ("select case id when :name then 1 else 2 end as n from person", ":¦name", "expected `int`, found `string`"),
        ("select id from person where id = :none", ":¦none", "unknown name `none`"),
        ("insert into person (name) values (:name)", ":¦name", "expected `human_name`, found `string`, which is not tested"),
        ("select id from person %if (id is int) { where id = :id } %if (b) { and id > 3 }", "¦and", "expected the end of the statement, found the word `and`; there is no `where` before it: `where 1 = 1` outside of the conditions lets each of them begin with `and`; when `id is int` is false and `b` is true (1 of 4 ways)"),
        ("select p.id from person p %if (b) { join item i on i.person_id = p.id } where i.id > 1", "¦i.id > 1", "no table here is called `i`; there are `p`; when `b` is false (1 of 2 ways)"),
        ("select p.id from person p %if (b || id is int) { join item i on i.person_id = p.id } where 1 = 1 %if (id is int) { and i.id = :id } %if (name == \"a\") { and i.done }", "¦i.done", "no table here is called `i`; there are `p`; when `b` is false and `id is int` is false and `name == \"a\"` is true (1 of 6 ways)"),
        ("select id %if (b) { , idd } from person", "¦idd", "did you mean `id`? Its columns are `id`, `name`, `mail`, `boss_id`, `born`, `type`; when `b` is true (1 of 2 ways)"),
        ("select id, id * 2 from person", "¦id * 2", "this column needs a name for the row's field, as `… as total`"),
        ("select id, name as id from person", "¦name", "the row has a column `id` already"),
        ("select nosuch(id) as a, id from person", "¦nosuch", "the type of this column cannot be told; give it one, as `cast(… as integer) as a`"),
        ("insert into item (title) values ('a')", "¦item", "`item.person_id` is required"),
        ("insert into tag (item_id, word) values (1)", "¦1", "1 value for 2 columns"),
        ("insert into tag values (1, null)", "¦null", "`tag.word` takes no null"),
        ("update person set nmae = 'x'", "¦nmae", "table `person` has no column `nmae`; did you mean `name`?"),
        ("select id from person where id in (...:ids, 3)", "¦...:ids", "`...:ids` is the whole list of an `in (…)`"),
        ("select id from person where id = :id.x", "¦:id", "only a plain variable goes after `:`"),
        ("select id from person where %if (f(id)) { id = 1 }", "¦f(", "a condition of a block calls nothing"),
        ("select id from person %if (id = 1) { }", "id ¦=", "a condition of a block changes nothing; `==` compares"),
        ("select id from person %else { }", "¦%else", "`%else` follows the `}` of an `%if` or an `%elseif`"),
        ("select id from person %if (b) { where id = 1", "¦{", "this `{` has no `}`"),
        ("select id from person { }", "¦{", "a `{` stands only after a directive"),
        ("select id from person %foreach (ids) { }", "¦ids) {", "a `%foreach` is written `(items as item)` or `(items as i => item)`"),
        ("select id from person where %foreach (ids as n) { id = :n or }", "¦or", ""),
        ("select id from person where 1 = 1 %foreach (ids as n) { and name = :n }", ":¦n }", "expected `string`, found `int`"),
        ("select id from person where 1 = 1 %foreach (ids as n) { and nme = :n }", "¦nme", "`type`; when `ids` has elements (2 of 3 ways)"),
        ("insert into tag values %foreach (ids as i => n) { (:n, 'a') }", "¦(:n", "expected the end of the statement, found `(`; when `ids` has two elements (1 of 2 ways)"),
        ("create table x (a int)", "¦create", "a block holds a `select`, an `insert`, an `update` or a `delete`"),
        ("select id from person where id = ?", "¦?", "a value goes into a block by the name of its variable, as `:id`"),
        ("select id from person where id = $id", "¦$id", "a value goes into a block by the name of its variable"),
        ("select 'a", "¦'a", ""),
        ("", "¦", ""),
    ];
    // A mistake in a block is told once, and not again wherever its rows
    // are used.
    std::fs::write(
        dir.join("main.ppl"),
        "import std.sql;\nfn f(sql.connection db): !sql.query_of<main_f_block_2> {\n    foreach (try db.fetch_all(<:sql select nme from person :>) as r) { echo r.nme + 1; }\n    array<main_f_block> all = [];\n    return <:sql select idd from person :>;\n}\n",
    )
    .unwrap();
    let r = pplc(&dir, &["-c", "."]);
    let m = heads(&text(&r.stderr));
    assert!(m.len() == 2 && m[0].contains("`nme`") && m[1].contains("`idd`"), "{:#?}", m);
    std::fs::write(
        dir.join("main.ppl"),
        "import std.sql;\nfn f(array<int> ids) {\n    auto q = <:sql:prep select id from person where id in (...:ids) :>;\n}\n",
    )
    .unwrap();
    let r = pplc(&dir, &["-c", "."]);
    assert!(text(&r.stderr).contains("it cannot go into a prepared statement; leave out `:prep`"), "{}", text(&r.stderr));
    // A variable that stands for its block.
    std::fs::write(
        dir.join("main.ppl"),
        "import std.sql;\nfn f(sql.connection db): !void {\n    int id;\n    ?int may = 5;\n    auto a = <:sql:prep delete from tag where item_id = :id :>;\n    discard try db.run(a);\n    id = 1;\n    discard try db.run(a);\n    a = <:sql:prep delete from tag where item_id = :id :>;\n    auto b = <:sql:prep delete from tag where item_id = :nope :>;\n    discard try db.run(b);\n    auto c = <:sql:prep delete from tag where item_id = :may :>;\n    discard try db.run(c);\n}\n",
    )
    .unwrap();
    let r = pplc(&dir, &["-c", "."]);
    let m = heads(&text(&r.stderr));
    let want = [
        "main.ppl:5:58: error: `id` may be read before it is assigned (section 4.1); `a` is used in line 6",
        "main.ppl:9:5: error: `a` stands for its block and cannot be assigned; change the variables that the block uses (section 14.9)",
        "main.ppl:10:58: error: unknown name `nope`",
        "main.ppl:12:58: error: expected `int`, found `?int`",
        "note: narrow it first with `is` or `try` (section 7)",
    ];
    assert_eq!(m, want);
    for (sql, at, want) in cases {
        let needle = at.replace('¦', "");
        let line = format!("    auto q = <:sql {} :>;", sql);
        let base = line.find(sql).unwrap() + sql.find(&needle).expect(at) + at.find('¦').unwrap();
        let column = line[..base].chars().count() + 1;
        std::fs::write(
            dir.join("main.ppl"),
            format!("import std.sql;\nfn f(?int id, string name, bool b, array<int> ids) {{\n{}\n}}\n", line),
        )
        .unwrap();
        let r = pplc(&dir, &["-c", "."]);
        let m = heads(&text(&r.stderr));
        assert!(!r.status.success(), "{}: {:?}", sql, m);
        if want.is_empty() {
            assert!(m[0].starts_with("main.ppl:3:"), "{}: {:?}", sql, m);
            continue;
        }
        assert!(
            m.iter().any(|l| l.starts_with(&format!("main.ppl:3:{}: error: ", column)) && l.contains(want)),
            "{} (column {}): {:#?}",
            sql,
            column,
            m
        );
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Conditions that depend on each other: no way that cannot happen is
/// checked.
#[test]
fn sql_paths_that_cannot_happen() {
    let dir = with_tables("sql-paths", "sqlite");
    for sql in [
        "select p.id from person p %if (b || id is int) { join item i on i.person_id = p.id } where 1 = 1 %if (b) { and i.done } %if (id is int) { and i.id = :id }",
        "select p.id from person p %if (!(b && c)) { join item i on i.person_id = p.id } where 1 = 1 %if (!b) { and i.done }",
        "select p.id from person p %if (name != 'a') { join item i on i.person_id = p.id } %if (name == 'b') { where i.done }",
        "select id from person %if (id is null) { where 1 = 1 } %elseif (id is int) { where id = :id }",
        "select id from person %if (id is null) { where 1 = 1 } %if (id is int) { where id = :id }",
        "select p.id from person p %if ((b || c) && name == '||)') { join item i on i.person_id = p.id } where 1 = 1 %if (c && name == '||)') { and i.done }",
        "select id from person where name in (...:names) or name not in (...:people) or mail between :name and 'z'",
        "select id, id % 2 as odd from person where id %if (b) { %3 = 1 } %else { = 1 }",
    ] {
        std::fs::write(
            dir.join("main.ppl"),
            format!("import std.sql;\nimport std.types;\nfn f(?int id, string name, bool b, bool c, array<string> names, array<types.human_name> people) {{\n    auto q = <:sql {} :>;\n}}\n", sql),
        )
        .unwrap();
        let r = pplc(&dir, &["-c", "."]);
        assert_eq!(text(&r.stderr), "", "{}", sql);
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The project in `examples/sql`.
#[test]
fn the_sql_example() {
    if !Path::new("/usr/include/sqlite3.h").exists() {
        eprintln!("note: sqlite3.h not found, the_sql_example skipped");
        return;
    }
    let dir = folder("sql-example").canonicalize().unwrap();
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/sql");
    for f in ["project.ini", "main.ppl", "app/queries.ppl", "sql/2026_12_24_start.sql"] {
        std::fs::create_dir_all(dir.join(f).parent().unwrap()).unwrap();
        std::fs::copy(from.join(f), dir.join(f)).unwrap();
    }
    let r = pplc(&dir, &["-c", ".", "-dsl:sql", sql_plugin()]);
    assert_eq!(text(&r.stderr), "");
    let r = Command::new(dir.join("store")).current_dir(&dir).output().unwrap();
    let out = text(&r.stdout);
    for line in [
        "  bought tea since March for 30: Dora/DE",
        "  Home: 3 below, 13 pieces, 265.0",
        "  TR 1. Ada 135.0, main, growth 45.0",
        "  2 5; taken before there are cups: 0, with cups: 2; left: 9",
        "  id=2 title=Cup price=5.0 with_tax=6.0 amount=5",
    ] {
        assert!(out.lines().any(|l| l == line), "{}: {}{}", line, out, text(&r.stderr));
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The lists and the tips in a block of SQL.
#[test]
fn sql_blocks_in_the_editor() {
    let dir = with_tables("sql-help", "sqlite");
    let main = dir.join("main.ppl");
    std::fs::write(&main, "").unwrap();
    let mu = uri(&main);
    let mut c = trusting(&dir);
    c.request("initialize", r#"{"capabilities":{}}"#);
    c.notify("initialized", "{}");
    c.notify("textDocument/didOpen", &format!(r#"{{"textDocument":{{"uri":"{}","languageId":"ppl","version":1,"text":""}}}}"#, mu));
    let mut version = 1;
    let mut show = |c: &mut Client, sql: &str| -> usize {
        version += 1;
        let line = format!("    auto q = <:sql {}:>;", sql);
        let program = format!("import std.sql;\nfn f(sql.connection db, int owner, ?string owner_name, array<int> others) {{\n{}\n}}\n", line.replace('¦', ""));
        c.notify("textDocument/didChange", &format!(r#"{{"textDocument":{{"uri":"{}","version":{}}},"contentChanges":[{{"text":{}}}]}}"#, mu, version, json_str(&program)));
        line.chars().position(|c| c == '¦').unwrap()
    };
    let label = |s: &str| format!("\"label\":{}", json_str(s));
    for (sql, sign, first, yes, no) in [
        ("select id from ¦", " ", "person", "tag", "title"),
        ("select ¦ from item i", "", "id", "title", "word"),
        ("select ¦ from item i join person p on p.id = i.person_id", "", "i.id", "p.id", "word"),
        ("select title from item join ¦", " ", "person", "tag", "title"),
        ("select title from item i join tag t on ¦", " ", "t.item_id = i.id", "i.id = t.item_id", "born"),
        ("select title from item join person p on p¦", "", "item.person_id = p.id", "p.id = item.person_id", "tag"),
        ("select a.name from person a join person b on ¦", "", "b.boss_id = a.id", "a.boss_id = b.id", "title"),
        ("select i.¦ from item i join tag t on t.item_id = i.id", ".", "id", "price", "word"),
        ("select id from item where person_id = :ow¦", "", "owner", "owner_name", "db"),
        ("select id from item where person_id in (...:¦)", ":", "owner", "others", "db"),
        ("select id from item %¦", "%", "if", "nocheck", "title"),
        ("select id from item %if (own¦) { }", "", "db", "owner", "title"),
        ("insert into tag (¦", "", "item_id", "word", "title"),
        ("select id from item where id in (select item_id from tag where w¦)", "", "item_id", "word", "born"),
        ("update person set ¦", "", "id", "born", "title"),
    ] {
        let at = show(&mut c, sql);
        let context = if sign.is_empty() { String::new() } else { format!(r#","context":{{"triggerKind":2,"triggerCharacter":{}}}"#, json_str(sign)) };
        let got = c.request("textDocument/completion", &format!(r#"{{"textDocument":{{"uri":"{}"}},"position":{{"line":2,"character":{}}}{}}}"#, mu, at, context));
        let begins = got.find("\"label\":").map(|i| got[i..].to_string()).unwrap_or_default();
        assert!(begins.starts_with(&label(first)), "{}: {}", sql, got);
        assert!(got.contains(&label(yes)) && !got.contains(&label(no)), "{}: {}", sql, got);
    }
    // The colors, also after a letter of two bytes: `select`, the text, its
    // name `x`, `from` and `item`.
    let _ = show(&mut c, "select 'ğü' x¦ from item");
    let t = c.request("textDocument/semanticTokens/full", &format!(r#"{{"textDocument":{{"uri":"{}"}}}}"#, mu));
    let places: Vec<u32> = t.split("\"data\":[").nth(1).unwrap().split(']').next().unwrap().split(',').map(|n| n.parse().unwrap()).collect();
    let words: Vec<(u32, u32)> = places.chunks(5).map(|w| (w[1], w[2])).collect();
    assert_eq!(words, [(19, 6), (7, 4), (5, 1), (2, 4), (5, 4)], "{}", t);
    // What puts a mistake right goes over the wrong name.
    for (sql, says) in [("select ¦titel from item", "title"), ("select id from ¦itme", "item"), ("select id from item where id = :¦onwer", "owner")] {
        let at = show(&mut c, sql);
        let got = c.request("textDocument/codeAction", &format!(r#"{{"textDocument":{{"uri":"{}"}},"range":{{"start":{{"line":2,"character":{at}}},"end":{{"line":2,"character":{at}}}}},"context":{{"diagnostics":[]}}}}"#, mu));
        assert!(got.contains(&format!("\"newText\":\"{}\"", says)), "{}: {}", sql, got);
        assert!(got.contains(&format!(r#""start":{{"character":{},"line":2}}"#, at)), "{}: {}", sql, got);
    }
    for sql in ["select 'a ¦' from item", "select id -- ¦"] {
        let at = show(&mut c, &format!("{}\n", sql));
        let got = c.request("textDocument/completion", &format!(r#"{{"textDocument":{{"uri":"{}"}},"position":{{"line":2,"character":{}}}}}"#, mu, at));
        assert!(got.contains(r#""items":[]"#), "{}: {}", sql, got);
    }
    for (sql, says) in [
        ("select id from it¦em", "`person_id` integer, not null, → person.id"),
        ("select ¦i.id from item i", "table item"),
        ("select per¦son_id from item", "person_id integer"),
        ("select p.ma¦il from person p", "a `email`"),
    ] {
        let at = show(&mut c, sql);
        let got = c.request("textDocument/hover", &format!(r#"{{"textDocument":{{"uri":"{}"}},"position":{{"line":2,"character":{}}}}}"#, mu, at));
        assert!(got.contains(says), "{}: {}", sql, got);
    }
    c.request("shutdown", "null");
    c.notify("exit", "null");
    assert!(c.child.wait().unwrap().success());
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The project in `examples/dsl`, in a copy with its plugins built as its
/// README says.
#[test]
fn the_example_project() {
    let dir = folder("example");
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/dsl");
    for f in ["project.ini", "main.ppl"] {
        std::fs::copy(source.join(f), dir.join(f)).unwrap();
    }
    std::fs::create_dir(dir.join("plugins")).unwrap();
    let (regex, shell) = plugins();
    std::fs::copy(regex, dir.join("plugins/regex")).unwrap();
    std::fs::copy(shell, dir.join("plugins/shell")).unwrap();
    let built = pplc(&dir, &["-c", "."]);
    assert!(built.status.success(), "{}", text(&built.stderr));
    let r = Command::new(dir.join("log_report")).output().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(
        text(&r.stdout),
        "2026-12-17: 09:14 disk full\n2026-12-18: 10:02 no network\ndisk|network|memory\nerrors in today's log (all)\n2\n"
    );
    assert!(r.status.success(), "{}", text(&r.stderr));
}
