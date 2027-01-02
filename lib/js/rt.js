// The runtime of the programs that ppljs makes. Each part starts with a
// line `//# name …` that lists what it defines; a script gets the parts it
// uses. `selfhost/jsgen/gen.ppl` says how values look.
let $files = [];
//# $host $out $flush $err $buf $size
// Where the program runs: a page, or node for the tests. `echo` goes to the
// console a line at a time, or to what `ppl_host` of the page gives.
const $host = (() => {
  const own = globalThis.ppl_host || {};
  const node = typeof process === "object" && process.versions && process.versions.node && typeof document === "undefined";
  if (node) {
    const fs = process.getBuiltinModule ? process.getBuiltinModule("fs") : require("fs");
    const all = (fd, data) => {
      const b = typeof data === "string" ? new TextEncoder().encode(data) : data;
      let at = 0;
      while (at < b.length) {
        try { at += fs.writeSync(fd, b, at); } catch (e) { if (e.code !== "EAGAIN") throw e; }
      }
    };
    return Object.assign({
      node: fs, args: process.argv.slice(1), env: process.env,
      out: (b) => all(1, b), err: (s) => all(2, s), exit: (n) => { process.exitCode = n; process.exit(n); },
    }, own);
  }
  let line = "", eline = "";
  const td = new TextDecoder();
  return Object.assign({
    node: null, args: ["program"], env: {},
    out: (b) => {
      line += typeof b === "string" ? b : td.decode(b);
      const i = line.lastIndexOf("\n");
      if (i >= 0) { console.log(line.slice(0, i)); line = line.slice(i + 1); }
    },
    err: (s) => {
      eline += s;
      const i = eline.lastIndexOf("\n");
      if (i >= 0) { console.error(eline.slice(0, i)); eline = eline.slice(i + 1); }
    },
    exit: () => { if (line) { console.log(line); line = ""; } },
  }, own);
})();
let $buf = [], $size = 0;
function $out(x) {
  $buf.push(x);
  $size += x.length;
  if ($size > 16384 || $host.node === null) $flush();
}
function $flush() {
  if (!$buf.length) return;
  const b = $buf;
  $buf = [];
  $size = 0;
  if (b.every((x) => typeof x === "string")) $host.out(b.join(""));
  else for (const x of b) $host.out(x);
}
function $err(s) {
  $flush();
  $host.err(s);
}
//# $echo
function $echo(s) { if (s !== "") $out(s); }
//# $echo_bytes
function $echo_bytes(b) { if (b.length) $out(b); }
//# $Exit $exit
class $Exit { constructor(code) { this.code = code; } }
function $exit(code) { throw new $Exit(code); }
//# $file $lineno
const $file = (at) => at ? $files[Math.floor(at / 1048576)] : "";
const $lineno = (at) => at % 1048576;
//# $Panic $panic
class $Panic extends Error {
  constructor(text, at) { super(text); this.name = "panic"; this.at = at; }
}
function $panic(text, at) { throw new $Panic(text, at); }
//# $assert_fail
function $assert_fail(at, text) { $panic(text === "" ? "assertion failed" : "assertion failed: " + text, at); }
//# $start $end $report $on_end
// Runs `main`, which waits when it is a generator, and ends the program
// with its status.
let $on_end = null;
function $report(e) {
  if (e instanceof $Exit) return e.code;
  if ($on_end && $on_end(e)) return 101;
  if (e instanceof $Panic) {
    $err("panic: " + e.message + "\n" + (e.at ? "  at " + $file(e.at) + ":" + $lineno(e.at) + "\n" : ""));
    return 101;
  }
  if (e instanceof RangeError && /call stack/i.test(e.message)) {
    $err("panic: stack overflow: the calls are nested too deeply, or never end\n");
    return 101;
  }
  throw e;
}
function $end(code) {
  $flush();
  let n = Number(BigInt.asUintN(8, BigInt(code)));
  if (n === 0 && code != 0) n = 1;
  $host.exit(n);
}
function $start(main) {
  // A program that a page started waits for its files.
  if ($host.link && !$host.link.ready) { $host.link.go = () => $start(main); return; }
  let r;
  try {
    r = main();
    if (typeof r !== "object") return $end(r);
  } catch (e) {
    return $end($report(e));
  }
  $go(r).then($end, (e) => $end($report(e)));
}
//# $go
// Runs a function that waits: it yields a promise for each wait, and gets
// what the promise gives.
function $go(g) {
  return new Promise((done, fail) => {
    const step = (v) => {
      try {
        for (;;) {
          const r = g.next(v);
          if (r.done) return done(r.value);
          if (r.value && typeof r.value.then === "function") return void r.value.then(step, fail);
          v = r.value;
        }
      } catch (e) { fail(e); }
    };
    step();
  });
}
//# $Err $error
// A plain error; the class of each error record extends it.
class $Err {
  constructor(message, cause, file, line, func) {
    this.$ = 0;
    this.message = message;
    this.cause = cause;
    this.file = file;
    this.line = line;
    this.func = func;
  }
}
function $error(text, at, func) { return new $Err(text, "", $file(at), $lineno(at), func); }
//# $cause $wrap
function $cause(e) {
  return e.message + " (" + e.file + ":" + e.line + ")" + (typeof e.cause === "string" && e.cause ? "; caused by: " + e.cause : "");
}
function $wrap(e, text, file, line, func) {
  const cause = $cause(e);
  const w = typeof e.cause === "string" ? Object.assign(Object.create(Object.getPrototypeOf(e)), e) : new $Err("", "", "", 0, "");
  w.$ = 0;
  w.message = text; w.cause = cause; w.file = file; w.line = line; w.func = func;
  return w;
}
//# $top_error
function $top_error(e) {
  let s = "error: ";
  for (let c = e; c; c = c.cause) {
    if (typeof c === "string") {
      // The text that `wrap` keeps: `message (file:line)`, each time.
      for (const x of c.split("; caused by: ")) s += "caused by: " + x.replace(/ \(([^()]*:\d+)\)$/, "\n  at $1") + "\n";
      break;
    }
    if (!(c instanceof $Err)) break;
    s += (c === e ? "" : "caused by: ") + c.message + "\n  at " + c.file + ":" + c.line + "\n";
  }
  $err(s);
  $exit(1);
}
//# $index_error
function $index_error(R, i, n, at, func) {
  return new R("index " + i + " out of range for length " + n, "", $file(at), $lineno(at), func, i, n);
}
//# $B
// A member of a union that looks like another one, with its type.
class $B { constructor(t, v) { this.t = t; this.v = v; } }
//# $T $tv
class $T {}
const $tv = new $T();
//# $Obj $is $close $holds
class $Obj {}
const $is = (x, name) => typeof x === "object" && x !== null && x[name] === 1;
// What open values hold (`@holds`), for resources that objects or closures refer to.
let $holds = [];
// Closes a resource once: its `destruct`, then the resources it owns.
function $close(o) {
  if (!o || o.$gone) return;
  if (o.$used) $panic("a `" + o.$name + "` is closed while it is used through an object or a closure that refers to it", 0);
  o.$gone = true;
  o.$end();
  if ($holds.length) $holds = $holds.filter(h => h.by !== o);
}
//# $use $let
function $use(o, name, at) {
  if (!o || o.$gone) $panic("the resource in `" + name + "` is already closed", at);
  o.$used = (o.$used | 0) + 1;
  return o;
}
function $let(o) { if (o) o.$used--; }
//# $hold_add $hold_test $hold_bug
function $hold_add(by, what, id, fn, at) {
  if (by instanceof $Obj) $holds.push({ by, what, id, fn, at });
}
function $hold_bug(h, name, at) {
  $panic("`" + name + "` is held: the `" + h.by.$name + "` that `" + h.fn + "` gave on line " + $lineno(h.at) + " is still open", at);
}
function $hold_test(o, at, name, fine, inside) {
  if (!$holds.length) return o;
  for (const h of $holds) if (h.what === o && !fine.includes(h.id)) $hold_bug(h, name, at);
  if (inside) {
    for (const v of Object.values(o)) if (v instanceof $Obj && v.$end) $hold_test(v, at, name, [], true);
  }
  return o;
}
//# $id $ids $id_n
const $ids = new WeakMap();
let $id_n = 0;
function $id(o) {
  let n = $ids.get(o);
  if (n === undefined) $ids.set(o, n = ++$id_n * 16);
  return n;
}
//# $s $su
// Marks a value as held by more than one place, for good.
function $s(x) { x.$ |= 1; return x; }
function $su(x) {
  if (typeof x === "object" && x !== null && !(x instanceof $Obj) && !(x instanceof Uint8Array)) {
    if (x instanceof $B) $su(x.v); else x.$ |= 1;
  }
  return x;
}
//# $pin $unpin
// The same until `$unpin`.
function $pin(x) { if (typeof x === "object" && x !== null) x.$ = (x.$ | 0) + 2; }
function $unpin(x) { if (typeof x === "object" && x !== null) x.$ -= 2; }
//# $mark
function $mark(a, share) { for (let i = 0; i < a.length; i++) share(a[i]); return a; }
//# $mall
function $mall(m, share) { for (const v of m.values()) share(v); return m; }
//# $cpa
function $cpa(a, share) { for (let i = 0; i < a.length; i++) share(a[i]); return a.slice(); }
//# $cpm
function $cpm(m, share) {
  if (share) for (const v of m.values()) share(v);
  return m instanceof $KM ? m.$copy() : new Map(m);
}
//# $cps
function $cps(s) { return s instanceof $KS ? s.$copy() : new Set(s); }
//# $KM $mkm
// A map whose keys are records, bytes and the like: by the text that
// stands for each.
class $KM extends Map {
  constructor(kf) { super(); this.kf = kf; }
  get(k) { const e = super.get(this.kf(k)); return e === undefined ? undefined : e[1]; }
  has(k) { return super.has(this.kf(k)); }
  set(k, v) {
    const t = this.kf(k), e = super.get(t);
    if (e === undefined) super.set(t, [k, v]); else e[1] = v;
    return this;
  }
  delete(k) { return super.delete(this.kf(k)); }
  entries() { return super.values(); }
  *keys() { for (const e of super.values()) yield e[0]; }
  *values() { for (const e of super.values()) yield e[1]; }
  [Symbol.iterator]() { return super.values(); }
  $copy() { const m = new $KM(this.kf); for (const e of super.values()) m.set(e[0], e[1]); return m; }
}
function $mkm(kf, list) { const m = new $KM(kf); for (const e of list) m.set(e[0], e[1]); return m; }
//# $KS $mks
class $KS extends Set {
  constructor(kf) { super(); this.kf = kf; this.m = new Map(); }
  get size() { return this.m === undefined ? 0 : this.m.size; }
  has(k) { return this.m.has(this.kf(k)); }
  add(k) { const t = this.kf(k); if (!this.m.has(t)) this.m.set(t, k); return this; }
  delete(k) { return this.m.delete(this.kf(k)); }
  clear() { this.m.clear(); }
  keys() { return this.m.values(); }
  values() { return this.m.values(); }
  [Symbol.iterator]() { return this.m.values(); }
  $copy() { const s = new $KS(this.kf); for (const k of this.m.values()) s.add(k); return s; }
}
function $mks(kf, list) { const s = new $KS(kf); for (const k of list) s.add(k); return s; }
//# $kp $kt $kb $kd $kl $ku $ident
// Texts that stand for keys.
const $kp = (x) => typeof x === "string" || typeof x === "number" ? x : typeof x === "bigint" ? x + "n" : String(x);
const $kt = (x) => typeof x === "string" ? x.length + ":" + x : x + ",";
const $kb = (b) => { let s = ""; for (let i = 0; i < b.length; i++) s += String.fromCharCode(b[i]); return s; };
const $kd = (d) => { let c = d.c, s = d.s; while (s > 0 && c % 10n === 0n) { c /= 10n; s--; } return c + "e" + (c === 0n ? 0 : s); };
const $kl = (a, f) => { let s = ""; for (const x of a) s += $kt(f(x)); return s; };
const $ku = (m, f, g) => {
  const list = [];
  if (g) for (const [k, v] of m.entries()) list.push($kt(f(k)) + $kt(g(v)));
  else for (const k of m) list.push($kt(f(k)));
  return list.sort().join("");
};
const $ident = (x) => "#" + $id(x);
//# $same
const $same = (a, b) => a === b;
//# $beq
function $beq(a, b) {
  if (a.length !== b.length) return false;
  for (let i = 0; i < a.length; i++) if (a[i] !== b[i]) return false;
  return true;
}
//# $aeq
function $aeq(a, b, eq) {
  if (a.length !== b.length) return false;
  for (let i = 0; i < a.length; i++) if (!eq(a[i], b[i])) return false;
  return true;
}
//# $meq
function $meq(a, b, eq) {
  if (a.size !== b.size) return false;
  for (const [k, v] of a.entries()) if (!b.has(k) || !eq(v, b.get(k))) return false;
  return true;
}
//# $zeq
function $zeq(a, b) {
  if (a.size !== b.size) return false;
  for (const k of a) if (!b.has(k)) return false;
  return true;
}
//# $lo $hi $kinds $norm $big
// Whole numbers. `k` numbers the types: int8, int16, int32, int64, uint8,
// uint16, uint32, uint64, int128, uint128.
const $lo = [-128, -32768, -2147483648, -(2n ** 63n), 0, 0, 0, 0, -(2n ** 127n), 0];
const $hi = [127, 32767, 2147483647, 2n ** 63n - 1n, 255, 65535, 4294967295, 2n ** 64n - 1n, 2n ** 127n - 1n, 2n ** 128n - 1n];
const $kinds = ["int8", "int16", "int32", "int", "uint8", "uint16", "uint32", "uint64", "int128", "uint128"];
// A BigInt as a value: a number when it is near enough to zero.
const $norm = (v) => v >= -9007199254740991n && v <= 9007199254740991n ? Number(v) : v;
//# $slow
function $slow(k, op, a, b, at) {
  a = BigInt(a);
  b = BigInt(b);
  const v = op === "+" ? a + b : op === "-" ? a - b : a * b;
  if (v < $lo[k] || v > $hi[k]) $panic("integer overflow in " + op, at);
  return $norm(v);
}
//# $add
function $add(a, b, at) {
  if (typeof a === "number" && typeof b === "number") {
    const r = a + b;
    if (r >= -9007199254740991 && r <= 9007199254740991) return r;
  }
  return $slow(3, "+", a, b, at);
}
//# $sub
function $sub(a, b, at) {
  if (typeof a === "number" && typeof b === "number") {
    const r = a - b;
    if (r >= -9007199254740991 && r <= 9007199254740991) return r;
  }
  return $slow(3, "-", a, b, at);
}
//# $mul
function $mul(a, b, at) {
  if (typeof a === "number" && typeof b === "number") {
    const r = a * b;
    if (r >= -9007199254740991 && r <= 9007199254740991) return r + 0;
  }
  return $slow(3, "*", a, b, at);
}
//# $div
function $div(a, b, at) {
  if (typeof a === "number" && typeof b === "number" && b !== 0) return Math.trunc(a / b) + 0;
  return $divk(3, a, b, at);
}
//# $rem
// Exact: both are whole and below 2^53. It is quicker than `%` on numbers
// that are not of 32 bits.
function $rem(a, b, at) {
  if (typeof a === "number" && typeof b === "number" && b !== 0) return a - Math.trunc(a / b) * b;
  return $remk(3, a, b, at);
}
//# $divk
function $divk(k, a, b, at) {
  if (typeof a === "number" && typeof b === "number") {
    if (b === 0) $panic("division by zero", at);
    if (b === -1 && a === $lo[k]) $panic("integer overflow in /", at);
    return Math.trunc(a / b) + 0;
  }
  if (b == 0) $panic("division by zero", at);
  const v = BigInt(a) / BigInt(b);
  if (v > $hi[k]) $panic("integer overflow in /", at);
  return $norm(v);
}
//# $remk
function $remk(k, a, b, at) {
  if (b == 0) $panic("division by zero in %", at);
  if (typeof a === "number" && typeof b === "number") return a % b + 0;
  return $norm(BigInt(a) % BigInt(b));
}
//# $addk
function $addk(k, a, b, at) {
  if (typeof a === "number" && typeof b === "number") {
    const r = a + b;
    if (r >= -9007199254740991 && r <= 9007199254740991 && r >= $lo[k] && r <= $hi[k]) return r;
  }
  return $slow(k, "+", a, b, at);
}
//# $subk
function $subk(k, a, b, at) {
  if (typeof a === "number" && typeof b === "number") {
    const r = a - b;
    if (r >= -9007199254740991 && r <= 9007199254740991 && r >= $lo[k] && r <= $hi[k]) return r;
  }
  return $slow(k, "-", a, b, at);
}
//# $mulk
function $mulk(k, a, b, at) {
  if (typeof a === "number" && typeof b === "number") {
    const r = a * b;
    if (r >= -9007199254740991 && r <= 9007199254740991 && r >= $lo[k] && r <= $hi[k]) return r + 0;
  }
  return $slow(k, "*", a, b, at);
}
//# $neg
function $neg(a, at) { return $sub(0, a, at); }
//# $negk
function $negk(k, a, at) { return $subk(k, 0, a, at); }
//# $wrapi
// `@wrapping` (section 5.4): modulo two to the power of the width.
function $wrapi(k, op, a, b, at) {
  const w = $bits[k];
  if (op === "**") {
    if (b < 0) $panic("negative exponent in **", at);
    let r = 1n;
    let m = BigInt(a);
    for (let n = BigInt(b); n > 0n; n >>= 1n) {
      if (n & 1n) r = BigInt.asUintN(w, r * m);
      m = BigInt.asUintN(w, m * m);
    }
    return $norm($lo[k] < 0 ? BigInt.asIntN(w, r) : r);
  }
  if (typeof a === "number" && typeof b === "number") {
    const r = op === "+" ? a + b : op === "-" ? a - b : a * b;
    if (r >= -9007199254740991 && r <= 9007199254740991) {
      if (r >= $lo[k] && r <= $hi[k]) return r + 0;
      if (w <= 32) {
        const m = 2 ** w;
        const u = r - Math.floor(r / m) * m;
        return $lo[k] < 0 && u >= m / 2 ? u - m : u;
      }
    }
  }
  a = BigInt(a);
  b = BigInt(b);
  const v = op === "+" ? a + b : op === "-" ? a - b : a * b;
  return $norm($lo[k] < 0 ? BigInt.asIntN(w, v) : BigInt.asUintN(w, v));
}
//# $next
const $next = (a) => typeof a === "number" && a < 9007199254740991 ? a + 1 : BigInt(a) + 1n;
//# $pow
function $pow(a, b, at) { return $powk(3, a, b, at); }
//# $powk
function $powk(k, a, b, at) {
  if (b < 0) $panic("negative exponent in **", at);
  const r = Number(a) ** Number(b);
  if (r >= -9007199254740991 && r <= 9007199254740991 && r >= $lo[k] && r <= $hi[k]) return r + 0;
  if (a != 1 && a != -1 && a != 0 && b > 128) $panic("integer overflow in **", at);
  const v = BigInt(a) ** BigInt(b);
  if (v < $lo[k] || v > $hi[k]) $panic("integer overflow in **", at);
  return $norm(v);
}
//# $ipow
function $ipow(k, a, b, at) {
  if (b < 0) $panic("pow: the exponent is negative", at);
  let r = 1;
  while (b > 0) {
    if (b % 2 === 1) r = $mulk(k, r, a, at);
    b = Math.floor(b / 2);
    if (b > 0) a = $mulk(k, a, a, at);
  }
  return r;
}
//# $bits
const $bits = [8, 16, 32, 64, 8, 16, 32, 64, 128, 128];
//# $shl
function $shl(a, n, at) { return $shlk(3, a, n, at); }
//# $shr
function $shr(a, n, at) { return $shrk(3, a, n, at); }
//# $shlk
function $shlk(k, a, n, at) {
  const w = $bits[k];
  if (n < 0 || n >= w) $panic("shift amount out of range", at);
  if (w === 64 && typeof a === "number") {
    const r = a * 2 ** n;
    if (r >= -9007199254740991 && r <= 9007199254740991) return r;
  }
  const v = BigInt(a) << BigInt(n);
  return $norm($lo[k] < 0 ? BigInt.asIntN(w, v) : BigInt.asUintN(w, v));
}
//# $shrk
function $shrk(k, a, n, at) {
  if (n < 0 || n >= $bits[k]) $panic("shift amount out of range", at);
  if (typeof a === "number") return (a | 0) === a ? (n > 31 ? (a < 0 ? -1 : 0) : a >> n) : Math.floor(a / 2 ** n);
  return $norm(BigInt(a) >> BigInt(n));
}
//# $and
function $and(a, b) {
  if (typeof a === "number" && typeof b === "number") {
    if ((a | 0) === a && (b | 0) === b) return a & b;
    return (Math.floor(a / 4294967296) & Math.floor(b / 4294967296)) * 4294967296 + ((a & b) >>> 0);
  }
  return $norm(BigInt(a) & BigInt(b));
}
//# $or
function $or(a, b) {
  if (typeof a === "number" && typeof b === "number") {
    if ((a | 0) === a && (b | 0) === b) return a | b;
    return (Math.floor(a / 4294967296) | Math.floor(b / 4294967296)) * 4294967296 + ((a | b) >>> 0);
  }
  return $norm(BigInt(a) | BigInt(b));
}
//# $xor
function $xor(a, b) {
  if (typeof a === "number" && typeof b === "number") {
    if ((a | 0) === a && (b | 0) === b) return a ^ b;
    return (Math.floor(a / 4294967296) ^ Math.floor(b / 4294967296)) * 4294967296 + ((a ^ b) >>> 0);
  }
  return $norm(BigInt(a) ^ BigInt(b));
}
//# $notk
function $notk(k, a) {
  if ($lo[k] < 0) return typeof a === "number" ? -1 - a : $norm(-1n - a);
  return $norm(BigInt($hi[k]) - BigInt(a));
}
//# $abs
function $abs(k, a, at) { return a < 0 ? $negk(k, a, at) : a; }
//# $imin
const $imin = (a, b) => a < b ? a : b;
//# $imax
const $imax = (a, b) => a > b ? a : b;
//# $clamp
function $clamp(a, lo, hi, at) {
  if (lo > hi) $panic("clamp: the low end is above the high end", at);
  return a < lo ? lo : a > hi ? hi : a;
}
//# $cmp
const $cmp = (a, b) => a < b ? -1 : a > b ? 1 : 0;
//# $i2f
const $i2f = (a) => typeof a === "number" ? a + 0 : Number(a);
//# $i2i
function $i2i(k, a, at) {
  if (a < $lo[k] || a > $hi[k]) $panic("integer overflow in conversion to " + $kinds[k], at);
  return a;
}
//# $f2i
function $f2i(k, x, at) {
  if (Number.isFinite(x)) {
    const v = Math.trunc(x);
    if (v >= -9007199254740991 && v <= 9007199254740991) {
      if (v >= $lo[k] && v <= $hi[k]) return v + 0;
    } else {
      const b = BigInt(v);
      if (b >= $lo[k] && b <= $hi[k]) return b;
    }
  }
  $panic("float value out of range for the integer type", at);
}
//# $checked
function $checked(k, op, a, b, R, at, func) {
  const fail = (why) => new R(op + ": " + why, "", $file(at), $lineno(at), func);
  a = BigInt(a);
  b = BigInt(b);
  if ((op === "div" || op === "rem") && b === 0n) return fail("division by zero");
  const v = op === "add" ? a + b : op === "sub" ? a - b : op === "mul" ? a * b : op === "div" ? a / b : op === "neg" ? -a : a % b;
  if (v < $lo[k] || v > $hi[k] || op === "rem" && b === -1n && $lo[k] < 0 && a === BigInt($lo[k])) return fail("the result does not fit in `" + $kinds[k] + "`");
  return $norm(v);
}
//# $to_base
function $to_base(a, base, at) {
  if (base < 2 || base > 36) $panic("to_base: the base " + base + " is not from 2 to 36", at);
  return a.toString(base);
}
//# $pint
function $pint(k, s, at, func) {
  if (/^-?[0-9]+$/.test(s) && (s[0] !== "-" || $lo[k] < 0)) {
    if (s.length < 16) {
      const v = Number(s) + 0;
      if (v >= $lo[k] && v <= $hi[k]) return v;
    } else {
      const v = BigInt(s);
      if (v >= $lo[k] && v <= $hi[k]) return $norm(v);
    }
  }
  return $error("cannot convert \"" + s + "\" to " + $kinds[k], at, func);
}
//# $pflt $to32
function $pflt(s, single, at, func) {
  const m = /^[+-]?(?:(?:[0-9]+\.?[0-9]*|\.[0-9]+)(?:[eE][+-]?[0-9]+)?|(inf(?:inity)?)|(nan))$/i.exec(s);
  if (!m) return $error("cannot convert \"" + s + "\" to " + (single ? "float32" : "float"), at, func);
  const v = m[1] ? (s[0] === "-" ? -Infinity : Infinity) : m[2] ? NaN : Number(s);
  return single ? $to32(s, v) : v;
}
// Text to a float32, rounded once: `v` is the text as a float.
function $to32(s, v) {
  const f = Math.fround(v);
  if (f === v || !Number.isFinite(v)) return f;
  // Only a float halfway between two float32 values may round wrong.
  const up = f < v;
  const step = Math.fround(up ? f + (v - f) * 2 : f - (f - v) * 2);
  if (step === f || !Number.isFinite(step) || (f + step) / 2 !== v) return f;
  const m = /^([+-]?)([0-9]*)\.?([0-9]*)(?:[eE]([+-]?[0-9]+))?$/.exec(s);
  const exact = (d, e) => [BigInt(d) * (e > 0 ? 10n ** BigInt(e) : 1n), e < 0 ? 10n ** BigInt(-e) : 1n];
  const [a, b] = exact(m[2] + m[3], Number(m[4] || 0) - m[3].length);
  let x = Math.abs(v), k = 0;
  while (x % 1 !== 0) { x *= 2; k++; }
  const l = a << BigInt(k), r = BigInt(x) * b;
  if (l === r) return f;
  return (l > r) === (Math.abs(f) > Math.abs(v)) ? f : step;
}
//# $aadd $cas
function $aadd(k, a, d, at) {
  const v = BigInt(a.v) + BigInt(d);
  if (v < $lo[k] || v > $hi[k]) $panic("integer overflow in atomic add", at);
  return a.v = $norm(v);
}
function $cas(a, old, now) {
  if (a.v !== old) return false;
  a.v = now;
  return true;
}
//# $powf
const $powf = (a, b) => a === 1 || b === 0 ? 1 : a === -1 && (b === Infinity || b === -Infinity) ? 1 : a ** b;
//# $fmin
const $fmin = (a, b) => a !== a ? b : b !== b ? a : Math.min(a, b);
//# $fmax
const $fmax = (a, b) => a !== a ? b : b !== b ? a : Math.max(a, b);
//# $fpow
const $fpow = (a, b) => $powf(a, b);
//# $fround
// Rounds the shortest text that reads back as x, half away from zero.
function $fround(x, digits) {
  if (!Number.isFinite(x) || x === 0 || digits > 400) return x;
  const neg = x < 0, zero = neg ? -0 : 0;
  if (digits < -400) return zero;
  const m = /^-?([0-9])(?:\.([0-9]+))?e([+-][0-9]+)$/.exec(x.toExponential());
  const d = m[1] + (m[2] || ""), ex = Number(m[3]), keep = ex + 1 + Number(digits);
  if (keep >= d.length) return x;
  if (keep < 0) return zero;
  let n = keep ? BigInt(d.slice(0, keep)) : 0n;
  if (d[keep] >= "5") n += 1n;
  if (n === 0n) return zero;
  return Number((neg ? "-" : "") + n + "e" + (ex + 1 - keep));
}
//# $ft $expo $plain
// A float as text: the shortest that reads back as the same number.
function $ft(x) {
  if (x !== x) return "NaN";
  if (x === Infinity) return "INF";
  if (x === -Infinity) return "-INF";
  if (x === 0) return Object.is(x, -0) ? "-0.0" : "0.0";
  const a = Math.abs(x);
  if (a >= 1e-4 && a < 1e15) {
    const s = String(x);
    if (s.includes("e")) return $plain(x);
    return s.includes(".") ? s : s + ".0";
  }
  return $expo(x.toExponential(), 15);
}
// d.ddde±x as C's %g writes it with as many digits as are needed, at least
// `prec`: with an exponent below 1e-4 and from 1e`digits` on.
function $expo(s, prec) {
  const m = /^(-?)([0-9])(?:\.([0-9]+))?e([+-][0-9]+)$/.exec(s);
  const d = m[2] + (m[3] || ""), e = Number(m[4]);
  if (e >= -4 && e < Math.max(prec, d.length)) {
    if (e < 0) return m[1] + "0." + "0".repeat(-e - 1) + d;
    const whole = d.slice(0, e + 1).padEnd(e + 1, "0"), rest = d.slice(e + 1);
    return m[1] + whole + "." + (rest || "0");
  }
  return m[1] + m[2] + (m[3] ? "." + m[3] : "") + "e" + e;
}
function $plain(x) { return $expo(x.toExponential(), 21); }
//# $ft32
function $ft32(x) {
  if (!Number.isFinite(x) || x === 0) return $ft(x);
  const from = Math.abs(x) < 1.1754943508222875e-38 ? 1 : 6;
  for (let p = from; p <= 17; p++) {
    const s = x.toExponential(p - 1);
    if (Math.fround(Number(s)) === x) {
      const t = s.replace(/\.?0+e/, "e");
      return $expo(t, p);
    }
  }
  return $ft(x);
}
//# $dt
// A duration as it is written in a program, such as 1h30m.
function $dt(ns) {
  if (ns == 0) return "0s";
  let s = "", v = BigInt(ns);
  if (v < 0n) { s = "-"; v = -v; }
  for (const [n, u] of [[3600000000000n, "h"], [60000000000n, "m"], [1000000000n, "s"], [1000000n, "ms"], [1000n, "us"], [1n, "ns"]]) {
    const k = v / n;
    if (k) { s += k + u; v -= k * n; }
  }
  return s;
}
//# $len $far $len_s $len_n
// Characters of a text. One of JavaScript is a UTF-16 unit, and a
// character past U+FFFF is two; a text without such has as many of both.
const $far = /[\ud800-\udbff]/;
let $len_s = "", $len_n = 0;
function $len(s) {
  if (s.length < 24) {
    let n = s.length;
    for (let i = 0; i < s.length; i++) if ((s.charCodeAt(i) & 0xfc00) === 0xd800) n--;
    return n;
  }
  if (s === $len_s) return $len_n;
  let n = s.length;
  if ($far.test(s)) for (let i = 0; i < s.length; i++) if ((s.charCodeAt(i) & 0xfc00) === 0xd800) n--;
  $len_s = s;
  $len_n = n;
  return n;
}
//# $off
// The unit where character `i` starts; and back.
function $off(s, i) {
  if ($len(s) === s.length) return i;
  let u = 0;
  while (i > 0 && u < s.length) { u += (s.charCodeAt(u) & 0xfc00) === 0xd800 ? 2 : 1; i--; }
  return u;
}
//# $chr
function $chr(s, u) {
  if ($len(s) === s.length) return u;
  let n = 0;
  for (let i = 0; i < u; i++) if ((s.charCodeAt(i) & 0xfc00) !== 0xdc00) n++;
  return n;
}
//# $sidx
function $sidx(s, i, at) {
  const n = $len(s);
  if (i < 0 || i >= n) $panic("string index " + i + " out of range for length " + n, at);
  return $s_get(s, i);
}
//# $s_get
function $s_get(s, i) {
  if (i < 0 || i >= $len(s)) return null;
  const u = $off(s, i);
  return (s.charCodeAt(u) & 0xfc00) === 0xd800 ? s.slice(u, u + 2) : s[u];
}
//# $s_slice
function $s_slice(s, a, b) {
  const n = $len(s);
  a = a < 0 ? 0 : a > n ? n : a;
  b = b === undefined || b === null || b > n ? n : b < 0 ? 0 : b;
  if (b <= a) return "";
  if (n === s.length) return s.slice(a, b);
  const u = $off(s, a);
  return s.slice(u, u + $off(s.slice(u), b - a));
}
//# $pos
const $pos = (p, n) => p < 0 ? (p + n < 0 ? 0 : p + n) : p > n ? n : p;
//# $s_find
function $s_find(s, x, from = 0) {
  const n = $len(s);
  if (from > n) return null;
  const at = s.indexOf(x, $off(s, $pos(from, n)));
  return at < 0 ? null : $chr(s, at);
}
//# $s_find_last
function $s_find_last(s, x) {
  const at = s.lastIndexOf(x);
  return at < 0 ? null : $chr(s, at);
}
//# $s_replace
function $s_replace(s, x, y, at) {
  if (x === "") $panic("replace: the text to replace is empty", at);
  return s.includes(x) ? s.split(x).join(y) : s;
}
//# $s_split
function $s_split(s, x, at) {
  if (x === "") $panic("split: the separator is empty", at);
  return s.split(x);
}
//# $s_repeat
function $s_repeat(s, n, at) {
  if (n < 0) $panic("repeat: the count is negative", at);
  if (s.length * Number(n) > 536870000) $panic("repeat: the result is too long", at);
  return s.repeat(Number(n));
}
//# $s_lower
const $s_lower = (s) => s.toLowerCase();
//# $s_upper
const $s_upper = (s) => s.toUpperCase();
//# $s_is_letter
const $s_is_letter = (s) => /^\p{Alphabetic}+$/u.test(s);
//# $space
const $space = "[\\t-\\r \\x85\\xa0\\u1680\\u2000-\\u200a\\u2028\\u2029\\u202f\\u205f\\u3000]+";
//# $s_trim_start $trs
const $trs = new RegExp("^" + $space);
const $s_trim_start = (s) => s.replace($trs, "");
//# $s_trim_end $is_sp
const $is_sp = new RegExp("^" + $space + "$");
function $s_trim_end(s) {
  let n = s.length;
  while (n > 0 && $is_sp.test(s[n - 1])) n--;
  return s.slice(0, n);
}
//# $s_trim
const $s_trim = (s) => $s_trim_end($s_trim_start(s));
//# $s_lines
function $s_lines(s) {
  if (s === "") return [];
  const a = s.split("\n");
  if (a[a.length - 1] === "") a.pop();
  else if (s.endsWith("\r")) { const l = a.pop(); return a.map((x) => x.endsWith("\r") ? x.slice(0, -1) : x).concat(l.slice(0, -1)); }
  return a.map((x) => x.endsWith("\r") ? x.slice(0, -1) : x);
}
//# $s_chars
const $s_chars = (s) => Array.from(s);
//# $s_pad_start
function $s_pad_start(s, n, w, at) { return $fill(s, n, w, at) + s; }
//# $s_pad_end
function $s_pad_end(s, n, w, at) { return s + $fill(s, n, w, at); }
//# $fill
function $fill(s, n, w, at) {
  const need = Number(n) - $len(s);
  if (need <= 0) return "";
  if (w === "") $panic("pad: the padding text is empty", at);
  const wn = $len(w);
  return w.repeat(Math.floor(need / wn)) + $s_slice(w, 0, need % wn);
}
//# $scmp
// By code points, which is not the order of UTF-16 units past U+D7FF.
function $scmp(a, b) {
  if (a === b) return 0;
  const n = Math.min(a.length, b.length);
  for (let i = 0; i < n; i++) {
    const x = a.charCodeAt(i), y = b.charCodeAt(i);
    if (x !== y) {
      if (x >= 0xd800 && y >= 0xd800 && (x < 0xe000) !== (y < 0xe000)) return x < 0xe000 ? 1 : -1;
      return x < y ? -1 : 1;
    }
  }
  return a.length < b.length ? -1 : 1;
}
//# $nob
const $nob = new Uint8Array(0);
//# $bytes $y2s $te $td
const $te = new TextEncoder(), $td = new TextDecoder("utf-8", { ignoreBOM: true });
const $bytes = (s) => $te.encode(s);
const $y2s = (b) => $td.decode(b);
//# $blen
function $blen(s) {
  let n = s.length;
  for (let i = 0; i < s.length; i++) {
    const c = s.charCodeAt(i);
    if (c > 127) n += c > 2047 && (c & 0xf800) !== 0xd800 ? 2 : 1;
  }
  return n;
}
//# $b64
function $b64(s) {
  const t = atob(s), b = new Uint8Array(t.length);
  for (let i = 0; i < t.length; i++) b[i] = t.charCodeAt(i);
  return b;
}
//# $from_utf8 $tdf
const $tdf = new TextDecoder("utf-8", { ignoreBOM: true, fatal: true });
function $from_utf8(b, at, func) {
  try { return $tdf.decode(b); } catch { return $error("the bytes are not valid UTF-8", at, func); }
}
//# $from_code_point
function $from_code_point(n, at, func) {
  return n >= 0 && n <= 0x10ffff && !(n >= 0xd800 && n < 0xe000) ? String.fromCodePoint(n) : $error("the number is not a Unicode code point", at, func);
}
//# $bat
function $bat(b, i, at) {
  if (!(i >= 0 && i < b.length)) $panic("bytes index " + i + " out of range for length " + b.length, at);
  return b[i];
}
//# $bjoin
function $bjoin(list, sep) {
  let n = list.length ? sep.length * (list.length - 1) : 0, at = 0;
  for (const b of list) n += b.length;
  const all = new Uint8Array(n);
  list.forEach((b, i) => {
    if (i) { all.set(sep, at); at += sep.length; }
    all.set(b, at);
    at += b.length;
  });
  return all;
}
//# $badd
// `b += x` again and again adds to the same buffer while there is room.
function $badd(a, b) {
  if (b.length === 0) return a;
  if (a.length === 0) return b;
  const n = a.length + b.length, end = a.byteOffset + a.length;
  if (a.buffer.$end === end && end + b.length <= a.buffer.byteLength) {
    new Uint8Array(a.buffer, end, b.length).set(b);
    a.buffer.$end = end + b.length;
    return new Uint8Array(a.buffer, a.byteOffset, n);
  }
  const r = new Uint8Array(Math.max(n * 2, 32));
  r.set(a);
  r.set(b, a.length);
  r.buffer.$end = n;
  return new Uint8Array(r.buffer, 0, n);
}
//# $b_search
function $b_search(b, x, from) {
  if (x.length === 0) return from <= b.length ? from : -1;
  for (let i = b.indexOf(x[0], from); i >= 0 && i + x.length <= b.length; i = b.indexOf(x[0], i + 1)) {
    let j = 1;
    while (j < x.length && b[i + j] === x[j]) j++;
    if (j === x.length) return i;
  }
  return -1;
}
//# $b_get
const $b_get = (b, i) => i >= 0 && i < b.length ? b[i] : null;
//# $b_contains
const $b_contains = (b, x) => $b_search(b, x, 0) >= 0;
//# $b_starts_with
const $b_starts_with = (b, x) => x.length <= b.length && $beq(b.subarray(0, x.length), x);
//# $b_ends_with
const $b_ends_with = (b, x) => x.length <= b.length && $beq(b.subarray(b.length - x.length), x);
//# $b_find
function $b_find(b, x, from = 0) {
  if (from > b.length) return null;
  const at = $b_search(b, x, $pos(from, b.length));
  return at < 0 ? null : at;
}
//# $b_find_last
function $b_find_last(b, x) {
  for (let i = b.length - x.length; i >= 0; i--) if ($beq(b.subarray(i, i + x.length), x)) return i;
  return null;
}
//# $b_slice
function $b_slice(b, s, e) {
  const n = b.length;
  s = s < 0 ? 0 : s > n ? n : s;
  e = e === undefined || e === null || e > n ? n : e < 0 ? 0 : e;
  return e <= s ? $nob : b.subarray(s, e);
}
//# $b_join
function $b_join(list) {
  let n = 0;
  for (const b of list) n += b.length;
  const r = new Uint8Array(n);
  n = 0;
  for (const b of list) { r.set(b, n); n += b.length; }
  return r;
}
//# $b_split
function $b_split(b, x, at) {
  if (x.length === 0) $panic("split: the separator is empty", at);
  const out = [];
  let i = 0, j;
  while ((j = $b_search(b, x, i)) >= 0) { out.push(b.subarray(i, j)); i = j + x.length; }
  out.push(b.subarray(i));
  return out;
}
//# $b_replace
function $b_replace(b, x, y, at) {
  if (x.length === 0) $panic("replace: the text to replace is empty", at);
  const parts = [];
  $b_split(b, x, at).forEach((p, i) => { if (i) parts.push(y); parts.push(p); });
  return $b_join(parts);
}
//# $b_repeat
function $b_repeat(b, n, at) {
  if (n < 0) $panic("repeat: the count is negative", at);
  const r = new Uint8Array(b.length * Number(n));
  for (let i = 0; i < n; i++) r.set(b, i * b.length);
  return r;
}
//# $get
const $get = (a, i) => i >= 0 && i < a.length ? a[i] : null;
//# $first
const $first = (a) => a.length ? a[0] : null;
//# $last
const $last = (a) => a.length ? a[a.length - 1] : null;
//# $gor
function $gor(m, k, d) {
  const v = m.get(k);
  return v !== undefined || m.has(k) ? v : d;
}
//# $orno
const $orno = (i) => i < 0 ? null : i;
//# $iof
function $iof(a, x, eq) {
  for (let i = 0; i < a.length; i++) if (eq(a[i], x)) return i;
  return -1;
}
//# $slice
function $slice(a, s, e) {
  return a.slice(s < 0 ? 0 : Number(s), e === undefined || e === null ? a.length : e < 0 ? 0 : Number(e));
}
//# $by
const $by = (f) => (a, b) => { const r = f(a, b); return r < 0 ? -1 : r > 0 ? 1 : 0; };
//# $sort_w
function* $sort_w(a, f) {
  const src = a.slice();
  const run = function*(lo, hi) {
    if (hi - lo < 2) return src.slice(lo, hi);
    const m = (lo + hi) >> 1, x = yield* run(lo, m), y = yield* run(m, hi), out = [];
    let i = 0, j = 0;
    while (i < x.length && j < y.length) out.push((yield* f(y[j], x[i])) < 0 ? y[j++] : x[i++]);
    while (i < x.length) out.push(x[i++]);
    while (j < y.length) out.push(y[j++]);
    return out;
  };
  const r = yield* run(0, src.length);
  for (let i = 0; i < r.length; i++) a[i] = r[i];
  return a;
}
//# $map
function $map(a, f) { const r = []; for (let i = 0, n = a.length; i < n; i++) r.push(f(a[i])); return r; }
//# $filter
function $filter(a, f) { const r = []; for (let i = 0, n = a.length; i < n; i++) { const x = a[i]; if (f(x)) r.push(x); } return r; }
//# $reduce
function $reduce(a, r, f) { for (let i = 0, n = a.length; i < n; i++) r = f(r, a[i]); return r; }
//# $find
function $find(a, f) { for (let i = 0, n = a.length; i < n; i++) { const x = a[i]; if (f(x)) return x; } return null; }
//# $findi
function $findi(a, f) { for (let i = 0, n = a.length; i < n; i++) if (f(a[i])) return i; return -1; }
//# $any
function $any(a, f) { for (let i = 0, n = a.length; i < n; i++) if (f(a[i])) return true; return false; }
//# $map_w
function* $map_w(a, f) { const r = []; for (let i = 0, n = a.length; i < n; i++) r.push(yield* f(a[i])); return r; }
//# $filter_w
function* $filter_w(a, f) { const r = []; for (let i = 0, n = a.length; i < n; i++) { const x = a[i]; if (yield* f(x)) r.push(x); } return r; }
//# $reduce_w
function* $reduce_w(a, r, f) { for (let i = 0, n = a.length; i < n; i++) r = yield* f(r, a[i]); return r; }
//# $find_w
function* $find_w(a, f) { for (let i = 0, n = a.length; i < n; i++) { const x = a[i]; if (yield* f(x)) return x; } return null; }
//# $findi_w
function* $findi_w(a, f) { for (let i = 0, n = a.length; i < n; i++) if (yield* f(a[i])) return i; return -1; }
//# $any_w
function* $any_w(a, f) { for (let i = 0, n = a.length; i < n; i++) if (yield* f(a[i])) return true; return false; }
//# $all
function $all(a, f) { for (let i = 0, n = a.length; i < n; i++) if (!f(a[i])) return false; return true; }
//# $all_w
function* $all_w(a, f) { for (let i = 0, n = a.length; i < n; i++) if (!(yield* f(a[i]))) return false; return true; }
//# $mnew
const $mnew = (m) => m instanceof $KM ? new $KM(m.kf) : new Map();
//# $mfilter
function $mfilter(m, f) { const r = $mnew(m); for (const [k, v] of m.entries()) if (f(k, v)) r.set(k, v); return r; }
//# $mfilter_w
function* $mfilter_w(m, f) { const r = $mnew(m); for (const [k, v] of m.entries()) if (yield* f(k, v)) r.set(k, v); return r; }
//# $mdel
function $mdel(m, k) {
  if (!m.has(k)) return null;
  const v = m.get(k);
  m.delete(k);
  return v;
}
//# $zadd
function $zadd(s, k) {
  if (s.has(k)) return false;
  s.add(k);
  return true;
}
//# $zunion
function $zunion(a, b) { const r = $cps(a); for (const k of b) r.add(k); return r; }
//# $zintersect
function $zintersect(a, b) { const r = a instanceof $KS ? new $KS(a.kf) : new Set(); for (const k of a) if (b.has(k)) r.add(k); return r; }
//# $zdifference
function $zdifference(a, b) { const r = a instanceof $KS ? new $KS(a.kf) : new Set(); for (const k of a) if (!b.has(k)) r.add(k); return r; }
//# $pusha
function $pusha(a, b, share) {
  for (let i = 0, n = b.length; i < n; i++) { const x = b[i]; if (share) share(x); a.push(x); }
}
//# $insert
function $insert(a, i, x, at) {
  if (!(i >= 0 && i <= a.length)) $panic("insert position " + i + " out of range for length " + a.length, at);
  a.splice(i, 0, x);
}
//# $remove
function $remove(a, i, at) {
  if (!(i >= 0 && i < a.length)) $panic("remove index " + i + " out of range for length " + a.length, at);
  return a.splice(i, 1)[0];
}
//# $pop
const $pop = (a) => a.length ? a.pop() : null;
//# $trunc
function $trunc(a, n, at) {
  if (n < 0) $panic("truncate length " + n + " is below 0", at);
  if (n < a.length) a.length = n;
}
//# $lens
function $lens(a, b, at) { $panic("arrays of different lengths: " + a + " and " + b, at); }
//# $mat_at
function $mat_at(i, j, rows, cols, at) {
  if (!(i >= 0 && i < rows && j >= 0 && j < cols)) $panic("matrix index [" + i + ", " + j + "] is out of range for " + rows + " rows and " + cols + " columns", at);
  return i * cols + j;
}
//# $mat_same
function $mat_same(ar, ac, br, bc, at) { if (ar !== br || ac !== bc) $panic("matrices of different sizes: " + ar + " x " + ac + " and " + br + " x " + bc, at); }
//# $mat_dot_fail
function $mat_dot_fail(ar, ac, br, bc, at) { $panic("dot of a matrix of " + ar + " x " + ac + " with one of " + br + " x " + bc + ": the second needs " + ac + " rows", at); }
//# $mat_zero
function $mat_zero(rows, cols, zero, at) {
  if (rows < 0 || cols < 0 || rows * cols > 4294967295) $panic("a matrix cannot have " + rows + " rows and " + cols + " columns", at);
  const out = [];
  for (let i = 0; i < rows * cols; i++) out.push(zero);
  return out;
}
//# $mat_of
function $mat_of(all, at) {
  const out = [], n = all.length ? all[0].length : 0;
  all.forEach((r, i) => {
    if (r.length !== n) $panic("the rows of a matrix have one length, but row " + i + " has " + r.length + " numbers and row 0 has " + n, at);
    for (let j = 0; j < n; j++) out.push(r[j]);
  });
  return out;
}
//# $mat_turn
function $mat_turn(cells, rows, cols) {
  const out = [];
  for (let j = 0; j < cols; j++) for (let i = 0; i < rows; i++) out.push(cells[i * cols + j]);
  return out;
}
//# $mat_line
function $mat_line(cells, rows, cols, i, row, at) {
  if (!(i >= 0 && i < (row ? rows : cols))) $panic((row ? "row " : "column ") + i + " is out of range for a matrix with " + (row ? rows : cols), at);
  if (row) return cells.slice(i * cols, (i + 1) * cols);
  const out = [];
  for (let k = 0; k < rows; k++) out.push(cells[k * cols + i]);
  return out;
}
//# $mat_set
function $mat_set(cells, rows, cols, i, values, row, at) {
  if (!(i >= 0 && i < (row ? rows : cols))) $panic((row ? "row " : "column ") + i + " is out of range for a matrix with " + (row ? rows : cols), at);
  const n = row ? cols : rows;
  if (values.length !== n) $panic("a " + (row ? "row" : "column") + " of this matrix has " + n + " numbers, not " + values.length, at);
  for (let k = 0; k < n; k++) cells[row ? i * cols + k : k * cols + i] = values[k];
}
//# $rule_text $g17
const $rule_text = (kind, v, text) => (kind === "n" ? "length " : "value ") + (kind === "f" ? $g17(v) : v) + " out of range " + text;
const $g17 = (v) => { if (v !== v) return "NaN"; if (!Number.isFinite(v)) return v > 0 ? "inf" : "-inf"; const s = $expo(v.toExponential(16).replace(/\.?0+e/, "e"), 17); return s.endsWith(".0") ? s.slice(0, -2) : s; };
//# $rule
function $rule(kind, v, lo, hi, text, at) {
  if (!(v >= lo && v <= hi)) $panic($rule_text(kind, v, text), at);
}
//# $ruled
function $ruled(kind, v, lo, hi, text, at) { $rule(kind, v, lo, hi, text, at); return v; }
//# $rule_len
function $rule_len(n, lo, hi, text, at) { if (n < lo || n > hi) $panic("length " + n + " out of range " + text, at); }
//# $rule_err
function $rule_err(kind, v, lo, hi, text, R, at, func) {
  if (v >= lo && v <= hi) return null;
  const s = (x) => kind === "n" ? x : kind === "f" ? $ft(x) : String(x);
  return new R($rule_text(kind, v, text), "", $file(at), $lineno(at), func, s(v), s(lo), s(hi));
}
//# $rule_kept
function $rule_kept(e, name, own, at) { $panic((own && e instanceof own ? name : "") + e.message, at); }
//# $C $z0 $z32
// A complex number, which nothing changes.
class $C { constructor(re, im) { this.re = re; this.im = im; } }
const $z0 = new $C(0, 0);
const $z32 = (z) => new $C(Math.fround(z.re), Math.fround(z.im));
//# $ceq $cneg $cadd $csub $cmul $cdiv
const $ceq = (a, b) => a.re === b.re && a.im === b.im, $cneg = (a) => new $C(-a.re, -a.im);
const $cadd = (a, b) => new $C(a.re + b.re, a.im + b.im), $csub = (a, b) => new $C(a.re - b.re, a.im - b.im);
const $cmul = (a, b) => new $C(a.re * b.re - a.im * b.im, a.re * b.im + a.im * b.re);
function $cdiv(a, b) {
  if (b.re === 0 && b.im === 0) {
    // As C has it: infinite, unless there is nothing to divide.
    const part = (x) => x === 0 || x !== x ? NaN : Object.is(b.re, -0) ? -x * Infinity : x * Infinity;
    return new $C(part(a.re), part(a.im));
  }
  if (Math.abs(b.re) >= Math.abs(b.im)) {
    const r = b.im / b.re, d = b.re + b.im * r;
    return new $C((a.re + a.im * r) / d, (a.im - a.re * r) / d);
  }
  const r = b.re / b.im, d = b.re * r + b.im;
  return new $C((a.re * r + a.im) / d, (a.im * r - a.re) / d);
}
//# $ct $ct32
const $ct = (z) => { const i = $ft(z.im); return $ft(z.re) + (i[0] === "-" ? "" : "+") + i + "i"; };
const $ct32 = (z) => { const i = $ft32(z.im); return $ft32(z.re) + (i[0] === "-" ? "" : "+") + i + "i"; };
//# $c_abs $c_arg $c_conj $c_exp $c_log $c_sqrt $c_pow $c_sin $c_cos
const $c_abs = (z) => Math.hypot(z.re, z.im), $c_arg = (z) => Math.atan2(z.im, z.re), $c_conj = (z) => new $C(z.re, -z.im);
const $c_exp = (z) => { const e = Math.exp(z.re); return z.im === 0 ? new $C(e, z.im) : new $C(e * Math.cos(z.im), e * Math.sin(z.im)); };
const $c_log = (z) => new $C(Math.log($c_abs(z)), $c_arg(z));
function $c_sqrt(z) {
  const m = $c_abs(z);
  if (m === 0) return new $C(0, z.im);
  const s = Math.sqrt((m + Math.abs(z.re)) / 2), t = Math.abs(z.im) / (2 * s);
  const sign = z.im < 0 || Object.is(z.im, -0) ? -1 : 1;
  return z.re >= 0 ? new $C(s, sign * t) : new $C(t, sign * s);
}
const $c_pow = (a, b) => a.re === 0 && a.im === 0 ? (b.re === 0 && b.im === 0 ? new $C(1, 0) : $z0) : $c_exp($cmul(b, $c_log(a)));
const $c_sin = (z) => new $C(Math.sin(z.re) * Math.cosh(z.im), Math.cos(z.re) * Math.sinh(z.im));
const $c_cos = (z) => new $C(Math.cos(z.re) * Math.cosh(z.im), -Math.sin(z.re) * Math.sinh(z.im));
//# $D $d0 $dl $p10
// A decimal: a whole number of up to 38 digits, and how many of them stand
// after the point.
class $D { constructor(c, s) { this.c = c; this.s = s; } }
const $d0 = new $D(0n, 0);
const $dl = (digits, scale) => new $D(BigInt(digits), scale);
const $p10 = (n) => 10n ** BigInt(n);
//# $dabs $digits
const $dabs = (c) => c < 0n ? -c : c;
const $digits = (m) => m === 0n ? 0 : m.toString().length;
//# $drop
// m / 10^k, rounded.
function $drop(m, k, mode, neg) {
  if (k <= 0) return m;
  const by = $p10(k), q = m / by, r = m % by;
  if (r === 0n) return q;
  let up;
  if (mode === "trunc") up = false;
  else if (mode === "round_up") up = true;
  else if (mode === "floor") up = neg;
  else if (mode === "ceil") up = !neg;
  else { const t = r * 2n; up = t > by || t === by && (mode === "round" || (q & 1n) === 1n); }
  return up ? q + 1n : q;
}
//# $dfit
// The decimal of size m at a scale that may be too large, or null.
function $dfit(m, neg, scale) {
  if (scale < 0) {
    if ($digits(m) - scale > 38) return null;
    m *= $p10(-scale);
    scale = 0;
  }
  for (let round = 0; round < 2; round++) {
    let drop = $digits(m) - 38;
    if (scale - 38 > drop) drop = scale - 38;
    if (drop <= 0) break;
    if (drop > scale) return null;
    m = $drop(m, drop, "round", neg);
    scale -= drop;
  }
  return $digits(m) > 38 ? null : new $D(neg ? -m : m, scale);
}
//# $dsum
function $dsum(a, b, minus) {
  const scale = Math.max(a.s, b.s);
  const v = a.c * $p10(scale - a.s) + (minus ? -b.c : b.c) * $p10(scale - b.s);
  return $dfit($dabs(v), v < 0n, scale);
}
//# $dprod
const $dprod = (a, b) => $dfit($dabs(a.c * b.c), a.c < 0n !== b.c < 0n, a.s + b.s);
//# $dquot
function $dquot(a, b) {
  let scale = Math.min(Math.max(a.s, b.s) + 6, 38);
  if (a.c === 0n) return new $D(0n, scale);
  let e = scale + b.s - a.s, top = $dabs(a.c);
  const room = 76 - $digits(top), by = $dabs(b.c);
  if (e > room) { scale -= e - room; e = room; }
  top *= $p10(e);
  let q = top / by;
  if (top % by * 2n >= by) q += 1n;
  return $dfit(q, a.c < 0n !== b.c < 0n && q !== 0n, scale);
}
//# $drest
function $drest(a, b) {
  const scale = Math.max(a.s, b.s), r = a.c * $p10(scale - a.s) % (b.c * $p10(scale - b.s));
  return $dfit($dabs(r), r < 0n, scale);
}
//# $dover
function $dover(d, op, at) { return d === null ? $panic("decimal overflow in " + op, at) : d; }
//# $dadd
const $dadd = (a, b, at) => $dover($dsum(a, b, false), "+", at);
//# $dsub
const $dsub = (a, b, at) => $dover($dsum(a, b, true), "-", at);
//# $dmul
const $dmul = (a, b, at) => $dover($dprod(a, b), "*", at);
//# $ddiv
const $ddiv = (a, b, at) => b.c === 0n ? $panic("division by zero", at) : $dover($dquot(a, b), "/", at);
//# $drem
const $drem = (a, b, at) => b.c === 0n ? $panic("division by zero", at) : $drest(a, b);
//# $dneg
const $dneg = (a) => new $D(-a.c, a.s);
//# $dcmp
function $dcmp(a, b) {
  const scale = Math.max(a.s, b.s), x = a.c * $p10(scale - a.s), y = b.c * $p10(scale - b.s);
  return x < y ? -1 : x > y ? 1 : 0;
}
//# $deq
const $deq = (a, b) => $dcmp(a, b) === 0;
//# $dect
function $dect(a) {
  const d = $dabs(a.c).toString().padStart(a.s + 1, "0"), n = d.length - a.s;
  return (a.c < 0n ? "-" : "") + (a.c === 0n && a.s === 0 ? "0" : a.s ? d.slice(0, n) + "." + d.slice(n) : d);
}
//# $dround
function $dround(a, digits, mode) {
  if (digits < -200) digits = -200;
  if (digits >= a.s) {
    for (let want = digits > 38 ? 38 : Number(digits); want > a.s; want--) {
      const c = a.c * $p10(want - a.s);
      if ($digits($dabs(c)) <= 38) return new $D(c, want);
    }
    return a;
  }
  const neg = a.c < 0n;
  let m = $drop($dabs(a.c), a.s - digits, mode, neg);
  if (digits < 0 && m !== 0n) m *= $p10(-digits);
  return $dover($dfit(m, neg && m !== 0n, digits < 0 ? 0 : digits), "round", 0);
}
//# $d_abs
const $d_abs = (a) => new $D($dabs(a.c), a.s);
//# $d_min
const $d_min = (a, b) => $dcmp(a, b) < 0 ? a : b;
//# $d_max
const $d_max = (a, b) => $dcmp(a, b) > 0 ? a : b;
//# $d_clamp
function $d_clamp(a, lo, hi, at) {
  if ($dcmp(lo, hi) > 0) $panic("clamp: the low end is above the high end", at);
  return $dcmp(a, lo) < 0 ? lo : $dcmp(a, hi) > 0 ? hi : a;
}
//# $dchecked
function $dchecked(op, a, b, R, at, func) {
  const fail = (why) => new R(op + ": " + why, "", $file(at), $lineno(at), func);
  if (op === "div" && b.c === 0n) return fail("division by zero");
  const r = op === "add" ? $dsum(a, b, false) : op === "sub" ? $dsum(a, b, true) : op === "mul" ? $dprod(a, b) : $dquot(a, b);
  return r === null ? fail("the result does not fit in `decimal`") : r;
}
//# $i2d
function $i2d(a, at) {
  const c = BigInt(a);
  if ($digits($dabs(c)) > 38) $panic("decimal overflow in conversion from an integer", at);
  return new $D(c, 0);
}
//# $d2i
function $d2i(k, a, at) {
  const v = a.c / $p10(a.s);
  if (v < $lo[k] || v > $hi[k]) $panic("integer overflow in conversion to " + $kinds[k], at);
  return $norm(v);
}
//# $d2f
const $d2f = (a) => Number($dect(a));
//# $f2d
function $f2d(x, single, at) {
  if (!Number.isFinite(x)) $panic("a decimal cannot hold an infinity or a NaN", at);
  let s = x.toExponential();
  if (single) for (let p = 0; p < 17; p++) { s = x.toExponential(p); if (Math.fround(Number(s)) === x) break; }
  const m = /^(-?)([0-9])(?:\.([0-9]+))?e([+-][0-9]+)$/.exec(s);
  let c = BigInt(m[2] + (m[3] || "")), scale = (m[3] || "").length - Number(m[4]);
  if (scale < 0) {
    if (c !== 0n && $digits(c) - scale > 38) $panic("decimal overflow in conversion from a float", at);
    c *= $p10(-scale);
    scale = 0;
  }
  if (scale > 114) return new $D(0n, 38);
  const r = $dfit(c, m[1] === "-", scale);
  return r === null ? $panic("decimal overflow in conversion from a float", at) : r;
}
//# $pdec
function $pdec(s, at, func) {
  const m = /^([+-]?)([0-9]+)(?:\.([0-9]+))?$/.exec(s);
  if (m) {
    const c = BigInt(m[2] + (m[3] || "")), scale = (m[3] || "").length;
    if ($digits(c) <= 38 && scale <= 38) return new $D(m[1] === "-" ? -c : c, scale);
  }
  return $error("cannot convert \"" + s + "\" to decimal", at, func);
}
//# $quote
function $quote(x) {
  let s = "\"";
  for (const ch of typeof x === "string" ? x : $kb(x)) {
    const c = ch.codePointAt(0);
    s += ch === "\"" ? "\\\"" : ch === "\\" ? "\\\\" : ch === "\n" ? "\\n" : ch === "\t" ? "\\t" : ch === "\r" ? "\\r" : c < 32 || c === 127 || typeof x !== "string" && c > 126 ? "\\x" + c.toString(16).padStart(2, "0") : ch;
  }
  return s + "\"";
}
//# $tests $Failed $test_now
// The tests of a program, run by `ppljs test` with node: `--run`, a file
// for the results, and the numbers of the tests. `cli/tests.ppl` has what
// it writes there. A test that fails ends the program, and the rest run in
// a new one.
class $Failed { constructor(kind, text, at) { this.kind = kind; this.text = text; this.at = at; } }
let $test_now = -1;
function* $tests(list) {
  const [, , report, ...ids] = $host.args;
  const say = (kind, place, text) => {
    const b = new TextEncoder().encode(place + "\n" + text);
    $host.node.appendFileSync(report, kind + " " + $test_now + " " + b.length + "\n" + place + "\n" + text + "\n");
  };
  $on_end = (e) => {
    const place = e.at ? $file(e.at) + ":" + $lineno(e.at) : "";
    $flush();
    if (e instanceof $Failed) say(e.kind, place, e.text);
    else if (e instanceof $Panic) say("fail", place, "panic: " + e.message);
    else if (e instanceof RangeError) say("fail", "", "panic: stack overflow: the calls are nested too deeply, or never end");
    else return false;
    return true;
  };
  for (const id of ids) {
    if (!list[id]) continue;
    $test_now = Number(id);
    $out("\x1ePPLTEST " + id + "\n");
    $flush();
    say("start", "", "");
    let r = list[id]();
    if (typeof r === "object" && r !== null && typeof r.next === "function") r = yield* r;
    $flush();
    if (r instanceof $Err) say("fail", r.file + ":" + r.line, "error passed up by try: " + r.message);
    else say("pass", "", "");
  }
  return 0;
}
//# $t_equal
function $t_equal(same, a, b, d, not, at) {
  if (same === not) $test_fail(not ? "test.not_equal: both values are " + d(a) : "test.equal: the values differ\n    actual:   " + d(a) + "\n    expected: " + d(b), at);
}
//# $t_near
function $t_near(a, b, w, at) { if (!(Math.abs(a - b) <= w)) $test_fail("test.near: " + $ft(a) + " is not within " + $ft(w) + " of " + $ft(b), at); }
//# $t_is_error
function $t_is_error(a, want, d, at) { $test_fail("test.is_error: expected an error of type " + want + ", found " + d(a), at); }
//# $test_fail
function $test_fail(text, at) { throw new $Failed("fail", text, at); }
//# $test_skip
function $test_skip(text, at) { throw new $Failed("skip", text, at); }
//# $lock $trylock $unlock
// Locks of `shared` values. One program runs in a page, so only itself can
// hold one.
function $trylock(list) {
  const take = Array.from(new Set(list));
  if (take.some((x) => x.held)) return null;
  for (const x of take) x.held = true;
  return take;
}
function $lock(list, at) {
  return $trylock(list) || $panic("lock: this thread already holds the lock, and locks are not re-entrant", at);
}
function $unlock(list) { for (const x of list) x.held = false; }
