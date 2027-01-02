//! An editor for the tests of `pplc lsp`.
#![allow(dead_code)]

use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::time::{Duration, Instant};

pub struct Client {
    pub child: Child,
    pub input: ChildStdin,
    output: std::sync::mpsc::Receiver<String>,
    next: u32,
    /// Notifications seen while waiting for answers.
    seen: Vec<String>,
}

fn read_one(out: &mut BufReader<ChildStdout>) -> Option<String> {
    let mut len = 0;
    loop {
        let mut line = String::new();
        if out.read_line(&mut line).ok()? == 0 {
            return None;
        }
        let line = line.trim();
        if line.is_empty() {
            break;
        }
        if let Some(v) = line.strip_prefix("Content-Length:") {
            len = v.trim().parse().ok()?;
        }
    }
    let mut body = vec![0; len];
    out.read_exact(&mut body).ok()?;
    String::from_utf8(body).ok()
}

impl Client {
    pub fn start() -> Client {
        Client::start_with(&[])
    }

    /// Starts the server with arguments after `lsp`.
    pub fn start_with(args: &[&str]) -> Client {
        Client::spawn(Command::new(super::pplc_bin()).arg("lsp").args(args))
    }

    /// Starts it with the user's configuration in `config`.
    pub fn start_in(config: &Path) -> Client {
        Client::spawn(Command::new(super::pplc_bin()).arg("lsp").env("XDG_CONFIG_HOME", config))
    }

    fn spawn(command: &mut Command) -> Client {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("pplc lsp starts");
        let input = child.stdin.take().unwrap();
        let mut out = BufReader::new(child.stdout.take().unwrap());
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            while let Some(m) = read_one(&mut out) {
                if tx.send(m).is_err() {
                    break;
                }
            }
        });
        Client {
            child,
            input,
            output: rx,
            next: 0,
            seen: vec![],
        }
    }

    pub fn send(&mut self, body: &str) {
        write!(self.input, "Content-Length: {}\r\n\r\n{}", body.len(), body).unwrap();
        self.input.flush().unwrap();
    }

    pub fn notify(&mut self, method: &str, params: &str) {
        self.send(&format!(
            r#"{{"jsonrpc":"2.0","method":"{}","params":{}}}"#,
            method, params
        ));
    }

    pub fn request(&mut self, method: &str, params: &str) -> String {
        self.next += 1;
        let id = self.next;
        self.send(&format!(
            r#"{{"jsonrpc":"2.0","id":{},"method":"{}","params":{}}}"#,
            id, method, params
        ));
        let want = format!(r#""id":{},"#, id);
        loop {
            let m = self
                .output
                .recv_timeout(Duration::from_secs(30))
                .expect("an answer");
            if m.contains(&want) && !m.contains(r#""method""#) {
                return m;
            }
            self.seen.push(m);
        }
    }

    /// Waits for a message that has `part`.
    pub fn message(&mut self, part: &str) -> String {
        let end = Instant::now() + Duration::from_secs(30);
        loop {
            if let Some(i) = self.seen.iter().position(|m| m.contains(part)) {
                return self.seen.remove(i);
            }
            let left = end.saturating_duration_since(Instant::now());
            let m = self.output.recv_timeout(left).expect("the message arrives");
            self.seen.push(m);
        }
    }

    /// Forgets the notifications that came until now.
    pub fn forget(&mut self) {
        self.seen.clear();
    }

    /// Whether a message with `part` came, without waiting for more.
    pub fn has(&self, part: &str) -> bool {
        self.seen.iter().any(|m| m.contains(part))
    }

    /// Waits for messages about `uri` until one passes `ok`.
    pub fn diagnostics(&mut self, uri: &str, ok: impl Fn(&str) -> bool) -> String {
        let end = Instant::now() + Duration::from_secs(30);
        let tag = format!(r#""uri":"{}""#, uri);
        loop {
            if let Some(i) = self
                .seen
                .iter()
                .rposition(|m| m.contains("publishDiagnostics") && m.contains(&tag) && ok(m))
            {
                return self.seen.remove(i);
            }
            let left = end.saturating_duration_since(Instant::now());
            let m = self.output.recv_timeout(left).expect("diagnostics arrive");
            self.seen.push(m);
        }
    }
}

pub fn json_str(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

pub fn uri(p: &Path) -> String {
    format!("file://{}", p.display())
}

/// The line and character (UTF-16) where `needle` starts, plus `delta`.
pub fn pos(text: &str, needle: &str, delta: usize) -> String {
    let i = text.find(needle).expect("needle in text") + delta;
    let line = text[..i].matches('\n').count();
    let start = text[..i].rfind('\n').map(|n| n + 1).unwrap_or(0);
    let ch: usize = text[start..i].encode_utf16().count();
    format!(r#"{{"line":{},"character":{}}}"#, line, ch)
}

pub fn workdir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("pplc-lsp-{}-{}", name, std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.canonicalize().unwrap()
}
