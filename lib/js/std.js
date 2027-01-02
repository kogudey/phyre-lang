// The functions that the modules of lib/std declare as `extern c`, in
// JavaScript, by the names they have in lib/runtime/ppl_std.c. A module
// function whose name is not here is an error when a program reaches it.
//# pplx_std_math_sqrt pplx_std_math_exp pplx_std_math_log pplx_std_math_log10 pplx_std_math_sin pplx_std_math_cos pplx_std_math_tan pplx_std_math_asin pplx_std_math_acos pplx_std_math_atan pplx_std_math_atan2
const pplx_std_math_sqrt = Math.sqrt, pplx_std_math_exp = Math.exp, pplx_std_math_log = Math.log;
const pplx_std_math_log10 = Math.log10, pplx_std_math_sin = Math.sin, pplx_std_math_cos = Math.cos, pplx_std_math_tan = Math.tan;
const pplx_std_math_asin = Math.asin, pplx_std_math_acos = Math.acos, pplx_std_math_atan = Math.atan, pplx_std_math_atan2 = Math.atan2;
//# pplx_std_math_pow
const pplx_std_math_pow = (a, b) => $powf(a, b);
//# $os $os_no $os_ok
// The last error of a call to the system, as last_kind and last_message
// give it: 0 none, 1 not found, 2 no permission, 4 another, 8 cancelled.
const $os = { kind: 0, text: "" };
function $os_no(text, kind = 4) { $os.kind = kind; $os.text = text; }
function $os_ok() { $os.kind = 0; $os.text = ""; }
//# $no_files
// What is read is not there, so a program that starts without its file does.
const $no_files = (what, path) => $os_no("cannot " + what + " \"" + path + "\": a program in a browser has no files", /^(read|list|remove|rename|change)/.test(what) ? 1 : 4);
//# $cwd $path_abs
let $cwd = $host.cwd || "/";
// The path from the root, without `.`, `..` and doubled `/`.
function $path_abs(p) {
  const out = [];
  for (const x of (p.startsWith("/") ? p : $cwd + "/" + p).split("/")) {
    if (x === "..") out.pop(); else if (x !== "" && x !== ".") out.push(x);
  }
  return "/" + out.join("/");
}
//# $tree
// The files that std.fs.memory keeps in memory, by their paths. A folder has
// `kids`, the names in it, and a file `data`.
const $tree = (() => {
  const nodes = new Map(), roots = [], counts = new Map();
  const listeners = new Set();
  let last = 0n, made = 0, quiet = null;
  const above = (p) => p.lastIndexOf("/") <= 0 ? "/" : p.slice(0, p.lastIndexOf("/"));
  const name = (p) => p.slice(p.lastIndexOf("/") + 1);
  // Later than any time before, so that a change always shows.
  function time() {
    const now = BigInt(Date.now()) * 1000000n;
    return last = now > last ? now : last + 1n;
  }
  function changed(p) {
    for (const f of listeners) if (f !== quiet) f(p);
    for (let x = p; ; x = above(x)) { counts.set(x, (counts.get(x) || 0) + 1); if (x === "/") return; }
  }
  function add(p, n) {
    n.ino = ++made;
    nodes.set(p, n);
    if (p !== "/") { const up = nodes.get(above(p)); up.kids.add(name(p)); up.time = time(); }
    changed(p);
  }
  const folder = (mode, at) => ({ kids: new Set(), data: null, mode, time: at });
  const no = (what, p, why, kind) => $os_no("cannot " + what + " \"" + p + "\": " + why, kind);
  const NONE = "No such file or directory";
  const t = {
    nodes, roots, folder, changed, above,
    // The path here of what the program names, or null for a place that is not
    // in memory.
    at(p) {
      if (roots.length === 0 || p === "") return null;
      const a = $path_abs(p);
      return roots.some((r) => r === "/" || a === r || a.startsWith(r + "/")) ? a : null;
    },
    mount(p) {
      const a = $path_abs(p);
      if (!roots.includes(a)) roots.push(a);
      if (!nodes.has("/")) nodes.set("/", folder(0o755, 0n));
      t.make(a, p);
    },
    // Tells `f` of each path that changes, until `untell`.
    tell(f) { listeners.add(f); },
    untell(f) { listeners.delete(f); },
    // Takes changes that another program made, as `sent` gives them; `from` is
    // the listener that hears nothing of them.
    take(all, from) {
      quiet = from;
      for (const [p, n] of all) {
        if (!n) { if (nodes.has(p)) t.remove(p, p, true); continue; }
        t.make(n.data ? above(p) : p, p);
        if (n.data) t.write(p, p, n.data, false, n.mode, n.time);
      }
      quiet = null;
      $os_ok();
    },
    // The path and what is there, or null, to send to another program. What is
    // in `/ppl` and `/tmp` is each program's own. The browser keeps neither
    // for the next time, nor what is in `/run`.
    sent(p) {
      const n = nodes.get(p);
      return [p, n ? { data: n.data, mode: n.mode, time: n.time } : null];
    },
    is_shared: (p) => !/^\/(ppl|tmp)(\/|$)/.test(p),
    is_kept: (p) => !/^\/(ppl|tmp|run)(\/|$)/.test(p),
    count: (p) => counts.get($path_abs(p)) || 0,
    // Makes a folder and those that it is in.
    make(a, p) {
      let at = "";
      for (const x of a.split("/").slice(1)) {
        if (x === "") break;
        at += "/" + x;
        const n = nodes.get(at);
        if (!n) add(at, folder(0o755, time()));
        else if (!n.kids) return no("make the folder", p, "a file is in the way", 3);
      }
      $os_ok();
    },
    write(a, p, data, append, mode, at) {
      // A part of a larger text would be kept with all of it.
      if (data.byteLength !== data.buffer.byteLength) data = data.slice();
      const up = nodes.get(above(a)), n = nodes.get(a), what = append ? "append to" : "write";
      if (!up || !up.kids) return no(what, p, up ? "Not a directory" : NONE, 1);
      if (n && n.kids) return no(what, p, "Is a directory", 4);
      if (n) {
        if (append) { const all = new Uint8Array(n.data.length + data.length); all.set(n.data); all.set(data, n.data.length); data = all; }
        n.data = data;
        n.time = at ?? time();
        if (mode !== undefined) n.mode = mode;
        changed(a);
      } else add(a, { kids: null, data, mode: mode ?? 0o644, time: at ?? time() });
      $os_ok();
    },
    read(a, p) {
      const n = nodes.get(a);
      if (n && n.data) { $os_ok(); return n.data; }
      no("read", p, n ? "Is a directory" : NONE, n ? 4 : 1);
      return null;
    },
    stat(a, p) {
      const n = nodes.get(a);
      if (n) $os_ok(); else no("read the details of", p, NONE, 1);
      return n || null;
    },
    list(a, p) {
      const n = nodes.get(a);
      if (n && n.kids) { $os_ok(); return Array.from(n.kids); }
      no("list", p, n ? "Not a directory" : NONE, 1);
      return [];
    },
    remove(a, p, whole) {
      const n = nodes.get(a);
      if (!n) { if (whole) $os_ok(); else no("remove", p, NONE, 1); return; }
      if (n.kids && n.kids.size && !whole) return no("remove", p, "Directory not empty", 4);
      if (n.kids) for (const k of Array.from(n.kids)) t.remove(a === "/" ? "/" + k : a + "/" + k, p, true);
      if (roots.includes(a)) return $os_ok();
      nodes.delete(a);
      const up = nodes.get(above(a));
      up.kids.delete(name(a));
      up.time = time();
      changed(a);
      $os_ok();
    },
    rename(a, b, p, q) {
      const n = nodes.get(a), to = nodes.get(b), up = nodes.get(above(b));
      if (!n || !up || !up.kids) return no("rename", p, NONE, 1);
      if (a === b) return $os_ok();
      if (b.startsWith(a + "/")) return no("rename", p, "Invalid argument", 4);
      if (to && (to.kids ? !n.kids || to.kids.size : n.kids)) return no("rename", p, to.kids ? (n.kids ? "Directory not empty" : "Is a directory") : "Not a directory", 4);
      if (to) t.remove(b, q, false);
      const move = (from, into) => {
        const x = nodes.get(from), kids = x.kids;
        if (kids) {
          add(into, Object.assign({}, x, { kids: new Set() }));
          for (const k of Array.from(kids)) move(from + "/" + k, into + "/" + k);
        } else add(into, Object.assign({}, x));
      };
      move(a, b);
      t.remove(a, p, true);
    },
  };
  // In a program that a page started, all its files are here, and the changes
  // of each go to the other.
  const l = $host.link;
  if (l) {
    const dirty = new Set();
    let late = false;
    const tell = (p) => {
      if (!t.is_shared(p)) return;
      dirty.add(p);
      if (!late) { late = true; Promise.resolve().then(l.flush); }
    };
    // Goes out before any output, so that the page has the files that the
    // program speaks of.
    l.flush = () => {
      late = false;
      if (dirty.size === 0) return;
      const all = Array.from(dirty, t.sent);
      dirty.clear();
      l.post({ files: all });
    };
    l.take = (all) => t.take(all, tell);
    t.mount("/");
    t.tell(tell);
  }
  return t;
})();
//# $keeping
// What std.fs.memory keeps in the browser, for the next time: the folders of
// `$tree`, in a database with a record for each path.
const $keeping = (() => {
  let db = null, late = 0, dirty = new Set(), trouble = "";
  const asked = (r) => new Promise((go, no) => { r.onsuccess = () => go(r.result); r.onerror = () => no(r.error); });
  function flush() {
    clearTimeout(late);
    late = 0;
    if (!db || dirty.size === 0) return;
    const all = dirty;
    dirty = new Set();
    try {
      const work = db.transaction("files", "readwrite"), store = work.objectStore("files");
      for (const p of all) {
        const n = $tree.nodes.get(p);
        if (n) store.put({ data: n.data, mode: n.mode, time: String(n.time) }, p); else store.delete(p);
      }
      work.oncomplete = () => { trouble = ""; };
      work.onabort = () => { trouble = String(work.error && work.error.message || "the browser stopped it"); for (const p of all) dirty.add(p); };
    } catch (e) { trouble = String(e.message); }
  }
  // Another page of the same program may have it: the two would write over
  // each other.
  const alone = (name) => typeof navigator !== "object" || !navigator.locks ? Promise.resolve(true) : new Promise((go) => {
    navigator.locks.request("ppl " + name, { ifAvailable: true }, (lock) => {
      go(!!lock);
      return lock ? new Promise(() => {}) : undefined;
    }).catch(() => go(true));
  });
  // How many files and folders there were, or why nothing is kept.
  async function start(name) {
    if (typeof indexedDB !== "object" || !indexedDB) return "this browser keeps nothing for a page";
    if (!await alone(name)) return "another tab has it";
    try {
      const open = indexedDB.open("ppl " + name, 1);
      open.onupgradeneeded = () => open.result.createObjectStore("files");
      db = await asked(open);
      const store = db.transaction("files").objectStore("files");
      const [keys, all] = await Promise.all([asked(store.getAllKeys()), asked(store.getAll())]);
      // A folder comes before what is in it.
      const order = keys.map((_, i) => i).sort((a, b) => keys[a] < keys[b] ? -1 : 1);
      let n = 0;
      for (const i of order) {
        const p = keys[i], x = all[i];
        if (!$tree.at(p)) continue;
        if (!x.data) $tree.make(p, p); else { $tree.make($tree.above(p), p); $tree.write(p, p, new Uint8Array(x.data), false); }
        const made = $tree.nodes.get(p);
        if (made) { made.mode = x.mode; if (x.data) made.time = BigInt(x.time); n++; }
      }
      $tree.tell((p) => { if (!$tree.is_kept(p)) return; dirty.add(p); if (!late) late = setTimeout(flush, 300); });
      if (typeof document === "object") {
        document.addEventListener("visibilitychange", () => { if (document.visibilityState === "hidden") flush(); });
        window.addEventListener("pagehide", flush);
      }
      return n;
    } catch (e) { db = null; return String(e && e.message || e); }
  }
  return { start, flush, trouble: () => trouble };
})();
//# pplx_std_page_input_within pplx_std_page_input_now
// Standard input of a program that a page started. Anywhere else it is at its
// end.
function* pplx_std_page_input_within(ms) {
  const l = $host.link;
  if (!l) return true;
  $flush();
  if (l.input.length === 0 && !l.ended) {
    yield new Promise((go) => {
      // It can be called again later, by the door, when something else waits already.
      const end = () => { clearTimeout(timer); if (l.wake === end) l.wake = null; go(); };
      const timer = ms > 0 ? setTimeout(end, Math.min(ms, 2000000000)) : 0;
      l.wake = end;
      // Only a look: what waits at the door comes in first.
      if (ms <= 0) l.look(end);
    });
  }
  return l.input.length > 0 || l.ended;
}
function* pplx_std_page_input_now() {
  const l = $host.link;
  if (!l) return $nob;
  while (l.input.length === 0 && !l.ended) yield* pplx_std_page_input_within(2000000000);
  return l.input.shift() || $nob;
}
//# pplx_std_page_programs
const pplx_std_page_programs = () => $host.link ? [] : $programs.names();
//# pplx_std_page_tab
const pplx_std_page_tab = (title) => !$host.link && $programs.tab(title);
//# pplx_std_page_drop_tab
function pplx_std_page_drop_tab() { if (!$host.link) $programs.drop(); }
//# pplx_std_fs_memory_mount_c
function pplx_std_fs_memory_mount_c(p) { $tree.mount(p); }
//# pplx_std_fs_memory_put_c
function pplx_std_fs_memory_put_c(p, data, mode, at) {
  const a = $tree.at(p);
  if (a) $tree.write(a, p, data, false, mode, at < 0 ? undefined : BigInt(at)); else $no_files("write", p);
}
//# pplx_std_fs_memory_count_c
const pplx_std_fs_memory_count_c = (p) => $tree.count(p);
//# pplx_std_fs_memory_keep_c
function* pplx_std_fs_memory_keep_c(name) {
  const r = yield $keeping.start(name);
  if (typeof r === "string") { $os_no(r); return 0; }
  $os_ok();
  return r;
}
//# pplx_std_fs_memory_kept_c
const pplx_std_fs_memory_kept_c = () => $keeping.trouble();
//# pplx_std_fs_memory_last_message
const pplx_std_fs_memory_last_message = () => $os.text;
//# pplx_std_fs_last_kind pplx_std_io_last_kind pplx_std_process_last_kind
const pplx_std_fs_last_kind = () => $os.kind, pplx_std_io_last_kind = pplx_std_fs_last_kind, pplx_std_process_last_kind = pplx_std_fs_last_kind;
//# pplx_std_fs_last_message pplx_std_io_last_message pplx_std_process_last_message
const pplx_std_fs_last_message = () => $os.text, pplx_std_io_last_message = pplx_std_fs_last_message, pplx_std_process_last_message = pplx_std_fs_last_message;
//# $vfiles
// The files that the user picked in a page, by the paths that the program got,
// and the paths that a program got for saving: what it writes there is a
// download.
const $vfiles = { all: new Map(), saves: new Set() };
//# $download
function $download(path, data) {
  if (!$vfiles.saves.has(path)) return $no_files("write", path);
  const a = document.createElement("a");
  a.href = URL.createObjectURL(new Blob([data]));
  a.download = path.slice(path.lastIndexOf("/") + 1);
  a.click();
  setTimeout(() => URL.revokeObjectURL(a.href), 60000);
  $os_ok();
}
//# pplx_std_fs_read_text_c
function pplx_std_fs_read_text_c(p) {
  const at = $tree.at(p), f = $vfiles.all.get(p) || at && $tree.read(at, p);
  if (!f) { if (!at) $no_files("read", p); return ""; }
  try { const s = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true }).decode(f); $os_ok(); return s; }
  catch (e) { $os_no("cannot read \"" + p + "\": the file is not valid UTF-8"); return ""; }
}
//# pplx_std_fs_read_bytes_c
function pplx_std_fs_read_bytes_c(p) {
  const at = $tree.at(p), f = $vfiles.all.get(p) || at && $tree.read(at, p);
  if (!f) { if (!at) $no_files("read", p); return $nob; }
  $os_ok();
  return f;
}
//# pplx_std_fs_write_c
function pplx_std_fs_write_c(p, data, append) {
  const at = $vfiles.saves.has(p) ? null : $tree.at(p);
  if (at) $tree.write(at, p, data, append); else $download(p, data);
}
//# pplx_std_fs_write_like_c
function pplx_std_fs_write_like_c(p, data, from) {
  const at = $vfiles.saves.has(p) ? null : $tree.at(p), like = $tree.at(from);
  if (at) $tree.write(at, p, data, false, $tree.nodes.has(at) || !like ? undefined : $tree.nodes.get(like)?.mode); else $download(p, data);
}
//# $stat pplx_std_fs_stat_c pplx_std_fs_stat_is_link pplx_std_fs_stat_is_socket pplx_std_fs_stat_mode pplx_std_fs_stat_owner pplx_std_fs_stat_group pplx_std_fs_stat_device pplx_std_fs_stat_inode pplx_std_fs_stat_size pplx_std_fs_stat_modified pplx_std_fs_stat_is_dir pplx_std_fs_stat_is_file
let $stat = null;
function pplx_std_fs_stat_c(p) {
  const at = $tree.at(p);
  $stat = at ? $tree.stat(at, p) : null;
  if (!at) $no_files("read", p);
}
const pplx_std_fs_stat_is_link = () => false, pplx_std_fs_stat_is_socket = pplx_std_fs_stat_is_link;
const pplx_std_fs_stat_is_dir = () => !!$stat && !!$stat.kids, pplx_std_fs_stat_is_file = () => !!$stat && !$stat.kids;
const pplx_std_fs_stat_mode = () => $stat ? $stat.mode : 0, pplx_std_fs_stat_size = () => $stat && $stat.data ? $stat.data.length : 0;
const pplx_std_fs_stat_modified = () => $stat ? $norm($stat.time) : 0, pplx_std_fs_stat_inode = () => $stat ? $stat.ino : 0;
const pplx_std_fs_stat_owner = () => 0, pplx_std_fs_stat_group = pplx_std_fs_stat_owner, pplx_std_fs_stat_device = pplx_std_fs_stat_owner;
//# pplx_std_fs_set_umask_c
const pplx_std_fs_set_umask_c = () => 0;
//# pplx_std_fs_list_c
function pplx_std_fs_list_c(p) {
  const at = $tree.at(p);
  if (at) return $tree.list(at, p);
  $no_files("list", p);
  return [];
}
//# pplx_std_fs_exists
const pplx_std_fs_exists = (p) => $vfiles.all.has(p) || $tree.nodes.has($tree.at(p));
//# pplx_std_fs_make_dir_c
function pplx_std_fs_make_dir_c(p) { const at = $tree.at(p); if (at) $tree.make(at, p); else $no_files("make the folder", p); }
//# pplx_std_fs_make_private_c
function pplx_std_fs_make_private_c(p, folder) {
  const at = $tree.at(p);
  if (!at) $no_files("make", p); else if (folder) $tree.make(at, p); else $tree.write(at, p, new Uint8Array(0), false, 0o600);
}
//# pplx_std_fs_remove_c
function pplx_std_fs_remove_c(p) {
  const at = $tree.at(p);
  if ($vfiles.all.delete(p)) $os_ok(); else if (at) $tree.remove(at, p, false); else $no_files("remove", p);
}
//# pplx_std_fs_remove_all_c
function pplx_std_fs_remove_all_c(p) { const at = $tree.at(p); if (at) $tree.remove(at, p, true); else $no_files("remove", p); }
//# pplx_std_fs_rename_c
function pplx_std_fs_rename_c(p, q) {
  const a = $tree.at(p), b = $tree.at(q);
  if (a && b) $tree.rename(a, b, p, q); else $no_files("rename", p);
}
//# pplx_std_fs_temp_dir pplx_std_env_temp_dir pplx_std_env_home_dir
const pplx_std_fs_temp_dir = () => "/tmp", pplx_std_env_temp_dir = pplx_std_fs_temp_dir, pplx_std_env_home_dir = () => "/";
//# pplx_std_fs_notify_open_c pplx_std_fs_notify_add_c pplx_std_fs_notify_remove_c pplx_std_fs_notify_read_c pplx_std_fs_notify_close_c pplx_std_fs_notify_remote_c pplx_std_fs_notify_is_fd_c pplx_std_fs_notify_wait_c
// Nothing tells of changes here, so a watcher compares from time to time.
const pplx_std_fs_notify_open_c = () => -1, pplx_std_fs_notify_add_c = pplx_std_fs_notify_open_c, pplx_std_fs_notify_remove_c = () => {}, pplx_std_fs_notify_close_c = pplx_std_fs_notify_remove_c;
const pplx_std_fs_notify_read_c = () => $nob, pplx_std_fs_notify_remote_c = () => false, pplx_std_fs_notify_is_fd_c = () => true, pplx_std_fs_notify_wait_c = () => {};
//# $env $env_ok
const $env = new Map(Object.entries($host.env));
const $env_ok = (n) => n !== "" && !n.includes("=") && !n.includes("\0");
//# pplx_std_env_has
const pplx_std_env_has = (n) => $env.has(n);
//# pplx_std_env_value_c
const pplx_std_env_value_c = (n) => $env.get(n) ?? "";
//# pplx_std_env_set_c
function pplx_std_env_set_c(n, v) {
  if (!$env_ok(n)) return 1;
  if (v.includes("\0")) return 2;
  $env.set(n, v);
  return 0;
}
//# pplx_std_env_remove_c
function pplx_std_env_remove_c(n) { $env.delete(n); return $env_ok(n); }
//# pplx_std_env_all_c
const pplx_std_env_all_c = () => Array.from($env, ([k, v]) => k + "=" + v);
//# pplx_std_env_os_c pplx_std_env_arch_c
const pplx_std_env_os_c = () => 3, pplx_std_env_arch_c = () => 2;
//# pplx_std_path_current_dir_c pplx_std_process_current_dir
const pplx_std_path_current_dir_c = () => $cwd, pplx_std_process_current_dir = pplx_std_path_current_dir_c;
//# pplx_std_path_has_drives
const pplx_std_path_has_drives = () => false;
//# pplx_std_process_args
const pplx_std_process_args = () => $host.args.slice();
//# pplx_std_process_exit
function pplx_std_process_exit(code) { $exit(code); }
//# pplx_std_process_id
const pplx_std_process_id = () => 1;
//# pplx_std_process_set_current_dir_c
function pplx_std_process_set_current_dir_c(p) {
  const at = $tree.at(p);
  if (!at) return $no_files("change to", p);
  $tree.list(at, p);
  if ($os.kind === 0) $cwd = at;
}
//# pplx_std_process_on_stop_c
function pplx_std_process_on_stop_c() {}
//# pplx_std_process_run_c
function pplx_std_process_run_c(cmd) { $os_no("cannot start \"" + (cmd[0] ?? "") + "\": a browser starts no programs"); return -1; }
//# pplx_std_process_run_out pplx_std_process_run_err
const pplx_std_process_run_out = () => $nob, pplx_std_process_run_err = pplx_std_process_run_out;
//# pplx_std_process_start_c
function pplx_std_process_start_c(cmd) { $os_no("cannot start \"" + (cmd[0] ?? "") + "\": a browser starts no programs"); return 0; }
//# pplx_std_process_signal_c pplx_std_process_kill_c pplx_std_process_free_c
const pplx_std_process_signal_c = () => {}, pplx_std_process_kill_c = pplx_std_process_signal_c, pplx_std_process_free_c = pplx_std_process_signal_c;
//# pplx_std_process_take_c pplx_std_process_child_file pplx_std_process_child_pid pplx_std_process_wait_c
const pplx_std_process_take_c = () => 0, pplx_std_process_child_file = pplx_std_process_take_c, pplx_std_process_child_pid = pplx_std_process_take_c, pplx_std_process_wait_c = pplx_std_process_take_c;
//# pplx_std_process_running_c
const pplx_std_process_running_c = () => false;
//# $io $io_use
// Streams 0, 1 and 2 are all there is; the first is at its end.
const $io = { end: false };
function $io_use(h, op) {
  $os_ok();
  $io.end = false;
  if ((h === 0) === (op === 1)) return true;
  $os_no("cannot " + (op === 1 ? "read from " : "write to ") + ["standard input", "standard output", "standard error"][h]);
  return false;
}
//# pplx_std_io_at_end
const pplx_std_io_at_end = () => $io.end;
//# pplx_std_io_open_c
function pplx_std_io_open_c(p, mode) { $no_files(mode === 0 ? "read" : "write", p); return 0; }
//# pplx_std_io_open_unnamed_c
function pplx_std_io_open_unnamed_c(p) { $no_files("make a file in", p); return 0; }
//# pplx_std_io_open_beneath_c
function pplx_std_io_open_beneath_c(r, p) { $no_files("open", p); return 0; }
//# pplx_std_io_free_c
function pplx_std_io_free_c() {}
//# pplx_std_io_write_c
function pplx_std_io_write_c(h, b) {
  if (!$io_use(h, 2) || b.length === 0) return;
  if (h === 1) $out(b); else $err($y2s(b));
}
//# pplx_std_io_flush_c
function pplx_std_io_flush_c() { $os_ok(); $flush(); }
//# pplx_std_io_read_c pplx_std_io_read_some_c pplx_std_io_read_all_c
function pplx_std_io_read_c(h) { if ($io_use(h, 1)) $io.end = true; return $nob; }
const pplx_std_io_read_some_c = pplx_std_io_read_c;
function pplx_std_io_read_all_c(h) { $io_use(h, 1); return $nob; }
//# pplx_std_io_read_line_c
function pplx_std_io_read_line_c(h) { if ($io_use(h, 1)) $io.end = true; return ""; }
//# pplx_std_io_seek_c
function pplx_std_io_seek_c() { $os_no("cannot seek in a stream"); }
//# pplx_std_io_position_c
function pplx_std_io_position_c() { $os_no("a stream has no position"); return 0; }
//# pplx_std_io_fd_c
const pplx_std_io_fd_c = (h) => h;
//# pplx_std_io_wait_c
// Nothing here gets ready later.
const pplx_std_io_wait_c = () => $nob;
//# pplx_std_io_copy_c
function pplx_std_io_copy_c(from, to) { if ($io_use(from, 1)) $io_use(to, 2); return 0; }
//# $u64 $s64
const $u64 = (v) => BigInt.asUintN(64, BigInt(v));
const $s64 = (v) => $norm(BigInt.asIntN(64, v));
//# $r_mix
function $r_mix(z) {
  z = $u64((z ^ (z >> 30n)) * 0xbf58476d1ce4e5b9n);
  z = $u64((z ^ (z >> 27n)) * 0x94d049bb133111ebn);
  return z ^ (z >> 31n);
}
//# $r_secret
const $r_secret = () => crypto.getRandomValues(new BigUint64Array(1))[0];
//# pplx_std_random_next_default $r_state
let $r_state = $r_secret();
function pplx_std_random_next_default() {
  $r_state = $u64($r_state + 0x9e3779b97f4a7c15n);
  return $s64($r_mix($r_state));
}
//# pplx_std_random_advance
const pplx_std_random_advance = (s) => $s64($u64(s) + 0x9e3779b97f4a7c15n);
//# pplx_std_random_mix
const pplx_std_random_mix = (s) => $s64($r_mix($u64(s)));
//# pplx_std_random_range_c
function pplx_std_random_range_c(r, min, max) {
  const span = $u64($u64(max) - $u64(min) + 1n);
  return span === 0n ? r : $s64($u64(min) + (($u64(r) * span) >> 64n));
}
//# pplx_std_random_fraction_c
const pplx_std_random_fraction_c = (r) => Number($u64(r) >> 11n) / 9007199254740992;
//# pplx_std_random_secret_bytes_c
function pplx_std_random_secret_bytes_c(n) {
  const b = new Uint8Array(n);
  for (let i = 0; i < n; i += 8) {
    let w = $u64($r_secret());
    for (let k = i; k < i + 8 && k < n; k++) { b[k] = Number(w & 255n); w >>= 8n; }
  }
  return b;
}
//# pplx_std_random_secret_c
const pplx_std_random_secret_c = () => $s64($r_secret());
//# pplx_std_time_now_c
const pplx_std_time_now_c = () => BigInt(Date.now()) * 1000000n;
//# pplx_std_time_monotonic_c
const pplx_std_time_monotonic_c = () => Math.round(performance.now() * 1e6);
//# $dl_at pplx_std_time_deadline_c pplx_std_time_set_deadline_c pplx_std_time_deadline_passed_c
let $dl_at = 0;
const pplx_std_time_deadline_c = () => $dl_at;
function pplx_std_time_set_deadline_c(at) { $dl_at = at < 0 ? 0 : at; }
const pplx_std_time_deadline_passed_c = () => $dl_at !== 0 && pplx_std_time_monotonic_c() >= $dl_at;
//# pplx_std_time_sleep_c
// The one place where code of a page waits by itself.
function* pplx_std_time_sleep_c(ns) {
  let ms = Number(ns) / 1e6;
  if ($dl_at !== 0) ms = Math.min(ms, Number($dl_at) / 1e6 - performance.now());
  if (ms <= 0) return;
  $flush();
  const end = performance.now() + ms;
  for (let left = ms; left > 0; left = end - performance.now())
    yield new Promise((go) => setTimeout(go, Math.min(Math.ceil(left), 2000000000)));
}
//# pplx_std_time_days_c
function pplx_std_time_days_c(y, m, d) {
  if (m <= 2) y--;
  const era = Math.floor(y / 400), yoe = y - era * 400;
  const doy = Math.trunc((153 * (m + (m > 2 ? -3 : 9)) + 2) / 5) + d - 1;
  return era * 146097 + yoe * 365 + Math.trunc(yoe / 4) - Math.trunc(yoe / 100) + doy - 719468;
}
//# $civil pplx_std_time_year_of pplx_std_time_month_of pplx_std_time_day_of
function $civil(z) {
  z += 719468;
  const era = Math.floor(z / 146097), doe = z - era * 146097;
  const yoe = Math.trunc((doe - Math.trunc(doe / 1460) + Math.trunc(doe / 36524) - Math.trunc(doe / 146096)) / 365);
  const doy = doe - (365 * yoe + Math.trunc(yoe / 4) - Math.trunc(yoe / 100)), mp = Math.trunc((5 * doy + 2) / 153);
  const m = mp < 10 ? mp + 3 : mp - 9;
  return [yoe + era * 400 + (m <= 2 ? 1 : 0), m, doy - Math.trunc((153 * mp + 2) / 5) + 1];
}
const pplx_std_time_year_of = (n) => $civil(n)[0], pplx_std_time_month_of = (n) => $civil(n)[1], pplx_std_time_day_of = (n) => $civil(n)[2];
//# $zones
// Time zones, from the browser's own data; 0 is UTC.
const $zones = [{ name: "UTC", f: null, at: 0, off: 0 }];
//# pplx_std_time_load_c
function pplx_std_time_load_c(name) {
  const i = $zones.findIndex((z) => z.name === name);
  if (i >= 0) return i;
  if (!/^[A-Z][A-Za-z0-9_+-]*(\/[A-Z][A-Za-z0-9_+-]*)*$/.test(name) || name.length > 200) return -1;
  try {
    const f = new Intl.DateTimeFormat("en-US", { timeZone: name, hourCycle: "h23", era: "short", year: "numeric", month: "numeric", day: "numeric", hour: "numeric", minute: "numeric", second: "numeric" });
    return $zones.push({ name, f, at: NaN, off: 0 }) - 1;
  } catch { return -1; }
}
//# pplx_std_time_local_c
function pplx_std_time_local_c() {
  const h = pplx_std_time_load_c(Intl.DateTimeFormat().resolvedOptions().timeZone || "UTC");
  return h < 0 ? 0 : h;
}
//# pplx_std_time_zone_name
const pplx_std_time_zone_name = (h) => ($zones[h] || $zones[0]).name;
//# pplx_std_time_offset_c
function pplx_std_time_offset_c(h, t) {
  const z = $zones[h];
  if (!z || !z.f) return 0;
  if (z.at === t) return z.off;
  // The browser knows the times of 270,000 years; the rules at the ends
  // hold for the rest.
  const at = Math.max(-8.6e12, Math.min(8.6e12, Number(t))), p = {};
  for (const x of z.f.formatToParts(at * 1000)) p[x.type] = x.value;
  const y = p.era[0] === "B" ? 1 - p.year : Number(p.year);
  const d = new Date(0);
  d.setUTCFullYear(y, p.month - 1, p.day);
  d.setUTCHours(p.hour, p.minute, p.second);
  z.at = t;
  return z.off = d.getTime() / 1000 - at;
}
//# pplx_std_time_to_utc_c
function pplx_std_time_to_utc_c(h, wall) {
  if (h <= 0) return wall;
  wall = Number(wall);
  const off = pplx_std_time_offset_c, before = off(h, wall - 86400), after = off(h, wall + 86400);
  const a = wall - before, b = wall - after, ok1 = off(h, a) === before, ok2 = off(h, b) === after;
  return ok1 && ok2 ? Math.min(a, b) : ok1 || !ok2 ? a : b;
}
//# $json
const $json = { line: 0, col: 0, text: "", bad: false, scan: 0 };
//# pplx_std_json_err_line pplx_std_json_err_column pplx_std_json_err_text
const pplx_std_json_err_line = () => $json.line, pplx_std_json_err_column = () => $json.col, pplx_std_json_err_text = () => $json.text;
//# pplx_std_json_bad
const pplx_std_json_bad = () => $json.bad;
//# pplx_std_json_parse_c
function pplx_std_json_parse_c(t, most) {
  const out = [], n = t.length;
  let i = t.charCodeAt(0) === 0xfeff ? 1 : 0, line = 1, start = i, depth = 0;
  class Stop {}
  const fail = (what) => {
    $json.line = line;
    $json.col = Array.from(t.slice(start, i)).length + 1;
    $json.text = what;
    throw new Stop();
  };
  const ws = () => {
    for (; i < n; i++) {
      const c = t.charCodeAt(i);
      if (c === 10) { line++; start = i + 1; } else if (c !== 32 && c !== 9 && c !== 13) break;
    }
  };
  const hex = () => {
    const h = t.slice(i, i + 4);
    if (!/^[0-9a-fA-F]{4}$/.test(h)) return -1;
    i += 4;
    return parseInt(h, 16);
  };
  const str = () => {
    let s = "", from = i;
    for (;;) {
      if (i >= n) fail("the text ends inside a string");
      const c = t.charCodeAt(i);
      if (c === 34) { s += t.slice(from, i++); return s; }
      if (c < 32) fail(c === 10 ? "a string runs past the end of the line" : "a control character inside a string must be escaped");
      if (c !== 92) { i++; continue; }
      s += t.slice(from, i++);
      from = i;
      if (i >= n) continue;
      const at = i - 1, e = t[i++];
      if (e === "u") {
        const half = "a \\u escape gives half of a character with no other half";
        const v = hex();
        if (v < 0) { i = at; fail("\\u must be followed by four hex digits"); }
        if (v >= 0xd800 && v < 0xdc00) {
          if (t[i] === "\\" && t[i + 1] === "u") {
            i += 2;
            const lo = hex();
            if (lo >= 0xdc00 && lo < 0xe000) { s += String.fromCharCode(v, lo); from = i; continue; }
          }
          i = at;
          fail(half);
        }
        if (v >= 0xdc00 && v < 0xe000) { i = at; fail(half); }
        s += String.fromCharCode(v);
      } else {
        const k = "\"\\/bfnrt".indexOf(e);
        if (k < 0) { i = at; fail("unknown escape in a string"); }
        s += "\"\\/\b\f\n\r\t"[k];
      }
      from = i;
    }
  };
  const digit = () => { const c = t.charCodeAt(i); return c >= 48 && c <= 57; };
  const value = () => {
    ws();
    if (i >= n) fail("expected a value, found the end of the text");
    const c = t[i];
    if (c === "{" || c === "[") {
      if (++depth > most) fail("the document is nested more than " + most + " levels deep");
      const obj = c === "{", close = obj ? "}" : "]", at = out.push("") - 1;
      let count = 0;
      i++;
      ws();
      if (t[i] === close) i++;
      else for (;;) {
        if (obj) {
          ws();
          if (t[i] !== "\"") fail(i >= n ? "the text ends inside an object" : "expected a key in double quotes");
          i++;
          out.push("k" + str());
          ws();
          if (t[i] !== ":") fail("expected `:` after the key");
          i++;
        }
        value();
        count++;
        ws();
        if (t[i] === ",") { i++; continue; }
        if (t[i] === close) { i++; break; }
        fail(i >= n ? (obj ? "the text ends inside an object" : "the text ends inside an array") : (obj ? "expected `,` or `}`" : "expected `,` or `]`"));
      }
      depth--;
      out[at] = (obj ? "o" : "a") + count;
      return;
    }
    if (c === "\"") { i++; out.push("s" + str()); return; }
    if (c === "-" || digit()) {
      const from = i;
      if (c === "-") i++;
      if (!digit()) fail("expected a digit");
      if (t[i] === "0") { i++; if (digit()) fail("a number cannot start with 0"); } else while (digit()) i++;
      if (t[i] === ".") { i++; if (!digit()) fail("expected a digit after `.`"); while (digit()) i++; }
      if (t[i] === "e" || t[i] === "E") {
        i++;
        if (t[i] === "+" || t[i] === "-") i++;
        if (!digit()) fail("expected a digit in the exponent");
        while (digit()) i++;
      }
      out.push("#" + t.slice(from, i));
      return;
    }
    for (const w of ["null", "true", "false"]) if (t.startsWith(w, i)) { i += w.length; out.push(w[0]); return; }
    fail(c === "'" ? "strings take double quotes" : c === "}" || c === "]" ? "expected a value; a `,` before a closing bracket is not allowed" : "expected a value");
  };
  try {
    value();
    ws();
    if (i < n) fail("expected the end of the text after the value");
  } catch (e) {
    if (e instanceof Stop) return [];
    throw e;
  }
  return out;
}
//# pplx_std_json_quote
function pplx_std_json_quote(s) {
  if (!/["\\\x00-\x1f]/.test(s)) return "\"" + s + "\"";
  return "\"" + s.replace(/["\\\x00-\x1f]/g, (c) => {
    const k = "\"\\\n\r\t\b\f".indexOf(c);
    return k < 0 ? "\\u" + c.charCodeAt(0).toString(16).padStart(4, "0") : "\\" + "\"\\nrtbf"[k];
  }) + "\"";
}
//# pplx_std_json_duration_c
function pplx_std_json_duration_c(s) {
  const bad = !/^-?([0-9]+(ms|us|ns|\xb5s|h|m|s))+$/.test(s);
  let v = 0n;
  if (!bad) for (const m of s.matchAll(/([0-9]+)(ms|us|ns|\xb5s|h|m|s)/g)) v += BigInt(m[1]) * { ms: 1000000n, us: 1000n, ns: 1n, "\xb5s": 1000n, h: 3600000000000n, m: 60000000000n, s: 1000000000n }[m[2]];
  $json.bad = bad || v > 9223372036854775807n;
  return $json.bad ? 0 : $norm(s[0] === "-" ? -v : v);
}
//# pplx_std_json_scan_c pplx_std_json_scan_state
function pplx_std_json_scan_c(b, start, state, eof) {
  const n = b.length;
  const tok = (c) => c >= 48 && c <= 57 || c >= 97 && c <= 122 || c >= 65 && c <= 90 || c === 45 || c === 43 || c === 46;
  let i = start, depth = Math.floor(state / 16), started = state & 1, esc = state >> 1 & 1, ins = state >> 2 & 1, bare = state >> 3 & 1;
  if (!started) {
    if (i >= n) { $json.scan = 0; return eof ? -2 : -1; }
    const c = b[i];
    started = 1;
    if (c === 123 || c === 91) { depth = 1; i++; } else if (c === 34) { ins = 1; i++; } else if (tok(c)) bare = 1; else return -2;
  }
  for (; i < n; i++) {
    const c = b[i];
    if (ins) {
      if (esc) esc = 0;
      else if (c === 92) esc = 1;
      else if (c === 34) { ins = 0; if (depth === 0) return i + 1; }
    } else if (bare) {
      if (!tok(c)) return i;
    } else if (c === 34) ins = 1;
    else if (c === 123 || c === 91) depth++;
    else if (c === 125 || c === 93) { if (--depth === 0) return i + 1; }
  }
  if (bare && eof) return n;
  $json.scan = depth * 16 + (bare << 3 | ins << 2 | esc << 1 | started);
  return -1;
}
const pplx_std_json_scan_state = () => $json.scan;
//# pplx_std_json_skip_ws_c
function pplx_std_json_skip_ws_c(b, i) {
  i = i < 0 ? 0 : i;
  while (i < b.length && (b[i] === 32 || b[i] === 9 || b[i] === 10 || b[i] === 13)) i++;
  return i;
}
//# pplx_std_json_byte_c
const pplx_std_json_byte_c = (b, i) => i >= 0 && i < b.length ? b[i] : -1;
//# pplx_std_json_newlines_c
function pplx_std_json_newlines_c(b, from, to) {
  let k = 0;
  for (let i = from < 0 ? 0 : from; i < to && i < b.length; i++) if (b[i] === 10) k++;
  return k;
}
//# pplx_std_json_column_c
function pplx_std_json_column_c(b, from, to, col) {
  for (let i = from < 0 ? 0 : from; i < to && i < b.length; i++) if (b[i] === 10) col = 1; else if ((b[i] & 0xc0) !== 0x80) col++;
  return col;
}
//# $log pplx_std_log_set_sink_c pplx_std_log_write_c
const $log = { line: 8192, cap: 0, day: -1, bytes: 0, dropped: 0 };
function pplx_std_log_set_sink_c(fd, line, day) { Object.assign($log, { line: Math.max(line, 64), cap: Math.max(day, 0), day: -1, bytes: 0, dropped: 0 }); }
function pplx_std_log_write_c(level, text) {
  const now = new Date(), day = Math.floor(now / 86400000), head = now.toISOString().slice(0, 19) + "Z " + level.slice(0, 16) + " ";
  let s = head, size = head.length;
  for (const ch of text) {
    const c = ch.codePointAt(0);
    const e = c === 10 ? "\\n" : c === 9 ? "\\t" : c === 13 ? "\\r" : c === 92 ? "\\\\" : c < 32 || c === 127 ? "\\x" + c.toString(16).padStart(2, "0") : ch;
    const n = e.length > 1 && e !== ch ? e.length : c < 128 ? 1 : c < 2048 ? 2 : c < 65536 ? 3 : 4;
    if (size + n > $log.line - 4) { s += "..."; size += 3; break; }
    s += e;
    size += n;
  }
  s += "\n";
  size++;
  if (day !== $log.day) {
    if ($log.dropped > 0) $err(head.slice(0, 20) + " note " + $log.dropped + " lines dropped past the day's cap\n");
    Object.assign($log, { day, bytes: 0, dropped: 0 });
  }
  if ($log.cap > 0 && $log.bytes + size > $log.cap) { $log.dropped++; return false; }
  $log.bytes += size;
  $err(s);
  return true;
}
//# $enc pplx_std_encoding_bad pplx_std_encoding_bad_at
const $enc = { bad: false, at: 0 };
const pplx_std_encoding_bad = () => $enc.bad, pplx_std_encoding_bad_at = () => $enc.at;
//# pplx_std_encoding_base64_c
function pplx_std_encoding_base64_c(b, url, pad) {
  let s = "";
  for (let i = 0; i < b.length; i += 8192) s += String.fromCharCode.apply(null, b.subarray(i, i + 8192));
  s = btoa(s);
  if (url) s = s.replace(/\+/g, "-").replace(/\//g, "_");
  return pad ? s : s.replace(/=+$/, "");
}
//# pplx_std_encoding_unbase64_c
function pplx_std_encoding_unbase64_c(s, mode) {
  const text = s.replace(/={1,2}$/, ""), pad = s.length - text.length, left = text.length % 4;
  const set = mode === 0 ? /^[A-Za-z0-9+/]*$/ : mode === 1 ? /^[A-Za-z0-9_-]*$/ : /^[A-Za-z0-9+/_-]*$/;
  $enc.bad = !set.test(text) || (mode === 0 && s.length % 4 !== 0) || (mode !== 2 && pad > 0 && s.length % 4 !== 0) || left === 1;
  if ($enc.bad) return $nob;
  const std = text.replace(/-/g, "+").replace(/_/g, "/"), bin = atob(std), b = new Uint8Array(bin.length);
  for (let i = 0; i < b.length; i++) b[i] = bin.charCodeAt(i);
  if (mode !== 2 && left > 0 && btoa(bin).replace(/=+$/, "") !== std) { $enc.bad = true; return $nob; }
  return b;
}
//# $hex2 pplx_std_encoding_hex_c
const $hex2 = Array.from({ length: 256 }, (_, i) => i.toString(16).padStart(2, "0"));
function pplx_std_encoding_hex_c(b) { let s = ""; for (let i = 0; i < b.length; i++) s += $hex2[b[i]]; return s; }
//# pplx_std_encoding_unhex_c
function pplx_std_encoding_unhex_c(s) {
  $enc.bad = s.length % 2 !== 0 || !/^[0-9a-fA-F]*$/.test(s);
  if ($enc.bad) return $nob;
  const b = new Uint8Array(s.length / 2);
  for (let i = 0; i < b.length; i++) b[i] = parseInt(s.slice(2 * i, 2 * i + 2), 16);
  return b;
}
//# $hash_in $hash_out
function $hash_in(b) {
  const n = Math.floor((b.length + 72) / 64) * 64, m = new Uint8Array(n), v = new DataView(m.buffer);
  m.set(b);
  m[b.length] = 0x80;
  v.setUint32(n - 8, Math.floor(b.length / 536870912));
  v.setUint32(n - 4, b.length * 8 >>> 0);
  return v;
}
function $hash_out(h) {
  const b = new Uint8Array(h.length * 4), v = new DataView(b.buffer);
  h.forEach((x, i) => v.setUint32(4 * i, x >>> 0));
  return b;
}
//# $sha512_k
const $sha512_k = "428a2f98d728ae227137449123ef65cdb5c0fbcfec4d3b2fe9b5dba58189dbbc3956c25bf348b53859f111f1b605d019923f82a4af194f9bab1c5ed5da6d8118d807aa98a303024212835b0145706fbe243185be4ee4b28c550c7dc3d5ffb4e272be5d74f27b896f80deb1fe3b1696b19bdc06a725c71235c19bf174cf692694e49b69c19ef14ad2efbe4786384f25e30fc19dc68b8cd5b5240ca1cc77ac9c652de92c6f592b02754a7484aa6ea6e4835cb0a9dcbd41fbd476f988da831153b5983e5152ee66dfaba831c66d2db43210b00327c898fb213fbf597fc7beef0ee4c6e00bf33da88fc2d5a79147930aa72506ca6351e003826f142929670a0e6e7027b70a8546d22ffc2e1b21385c26c9264d2c6dfc5ac42aed53380d139d95b3df650a73548baf63de766a0abb3c77b2a881c2c92e47edaee692722c851482353ba2bfe8a14cf10364a81a664bbc423001c24b8b70d0f89791c76c51a30654be30d192e819d6ef5218d69906245565a910f40e35855771202a106aa07032bbd1b819a4c116b8d2d0c81e376c085141ab532748774cdf8eeb9934b0bcb5e19b48a8391c0cb3c5c95a634ed8aa4ae3418acb5b9cca4f7763e373682e6ff3d6b2b8a3748f82ee5defb2fc78a5636f43172f6084c87814a1f0ab728cc702081a6439ec90befffa23631e28a4506cebde82bde9bef9a3f7b2c67915c67178f2e372532bca273eceea26619cd186b8c721c0c207eada7dd6cde0eb1ef57d4f7fee6ed17806f067aa72176fba0a637dc5a2c898a6113f9804bef90dae1b710b35131c471b28db77f523047d8432caab7b40c724933c9ebe0a15c9bebc431d67c49c100d4c4cc5d4becb3e42b6597f299cfc657e2a5fcb6fab3ad6faec6c44198c4a475817".match(/.{16}/g).map((x) => BigInt("0x" + x));
//# pplx_std_hash_sha512_c
function pplx_std_hash_sha512_c(data) {
  const n = Math.floor((data.length + 144) / 128) * 128, m = new Uint8Array(n), v = new DataView(m.buffer);
  m.set(data);
  m[data.length] = 0x80;
  v.setBigUint64(n - 8, BigInt(data.length) * 8n);
  const h = "6a09e667f3bcc908bb67ae8584caa73b3c6ef372fe94f82ba54ff53a5f1d36f1510e527fade682d19b05688c2b3e6c1f1f83d9abfb41bd6b5be0cd19137e2179".match(/.{16}/g).map((x) => BigInt("0x" + x)), w = [];
  const cut = (x) => BigInt.asUintN(64, x), ror = (x, k) => x >> k | cut(x << 64n - k);
  for (let at = 0; at < n; at += 128) {
    for (let i = 0; i < 80; i++) {
      if (i < 16) { w[i] = v.getBigUint64(at + 8 * i); continue; }
      const a = w[i - 15], b = w[i - 2];
      w[i] = cut(w[i - 16] + (ror(a, 1n) ^ ror(a, 8n) ^ a >> 7n) + w[i - 7] + (ror(b, 19n) ^ ror(b, 61n) ^ b >> 6n));
    }
    let [a, b, c, d, e, f, g, z] = h;
    for (let i = 0; i < 80; i++) {
      const x = z + (ror(e, 14n) ^ ror(e, 18n) ^ ror(e, 41n)) + (e & f ^ cut(~e) & g) + $sha512_k[i] + w[i];
      const y = (ror(a, 28n) ^ ror(a, 34n) ^ ror(a, 39n)) + (a & b ^ a & c ^ b & c);
      z = g; g = f; f = e; e = cut(d + x); d = c; c = b; b = a; a = cut(x + y);
    }
    [a, b, c, d, e, f, g, z].forEach((x, i) => { h[i] = cut(h[i] + x); });
  }
  const out = new DataView(new ArrayBuffer(64));
  h.forEach((x, i) => out.setBigUint64(8 * i, x));
  return new Uint8Array(out.buffer);
}
//# pplx_std_hash_pad_c
function pplx_std_hash_pad_c(key, size, mask) {
  const b = new Uint8Array(Number(size)).fill(Number(mask));
  key.forEach((x, i) => { b[i] ^= x; });
  return b;
}
//# pplx_std_hash_equal_c
function pplx_std_hash_equal_c(a, b) {
  let d = a.length ^ b.length;
  for (let i = 0; i < a.length && i < b.length; i++) d |= a[i] ^ b[i];
  return d === 0;
}
//# pplx_std_hash_sha1_c
function pplx_std_hash_sha1_c(data) {
  const v = $hash_in(data), h = [0x67452301, 0xefcdab89, 0x98badcfe, 0x10325476, 0xc3d2e1f0], w = new Int32Array(80);
  const rol = (x, n) => x << n | x >>> 32 - n;
  for (let at = 0; at < v.byteLength; at += 64) {
    for (let i = 0; i < 80; i++) w[i] = i < 16 ? v.getInt32(at + 4 * i) : rol(w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16], 1);
    let [a, b, c, d, e] = h;
    for (let i = 0; i < 80; i++) {
      const f = i < 20 ? (b & c | ~b & d) + 0x5a827999 : i < 40 ? (b ^ c ^ d) + 0x6ed9eba1 : i < 60 ? (b & c | b & d | c & d) + 0x8f1bbcdc : (b ^ c ^ d) + 0xca62c1d6;
      const t = rol(a, 5) + f + e + w[i] | 0;
      e = d; d = c; c = rol(b, 30); b = a; a = t;
    }
    [a, b, c, d, e].forEach((x, i) => { h[i] = h[i] + x | 0; });
  }
  return $hash_out(h);
}
//# pplx_std_hash_sha256_c $sha_k
const $sha_k = (() => {
  // The first 32 bits of the fractions of the cube and square roots of
  // the first primes.
  const k = [], h = [];
  for (let p = 2; k.length < 64; p++) {
    let prime = true;
    for (let q = 2; q * q <= p; q++) if (p % q === 0) prime = false;
    if (!prime) continue;
    if (h.length < 8) h.push((Math.sqrt(p) % 1) * 4294967296 | 0);
    k.push((Math.cbrt(p) % 1) * 4294967296 | 0);
  }
  return { k, h };
})();
function pplx_std_hash_sha256_c(data) {
  const v = $hash_in(data), H = $sha_k.h.slice(), k = $sha_k.k, w = new Int32Array(64);
  const ror = (x, n) => x >>> n | x << 32 - n;
  for (let at = 0; at < v.byteLength; at += 64) {
    for (let i = 0; i < 64; i++) {
      if (i < 16) { w[i] = v.getInt32(at + 4 * i); continue; }
      const x = w[i - 15], y = w[i - 2];
      w[i] = w[i - 16] + (ror(x, 7) ^ ror(x, 18) ^ x >>> 3) + w[i - 7] + (ror(y, 17) ^ ror(y, 19) ^ y >>> 10);
    }
    let [a, b, c, d, e, f, g, h] = H;
    for (let i = 0; i < 64; i++) {
      const t = h + (ror(e, 6) ^ ror(e, 11) ^ ror(e, 25)) + (e & f ^ ~e & g) + k[i] + w[i] | 0;
      const u = (ror(a, 2) ^ ror(a, 13) ^ ror(a, 22)) + (a & b ^ a & c ^ b & c) | 0;
      h = g; g = f; f = e; e = d + t | 0; d = c; c = b; b = a; a = t + u | 0;
    }
    [a, b, c, d, e, f, g, h].forEach((x, i) => { H[i] = H[i] + x | 0; });
  }
  return $hash_out(H);
}
//# $cs $cs_alias $cs_high
// Charsets: the upper half of each single-byte one, as runs of characters
// that follow each other (`first.count`, in hexadecimal; 0 is none).
const $cs = [["utf-8"], ["us-ascii"], ["utf-16"], ["utf-16le"], ["utf-16be"],
  ["iso-8859-1", "80.80"],
  ["iso-8859-2", "80.21 104 2d8 141 a4 13d 15a a7.2 160 15e 164 179 ad 17d 17b b0 105 2db 142 b4 13e 15b 2c7 b8 161 15f 165 17a 2dd 17e 17c 154 c1.2 102 c4 139 106 c7 10c c9 118 cb 11a cd.2 10e 110 143 147 d3.2 150 d6.2 158 16e da 170 dc.2 162 df 155 e1.2 103 e4 13a 107 e7 10d e9 119 eb 11b ed.2 10f 111 144 148 f3.2 151 f6.2 159 16f fa 171 fc.2 163 2d9"],
  ["iso-8859-3", "80.21 126 2d8 a3.2 0 124 a7.2 130 15e 11e 134 ad 0 17b b0 127 b2.4 125 b7.2 131 15f 11f 135 bd 0 17c c0.3 0 c4 10a 108 c7.9 0 d1.4 120 d6.2 11c d9.4 16c 15c df.4 0 e4 10b 109 e7.9 0 f1.4 121 f6.2 11d f9.4 16d 15d 2d9"],
  ["iso-8859-4", "80.21 104 138 156 a4 128 13b a7.2 160 112 122 166 ad 17d af.2 105 2db 157 b4 129 13c 2c7 b8 161 113 123 167 14a 17e 14b 100 c1.6 12e 10c c9 118 cb 116 cd.2 12a 110 145 14c 136 d4.5 172 da.3 168 16a df 101 e1.6 12f 10d e9 119 eb 117 ed.2 12b 111 146 14d 137 f4.5 173 fa.3 169 16b 2d9"],
  ["iso-8859-5", "80.21 401.c ad 40e.42 2116 451.c a7 45e.2"],
  ["iso-8859-6", "80.21 0.3 a4 0.7 60c ad 0.d 61b 0.3 61f 0 621.1a 0.5 640.13 0.d"],
  ["iso-8859-7", "80.21 2018.2 a3 20ac 20af a6.4 37a ab.3 0 2015 b0.4 384.3 b7 388.3 bb 38c bd 38e.14 0 3a3.2c 0"],
  ["iso-8859-8", "80.21 0 a2.8 d7 ab.f f7 bb.4 0.20 2017 5d0.1b 0.2 200e.2 0"],
  ["iso-8859-9", "80.50 11e d1.c 130 15e df.11 11f f1.c 131 15f ff"],
  ["iso-8859-10", "80.21 104 112 122 12a 128 136 a7 13b 110 160 166 17d ad 16a 14a b0 105 113 123 12b 129 137 b7 13c 111 161 167 17e 2015 16b 14b 100 c1.6 12e 10c c9 118 cb 116 cd.4 145 14c d3.4 168 d8 172 da.6 101 e1.6 12f 10d e9 119 eb 117 ed.4 146 14d f3.4 169 f8 173 fa.5 138"],
  ["iso-8859-11", "80.21 e01.3a 0.4 e3f.1d 0.4"],
  ["iso-8859-13", "80.21 201d a2.3 201e a6.2 d8 a9 156 ab.4 c6 b0.4 201c b5.3 f8 b9 157 bb.4 e6 104 12e 100 106 c4.2 118 112 10c c9 179 116 122 136 12a 13b 160 143 145 d3 14c d5.3 172 141 15a 16a dc 17b 17d df 105 12f 101 107 e4.2 119 113 10d e9 17a 117 123 137 12b 13c 161 144 146 f3 14d f5.3 173 142 15b 16b fc 17c 17e 2019"],
  ["iso-8859-14", "80.21 1e02.2 a3 10a.2 1e0a a7 1e80 a9 1e82 1e0b 1ef2 ad.2 178 1e1e.2 120.2 1e40.2 b6 1e56 1e81 1e57 1e83 1e60 1ef3 1e84.2 1e61 c0.10 174 d1.6 1e6a d8.6 176 df.11 175 f1.6 1e6b f8.6 177 ff"],
  ["iso-8859-15", "80.24 20ac a5 160 a7 161 a9.b 17d b5.3 17e b9.3 152.2 178 bf.41"],
  ["iso-8859-16", "80.21 104.2 141 20ac 201e 160 a7 161 a9 218 ab 179 ad 17a.2 b0.2 10c 142 17d 201d b6.2 17e 10d 219 bb 152.2 178 17c c0.3 102 c4 106 c6.a 110 143 d2.3 150 d6 15a 170 d9.4 118 21a df.4 103 e4 107 e6.a 111 144 f2.3 151 f6 15b 171 f9.4 119 21b ff"],
  ["windows-1250", "20ac 0 201a 0 201e 2026 2020.2 0 2030 160 2039 15a 164 17d 179 0 2018.2 201c.2 2022 2013.2 0 2122 161 203a 15b 165 17e 17a a0 2c7 2d8 141 a4 104 a6.4 15e ab.4 17b b0.2 2db 142 b4.5 105 15f bb 13d 2dd 13e 17c 154 c1.2 102 c4 139 106 c7 10c c9 118 cb 11a cd.2 10e 110 143 147 d3.2 150 d6.2 158 16e da 170 dc.2 162 df 155 e1.2 103 e4 13a 107 e7 10d e9 119 eb 11b ed.2 10f 111 144 148 f3.2 151 f6.2 159 16f fa 171 fc.2 163 2d9"],
  ["windows-1251", "402.2 201a 453 201e 2026 2020.2 20ac 2030 409 2039 40a 40c 40b 40f 452 2018.2 201c.2 2022 2013.2 0 2122 459 203a 45a 45c 45b 45f a0 40e 45e 408 a4 490 a6.2 401 a9 404 ab.4 407 b0.2 406 456 491 b5.3 451 2116 454 bb 458 405 455 457 410.40"],
  ["windows-1252", "20ac 0 201a 192 201e 2026 2020.2 2c6 2030 160 2039 152 0 17d 0.2 2018.2 201c.2 2022 2013.2 2dc 2122 161 203a 153 0 17e 178 a0.60"],
  ["windows-1253", "20ac 0 201a 192 201e 2026 2020.2 0 2030 0 2039 0.5 2018.2 201c.2 2022 2013.2 0 2122 0 203a 0.4 a0 385.2 a3.7 0 ab.4 2015 b0.4 384 b5.3 388.3 bb 38c bd 38e.14 0 3a3.2c 0"],
  ["windows-1254", "20ac 0 201a 192 201e 2026 2020.2 2c6 2030 160 2039 152 0.4 2018.2 201c.2 2022 2013.2 2dc 2122 161 203a 153 0.2 178 a0.30 11e d1.c 130 15e df.11 11f f1.c 131 15f ff"],
  ["windows-1255", "20ac 0 201a 192 201e 2026 2020.2 2c6 2030 0 2039 0.5 2018.2 201c.2 2022 2013.2 2dc 2122 0 203a 0.4 a0.4 20aa a5.5 d7 ab.f f7 bb.5 5b0.a 0 5bb.9 5f0.5 0.7 5d0.1b 0.2 200e.2 0"],
  ["windows-1256", "20ac 67e 201a 192 201e 2026 2020.2 2c6 2030 679 2039 152 686 698 688 6af 2018.2 201c.2 2022 2013.2 6a9 2122 691 203a 153 200c.2 6ba a0 60c a2.8 6be ab.f 61b bb.4 61f 6c1 621.16 d7 637.4 640.4 e0 644 e2 645.4 e7.5 649.2 ee.2 64b.4 f4 64f.2 f7 651 f9 652 fb.2 200e.2 6d2"],
  ["windows-1257", "20ac 0 201a 0 201e 2026 2020.2 0 2030 0 2039 0 a8 2c7 b8 0 2018.2 201c.2 2022 2013.2 0 2122 0 203a 0 af 2db 0 a0 0 a2.3 0 a6.2 d8 a9 156 ab.4 c6 b0.8 f8 b9 157 bb.4 e6 104 12e 100 106 c4.2 118 112 10c c9 179 116 122 136 12a 13b 160 143 145 d3 14c d5.3 172 141 15a 16a dc 17b 17d df 105 12f 101 107 e4.2 119 113 10d e9 17a 117 123 137 12b 13c 161 144 146 f3 14d f5.3 173 142 15b 16b fc 17c 17e 2d9"],
  ["windows-1258", "20ac 0 201a 192 201e 2026 2020.2 2c6 2030 0 2039 152 0.4 2018.2 201c.2 2022 2013.2 2dc 2122 0 203a 153 0.2 178 a0.23 102 c4.8 300 cd.3 110 d1 309 d3.2 1a0 d6.7 1af 303 df.4 103 e4.8 301 ed.3 111 f1 323 f3.2 1a1 f6.7 1b0 20ab ff"],
  ["windows-874", "20ac 0.4 2026 0.b 2018.2 201c.2 2022 2013.2 0.8 a0 e01.3a 0.4 e3f.1d 0.4"],
  ["koi8-r", "2500 2502 250c 2510 2514 2518 251c 2524 252c 2534 253c 2580 2584 2588 258c 2590.4 2320 25a0 2219.2 2248 2264.2 a0 2321 b0 b2 b7 f7 2550.3 451 2553.f 401 2562.b a9 44e 430.2 446 434.2 444 433 445 438.8 44f 440.4 436 432 44c 44b 437 448 44d 449 447 44a 42e 410.2 426 414.2 424 413 425 418.8 42f 420.4 416 412 42c 42b 417 428 42d 429 427 42a"],
  ["koi8-u", "2500 2502 250c 2510 2514 2518 251c 2524 252c 2534 253c 2580 2584 2588 258c 2590.4 2320 25a0 2219.2 2248 2264.2 a0 2321 b0 b2 b7 f7 2550.3 451 454 2554 456.2 2557.5 491 255d.5 401 404 2563 406.2 2566.5 490 256c a9 44e 430.2 446 434.2 444 433 445 438.8 44f 440.4 436 432 44c 44b 437 448 44d 449 447 44a 42e 410.2 426 414.2 424 413 425 418.8 42f 420.4 416 412 42c 42b 417 428 42d 429 427 42a"],
  ["macintosh", "c4.2 c7 c9 d1 d6 dc e1 e0 e2 e4 e3 e5 e7 e9 e8 ea.2 ed ec ee.2 f1 f3 f2 f4 f6 f5 fa f9 fb.2 2020 b0 a2.2 a7 2022 b6 df ae a9 2122 b4 a8 2260 c6 d8 221e b1 2264.2 a5 b5 2202 2211 220f 3c0 222b aa ba 3a9 e6 f8 bf a1 ac 221a 192 2248 2206 ab bb 2026 a0 c0 c3 d5 152.2 2013.2 201c.2 2018.2 f7 25ca ff 178 2044 20ac 2039.2 fb01.2 2021 b7 201a 201e 2030 c2 ca c1 cb c8 cd.3 cc d3.2 f8ff d2 da.2 d9 131 2c6 2dc af 2d8.3 b8 2dd 2db 2c7"]];
const $cs_alias = "utf8=utf-8 ascii=us-ascii usascii=us-ascii ansix3.41968=us-ascii utf16=utf-16 utf16le=utf-16le utf16be=utf-16be latin1=iso-8859-1 l1=iso-8859-1 latin2=iso-8859-2 l2=iso-8859-2 latin3=iso-8859-3 l3=iso-8859-3 latin4=iso-8859-4 l4=iso-8859-4 cyrillic=iso-8859-5 arabic=iso-8859-6 greek=iso-8859-7 hebrew=iso-8859-8 latin5=iso-8859-9 l5=iso-8859-9 latin6=iso-8859-10 l6=iso-8859-10 tis620=iso-8859-11 latin7=iso-8859-13 l7=iso-8859-13 latin8=iso-8859-14 l8=iso-8859-14 latin9=iso-8859-15 l9=iso-8859-15 latin10=iso-8859-16 l10=iso-8859-16 koi8r=koi8-r koi8u=koi8-u macroman=macintosh mac=macintosh dos874=windows-874".split(" ").map((x) => x.split("="));
function $cs_high(id) {
  const c = $cs[id];
  if (!c || !c[1]) return new Array(128).fill(0);
  if (c.length === 2) c.push(c[1].split(" ").flatMap((r) => {
    const [a, n] = r.split(".").map((x) => parseInt(x, 16));
    return Array.from({ length: n || 1 }, (_, i) => a ? a + i : 0);
  }));
  return c[2];
}
//# pplx_std_encoding_charset_c
function pplx_std_encoding_charset_c(name) {
  const key = (s) => s.replace(/[A-Z]/g, (c) => c.toLowerCase()).replace(/[-_ ]/g, "");
  const find = (k) => $cs.findIndex((c) => key(c[0]) === k);
  const k = key(name);
  if (k === "" || k.length > 39) return -1;
  const id = find(k);
  if (id >= 0) return id;
  const other = $cs_alias.find((a) => a[0] === k);
  if (other) return find(key(other[1]));
  const page = /^x?cp(.*)$/.exec(k);
  return page ? find("windows" + page[1]) : -1;
}
//# pplx_std_encoding_charset_count
const pplx_std_encoding_charset_count = () => $cs.length;
//# pplx_std_encoding_charset_name_c
const pplx_std_encoding_charset_name_c = (id) => $cs[id] ? $cs[id][0] : "";
//# $utf8_one
// How many bytes at `i` are one character of UTF-8; 0 when they are none.
function $utf8_one(b, i) {
  const c = b[i], n = c < 0x80 ? 1 : c >= 0xc2 && c < 0xe0 ? 2 : c >= 0xe0 && c < 0xf0 ? 3 : c >= 0xf0 && c < 0xf5 ? 4 : 0;
  if (n < 2) return n;
  if (i + n > b.length) return 0;
  for (let k = 1; k < n; k++) if ((b[i + k] & 0xc0) !== 0x80) return 0;
  const d = b[i + 1];
  return c === 0xe0 && d < 0xa0 || c === 0xed && d > 0x9f || c === 0xf0 && d < 0x90 || c === 0xf4 && d > 0x8f ? 0 : n;
}
//# pplx_std_encoding_decode_c
function pplx_std_encoding_decode_c(b, id, replace) {
  $enc.bad = false;
  $enc.at = 0;
  if (b.length === 0 || !$cs[id]) return "";
  const fail = (at) => { $enc.bad = true; $enc.at = at; return ""; };
  let s = "", i = 0;
  if (id === 0) {
    let from = 0;
    while (i < b.length) {
      const k = $utf8_one(b, i);
      if (k > 0) { i += k; continue; }
      if (!replace) return fail(i);
      s += $y2s(b.subarray(from, i++)) + "\ufffd";
      while (i < b.length && (b[i] & 0xc0) === 0x80 && $utf8_one(b, i) === 0) i++;
      from = i;
    }
    return s + $y2s(b.subarray(from));
  }
  if (id <= 4 && id >= 2) {
    let little = id === 3;
    if (id === 2 && b.length >= 2) {
      if (b[0] === 0xff && b[1] === 0xfe) { little = true; i = 2; } else if (b[0] === 0xfe && b[1] === 0xff) i = 2;
    }
    const unit = (k) => little ? b[k] | b[k + 1] << 8 : b[k] << 8 | b[k + 1];
    for (; i < b.length; i += 2) {
      if (i + 1 >= b.length) return replace ? s + "\ufffd" : fail(i);
      const c = unit(i);
      if (c >= 0xd800 && c < 0xdc00 && i + 3 < b.length) {
        const d = unit(i + 2);
        if (d >= 0xdc00 && d < 0xe000) { s += String.fromCharCode(c, d); i += 2; continue; }
      }
      if (c >= 0xd800 && c < 0xe000) {
        if (!replace) return fail(i);
        s += "\ufffd";
      } else s += String.fromCharCode(c);
    }
    return s;
  }
  const high = $cs_high(id);
  for (; i < b.length; i++) {
    const c = b[i] < 0x80 ? b[i] : high[b[i] - 0x80];
    if (c === 0 && b[i] !== 0) {
      if (!replace) return fail(i);
      s += "\ufffd";
    } else s += String.fromCharCode(c);
  }
  return s;
}
//# pplx_std_encoding_encode_c
function pplx_std_encoding_encode_c(s, id, replace) {
  $enc.bad = false;
  $enc.at = 0;
  if (!$cs[id]) return $nob;
  if (id === 0) return $bytes(s);
  const out = id === 2 ? [0xfe, 0xff] : [];
  if (id >= 2 && id <= 4) {
    for (let i = 0; i < s.length; i++) {
      const c = s.charCodeAt(i);
      if (id === 3) out.push(c & 255, c >> 8); else out.push(c >> 8, c & 255);
    }
    return Uint8Array.from(out);
  }
  const high = $cs_high(id);
  let at = 0;
  for (const ch of s) {
    const c = ch.codePointAt(0), k = c < 0x80 ? c : high.indexOf(c);
    if (k < 0 && !replace) { $enc.bad = true; $enc.at = at; return $nob; }
    out.push(k < 0 ? 63 : c < 0x80 ? k : k + 0x80);
    at += $blen(ch);
  }
  return Uint8Array.from(out);
}
//# $asked pplx_std_http_client_answer_status pplx_std_http_client_answer_text pplx_std_http_client_answer_headers pplx_std_http_client_answer_body
// What the last `ask` gave, which the program reads before it waits again.
let $asked = { status: 0, text: "", headers: [], body: $nob };
const pplx_std_http_client_answer_status = () => $asked.status, pplx_std_http_client_answer_text = () => $asked.text;
const pplx_std_http_client_answer_headers = () => $asked.headers, pplx_std_http_client_answer_body = () => $asked.body;
//# $ask
// The time limit is for each wait, as natively: for the head of the answer and
// for each part of its body.
async function $ask(url, method, pairs, body, limit, max, stop = new AbortController()) {
  const fail = (text) => ({ kind: 2, text: "cannot ask " + url + ": " + text });
  const page = typeof location === "object" && location ? location.href : undefined;
  let to;
  try { to = new URL(url, page); } catch (e) { return { kind: 2, text: "`" + url + "` is not an http or https address" }; }
  if (to.protocol !== "http:" && to.protocol !== "https:") return { kind: 2, text: "`" + url + "` is not an http or https address" };
  if (to.username || to.password) return { kind: 2, text: "`" + url + "` has a user name in it; send it in a header instead" };
  if (body.length && (method === "GET" || method === "HEAD")) return fail("a browser sends no body with " + method);
  const headers = new globalThis.Headers();
  try {
    for (let i = 0; i < pairs.length; i += 2) if (!/^(host|content-length|connection|transfer-encoding)$/i.test(pairs[i])) headers.append(pairs[i], pairs[i + 1]);
  } catch (e) { return fail("a header has a character that no header can have"); }
  if (body.length && !headers.has("content-type")) headers.set("content-type", "application/octet-stream");
  let timer = 0, late = false;
  const wait = () => {
    clearTimeout(timer);
    let ms = limit;
    if ($dl_at !== 0) ms = Math.min(ms, Number($dl_at) / 1e6 - performance.now());
    timer = setTimeout(() => { late = true; stop.abort(); }, Math.max(0, Math.min(ms, 2000000000)));
  };
  try {
    wait();
    const r = await globalThis.fetch(to.href, { method, headers, body: body.length ? body : undefined, signal: stop.signal });
    const out = { kind: 0, status: r.status, text: r.statusText, headers: [...r.headers].flat(), body: $nob };
    if (!r.body) return out;
    const from = r.body.getReader(), parts = [];
    let size = 0;
    for (;;) {
      wait();
      const { done, value } = await from.read();
      if (done) break;
      size += value.length;
      if (size > max) { stop.abort(); return fail("the answer is larger than " + max + " bytes"); }
      parts.push(value);
    }
    out.body = new Uint8Array(size);
    let at = 0;
    for (const p of parts) { out.body.set(p, at); at += p.length; }
    return out;
  } catch (e) {
    if (late) return { kind: 1, text: "cannot ask " + url + ": the time ran out" };
    const other = page !== undefined && to.origin !== new URL(page).origin;
    return fail(other ? "the server cannot be reached, or it does not let this page read its answer (CORS)" : "the server cannot be reached");
  } finally { clearTimeout(timer); }
}
//# pplx_std_http_client_ask
function* pplx_std_http_client_ask(url, method, pairs, body, limit, max) {
  $flush();
  const r = yield $ask(url, method, pairs, body, limit, max);
  $asked = r;
  return r.kind;
}
//# pplx_std_translate_browser_browser_languages
const pplx_std_translate_browser_browser_languages = () => {
  if ($host.node || typeof navigator !== "object") return "";
  const all = navigator.languages && navigator.languages.length ? navigator.languages : [navigator.language || ""];
  return [...all].join(":");
};
