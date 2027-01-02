// Writes lib/std/collation/table.ppl: how std.collation orders the letters,
// digits and signs of Latin, Greek and Cyrillic, measured from the root
// order of Unicode's CLDR as ICU gives it in Node (Intl.Collator). Run it
// from the repository's folder with a Node that has full ICU:
//
//   node tools/gen_collation.mjs            write the table
//   node tools/gen_collation.mjs --check    say whether it is up to date
//
// Each code point has one integer:
//   bits  0-15  its place among the letters (0: it has none)
//   bits 16-19  1 small or without case, 2 capital, 3 another form
//   bits 20-27, 28-35, 36-43  the accents on it, in order
//   bits 44-59  the place of a second letter, for signs such as æ and ß
import fs from "node:fs";

const OUT = "lib/std/collation/table.ppl";
const RANGES = [[0, 0x530], [0x1e00, 0x2150]];
const at = (cp) => String.fromCodePoint(cp);
const coll = (s) => { const c = new Intl.Collator("en", { sensitivity: s, ignorePunctuation: false }); return (a, b) => c.compare(a, b); };
const base = coll("base"), accent = coll("accent"), full = coll("variant");
const cps = RANGES.flatMap(([a, b]) => Array.from({ length: b - a }, (_, i) => a + i));
const isMark = (ch) => base(ch, "") === 0 && accent(ch, "") !== 0;

// The accents, in order; 1 is none.
const marks = cps.filter((c) => isMark(at(c)) && at(c).normalize("NFD") === at(c)).sort((x, y) => full("a" + at(x), "a" + at(y)) || x - y);
const markRank = new Map();
marks.forEach((c, i) => markRank.set(c, i > 0 && full("a" + at(marks[i - 1]), "a" + at(c)) === 0 ? markRank.get(marks[i - 1]) : markRank.size + 2));
const ranks = new Set(markRank.values());
if (Math.max(...ranks) > 239) throw new Error("too many accents");

const pairs = new Map();
const lower = "abcdefghijklmnopqrstuvwxyz";
const own = [], single = [], composed = new Map(), double = new Map();
for (const c of cps) {
  const ch = at(c);
  if (full(ch, "") === 0 || isMark(ch)) continue;
  const d = [...ch.normalize("NFD")];
  // A letter of its own though it is written with a mark, such as й.
  if (d.length === 2 && base(ch, d[0]) !== 0) { own.push(d[0].codePointAt(0), d[1].codePointAt(0), c); single.push(c); continue; }
  if (d.length > 1 && d.slice(1).every((m) => markRank.has(m.codePointAt(0)))) { composed.set(c, d); continue; }
  if (d.length === 1 && d[0] !== ch) { composed.set(c, d); continue; }
  let two = null;
  if (c > 0x7f && ![...lower].some((x) => base(ch, x) === 0)) for (const x of lower) for (const y of lower) if (!two && base(ch, x + y) === 0) two = [x, y];
  if (two) { double.set(c, two); continue; }
  single.push(c);
}
single.sort((x, y) => base(at(x), at(y)) || full(at(x), at(y)) || x - y);
const place = new Map(), rep = new Map();
let n = 0;
single.forEach((c, i) => {
  if (i === 0 || base(at(single[i - 1]), at(c)) !== 0) { n++; rep.set(n, c); }
  place.set(c, n);
});
const STEP = 16, FIRST = 0x100;
const w = (p) => FIRST + p * STEP;
const isCap = (ch) => ch.toLowerCase() !== ch;
const out = new Map();
for (const c of single) {
  const p = place.get(c), r = at(rep.get(p)), ch = at(c);
  let t = isCap(ch) ? 2 : 1, m = 0;
  if (accent(ch, r) !== 0) {
    // The same letter with a stroke or the like: which accent is it?
    const found = marks.find((k) => accent(r + at(k), ch) === 0);
    m = found ? markRank.get(found) : 255;
  } else if (!isCap(ch) && full(ch, r) !== 0 && c > 0x7f) t = 3;
  out.set(c, [w(p), t, m ? [m] : [], 0]);
}
for (const [c, [x, y]] of double) {
  const same = accent(at(c), x + y) === 0;
  out.set(c, [w(place.get(x.charCodeAt(0))), isCap(at(c)) ? 2 : same ? 3 : 1, same ? [] : [254], w(place.get(y.charCodeAt(0)))]);
}
for (const [c, d] of composed) {
  const b = out.get(d[0].codePointAt(0));
  if (!b) continue;
  const m = [...b[2], ...d.slice(1).map((x) => markRank.get(x.codePointAt(0)))].slice(0, 3);
  out.set(c, [b[0], b[1], m, b[3]]);
}
for (const [c, r] of markRank) out.set(c, [0, 1, [r], 0]);
const pack = ([p, t, m, q]) => BigInt(p) | (BigInt(t) << 16n) | m.reduce((a, x, i) => a | (BigInt(x) << BigInt(20 + 8 * i)), 0n) | (BigInt(q) << 44n);
const nums = cps.map((c) => (out.has(c) ? pack(out.get(c)).toString() : "0"));
const byRank = [];
for (const c of marks) if (byRank[markRank.get(c)] === undefined) byRank[markRank.get(c)] = c;
const lines = (a) => { const r = []; for (let i = 0; i < a.length; i += 16) r.push("    " + a.slice(i, i + 16).join(", ") + ","); return r.join("\n"); };
const text = `// The order of letters, digits and signs, from Unicode CLDR ${process.versions.cldr}'s root
// order. Made by tools/gen_collation.mjs, which says what the numbers mean;
// do not change it by hand.
@hosting_safe;

// How many code points from 0 the first part of the table holds, and where
// the second part starts and ends.
public const int LOW = ${RANGES[0][1]};
public const int FROM = ${RANGES[1][0]};
public const int TO = ${RANGES[1][1]};

public const array<int> WEIGHTS = [
${lines(nums)}
];

// Letters of their own that can also be written as another letter and a
// mark: the letter, the mark and the whole.
public const array<int> OWN = [
${lines(own.map(String))}
];

// The combining mark of each accent, by its number in WEIGHTS.
public const array<int> MARKS = [
${lines(Array.from(byRank, (x) => String(x ?? 0)))}
];
`;
if (process.argv.includes("--check")) {
  const same = fs.existsSync(OUT) && fs.readFileSync(OUT, "utf8").replace(/CLDR [\d.]+/, "") === text.replace(/CLDR [\d.]+/, "");
  console.log(same ? OUT + " is up to date" : OUT + " is not up to date");
  process.exit(same ? 0 : 1);
}
fs.mkdirSync("lib/std/collation", { recursive: true });
fs.writeFileSync(OUT, text);
console.log(`wrote ${OUT}: ${single.length} letters and signs in ${n} places, ${composed.size} with accents, ${double.size} double, ${marks.length} accents, ${own.length / 3} letters of their own`);
