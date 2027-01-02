//! `pplc lsp`: the language server of section 15.8, speaking the Language
//! Server Protocol over standard input and output.
//!
//! One thread reads messages and answers requests. Checking for errors
//! runs on a second thread, a moment after the last change, so typing is
//! never held up; a request that needs the program checks it on the spot
//! when the background result is older than the text.

pub mod analysis;
pub mod features;
pub mod json;
pub mod pos;

use analysis::{analyze, unit_of, Analysis, Doc, Unit};
use json::{obj, Json};
use pos::{path_uri, uri_path, Encoding, Lines};
use crate::dsl::{Config, Hosts};
use ppl_syntax::diag::Severity;
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// How long to wait after a change before checking.
const SETTLE: Duration = Duration::from_millis(150);

/// What both threads share.
pub(crate) struct Shared {
    out: Mutex<std::io::Stdout>,
    enc: Mutex<Encoding>,
    docs: Mutex<HashMap<PathBuf, Doc>>,
    /// The newest analysis of each unit.
    cache: Mutex<HashMap<Unit, Arc<Analysis>>>,
    /// The files each unit last sent messages for, so fixed ones are cleared.
    published: Mutex<HashMap<Unit, HashSet<String>>>,
    /// The DSL plugins.
    hosts: Hosts,
}

impl Shared {
    fn send(&self, msg: &Json) {
        let body = msg.text();
        let mut out = self.out.lock().unwrap();
        let _ = write!(out, "Content-Length: {}\r\n\r\n{}", body.len(), body);
        let _ = out.flush();
    }

    fn notify(&self, method: &str, params: Json) {
        self.send(&obj! { "jsonrpc" => "2.0", "method" => method, "params" => params });
    }

    fn enc(&self) -> Encoding {
        *self.enc.lock().unwrap()
    }

    fn unit_for(&self, path: &Path) -> (Unit, Option<String>) {
        let cache = self.cache.lock().unwrap();
        let known: Vec<Unit> = cache.keys().cloned().collect();
        unit_of(path, &known, |u| {
            cache.get(u).map(|a| a.keys()).unwrap_or_default()
        })
    }

    /// Checks a unit now and keeps the result.
    fn check(&self, unit: &Unit) -> Arc<Analysis> {
        let docs = self.docs.lock().unwrap().clone();
        let a = Arc::new(analyze(unit, &docs, &self.hosts));
        self.cache.lock().unwrap().insert(unit.clone(), a.clone());
        a
    }

    /// The analysis of the unit holding a file, checked again if the
    /// file changed since.
    fn analysis_for(&self, key: &Path) -> Arc<Analysis> {
        let (unit, _) = self.unit_for(key);
        let cached = self.cache.lock().unwrap().get(&unit).cloned();
        if let Some(a) = cached {
            let docs = self.docs.lock().unwrap();
            let fresh = a.keys().iter().all(|k| a.fresh_for(k, &docs));
            if fresh && !a.keys().is_empty() {
                return a;
            }
        }
        self.check(&unit)
    }

    /// Sends the messages of an analysis, clearing files that had some
    /// before and have none now.
    fn publish(&self, a: &Analysis, ini_error: Option<&str>) {
        let enc = self.enc();
        let mut by_uri: HashMap<String, Vec<Json>> = HashMap::new();
        let docs = self.docs.lock().unwrap().clone();
        if let Some(l) = &a.loaded {
            for d in &a.diags {
                let Some(path) = l.paths.get(d.span.file.0 as usize) else {
                    continue;
                };
                let text = &l.map.get(d.span.file).text;
                let lines = Lines::new(text);
                let mut message = d.message.clone();
                for n in &d.notes {
                    message.push('\n');
                    message.push_str(n);
                }
                let severity = match d.severity {
                    Severity::Error => 1,
                    Severity::Warning => 2,
                };
                by_uri.entry(uri_of(path, &docs)).or_default().push(obj! {
                    "range" => lines.range(d.span.lo as usize, d.span.hi as usize, enc),
                    "severity" => severity,
                    "source" => "pplc",
                    "message" => message,
                });
            }
        }
        // Errors with no place go on the first line of the open files of the unit.
        let mut placeless: Vec<String> = a.errors.clone();
        placeless.extend(ini_error.map(String::from));
        if !placeless.is_empty() {
            let keys = a.keys();
            for (k, d) in &docs {
                let mine = keys.contains(k)
                    || a.unit.start.as_deref().map(analysis_key) == Some(k.clone())
                    || k.starts_with(&a.unit.root) && a.unit.scope == project::Scope::Project;
                if !mine {
                    continue;
                }
                for e in &placeless {
                    by_uri.entry(d.uri.clone()).or_default().push(obj! {
                        "range" => pos::range_json((0, 0), (0, 0)),
                        "severity" => 1,
                        "source" => "pplc",
                        "message" => e.as_str(),
                    });
                }
            }
        }
        let now: HashSet<String> = by_uri.keys().cloned().collect();
        let before = self
            .published
            .lock()
            .unwrap()
            .insert(a.unit.clone(), now.clone())
            .unwrap_or_default();
        for uri in before.difference(&now) {
            self.notify(
                "textDocument/publishDiagnostics",
                obj! { "uri" => uri.as_str(), "diagnostics" => Vec::<Json>::new() },
            );
        }
        let mut uris: Vec<_> = by_uri.into_iter().collect();
        uris.sort_by(|x, y| x.0.cmp(&y.0));
        for (uri, diags) in uris {
            let version = docs
                .values()
                .find(|d| d.uri == uri)
                .map(|d| Json::from(d.version))
                .unwrap_or(Json::Null);
            self.notify(
                "textDocument/publishDiagnostics",
                obj! { "uri" => uri, "version" => version, "diagnostics" => diags },
            );
        }
        // Open files of this unit with nothing to say are cleared too, in
        // case another unit had sent them messages.
        for k in a.keys() {
            if let Some(d) = docs.get(&k) {
                if !now.contains(&d.uri) && !before.contains(&d.uri) {
                    self.notify(
                        "textDocument/publishDiagnostics",
                        obj! { "uri" => d.uri.as_str(), "diagnostics" => Vec::<Json>::new() },
                    );
                }
            }
        }
    }

    fn clear(&self, unit: &Unit) {
        let before = self
            .published
            .lock()
            .unwrap()
            .remove(unit)
            .unwrap_or_default();
        for uri in before {
            self.notify(
                "textDocument/publishDiagnostics",
                obj! { "uri" => uri, "diagnostics" => Vec::<Json>::new() },
            );
        }
    }
}

use crate::project;

fn analysis_key(p: &Path) -> PathBuf {
    project::file_key(p)
}

/// The URI the editor uses for a file, or one made from its path.
pub(crate) fn uri_of(path: &Path, docs: &HashMap<PathBuf, Doc>) -> String {
    let key = project::file_key(path);
    match docs.get(&key) {
        Some(d) => d.uri.clone(),
        None => path_uri(&std::path::absolute(&key).unwrap_or(key)),
    }
}

/// The longest message taken; a longer one can only be a broken length.
const MAX_MESSAGE: u64 = 1 << 30;

/// Reads one message; `None` at the end of the input.
fn read_message(input: &mut impl BufRead) -> Option<Result<Json, String>> {
    let mut length = None;
    loop {
        let mut line = String::new();
        if input.read_line(&mut line).ok()? == 0 {
            return None;
        }
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            if k.eq_ignore_ascii_case("content-length") {
                length = v.trim().parse::<u64>().ok();
            }
        }
    }
    let Some(n) = length else {
        return Some(Err("a message without Content-Length".into()));
    };
    if n > MAX_MESSAGE {
        // Nothing after this can be told apart any more.
        eprintln!("pplc lsp: a message of {} bytes is too long", n);
        return None;
    }
    // Grows with what arrives, so a wrong length takes no memory.
    let mut body = vec![];
    input.take(n).read_to_end(&mut body).ok()?;
    if (body.len() as u64) < n {
        return None;
    }
    let text = String::from_utf8_lossy(&body);
    Some(json::parse(&text))
}

/// What the main thread tells the checking thread.
enum Work {
    Check(Unit, Option<String>),
    Stop,
}

fn checker(shared: Arc<Shared>, rx: Receiver<Work>) {
    let mut pending: Vec<(Unit, Option<String>)> = vec![];
    loop {
        let msg = if pending.is_empty() {
            rx.recv().map_err(|_| RecvTimeoutError::Disconnected)
        } else {
            rx.recv_timeout(SETTLE)
        };
        match msg {
            Ok(Work::Check(u, e)) => {
                pending.retain(|(p, _)| p != &u);
                pending.push((u, e));
            }
            Ok(Work::Stop) | Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) => {
                for (u, e) in std::mem::take(&mut pending) {
                    let a = shared.check(&u);
                    shared.publish(&a, e.as_deref());
                }
            }
        }
    }
}

struct Server {
    shared: Arc<Shared>,
    work: Sender<Work>,
    shut_down: bool,
}

const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;
const NOT_INITIALIZED: i64 = -32002;
const INVALID_REQUEST: i64 = -32600;

impl Server {
    fn reply(&self, id: &Json, result: Json) {
        self.shared
            .send(&obj! { "jsonrpc" => "2.0", "id" => id.clone(), "result" => result });
    }

    fn fail(&self, id: &Json, code: i64, message: &str) {
        self.shared.send(&obj! {
            "jsonrpc" => "2.0",
            "id" => id.clone(),
            "error" => obj! { "code" => code, "message" => message },
        });
    }

    fn initialize(&self, params: &Json) -> Json {
        let offered = params.at("capabilities.general.positionEncodings").arr();
        let enc = if offered.iter().any(|e| e.str() == Some("utf-8")) {
            Encoding::Utf8
        } else {
            Encoding::Utf16
        };
        *self.shared.enc.lock().unwrap() = enc;
        obj! {
            "capabilities" => obj! {
                "positionEncoding" => enc.name(),
                "textDocumentSync" => obj! {
                    "openClose" => true,
                    "change" => 1,
                    "save" => obj! { "includeText" => false },
                },
                "hoverProvider" => true,
                "definitionProvider" => true,
                "referencesProvider" => true,
                "documentHighlightProvider" => true,
                "renameProvider" => obj! { "prepareProvider" => true },
                "completionProvider" => obj! { "triggerCharacters" => vec![Json::from(".")] },
                "documentSymbolProvider" => true,
                "documentFormattingProvider" => true,
            },
            "serverInfo" => obj! { "name" => "pplc", "version" => env!("CARGO_PKG_VERSION") },
        }
    }

    /// Queues a check of the unit holding a file.
    fn changed(&self, key: &Path) {
        let (unit, err) = self.shared.unit_for(key);
        let _ = self.work.send(Work::Check(unit, err));
    }

    /// A document's URI and its key. An open one keeps the key it was
    /// opened with, whatever happens to the file meanwhile.
    fn doc_key(&self, params: &Json) -> Option<(String, PathBuf)> {
        let uri = params.at("textDocument.uri").str()?;
        let docs = self.shared.docs.lock().unwrap();
        if let Some((k, _)) = docs.iter().find(|(_, d)| d.uri == uri) {
            return Some((uri.to_string(), k.clone()));
        }
        let path = uri_path(uri)?;
        Some((uri.to_string(), project::file_key(&path)))
    }

    fn notification(&mut self, method: &str, params: &Json) {
        match method {
            "textDocument/didOpen" => {
                let Some((uri, key)) = self.doc_key(params) else {
                    return;
                };
                let doc = Doc {
                    uri,
                    text: params
                        .at("textDocument.text")
                        .str()
                        .unwrap_or("")
                        .to_string(),
                    version: params.at("textDocument.version").int().unwrap_or(0),
                };
                self.shared.docs.lock().unwrap().insert(key.clone(), doc);
                self.changed(&key);
            }
            "textDocument/didChange" => {
                let Some((_, key)) = self.doc_key(params) else {
                    return;
                };
                // Whole-text changes; a ranged one is applied in case a
                // client sends it anyway.
                let mut docs = self.shared.docs.lock().unwrap();
                let Some(doc) = docs.get_mut(&key) else {
                    return;
                };
                let enc = self.shared.enc();
                for ch in params.get("contentChanges").arr() {
                    let new = ch.get("text").str().unwrap_or("");
                    match ch.get("range") {
                        Json::Null => doc.text = new.to_string(),
                        r => {
                            let lines = Lines::new(&doc.text);
                            let at = |p: &Json| {
                                lines.offset(
                                    p.get("line").int().unwrap_or(0) as u32,
                                    p.get("character").int().unwrap_or(0) as u32,
                                    enc,
                                )
                            };
                            let (lo, hi) = (at(r.get("start")), at(r.get("end")));
                            let (lo, hi) = (lo.min(hi), hi.max(lo));
                            doc.text.replace_range(lo..hi, new);
                        }
                    }
                }
                if let Some(v) = params.at("textDocument.version").int() {
                    doc.version = v;
                }
                drop(docs);
                self.changed(&key);
            }
            "textDocument/didSave" => {
                if let Some((_, key)) = self.doc_key(params) {
                    self.changed(&key);
                }
            }
            "textDocument/didClose" => {
                let Some((_, key)) = self.doc_key(params) else {
                    return;
                };
                self.shared.docs.lock().unwrap().remove(&key);
                let (unit, err) = self.shared.unit_for(&key);
                let still_open = {
                    let docs = self.shared.docs.lock().unwrap();
                    let cache = self.shared.cache.lock().unwrap();
                    let keys = cache.get(&unit).map(|a| a.keys()).unwrap_or_default();
                    keys.iter().any(|k| docs.contains_key(k))
                };
                if unit.scope == project::Scope::Project || still_open {
                    let _ = self.work.send(Work::Check(unit, err));
                } else {
                    // A start file nobody has open any more: forget it.
                    self.shared.cache.lock().unwrap().remove(&unit);
                    self.shared.clear(&unit);
                }
            }
            _ => {}
        }
    }

    /// Answers a request; `Err` is an error code and message.
    fn request(&mut self, method: &str, params: &Json) -> Result<Json, (i64, String)> {
        match method {
            "shutdown" => {
                self.shut_down = true;
                Ok(Json::Null)
            }
            "textDocument/hover" => features::hover(&self.shared, params),
            "textDocument/definition" => features::definition(&self.shared, params),
            "textDocument/references" => features::references(&self.shared, params),
            "textDocument/documentHighlight" => features::highlight(&self.shared, params),
            "textDocument/prepareRename" => features::prepare_rename(&self.shared, params),
            "textDocument/rename" => features::rename(&self.shared, params),
            "textDocument/completion" => features::completion(&self.shared, params),
            "textDocument/documentSymbol" => features::document_symbols(&self.shared, params),
            "textDocument/formatting" => features::formatting(&self.shared, params),
            _ => Err((
                METHOD_NOT_FOUND,
                format!("pplc lsp does not handle `{}`", method),
            )),
        }
    }
}

/// `pplc lsp`: serves one editor until it says `exit` or closes the input.
pub fn main(args: &[String], config: Config) -> ExitCode {
    if args.iter().any(|a| a != "--stdio") {
        eprintln!("usage: pplc lsp [--stdio]");
        return ExitCode::from(2);
    }
    let shared = Arc::new(Shared {
        out: Mutex::new(std::io::stdout()),
        enc: Mutex::new(Encoding::Utf16),
        docs: Mutex::new(HashMap::new()),
        cache: Mutex::new(HashMap::new()),
        published: Mutex::new(HashMap::new()),
        hosts: Hosts::new(config),
    });
    let (tx, rx) = channel();
    let worker = {
        let shared = shared.clone();
        std::thread::Builder::new()
            .stack_size(crate::project::STACK)
            .spawn(move || checker(shared, rx))
            .expect("a thread for the checker")
    };
    let mut server = Server {
        shared: shared.clone(),
        work: tx,
        shut_down: false,
    };
    let mut input = BufReader::new(std::io::stdin().lock());
    let mut initialized = false;
    let code = loop {
        let msg = match read_message(&mut input) {
            None => break 1,
            Some(Err(e)) => {
                shared.send(&obj! {
                    "jsonrpc" => "2.0",
                    "id" => Json::Null,
                    "error" => obj! { "code" => -32700, "message" => e },
                });
                continue;
            }
            Some(Ok(m)) => m,
        };
        let method = msg.get("method").str().unwrap_or("").to_string();
        let params = msg.get("params");
        let id = msg.get("id");
        if method == "exit" {
            break if server.shut_down { 0 } else { 1 };
        }
        if id.is_null() {
            if initialized && !server.shut_down {
                server.notification(&method, params);
            }
            continue;
        }
        if method == "initialize" {
            let r = server.initialize(params);
            initialized = true;
            server.reply(id, r);
            continue;
        }
        if !initialized {
            server.fail(id, NOT_INITIALIZED, "the server is not initialized yet");
            continue;
        }
        if server.shut_down {
            server.fail(id, INVALID_REQUEST, "the server is shut down");
            continue;
        }
        let answer = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            server.request(&method, params)
        }));
        match answer {
            Ok(Ok(r)) => server.reply(id, r),
            Ok(Err((code, m))) => server.fail(id, code, &m),
            Err(_) => server.fail(id, INVALID_PARAMS, "the server failed on this request"),
        }
    };
    let _ = server.work.send(Work::Stop);
    let _ = worker.join();
    shared.hosts.finish();
    ExitCode::from(code)
}
