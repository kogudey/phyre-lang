//! DSL plugins (sections 14.4 and 14.7 to 14.11): which ones a program
//! uses, the sessions with them, and the code they return for its blocks.
//!
//! A plugin is a program of its own. The compiler writes one JSON object on
//! a line to it and reads one back. This compiler asks for blocks in value
//! position; a plugin that makes members or files cannot do that here yet.

use crate::lsp::json::{self, obj, Json};
use ppl_syntax::diag::Diagnostic;
use ppl_syntax::made::{place_in, Answer, Block};
use ppl_syntax::span::Span;
use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

/// The protocol version this compiler speaks.
const PROTOCOL: i64 = 1;

/// The longest answer taken. A line that goes on after it can only be a
/// broken plugin.
const MAX_LINE: u64 = 64 << 20;

/// How long a plugin may take to end after `bye`.
const BYE: Duration = Duration::from_secs(5);

/// How often a plugin may fail in one build.
const MAX_FAILURES: u32 = 2;

/// How many answers the language server keeps; every change inside a block
/// makes a new one.
const MAX_KEPT: usize = 1000;

/// What the command line and `project.ini` say about plugins.
#[derive(Clone, PartialEq, Debug)]
pub struct Config {
    /// The program of each DSL.
    plugins: BTreeMap<String, PathBuf>,
    /// The settings of each DSL, for its plugin.
    settings: BTreeMap<String, BTreeMap<String, String>>,
    /// `--dsl-time`: how long one answer may take.
    time: Duration,
    /// `--verbose`: show what plugins write to their standard error.
    verbose: bool,
    /// Whether the command line gave any of this.
    pub given: bool,
}

impl Default for Config {
    fn default() -> Config {
        Config {
            plugins: BTreeMap::new(),
            settings: BTreeMap::new(),
            time: Duration::from_secs(30),
            verbose: false,
            given: false,
        }
    }
}

/// A name of a DSL or a mode: lowercase letters, digits and `_`, with a
/// letter first (section 14.1).
fn is_name(s: &str) -> bool {
    s.starts_with(|c: char| c.is_ascii_lowercase())
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

fn check_name(name: &str) -> Result<(), String> {
    if name == "txt" {
        return Err("the `txt` DSL is part of the compiler and takes no plugin".into());
    }
    if ["project", "build", "dsl", "dependencies"].contains(&name) {
        return Err(format!(
            "`{0}` cannot be the name of a DSL, because `[{0}]` in project.ini is for the compiler",
            name
        ));
    }
    if !is_name(name) {
        return Err(format!(
            "`{}` cannot be the name of a DSL; a name has lowercase letters, digits and `_`, and starts with a letter",
            name
        ));
    }
    Ok(())
}

impl Config {
    /// Takes the plugin options out of the command line; the rest of the
    /// arguments. After the file of `pplc run` they are the program's own.
    pub fn take(args: &[String]) -> Result<(Config, Vec<String>), String> {
        let mut c = Config::default();
        let mut rest: Vec<String> = vec![];
        let mut i = 0;
        while i < args.len() {
            let a = args[i].as_str();
            if rest.len() >= 2 && rest[0] == "run" {
                rest.extend_from_slice(&args[i..]);
                break;
            }
            let value = args.get(i + 1);
            i += 1;
            if let Some(name) = a.strip_prefix("-dsl:") {
                check_name(name)?;
                let Some(v) = value.filter(|v| !v.is_empty()) else {
                    return Err(format!("`{}` needs the path of the plugin", a));
                };
                c.plugins.insert(name.to_string(), PathBuf::from(v));
                i += 1;
            } else if a == "--dsl-set" {
                let Some(v) = value else {
                    return Err(format!("`{}` needs a setting, as in `sql.dialect=mysql`", a));
                };
                let parts = v
                    .split_once('=')
                    .and_then(|(k, v)| Some((k.split_once('.')?, v)));
                let Some(((name, key), v)) = parts.filter(|((_, key), _)| !key.is_empty()) else {
                    return Err(format!(
                        "`{}` needs a setting, as in `sql.dialect=mysql`, not `{}`",
                        a, v
                    ));
                };
                check_name(name)?;
                c.set(name, key, v);
                i += 1;
            } else if a == "--dsl-time" {
                let seconds = value
                    .and_then(|v| v.parse::<f64>().ok())
                    .filter(|&s| s > 0.0)
                    .and_then(|s| Duration::try_from_secs_f64(s).ok());
                match (seconds, value) {
                    (Some(s), _) => c.time = s,
                    (None, Some(v)) => {
                        return Err(format!("`{}` needs a number of seconds, not `{}`", a, v))
                    }
                    (None, None) => return Err(format!("`{}` needs a number of seconds", a)),
                }
                i += 1;
            } else if a == "--verbose" {
                c.verbose = true;
            } else {
                rest.push(a.to_string());
                continue;
            }
            c.given = true;
        }
        Ok((c, rest))
    }

    fn set(&mut self, name: &str, key: &str, value: &str) {
        self.settings
            .entry(name.to_string())
            .or_default()
            .insert(key.to_string(), value.to_string());
    }

    /// Adds a line of `[dsl]` in the `project.ini` of the project in
    /// `root`.
    pub fn ini_line(&mut self, root: &Path, key: &str, value: &str) -> Result<(), String> {
        check_name(key)?;
        if value.is_empty() {
            return Err(format!("`{}` needs the path of the plugin", key));
        }
        self.plugins.insert(key.to_string(), root.join(value));
        Ok(())
    }

    /// Adds a line of the section `[name]`, a setting for the plugin `name`.
    pub fn setting_line(&mut self, name: &str, key: &str, value: &str) -> Result<(), String> {
        check_name(name)?;
        match key {
            "" => Err("a setting needs a name before its `=`".into()),
            "generate" => Err(format!(
                "`{}` in section `[{}]`: plugins that make source files are not supported by this compiler yet",
                key, name
            )),
            _ => {
                self.set(name, key, value);
                Ok(())
            }
        }
    }

    /// This configuration over the one of a project: what the command line
    /// says wins.
    pub fn over(&self, ini: &Config) -> Config {
        let mut out = self.clone();
        for (name, path) in &ini.plugins {
            out.plugins.entry(name.clone()).or_insert(path.clone());
        }
        for (name, settings) in &ini.settings {
            for (k, v) in settings {
                out.settings
                    .entry(name.clone())
                    .or_default()
                    .entry(k.clone())
                    .or_insert(v.clone());
            }
        }
        out
    }
}

/// What a plugin said it supports.
struct Hello {
    modes: Vec<Mode>,
    positions: Vec<String>,
    /// It reads files, so an answer is not kept for the next time.
    inputs: bool,
}

struct Mode {
    name: String,
    ty: Option<String>,
    combine: bool,
}

/// Why there is no answer.
enum Failure {
    /// The plugin cannot be used at all.
    Never(String),
    /// It stopped, hung or answered wrongly; a new session may do better.
    Broken(String),
}

/// A running plugin.
struct Session {
    child: Child,
    /// To its standard input, through a thread, so that a plugin that does
    /// not read cannot hold up the compiler.
    write: Option<Sender<String>>,
    read: Receiver<Result<String, String>>,
    next_id: i64,
}

impl Session {
    fn start(name: &str, path: &Path, verbose: bool) -> Result<Session, Failure> {
        let cannot = |why: &str| {
            Failure::Never(format!(
                "cannot start the plugin `{}`, {}: {}",
                name,
                path.display(),
                why
            ))
        };
        if !path.is_file() {
            return Err(cannot("there is no such file"));
        }
        // With a `/` in it, or the shell's search path would be used.
        let full = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
        let mut child = Command::new(full)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(if verbose {
                Stdio::inherit()
            } else {
                Stdio::null()
            })
            .spawn()
            .map_err(|e| cannot(&e.to_string()))?;
        let mut input = child.stdin.take().expect("it is piped");
        let output = child.stdout.take().expect("it is piped");
        let (write, lines) = channel::<String>();
        std::thread::spawn(move || {
            for l in lines {
                if input.write_all(l.as_bytes()).and_then(|_| input.flush()).is_err() {
                    break;
                }
            }
        });
        let (found, read) = channel();
        std::thread::spawn(move || {
            let mut output = BufReader::new(output);
            loop {
                let mut line = vec![];
                let got = match (&mut output).take(MAX_LINE).read_until(b'\n', &mut line) {
                    Ok(0) | Err(_) => return,
                    Ok(_) if line.last() != Some(&b'\n') && line.len() as u64 == MAX_LINE => {
                        Err("sent an answer that is too long".to_string())
                    }
                    Ok(_) => String::from_utf8(line)
                        .map_err(|_| "sent a line that is not UTF-8".to_string()),
                };
                let last = got.is_err();
                if found.send(got).is_err() || last {
                    return;
                }
            }
        });
        Ok(Session {
            child,
            write: Some(write),
            read,
            next_id: 1,
        })
    }

    /// Sends a request and reads the answer to it; why there is none, as a
    /// sentence that starts after the plugin's name.
    fn ask(&mut self, kind: &str, mut request: Json, time: Duration) -> Result<Json, String> {
        let id = self.next_id;
        self.next_id += 1;
        if let Json::Obj(m) = &mut request {
            m.insert("id".into(), Json::from(id));
            m.insert("type".into(), Json::from(kind));
        }
        if let Some(w) = &self.write {
            let _ = w.send(request.text() + "\n");
        }
        let line = match self.read.recv_timeout(time) {
            Ok(l) => l?,
            Err(RecvTimeoutError::Timeout) => {
                return Err(format!("gave no answer in {} seconds", time.as_secs_f64()))
            }
            Err(RecvTimeoutError::Disconnected) => {
                return Err("stopped without an answer".into())
            }
        };
        let answer = match json::parse(line.trim()) {
            Ok(a @ Json::Obj(_)) => a,
            _ => return Err("sent a line that is not a JSON object".into()),
        };
        if answer.get("id").int() != Some(id) {
            return Err(format!("sent an answer without the `id` {}", id));
        }
        Ok(answer)
    }

    /// Asks the plugin to end.
    fn bye(&mut self) {
        if let Some(w) = self.write.take() {
            let request = obj! { "id" => self.next_id, "type" => "bye" };
            let _ = w.send(request.text() + "\n");
        }
    }

    /// Waits for the plugin to end, until `limit` at the longest.
    fn wait(&mut self, limit: Instant) {
        while Instant::now() < limit {
            if !matches!(self.child.try_wait(), Ok(None)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        self.stop();
    }

    fn stop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// A plugin in this build.
#[derive(Default)]
struct State {
    session: Option<Session>,
    hello: Option<Hello>,
    failures: u32,
    /// It will not be asked again in this build.
    over: bool,
    /// When the plugin's file was changed last, and its size.
    stamp: Option<(SystemTime, u64)>,
}

/// What came of a block: the code, if there is any, and the messages.
pub type Outcome = (Option<Answer>, Vec<Diagnostic>);

/// The plugins of a project while it is built or open in an editor.
pub struct Host {
    pub config: Config,
    /// The project folder.
    root: PathBuf,
    pub editor: bool,
    states: HashMap<String, State>,
    /// The outcome for each block, by its DSL, modes and text, for the
    /// language server.
    kept: HashMap<(String, String, String), Outcome>,
}

impl Host {
    pub fn new(config: Config, root: &Path, editor: bool) -> Host {
        let full = std::path::absolute(root).unwrap_or_else(|_| root.to_path_buf());
        Host {
            config,
            root: full.canonicalize().unwrap_or(full),
            editor,
            states: HashMap::new(),
            kept: HashMap::new(),
        }
    }

    /// Whether there is a plugin for the DSL.
    pub fn knows(&self, name: &str) -> bool {
        self.config.plugins.contains_key(name)
    }

    /// Starts a build: a plugin that failed in the last one gets another
    /// chance, and one whose file changed is started anew.
    pub fn begin(&mut self) {
        if self.kept.len() > MAX_KEPT {
            self.kept.clear();
        }
        for (name, s) in &mut self.states {
            s.failures = 0;
            s.over = false;
            let now = self.config.plugins.get(name).and_then(|p| stamp(p));
            if s.stamp != now {
                end(s.session.take());
                s.hello = None;
                self.kept.retain(|(n, _, _), _| n != name);
            }
        }
    }

    /// Ends every session.
    pub fn finish(&mut self) {
        let mut sessions: Vec<Session> = self
            .states
            .values_mut()
            .filter_map(|s| s.session.take())
            .collect();
        for s in &mut sessions {
            s.bye();
        }
        let limit = Instant::now() + BYE;
        for s in &mut sessions {
            s.wait(limit);
        }
    }

    /// Asks the plugin for the code of a block. `file` is the block's file
    /// and `at` the line and column of its text there.
    pub fn expand(&mut self, block: &Block, file: &Path, at: (usize, usize)) -> Outcome {
        if block.token.modes.iter().any(|m| m == "src") {
            // The text is a file's, so a message has no place in the block
            // other than the block itself (section 14.1).
            return match self.from_src(block, file) {
                Ok(made) => {
                    let (answer, mut diags) = self.expand(&made, file, at);
                    for d in &mut diags {
                        d.span = block.span;
                    }
                    (answer, diags)
                }
                Err(e) => (None, vec![Diagnostic::error(block.span, e)]),
            };
        }
        let d = &block.token;
        let modes = d.modes.join(":");
        let key = (d.name.clone(), modes.clone(), d.text.clone());
        if let Some((answer, diags)) = self.kept.get(&key) {
            // The text is the same, but perhaps somewhere else.
            let moved = |s: Span| Span {
                file: block.span.file,
                lo: block.span.lo + s.lo,
                hi: block.span.lo + s.hi,
            };
            let mut diags = diags.clone();
            for d in &mut diags {
                d.span = moved(d.span);
            }
            return (answer.clone(), diags);
        }
        let mut s = self.states.remove(&d.name).unwrap_or_default();
        let out = self.expand_with(&mut s, block, modes, file, at);
        let keep = self.editor && out.2 && s.hello.as_ref().is_some_and(|h| !h.inputs);
        self.states.insert(d.name.clone(), s);
        if keep {
            let mut diags = out.1.clone();
            for d in &mut diags {
                d.span.lo -= block.span.lo;
                d.span.hi -= block.span.lo;
            }
            self.kept.insert(key, (out.0.clone(), diags));
        }
        (out.0, out.1)
    }

    /// A block with `src` as the plugin sees it: the file's text in place of
    /// the path, and its other modes (section 14.1).
    fn from_src(&self, block: &Block, file: &Path) -> Result<Block, String> {
        let p = block.token.text.trim();
        if p.is_empty() || p.chars().any(char::is_whitespace) {
            return Err("a block with `src` holds only the path of a file, with no other text (section 14.1)".into());
        }
        let (bytes, _) = ppl_sema::read_in_project(file, p, ppl_sema::EMBED_LIMIT, "`src`", false, &self.root)?;
        if let Some(at) = ppl_sema::bad_utf8(&bytes) {
            return Err(format!("`{}` is not UTF-8 text: the byte at offset {} is not valid (section 14.1)", p, at));
        }
        let mut made = block.clone();
        made.token.text = String::from_utf8(bytes).unwrap_or_default();
        made.token.modes.retain(|m| m != "src");
        Ok(made)
    }

    /// The outcome, and whether it is the plugin's answer to the block.
    fn expand_with(
        &mut self,
        s: &mut State,
        block: &Block,
        modes: String,
        file: &Path,
        at: (usize, usize),
    ) -> (Option<Answer>, Vec<Diagnostic>, bool) {
        let name = &block.token.name;
        if s.over {
            // Said at the block where it failed for the last time.
            return (None, vec![], false);
        }
        let wrong = |text: String| (None, vec![Diagnostic::error(block.span, text)], false);
        if let Err(f) = self.greet(s, name) {
            return wrong(self.failed(s, name, f));
        }
        let hello = s.hello.as_ref().expect("it has answered");
        let mode_type = match mode_type(hello, block) {
            Ok(t) => t,
            Err(e) => return wrong(e),
        };
        let shown = file
            .canonicalize()
            .ok()
            .and_then(|f| f.strip_prefix(&self.root).map(Path::to_path_buf).ok())
            .unwrap_or_else(|| file.to_path_buf());
        let request = obj! {
            "file" => shown.display().to_string(),
            "line" => at.0 as i64,
            "column" => at.1 as i64,
            "mode" => modes,
            "position" => "value",
            "target" => Json::Null,
            "class" => Json::Null,
            "tokens" => false,
            "text" => block.token.text.as_str(),
        };
        let session = s.session.as_mut().expect("it is running");
        let answer = session
            .ask("expand", request, self.config.time)
            .and_then(|a| read_answer(name, block, mode_type, &a));
        match answer {
            Ok((answer, diags)) => (answer, diags, true),
            Err(why) => wrong(self.failed(s, name, Failure::Broken(why))),
        }
    }

    /// Notes a failure, and says it.
    fn failed(&self, s: &mut State, name: &str, f: Failure) -> String {
        if let Some(mut x) = s.session.take() {
            x.stop();
        }
        s.failures += 1;
        match f {
            Failure::Never(text) => {
                s.over = true;
                text
            }
            Failure::Broken(why) if s.failures >= MAX_FAILURES => {
                s.over = true;
                format!(
                    "the plugin `{}` {}; this was its second failure, so it gets no more blocks",
                    name, why
                )
            }
            Failure::Broken(why) => format!("the plugin `{}` {}", name, why),
        }
    }

    /// Starts a session unless there is one, and says hello.
    fn greet(&self, s: &mut State, name: &str) -> Result<(), Failure> {
        if s.session.is_some() && s.hello.is_some() {
            return Ok(());
        }
        let path = &self.config.plugins[name];
        s.stamp = stamp(path);
        let mut settings = BTreeMap::new();
        for (k, v) in self.config.settings.get(name).into_iter().flatten() {
            settings.insert(k.clone(), Json::from(v.as_str()));
        }
        let request = obj! {
            "protocol" => PROTOCOL,
            "compiler" => env!("CARGO_PKG_VERSION"),
            "project_dir" => self.root.display().to_string(),
            "name" => name,
            "purpose" => if self.editor { "editor" } else { "build" },
            "settings" => Json::Obj(settings),
        };
        let session = s.session.insert(Session::start(name, path, self.config.verbose)?);
        let a = session
            .ask("hello", request, self.config.time)
            .map_err(Failure::Broken)?;
        s.hello = Some(read_hello(name, &a)?);
        Ok(())
    }
}

/// The plugins of every project open in an editor, by the project folder.
pub struct Hosts {
    /// What the command line said.
    config: Config,
    by_root: Mutex<HashMap<PathBuf, Host>>,
}

impl Hosts {
    pub fn new(config: Config) -> Hosts {
        Hosts {
            config,
            by_root: Mutex::new(HashMap::new()),
        }
    }

    /// Runs `f` with the plugins of a project whose `project.ini` says
    /// `ini`. The sessions stay for the next time.
    pub fn with<R>(&self, root: &Path, ini: &Config, f: impl FnOnce(&mut Host) -> R) -> R {
        let config = self.config.over(ini);
        let mut hosts = self.by_root.lock().unwrap_or_else(|p| p.into_inner());
        if hosts.get(root).is_some_and(|h| h.config != config) {
            hosts.remove(root);
        }
        let host = hosts
            .entry(root.to_path_buf())
            .or_insert_with(|| Host::new(config, root, true));
        f(host)
    }

    /// Ends every session.
    pub fn finish(&self) {
        self.by_root
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clear();
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        self.finish();
    }
}

fn end(session: Option<Session>) {
    if let Some(mut s) = session {
        s.bye();
        s.wait(Instant::now() + BYE);
    }
}

fn stamp(path: &Path) -> Option<(SystemTime, u64)> {
    let m = std::fs::metadata(path).ok()?;
    Some((m.modified().ok()?, m.len()))
}

fn read_hello(name: &str, a: &Json) -> Result<Hello, Failure> {
    match a.get("protocol").int() {
        Some(PROTOCOL) => {}
        Some(n) => {
            return Err(Failure::Never(format!(
                "the plugin `{}` speaks version {} of the plugin protocol, and this compiler speaks version {}",
                name, n, PROTOCOL
            )))
        }
        None => return Err(no_field("hello", "protocol")),
    }
    let mut modes = vec![];
    for m in a.get("modes").arr() {
        let Some(mode) = m.get("mode").str() else {
            return Err(no_field("hello", "mode"));
        };
        if mode == "src" {
            return Err(Failure::Never(format!(
                "the plugin `{}` lists a mode `src`, which the compiler keeps for itself: it reads a block's text from a file (section 14.8)",
                name
            )));
        }
        modes.push(Mode {
            name: mode.to_string(),
            ty: m.get("type").str().map(String::from),
            combine: m.get("combine").bool() == Some(true),
        });
    }
    Ok(Hello {
        modes,
        positions: a
            .get("positions")
            .arr()
            .iter()
            .filter_map(|p| p.str().map(String::from))
            .collect(),
        inputs: !a.get("inputs").arr().is_empty(),
    })
}

fn no_field(message: &str, field: &str) -> Failure {
    Failure::Broken(format!(
        "answered `{}` without a correct `{}`",
        message, field
    ))
}

/// The type that the modes of a block give it (section 14.9), or what is
/// wrong with them.
fn mode_type(hello: &Hello, block: &Block) -> Result<String, String> {
    let name = &block.token.name;
    if !hello.positions.iter().any(|p| p == "value") {
        return Err(format!(
            "a `{}` block cannot be used as a value (section 14.5)",
            name
        ));
    }
    let mut typed: Option<&Mode> = None;
    for m in &block.token.modes {
        let Some(mode) = hello.modes.iter().find(|x| x.name == *m && !m.is_empty()) else {
            let all: Vec<String> = hello
                .modes
                .iter()
                .filter(|x| !x.name.is_empty())
                .map(|x| format!("`{}`", x.name))
                .collect();
            let has = match all.len() {
                0 => "it has none".to_string(),
                _ => format!("it has {}", all.join(", ")),
            };
            return Err(format!("the `{}` DSL has no mode `{}`; {}", name, m, has));
        };
        if mode.combine {
            continue;
        }
        if let Some(t) = typed {
            return Err(format!(
                "the modes `{}` and `{}` cannot be used together on one block (section 14.9)",
                t.name, mode.name
            ));
        }
        typed = Some(mode);
    }
    let mode = match typed.or(hello.modes.iter().find(|x| x.name.is_empty())) {
        Some(m) => m,
        None => {
            return Err(format!(
                "a `{}` block needs a mode that gives it a type (section 14.9)",
                name
            ))
        }
    };
    let Some(t) = &mode.ty else {
        return Err(format!(
            "a `{}` block with this mode is only for use after `use` (section 14.5)",
            name
        ));
    };
    let words = t.split(|c: char| !c.is_alphanumeric() && c != '_');
    if words.into_iter().any(|w| w == "record") {
        return Err(format!(
            "this `{}` block has the type `{}`, with a record that the plugin declares; this compiler does not support such blocks yet (section 14.9)",
            name, t
        ));
    }
    Ok(t.clone())
}

/// Reads the answer to `expand`; what is wrong with it, as a sentence that
/// starts after the plugin's name.
fn read_answer(name: &str, b: &Block, mode_type: String, a: &Json) -> Result<Outcome, String> {
    let mut diags = vec![];
    let mut failed = false;
    for e in a.get("errors").arr() {
        let Some(message) = e.get("message").str() else {
            return Err("sent an error without a `message`".into());
        };
        let message = message.trim().replace('\n', " ");
        let span = place(b, e);
        if e.get("severity").str() == Some("warning") {
            diags.push(Diagnostic::warning(span, message));
        } else {
            failed = true;
            diags.push(Diagnostic::error(span, message));
        }
    }
    if failed {
        return Ok((None, diags));
    }
    let Some(code) = a.get("code").str() else {
        return Err("answered without `code` or an error".into());
    };
    let answer = Answer {
        plugin: name.to_string(),
        code: code.to_string(),
        mode_type,
        own_type: a.get("type").str().map(String::from),
        declares: a.get("declares").str().unwrap_or("").to_string(),
    };
    Ok((Some(answer), diags))
}

/// The place in the file of an error inside the block; the whole block when
/// the error has no place in it.
fn place(b: &Block, e: &Json) -> Span {
    let number = |k: &str| e.get(k).int().and_then(|n| usize::try_from(n).ok());
    let lo = number("line")
        .zip(number("column"))
        .and_then(|(l, c)| place_in(b, l, c));
    let Some(lo) = lo else {
        return b.span;
    };
    let from = (lo - b.token.text_span.lo) as usize;
    let length = number("length").unwrap_or(1).max(1);
    let hi = b.token.text[from..]
        .char_indices()
        .nth(length)
        .map_or(b.token.text.len(), |(o, _)| from + o);
    Span {
        file: b.span.file,
        lo,
        // An error at the end of the text stands on what comes after it.
        hi: (b.token.text_span.lo + hi as u32).max(lo + 1),
    }
}
