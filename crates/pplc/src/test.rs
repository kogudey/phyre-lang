//! `pplc test` (sections 15.7 and 19.8): builds the program with its
//! `test` blocks, runs the tests of each file in their own process, and
//! prints what passed, failed and was skipped.
//!
//! The test program runs the tests whose numbers it is given and writes
//! each result to a report file. A failed check, a panic or a crash ends
//! its process, so the runner starts a new one for the file's remaining
//! tests.

use crate::build::{self, Options};
use crate::dsl::{Config, Host};
use crate::project::{default_jobs, par_map, Scope};
use crate::{folder_of, project_place};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::time::{Duration, Instant};

struct Args {
    place: PathBuf,
    filter: Option<String>,
    jobs: usize,
    timeout: Duration,
    /// Keep the generated C here (`--emit-c`).
    emit_c: Option<PathBuf>,
    /// The C compiler (`--cc`, or CC).
    cc: Option<String>,
}

fn parse_args(args: &[String]) -> Result<Args, String> {
    let mut a = Args {
        place: PathBuf::from("."),
        filter: None,
        jobs: default_jobs(),
        timeout: Duration::from_secs(60),
        emit_c: None,
        cc: None,
    };
    let mut place = None;
    let mut it = args.iter();
    while let Some(x) = it.next() {
        match x.as_str() {
            "--filter" => a.filter = Some(it.next().ok_or("--filter needs a text")?.clone()),
            "-j" => {
                let n = it.next().ok_or("-j needs a number")?;
                a.jobs = n
                    .parse::<usize>()
                    .ok()
                    .filter(|&n| n > 0)
                    .ok_or_else(|| format!("-j needs a number above 0, not `{}`", n))?;
            }
            "--test-timeout" => {
                let s = it
                    .next()
                    .ok_or("--test-timeout needs a number of seconds")?;
                a.timeout = s
                    .parse::<f64>()
                    .ok()
                    .filter(|&s| s > 0.0)
                    .and_then(|s| Duration::try_from_secs_f64(s).ok())
                    .ok_or_else(|| {
                        format!("--test-timeout needs a number of seconds, not `{}`", s)
                    })?;
            }
            "--emit-c" => {
                a.emit_c = Some(PathBuf::from(it.next().ok_or("--emit-c needs a folder")?))
            }
            "--cc" => a.cc = Some(it.next().ok_or("--cc needs a compiler")?.clone()),
            "--memory=rc" => {}
            m if m.starts_with("--memory=") => {
                return Err(format!(
                    "memory manager `{}` is not built yet; only `rc` is available",
                    &m["--memory=".len()..]
                ))
            }
            s if s.starts_with('-') => return Err(format!("unknown option `{}`", s)),
            _ if place.is_none() => place = Some(PathBuf::from(x)),
            _ => return Err(format!("unexpected argument `{}`", x)),
        }
    }
    if let Some(p) = place {
        a.place = p;
    }
    Ok(a)
}

/// One test's result.
#[derive(Clone)]
enum Outcome {
    Pass,
    Fail { place: String, message: String },
    Skip { reason: String },
}

#[derive(Clone)]
struct Done {
    outcome: Outcome,
    /// What the test printed, shown when it fails.
    output: String,
}

pub fn main(args: &[String], config: Config) -> ExitCode {
    let a = match parse_args(args) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("pplc test: {}", e);
            eprintln!("usage: pplc test [<project dir, project.ini or file.ppl>] [--filter <text>] [-j <n>] [--test-timeout <s>] [--emit-c <dir>] [--cc <compiler>] [-dsl:<name> <path>]");
            return ExitCode::from(2);
        }
    };
    // A .ppl file: it and the modules it imports. Otherwise every file of
    // the project, with the start file if the project has one.
    let (root, start, scope, config) = if a.place.extension().is_some_and(|x| x == "ppl") {
        (
            folder_of(&a.place),
            Some(a.place.clone()),
            Scope::Script,
            config,
        )
    } else {
        match project_place(&a.place, &config) {
            Ok(p) => {
                let start = p.ini_start.or_else(|| {
                    let m = p.root.join("main.ppl");
                    m.is_file().then_some(m)
                });
                (p.root, start, Scope::Project, p.dsl)
            }
            Err(e) => {
                eprintln!("pplc test: {}", e);
                return ExitCode::from(2);
            }
        }
    };
    let host = Host::new(config, &root, false);
    let Some((loaded, program)) =
        build::front_for(&root, start.as_deref(), scope, a.jobs, host, true)
    else {
        return ExitCode::from(1);
    };

    // The tests to run, grouped by file in the order files were found.
    let chosen: Vec<usize> = (0..program.tests.len())
        .filter(|&i| {
            a.filter
                .as_ref()
                .is_none_or(|f| program.tests[i].name.contains(f.as_str()))
        })
        .collect();
    if chosen.is_empty() {
        if a.filter.is_some() {
            println!("no tests match the filter");
        } else {
            println!("no tests found");
        }
        return ExitCode::SUCCESS;
    }
    let file_of = |i: usize| program.tests[i].span.file;
    let mut groups: Vec<Vec<usize>> = vec![];
    for &i in &chosen {
        match groups.iter_mut().find(|g| file_of(g[0]) == file_of(i)) {
            Some(g) => g.push(i),
            None => groups.push(vec![i]),
        }
    }

    let dir = match crate::files::temp_dir() {
        Ok(d) => d,
        Err(e) => {
            eprintln!("pplc test: {}", e);
            return ExitCode::from(1);
        }
    };
    crate::signals::watch();
    let exe = dir.join("tests");
    let mut opts = Options {
        jobs: a.jobs,
        ..Options::default()
    };
    if let Some(cc) = &a.cc {
        opts.cc = cc.clone();
    }
    let c_dir = a.emit_c.clone().unwrap_or_else(|| dir.join("c"));
    if let Err(e) = build::compile(&loaded, &program, &c_dir, &opts, build::Target::Program(&exe)) {
        eprintln!("pplc: {}", e);
        let _ = std::fs::remove_dir_all(&dir);
        return ExitCode::from(1);
    }

    let numbered: Vec<(usize, Vec<usize>)> = groups.into_iter().enumerate().collect();
    let results = par_map(&numbered, a.jobs, |(g, ids)| {
        run_group(&exe, &root, &dir, *g, ids, a.timeout)
    });
    let _ = std::fs::remove_dir_all(&dir);

    if let Some(sig) = crate::signals::caught() {
        eprintln!("pplc test: stopped by signal {}", sig);
        return ExitCode::from(128 + sig as u8);
    }

    let (mut passed, mut failed, mut skipped) = (0, 0, 0);
    for ((_, ids), res) in numbered.iter().zip(results) {
        for &i in ids {
            let t = &program.tests[i];
            let file = &loaded.map.get(t.span.file).name;
            let done = res.get(&i).cloned().unwrap_or(Done {
                outcome: Outcome::Fail {
                    place: String::new(),
                    message: "the test did not run".into(),
                },
                output: String::new(),
            });
            match &done.outcome {
                Outcome::Pass => {
                    passed += 1;
                    println!("ok    {}: {}", file, t.name);
                }
                Outcome::Skip { reason } => {
                    skipped += 1;
                    if reason.is_empty() {
                        println!("skip  {}: {}", file, t.name);
                    } else {
                        println!("skip  {}: {} ({})", file, t.name, reason);
                    }
                }
                Outcome::Fail { place, message } => {
                    failed += 1;
                    println!("FAIL  {}: {}", file, t.name);
                    let mut lines = message.lines();
                    let first = lines.next().unwrap_or("");
                    if place.is_empty() {
                        println!("      {}", first);
                    } else {
                        println!("      {}: {}", place, first);
                    }
                    for l in lines {
                        println!("      {}", l);
                    }
                    if !done.output.is_empty() {
                        println!("      output:");
                        for l in done.output.lines() {
                            println!("        {}", l);
                        }
                    }
                }
            }
        }
    }
    println!(
        "\n{} passed, {} failed, {} skipped",
        passed, failed, skipped
    );
    if failed > 0 {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}

/// One record of the report: `kind id length`, a newline, then the body:
/// the place, a newline and the message.
struct Record {
    kind: String,
    id: i64,
    place: String,
    message: String,
}

fn read_report(path: &Path) -> Vec<Record> {
    let Ok(bytes) = std::fs::read(path) else {
        return vec![];
    };
    let mut out = vec![];
    let mut at = 0;
    while at < bytes.len() {
        let Some(nl) = bytes[at..].iter().position(|&b| b == b'\n') else {
            break;
        };
        let head = String::from_utf8_lossy(&bytes[at..at + nl]).to_string();
        let mut parts = head.split(' ');
        let (Some(kind), Some(id), Some(len)) = (parts.next(), parts.next(), parts.next()) else {
            break;
        };
        let (Ok(id), Ok(len)) = (id.parse::<i64>(), len.parse::<usize>()) else {
            break;
        };
        let body_at = at + nl + 1;
        if body_at + len > bytes.len() {
            break; // written only in part
        }
        let body = String::from_utf8_lossy(&bytes[body_at..body_at + len]).to_string();
        let (place, message) = body.split_once('\n').unwrap_or(("", &body));
        out.push(Record {
            kind: kind.to_string(),
            id,
            place: place.to_string(),
            message: message.to_string(),
        });
        at = body_at + len + 1;
    }
    out
}

/// Splits the captured output at the marks the program prints before each
/// test.
fn split_output(text: &str) -> HashMap<i64, String> {
    let mut out: HashMap<i64, String> = HashMap::new();
    // A mark can follow text on the same line, when the test before it did
    // not end its output with a line break.
    for part in text.split("\u{1e}PPLTEST ").skip(1) {
        let (id, rest) = part.split_once('\n').unwrap_or((part, ""));
        if let (Ok(id), false) = (id.trim().parse(), rest.is_empty()) {
            out.entry(id).or_default().push_str(rest);
        }
    }
    out
}

fn fail_all(done: &mut HashMap<usize, Done>, left: &[usize], message: String) {
    for &i in left {
        done.entry(i).or_insert_with(|| Done {
            outcome: Outcome::Fail {
                place: String::new(),
                message: message.clone(),
            },
            output: String::new(),
        });
    }
}

/// Runs one file's tests, starting a new process after each one that ends
/// its process.
fn run_group(
    exe: &Path,
    root: &Path,
    dir: &Path,
    group: usize,
    ids: &[usize],
    timeout: Duration,
) -> HashMap<usize, Done> {
    let mut done: HashMap<usize, Done> = HashMap::new();
    let mut left: Vec<usize> = ids.to_vec();
    let mut round = 0;
    while !left.is_empty() {
        round += 1;
        let report = dir.join(format!("report-{}-{}", group, round));
        let out_path = dir.join(format!("output-{}-{}", group, round));
        let files = std::fs::File::create(&out_path).and_then(|f| f.try_clone().map(|g| (f, g)));
        let (out_file, err_file) = match files {
            Ok(f) => f,
            Err(e) => {
                fail_all(
                    &mut done,
                    &left,
                    format!("cannot capture the output: {}", e),
                );
                break;
            }
        };
        let mut command = Command::new(exe);
        // A group of its own, so a test that takes too long is stopped
        // together with the programs it started.
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        let mut child = match command
            .arg("--run")
            .arg(&report)
            .args(left.iter().map(|i| i.to_string()))
            .current_dir(root)
            .stdin(Stdio::null())
            .stdout(out_file)
            .stderr(err_file)
            .spawn()
        {
            Ok(c) => c,
            Err(e) => {
                fail_all(&mut done, &left, format!("cannot start the tests: {}", e));
                break;
            }
        };
        // Wait, watching how long the running test takes. Getting to the
        // first test, and ending after the last one, has the same limit.
        let mut seen = 0;
        let mut since = Instant::now();
        let mut timed_out = false;
        let status = loop {
            match child.try_wait() {
                Ok(Some(s)) => break Some(s),
                Ok(None) => {}
                Err(_) => break None,
            }
            let stopped = crate::signals::caught().is_some();
            let n = read_report(&report).len();
            if n != seen {
                (seen, since) = (n, Instant::now());
            }
            if stopped || since.elapsed() > timeout {
                crate::signals::kill_group(child.id());
                let _ = child.kill();
                let _ = child.wait();
                if stopped {
                    return done;
                }
                timed_out = true;
                break None;
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        let too_long = || {
            let secs = timeout.as_secs_f64();
            let unit = if secs == 1.0 { "second" } else { "seconds" };
            format!("took longer than {} {}; it was stopped", secs, unit)
        };
        let recs = read_report(&report);
        let text = std::fs::read(&out_path)
            .map(|b| String::from_utf8_lossy(&b).to_string())
            .unwrap_or_default();
        let outputs = split_output(&text);
        let mut started = false;
        let mut open: Option<i64> = None;
        for r in &recs {
            if r.id < 0 {
                // The program stopped while setting up its constants and
                // statics, before any test ran.
                let sep = if r.place.is_empty() { "" } else { ": " };
                let msg = format!(
                    "the program failed before its tests ran: {}{}{}",
                    r.place, sep, r.message
                );
                fail_all(&mut done, &left, msg);
                return done;
            }
            let outcome = match r.kind.as_str() {
                "start" => {
                    started = true;
                    open = Some(r.id);
                    continue;
                }
                "pass" => Outcome::Pass,
                "skip" => Outcome::Skip {
                    reason: r.message.clone(),
                },
                _ => Outcome::Fail {
                    place: r.place.clone(),
                    message: r.message.clone(),
                },
            };
            if open == Some(r.id) {
                open = None;
            }
            done.insert(
                r.id as usize,
                Done {
                    outcome,
                    output: outputs.get(&r.id).cloned().unwrap_or_default(),
                },
            );
        }
        if let Some(id) = open {
            // The test started and its process ended without a result.
            let message = if timed_out {
                too_long()
            } else {
                match status {
                    Some(s) => describe_exit(s),
                    None => "the test process could not be watched".into(),
                }
            };
            done.insert(
                id as usize,
                Done {
                    outcome: Outcome::Fail {
                        place: String::new(),
                        message,
                    },
                    output: outputs.get(&id).cloned().unwrap_or_default(),
                },
            );
        } else if !started {
            let why = match status {
                Some(s) => describe_exit(s),
                None if timed_out => format!("setting up its constants and statics {}", too_long()),
                None => "the test process could not be watched".into(),
            };
            let shown = text.trim_end();
            let msg = if shown.is_empty() {
                format!("the tests did not start: {}", why)
            } else {
                format!("the tests did not start: {}\n{}", why, shown)
            };
            fail_all(&mut done, &left, msg);
            break;
        }
        if timed_out && open.is_none() {
            eprintln!(
                "pplc test: the program did not end after a test had finished: it {}",
                too_long()
            );
        }
        left.retain(|i| !done.contains_key(i));
    }
    done
}

fn describe_exit(s: std::process::ExitStatus) -> String {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(sig) = s.signal() {
            let name = match sig {
                4 => " (illegal instruction)",
                6 => " (abort)",
                7 => " (bus error)",
                8 => " (arithmetic error)",
                9 => " (killed)",
                11 => " (segmentation fault)",
                _ => "",
            };
            return format!("the test process was stopped by signal {}{}", sig, name);
        }
    }
    match s.code() {
        Some(c) => format!("the test process ended with exit code {} and no result", c),
        None => "the test process ended with no result".into(),
    }
}
