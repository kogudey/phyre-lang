//! `std.http` (section 19.12): reading requests, the controllers the
//! compiler finds, and a server that answers with them.
//!
//! - `tests/http/parse.ppl`: what the request reader takes and refuses;
//! - `tests/http/server.ppl`: starts itself as a server and sends requests,
//!   also for a response that is written while it is sent;
//! - `tests/http/params.ppl`: parameters filled from the query string, forms,
//!   JSON and uploaded files;
//! - `tests/http/sessions.ppl`: the store of sessions (`std.http.sessions`);
//! - `tests/http/deadline.ppl`: a request past its deadline answers 504,
//!   and the server goes on;
//! - `tests/http/errors.ppl`: mistakes in controllers, in `errors.txt`;
//! - `tests/http/fuzz.ppl`: the request reader on 20,000 changed requests,
//!   built with `--memory=check`, which stops at a fault in memory.
//!   `tools/fuzz-http.py` runs the same program for as long as asked.
//!
//! - the project in `examples/http` must build, and answer a request.
//!
//! The first five run with each memory manager and must print their `.out`
//! file, with nothing left in memory at the end.
//!
//! `std.http` is in the standard library of the compiler written in PPL
//! only, so these tests use that compiler: the one that `PPLC_TEST_BIN`
//! names, or one built from `selfhost/` when that is not set.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;

/// The memory managers (section 12.7).
const MANAGERS: [&str; 3] = ["rc", "check", "tiered"];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn data() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/http")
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
        let exe = Path::new(env!("CARGO_TARGET_TMPDIR")).join("pplc-ppl-http");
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

fn work_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("pplc-http-{}-{}", name, std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Builds a test program with a memory manager: where it is.
fn build(name: &str, memory: &str, work: &Path) -> PathBuf {
    let exe = work.join(name);
    let built = Command::new(compiler())
        .args(["build", &format!("{}.ppl", name), &format!("--memory={}", memory), "-o"])
        .arg(&exe)
        .current_dir(data())
        .output()
        .unwrap();
    assert!(built.status.success(), "{} with {}:\n{}", name, memory, text(&built.stderr));
    exe
}

/// Runs a test program with each memory manager: it must print its `.out`
/// file and leave nothing in memory.
fn same_with_each_manager(name: &str) {
    let want = std::fs::read_to_string(data().join(format!("{}.out", name))).unwrap();
    for memory in MANAGERS {
        let work = work_dir(&format!("{}-{}", name, memory));
        let exe = build(name, memory, &work);
        let out = Command::new(&exe)
            .env("PPL_LEAKCHECK", "1")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let _ = std::fs::remove_dir_all(&work);
        let err = text(&out.stderr);
        let got = text(&out.stdout);
        assert!(out.status.success(), "{} with {}: {}\n{}", name, memory, out.status, err);
        assert!(err.contains("ppl leak check: 0 live"), "{} with {}:\n{}", name, memory, err);
        assert!(got == want, "{} with {}\n--- want\n{}\n--- got\n{}", name, memory, want, got);
    }
}

#[test]
fn requests_are_read_or_refused() {
    same_with_each_manager("parse");
}

#[test]
fn a_server_answers_with_its_controllers() {
    same_with_each_manager("server");
}

#[test]
fn what_a_request_sends_fills_the_parameters() {
    same_with_each_manager("params");
}

#[test]
fn a_form_is_a_record_with_rules() {
    same_with_each_manager("forms");
}

#[test]
fn sessions_are_kept_for_each_visitor() {
    same_with_each_manager("sessions");
}

#[test]
fn requests_from_other_sites_are_refused() {
    same_with_each_manager("elsewhere");
}

#[test]
fn an_address_may_ask_so_often() {
    same_with_each_manager("rates");
}

#[test]
fn tasks_run_at_their_times() {
    same_with_each_manager("tasks");
}

#[test]
fn schedules_have_their_times() {
    let out = Command::new(compiler()).args(["test", "schedule_test.ppl"]).current_dir(data()).output().unwrap();
    assert!(out.status.success(), "{}{}", text(&out.stdout), text(&out.stderr));
}

#[test]
fn a_request_past_its_deadline_answers_504() {
    same_with_each_manager("deadline");
}

#[test]
fn mistakes_in_controllers_are_told_at_their_place() {
    let out = Command::new(compiler())
        .args(["check", "errors.ppl"])
        .current_dir(data())
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let got = text(&out.stderr);
    let want = std::fs::read_to_string(data().join("errors.txt")).unwrap();
    assert!(got == want, "--- want\n{}\n--- got\n{}", want, got);
}

/// A small generator of numbers, the same on every run.
struct Numbers(u64);

impl Numbers {
    fn next(&mut self, below: usize) -> usize {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 33) as usize) % below.max(1)
    }
}

#[test]
fn changed_requests_do_not_stop_the_reader() {
    let seeds: [&[u8]; 6] = [
        b"GET /a/b?x=1 HTTP/1.1\r\nHost: example\r\nAccept: */*\r\n\r\n",
        b"POST /in HTTP/1.1\r\nHost: h\r\nContent-Length: 5\r\n\r\nhello",
        b"POST /c HTTP/1.1\r\nHost: h\r\nTransfer-Encoding: chunked\r\n\r\n5;x=1\r\nhello\r\nA\r\n0123456789\r\n0\r\nX-Sum: 1\r\n\r\n",
        b"GET /old HTTP/1.0\r\n\r\n",
        b"OPTIONS * HTTP/1.1\r\nHost: h\r\n\r\n",
        b"PUT /caf%C3%A9 HTTP/1.1\r\nHost: h\r\nContent-Length: 0\r\n\r\n",
    ];
    let words: [&[u8]; 12] = [
        b"\r\n", b"\n", b"\r", b" ", b":", b"%", b"\x00", b"\xff", b"Content-Length: ", b"0\r\n\r\n",
        b"99999999999999999999", b"ffffffffffffffff",
    ];
    let cases = 20000;
    let mut rng = Numbers(1);
    let mut input: Vec<u8> = Vec::new();
    for _ in 0..cases {
        let mut case = seeds[rng.next(seeds.len())].to_vec();
        for _ in 0..1 + rng.next(5) {
            let at = rng.next(case.len() + 1);
            match rng.next(5) {
                0 if !case.is_empty() => {
                    let i = rng.next(case.len());
                    case[i] = rng.next(256) as u8;
                }
                1 if at < case.len() => {
                    let end = (at + 1 + rng.next(8)).min(case.len());
                    case.drain(at..end);
                }
                2 => {
                    let w = words[rng.next(words.len())];
                    case.splice(at..at, w.iter().copied());
                }
                3 => case.extend_from_slice(seeds[rng.next(seeds.len())]),
                _ => case.truncate(at),
            }
        }
        input.extend_from_slice(&((case.len() + 1) as u32).to_le_bytes());
        input.push(rng.next(256) as u8);
        input.extend_from_slice(&case);
    }
    let work = work_dir("fuzz");
    let exe = build("fuzz", "check", &work);
    let mut child = Command::new(&exe)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let writer = std::thread::spawn(move || {
        let _ = stdin.write_all(&input);
    });
    let out = child.wait_with_output().unwrap();
    writer.join().unwrap();
    let _ = std::fs::remove_dir_all(&work);
    assert!(
        out.status.success(),
        "{}\n{}\n{}",
        out.status,
        text(&out.stdout).lines().last().unwrap_or(""),
        text(&out.stderr)
    );
    assert_eq!(text(&out.stdout).lines().count(), cases);
}

#[test]
fn the_example_project() {
    let dir = work_dir("example");
    let source = root().join("examples/http");
    for f in ["project.ini", "main.ppl"] {
        std::fs::copy(source.join(f), dir.join(f)).unwrap();
    }
    std::fs::create_dir(dir.join("plugins")).unwrap();
    let plugin = Command::new(compiler())
        .args(["build", "html.ppl", "-o"])
        .arg(dir.join("plugins/html"))
        .current_dir(root().join("plugins"))
        .output()
        .unwrap();
    assert!(plugin.status.success(), "{}", text(&plugin.stderr));
    let built = Command::new(compiler()).args(["-c", "."]).current_dir(&dir).output().unwrap();
    assert!(built.status.success(), "{}", text(&built.stderr));

    // Port 0 lets the system pick one, which the server prints.
    let mut server = Command::new(dir.join("shop_server"))
        .args(["no-such.db", "0"])
        .current_dir(&dir)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut first = String::new();
    BufReader::new(server.stdout.take().unwrap()).read_line(&mut first).unwrap();
    let port: u16 = first
        .trim()
        .trim_end_matches('/')
        .rsplit(':')
        .next()
        .and_then(|p| p.parse().ok())
        .unwrap_or_else(|| panic!("no port in {:?}", first));
    let mut c = TcpStream::connect(("127.0.0.1", port)).unwrap();
    c.write_all(b"GET / HTTP/1.1\r\nHost: t\r\nConnection: close\r\n\r\n").unwrap();
    let mut got = String::new();
    c.read_to_string(&mut got).unwrap();
    let _ = server.kill();
    let _ = server.wait();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(got.starts_with("HTTP/1.1 302 Found\r\n"), "{}", got);
    assert!(got.contains("\r\nlocation: /products\r\n"), "{}", got);
}

/// The requests that `cgi.ppl` answers as a CGI program: a name, the body,
/// and the meta-variables.
const CGI_CASES: [(&str, &str, &[&str]); 13] = [
    ("home", "", &["REQUEST_METHOD=GET", "REQUEST_URI=/", "SERVER_PROTOCOL=HTTP/1.1", "HTTP_HOST=example.org", "REMOTE_ADDR=10.0.0.2", "REMOTE_PORT=51000", "SERVER_ADDR=10.0.0.1", "SERVER_PORT=443", "HTTPS=on"]),
    ("below the script", "", &["REQUEST_METHOD=GET", "SCRIPT_NAME=/cgi-bin/app.cgi", "PATH_INFO=/products/7", "QUERY_STRING=a=1&b=%20", "REQUEST_URI=/cgi-bin/app.cgi/products/7?a=1&b=%20", "SERVER_PROTOCOL=HTTP/1.0", "HTTP_USER_AGENT=test/1"]),
    ("the script itself", "", &["REQUEST_METHOD=GET", "SCRIPT_NAME=/cgi-bin/app.cgi", "SERVER_NAME=h", "SERVER_PROTOCOL=HTTP/1.1"]),
    ("put", "{\"id\":1,\"name\":\"pen\"}", &["REQUEST_METHOD=PUT", "PATH_INFO=/products/3", "CONTENT_TYPE=application/json", "CONTENT_LENGTH=21", "HTTP_HOST=h"]),
    ("head", "", &["REQUEST_METHOD=HEAD", "PATH_INFO=/products/3", "HTTP_HOST=h"]),
    ("streamed", "", &["REQUEST_METHOD=GET", "PATH_INFO=/stream", "HTTP_HOST=h"]),
    ("redirect", "", &["REQUEST_METHOD=GET", "PATH_INFO=/moved", "HTTP_HOST=h"]),
    ("no route", "", &["REQUEST_METHOD=GET", "PATH_INFO=/nothing", "HTTP_HOST=h"]),
    ("dot dot", "", &["REQUEST_METHOD=GET", "PATH_INFO=/a/../etc", "HTTP_HOST=h"]),
    ("encoded slash", "", &["REQUEST_METHOD=GET", "PATH_INFO=/a/b", "REQUEST_URI=/a%2fb", "HTTP_HOST=h"]),
    ("unknown method", "", &["REQUEST_METHOD=PROPFIND", "PATH_INFO=/", "HTTP_HOST=h"]),
    ("short body", "{\"id\"", &["REQUEST_METHOD=PUT", "PATH_INFO=/products/3", "CONTENT_TYPE=application/json", "CONTENT_LENGTH=21", "HTTP_HOST=h"]),
    ("too large", "", &["REQUEST_METHOD=PUT", "PATH_INFO=/products/3", "CONTENT_LENGTH=99999999999", "HTTP_HOST=h"]),
];

#[test]
fn a_program_answers_one_request_as_a_cgi_program() {
    let want = std::fs::read_to_string(data().join("cgi.out")).unwrap();
    let form = "--b\r\nContent-Disposition: form-data; name=\"title\"\r\n\r\nhello\r\n--b\r\nContent-Disposition: form-data; name=\"file\"; filename=\"a.txt\"\r\nContent-Type: text/plain\r\n\r\nfile text\r\n--b--\r\n";
    let form_length = format!("CONTENT_LENGTH={}", form.len());
    let form_vars = ["REQUEST_METHOD=POST", "PATH_INFO=/form", "CONTENT_TYPE=multipart/form-data; boundary=b", &form_length, "HTTP_HOST=h"];
    for memory in MANAGERS {
        let work = work_dir(&format!("cgi-{}", memory));
        let exe = build("cgi", memory, &work);
        let uploads = work.join("uploads");
        std::fs::create_dir(&uploads).unwrap();
        let mut got = String::new();
        let mut cases: Vec<(&str, &str, Vec<&str>)> = CGI_CASES.iter().map(|(n, b, v)| (*n, *b, v.to_vec())).collect();
        cases.push(("form", form, form_vars.to_vec()));
        for (name, body, vars) in cases {
            let mut cmd = Command::new(&exe);
            cmd.env_clear().env("PPL_LEAKCHECK", "1").env("TMPDIR", &uploads);
            for v in vars {
                let (k, val) = v.split_once('=').unwrap();
                cmd.env(k, val);
            }
            let mut child = cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
            child.stdin.take().unwrap().write_all(body.as_bytes()).unwrap();
            let out = child.wait_with_output().unwrap();
            let err = text(&out.stderr);
            assert!(out.status.success(), "{} with {}: {}\n{}", name, memory, out.status, err);
            assert!(err.contains("ppl leak check: 0 live"), "{} with {}:\n{}", name, memory, err);
            got.push_str(&format!("== {}\n{}", name, text(&out.stdout).replace("\r\n", "\n")));
        }
        let left = std::fs::read_dir(&uploads).unwrap().count();
        let _ = std::fs::remove_dir_all(&work);
        assert_eq!(left, 0, "temporary files were left with {}", memory);
        assert!(got == want, "with {}\n--- want\n{}\n--- got\n{}", memory, want, got);
    }
}

#[test]
fn cgi_answers_are_read_strictly() {
    same_with_each_manager("gateway");
}

#[test]
fn a_program_answers_requests_as_a_fastcgi_application() {
    same_with_each_manager("fastcgi");
}

#[test]
fn websocket_frames_are_read_strictly() {
    same_with_each_manager("websocket");
}

#[test]
fn websocket_controllers_answer_in_the_server() {
    same_with_each_manager("sockets");
}
