// The windows of std.ui in a page: the other side of lib/js/std/ui/platform.ppl.
//
// std.ui styles and lays out its tree and says what it paints, as it does for
// a window of a system. Here each of its elements is an element of the page
// (`enter` … `leave`), placed where the layout put it: its first box is the
// element's own background and border, its texts are texts, and where it has a
// control, as a text field, a checkbox or a list, that is the browser's own.
// A frame is made as a tree of plain objects first, and only what differs from
// the frame before is changed in the page.
//
//# $page
const $page = (() => {
  // The kinds of events, in the order of KINDS in platform.ppl.
  const CLOSE = 2, RESIZE = 3, MOVE = 5, DOWN = 6, UP = 7, WHEEL = 8, KEY = 9, KEY_UP = 10, TEXT = 11, FOCUS_IN = 12, FOCUS_OUT = 13, LEAVE = 14, WAKE = 15, DIALOG = 16, READY = 17, PAGE = 19;
  const SVG = "http://www.w3.org/2000/svg";
  const TAGS = new Set("a article aside b button dialog details div em fieldset figure footer form h1 h2 h3 h4 h5 h6 header hr i label legend li main nav ol p pre section small span strong summary table tbody td th thead tr ul".split(" "));
  // `display: block` takes the meaning of a table away, so it is said again.
  const ROLES = { table: "table", tbody: "rowgroup", thead: "rowgroup", tr: "row", td: "cell", th: "columnheader" };
  const FAMILY = ["\"Noto Sans\", \"Segoe UI\", Roboto, \"Helvetica Neue\", Arial, sans-serif", "\"Noto Sans\", \"Segoe UI\", Roboto, \"Helvetica Neue\", Arial, sans-serif", "\"Noto Sans Mono\", ui-monospace, Menlo, Consolas, \"DejaVu Sans Mono\", monospace"];
  const CSS = `
.ppl-window{position:absolute;isolation:isolate;overflow:hidden;outline:none;touch-action:none;-webkit-tap-highlight-color:transparent;text-size-adjust:none;-webkit-text-size-adjust:none}
.ppl-window *{position:absolute;display:block;box-sizing:border-box;margin:0;padding:0;border:0 solid;background:none;color:inherit;font:inherit;letter-spacing:normal;text-transform:none;text-indent:0;text-align:left;text-decoration:none;line-height:normal;list-style:none;outline:none;box-shadow:none;border-radius:0;min-width:0;min-height:0;max-width:none;max-height:none;cursor:inherit;appearance:none;-webkit-appearance:none;user-select:none;-webkit-user-select:none;overflow:visible}
.ppl-window ::before,.ppl-window ::after,.ppl-window ::marker{content:none}
.ppl-window .ppl-clip{overflow:hidden;overflow:clip}
.ppl-window .ppl-text{white-space:pre;pointer-events:none}
.ppl-window .ppl-ghost{opacity:0}
.ppl-window .ppl-over{pointer-events:none}
.ppl-window .ppl-shape{pointer-events:none}
.ppl-window .ppl-shape>*{pointer-events:auto}
.ppl-window .ppl-shape>.ppl-text,.ppl-window .ppl-shape>.ppl-shape,.ppl-window .ppl-shape>.ppl-over{pointer-events:none}
.ppl-window .ppl-field{user-select:text;-webkit-user-select:text;cursor:text;resize:none;white-space:pre}
.ppl-window textarea.ppl-field{overflow:auto}
.ppl-window .ppl-field::placeholder{color:var(--hint);opacity:1}
.ppl-window .ppl-field::selection{background:var(--mark);color:var(--marked)}
.ppl-window svg,.ppl-window canvas{pointer-events:none;overflow:visible}
.ppl-window svg *,.ppl-window option{position:static}
.ppl-window select{color:var(--ink)!important;background:var(--paper)}
.ppl-window option{color:var(--ink);background:var(--paper)}
.ppl-frame{position:fixed;z-index:1000;border:1px solid #8a8a8a;border-radius:6px;box-shadow:0 8px 30px rgba(0,0,0,.35);overflow:hidden;background:#e8e8e8;max-width:100vw;max-height:100vh}
.ppl-title{display:flex;align-items:center;height:30px;padding:0 4px 0 10px;font:600 13px ${FAMILY[0]};color:#222;cursor:default;user-select:none;-webkit-user-select:none;touch-action:none}
.ppl-title span{flex:1;overflow:hidden;white-space:nowrap;text-overflow:ellipsis}
.ppl-title button{width:28px;height:24px;border:0;background:none;font:16px sans-serif;color:#444;cursor:pointer}
.ppl-body{position:relative}`;

  const has_page = typeof document === "object" && !!document && typeof window === "object";
  const windows = new Map();
  const queue = [];
  let current = null, wake_up = null, timer = 0, used = false, slept = 0;
  let ids = 0, window_ids = 0, active = 0;
  let clip_text = "";

  // ---- events, and the program that waits for them ----

  // Gives an event to the program. When the program waits for one it runs
  // now, until it waits again; then true says that it used the event.
  function send(kind, w, about) {
    const e = Object.assign({ kind, window: w ? w.id : 0, button: 0, mods: 0, clicks: 0, repeat: false, x: 0, y: 0, dx: 0, dy: 0, code: 0, key: "", text: "" }, about);
    const last = queue[queue.length - 1];
    if (kind === MOVE && last && last.kind === MOVE && last.window === e.window) queue[queue.length - 1] = e;
    else queue.push(e);
    used = false;
    if (!wake_up) return false;
    const go = wake_up;
    wake_up = null;
    clearTimeout(timer);
    go(true);
    return used;
  }
  // Whether the program did all there was to do.
  const idle = () => wake_up !== null && queue.length === 0;

  function* next(ms) {
    if (queue.length === 0) {
      if (ms === 0 && performance.now() - slept < 12) return false;
      $flush();
      const got = yield { then(go) {
        wake_up = go;
        if (ms >= 0) timer = setTimeout(() => { if (wake_up === go) { wake_up = null; slept = performance.now(); go(false); } }, Math.min(ms, 2000000000));
      } };
      slept = performance.now();
      if (!got && queue.length === 0) return false;
    }
    current = queue.shift();
    return true;
  }
  const NUMBERS = ["kind", "window", "button", "mods", "clicks", "repeat", "x", "y", "dx", "dy", "code"];
  const number = (i) => Number(current[NUMBERS[i]]);
  const word = (i) => i === 0 ? current.key : current.text;

  // ---- texts ----

  const px = (v) => Math.round(v * 1000) / 1000 + "px";
  function color(c, alpha) {
    const a = ((c >>> 24) & 255) / 255 * alpha;
    return a >= 1 ? "#" + (c & 0xFFFFFF).toString(16).padStart(6, "0") : `rgba(${(c >> 16) & 255},${(c >> 8) & 255},${c & 255},${Math.round(a * 1000) / 1000})`;
  }
  // The faces after the three: one of those with features of the font on or off.
  const featured = [];
  const base_of = (font) => font < 3 ? font : featured[font - 3].base;
  function font_with(font, features) {
    // What a font does by itself the browser knows.
    if (features[0] === "?") return font;
    const base = base_of(font), on = (font < 3 ? "" : featured[font - 3].on) + features;
    let i = featured.findIndex((f) => f.base === base && f.on === on);
    if (i < 0) {
      const css = on.trim().split(" ").reduce((all, x, n) => n % 2 ? all + " " + Number(x) : all + (all ? "," : "") + JSON.stringify(x), "");
      i = featured.push({ base, on, css: `font-feature-settings:${css};` }) - 1;
    }
    return i + 3;
  }
  // What the text needs beside its font. The letters of what is written from
  // right to left come in the order in which they stand.
  const RIGHT = /[\u0590-\u08ff\ufb1d-\ufdff\ufe70-\ufefc]/;
  const manner = (font, s) => (font < 3 ? "" : featured[font - 3].css) + (RIGHT.test(s) ? "direction:ltr;unicode-bidi:bidi-override;" : "");
  const ordered = (s) => RIGHT.test(s) ? "\u202d" + s : s;
  // Where the ink of a text crosses the space between two heights: from and to,
  // for each part of it.
  let inks = null;
  function ink_gaps(font, size, text, y0, y1) {
    const f = face(font, size), w = Math.ceil(wide(f, text)) + 4, h = Math.max(1, Math.ceil(y1 - y0));
    if (!pen || w > 4000) return "";
    const key = [font, size, y0, y1, text].join(" ");
    f.gaps = f.gaps && f.gaps.size < 2000 ? f.gaps : new Map();
    if (f.gaps.has(key)) return f.gaps.get(key);
    let out = "";
    try {
      inks = inks || (has_page ? document.createElement("canvas") : new OffscreenCanvas(1, 1));
      inks.width = w * 2; inks.height = h * 2;
      const c = inks.getContext("2d", { willReadFrequently: true });
      c.setTransform(2, 0, 0, 2, 0, 0);
      c.font = f.css; c.fillText(ordered(text), 2, -y0);
      const d = c.getImageData(0, 0, w * 2, h * 2).data;
      let from = -1;
      for (let x = 0; x <= w * 2; x++) {
        let any = false;
        for (let y = 0; y < h * 2 && !any && x < w * 2; y++) any = d[(y * w * 2 + x) * 4 + 3] > 60;
        if (any && from < 0) from = x;
        else if (!any && from >= 0) { out += (from / 2 - 2) + " " + (x / 2 - 2) + " "; from = -1; }
      }
    } catch (e) { out = ""; }
    f.gaps.set(key, out);
    return out;
  }
  const font_of = (font, size) => (base_of(font) === 1 ? "700 " : "400 ") + size + "px";
  let pen = null;
  const fonts = new Map();
  function face(font, size) {
    const key = font * 100000 + size;
    let f = fonts.get(key);
    if (!f) {
      if (!pen) {
        try { pen = (has_page ? document.createElement("canvas") : new OffscreenCanvas(1, 1)).getContext("2d"); } catch (e) { pen = null; }
      }
      f = { css: font_of(font, size) + " " + (FAMILY[base_of(font)] || FAMILY[0]), widths: new Map(), up: size * 1.069, down: size * 0.293, font };
      if (pen) {
        pen.font = f.css;
        const m = pen.measureText("Hg");
        if (m.fontBoundingBoxAscent) { f.up = m.fontBoundingBoxAscent; f.down = m.fontBoundingBoxDescent; }
      }
      f.size = size;
      fonts.set(key, f);
    }
    return f;
  }
  function wide(f, text) {
    if (text === "") return 0;
    let w = f.widths.get(text);
    if (w === undefined) {
      if (pen) { pen.font = f.css; w = pen.measureText(text).width; }
      else w = [...text].length * f.size * (base_of(f.font) === 2 ? 0.6 : base_of(f.font) === 1 ? 0.58 : 0.54);
      if (f.widths.size > 20000) f.widths.clear();
      f.widths.set(text, w);
    }
    return w;
  }
  const text_width = (font, size, text) => wide(face(font, size), text);
  // The place between two characters that is nearest to `x`.
  function text_hit(font, size, text, x) {
    const f = face(font, size), cs = [...text];
    let lo = 0, hi = cs.length;
    const at = (n) => wide(f, cs.slice(0, n).join(""));
    while (lo < hi) {
      const mid = (lo + hi) >> 1;
      if ((at(mid) + at(mid + 1)) / 2 < x) lo = mid + 1; else hi = mid;
    }
    return lo;
  }
  // PPL counts characters, and JavaScript two for some of them.
  const to_js = (text, n) => { let i = 0; for (const c of text) { if (n-- <= 0) break; i += c.length; } return i; };
  const to_ppl = (text, n) => { let k = 0; for (let i = 0; i < n && i < text.length; k++) i += text.codePointAt(i) > 0xFFFF ? 2 : 1; return k; };

  // ---- pictures ----

  const urls = new WeakMap();
  function kind_of(d) {
    if (d[0] === 0x89 && d[1] === 0x50) return "image/png";
    if (d[0] === 0xFF && d[1] === 0xD8) return "image/jpeg";
    if (d[0] === 0x47 && d[1] === 0x49) return "image/gif";
    if (d[0] === 0x52 && d[1] === 0x49 && d[8] === 0x57) return "image/webp";
    if (d[0] === 0 && d[1] === 0 && d[2] === 1 && d[3] === 0) return "image/x-icon";
    return "";
  }
  function picture_url(data) {
    let u = urls.get(data);
    if (u === undefined) {
      u = URL.createObjectURL(new Blob([data], { type: kind_of(data) }));
      urls.set(data, u);
    }
    return u;
  }
  function picture_size(d) {
    const be = (i) => (d[i] << 8) | d[i + 1], le = (i) => d[i] | (d[i + 1] << 8);
    switch (kind_of(d)) {
      case "image/png": return d.length < 24 ? [] : [be(16) * 65536 + be(18), be(20) * 65536 + be(22)];
      case "image/gif": return [le(6), le(8)];
      case "image/webp": {
        const k = String.fromCharCode(d[12], d[13], d[14], d[15]);
        if (k === "VP8X") return [(d[24] | d[25] << 8 | d[26] << 16) + 1, (d[27] | d[28] << 8 | d[29] << 16) + 1];
        if (k === "VP8L") return [((d[21] | d[22] << 8) & 0x3FFF) + 1, (((d[22] >> 6) | (d[23] << 2) | (d[24] << 10)) & 0x3FFF) + 1];
        return [le(26) & 0x3FFF, le(28) & 0x3FFF];
      }
      case "image/x-icon": {
        let best = [];
        for (let i = 0; i < le(4) && 6 + i * 16 < d.length; i++) {
          const w = d[6 + i * 16] || 256, h = d[7 + i * 16] || 256;
          if (!best.length || w > best[0]) best = [w, h];
        }
        return best;
      }
      case "image/jpeg":
        for (let i = 2; i + 9 < d.length;) {
          if (d[i] !== 0xFF) { i++; continue; }
          const m = d[i + 1];
          if (m >= 0xC0 && m <= 0xCF && m !== 0xC4 && m !== 0xC8 && m !== 0xCC) return [be(i + 7), be(i + 5)];
          i += m === 0xFF ? 1 : m >= 0xD0 && m <= 0xD9 ? 2 : 2 + be(i + 2);
        }
    }
    return [];
  }

  // ---- a frame, as a tree of plain objects ----

  let win = null, stack = [], shadows = [];
  const top = () => stack[stack.length - 1];

  function begin(id, background) {
    win = windows.get(id);
    win.ground = color(background, 1);
    win.focus = null;
    win.mark = null;
    stack = [{ k: "root", x: 0, y: 0, ox: 0, oy: 0, kids: [] }];
    shadows = [];
  }
  const place = (x, y, w, h) => { const p = top(); return `left:${px(x - p.ox)};top:${px(y - p.oy)};width:${px(w)};height:${px(h)};`; };

  // The tag and the attributes of an element, as `page_node.written` gives them.
  function read(about) {
    const lines = about.split("\n"), out = {};
    for (let i = 1; i < lines.length; i++) {
      const at = lines[i].indexOf("=");
      out[lines[i].slice(0, at)] = lines[i].slice(at + 1).replace(/\u2028/g, "\n");
    }
    return [lines[0], out];
  }

  function enter(num, x, y, w, h, about) {
    const [tag, attrs] = read(about);
    const n = { k: "e", num, tag: TAGS.has(tag) ? tag : "div", attrs, x, y, w, h, ox: x, oy: y, css: place(x, y, w, h), own: "", inner: false, shade: "", kids: [], field: null };
    if ("focused" in attrs) win.focus = n;
    if ("active" in attrs) win.mark = n;
    n.drag = "drag" in attrs;
    for (const k of ["focused", "active", "drag"]) delete attrs[k];
    const role = ROLES[n.tag];
    if (role && !attrs.role) attrs.role = role;
    if (n.tag === "button") attrs.type = "button";
    top().kids.push(n);
    stack.push(n);
  }
  function leave() { stack.pop(); }

  function field(x, y, w, h, font, size, ink, about) {
    const [kind, attrs] = read(about);
    const n = { k: "f", kind, attrs, css: place(x, y, w, h), kids: null };
    if (size > 0) {
      const f = face(font, size);
      n.css += `font:${f.css};line-height:${attrs.line ? attrs.line + "px" : px(h)};color:${color(ink, 1)};`;
    }
    if (attrs.paper) n.css += `--ink:${color(Number(attrs.ink), 1)};--paper:${color(Number(attrs.paper), 1)};`;
    if (attrs.hint) n.css += `--hint:${color(Number(attrs.hint), 1)};--mark:${color(Number(attrs.mark), 1)};${attrs.marked ? `--marked:${color(Number(attrs.marked), 1)};` : ""}`;
    for (let i = stack.length - 1; i >= 0; i--) {
      if (stack[i].num) {
        const owner = stack[i];
        n.num_of = owner.num;
        owner.field = n;
        if (kind === "typing") for (const k in owner.attrs) if (k === "role" || k.startsWith("aria-")) attrs[k] = owner.attrs[k];
        if (owner.attrs.id && !attrs.name) attrs.name = owner.attrs.id;
        delete owner.attrs.tabindex;
        break;
      }
    }
    top().kids.push(n);
  }

  function shadow(c, x, y, blur, spread) { shadows.push([c, x, y, blur, spread]); }

  function box(x, y, w, h, r, b, c, from, to, alpha) {
    let css = "", shade = "";
    for (const s of shadows) shade = `${px(s[1])} ${px(s[2])} ${px(s[3])} ${px(s[4])} ${color(s[0], alpha)}` + (shade ? "," + shade : "");
    shadows = [];
    const plain = from === to;
    if ((from >>> 24) !== 0 || (to >>> 24) !== 0) css += plain ? `background-color:${color(from, alpha)};` : `background-image:linear-gradient(${color(from, alpha)},${color(to, alpha)});background-origin:border-box;`;
    const edges = b[0] > 0 || b[1] > 0 || b[2] > 0 || b[3] > 0;
    if (edges) css += `border-width:${b.map(px).join(" ")};border-color:${c.map((k) => color(k, alpha)).join(" ")};`;
    const round = r[0] > 0 || r[1] > 0 || r[2] > 0 || r[3] > 0;
    if (round) css += `border-radius:${r.map(px).join(" ")};`;
    const p = top();
    if (p.k === "e" && p.kids.length === 0 && !p.own && !p.inner && Math.abs(p.x - x) < 0.01 && Math.abs(p.y - y) < 0.01 && Math.abs(p.w - w) < 0.01 && Math.abs(p.h - h) < 0.01) {
      // The element's own; what is under it was only shadows.
      if (shade) p.shade = shade + (p.shade ? "," + p.shade : "");
      if (css) {
        p.own = css;
        p.ox = x + b[3];
        p.oy = y + b[0];
      }
      return;
    }
    if (shade) css += `box-shadow:${shade};`;
    if (!css) return;
    p.kids.push({ k: "b", css: place(x, y, w, h) + css, flat: plain && !edges && !round && !shade ? [x, y, w, h, color(from, alpha)] : null });
  }

  function clip(x, y, w, h) {
    const p = top();
    if (p.k === "e" && p.kids.length === 0 && !p.inner && Math.abs(p.ox - x) < 0.01 && Math.abs(p.oy - y) < 0.01 && x + w <= p.x + p.w + 0.01 && y + h <= p.y + p.h + 0.01 && x + w + (p.ox - p.x) + 20 > p.x + p.w) {
      p.inner = true;
      stack.push(p);
      return;
    }
    const n = { k: "c", css: place(x, y, w, h), ox: x, oy: y, kids: [] };
    p.kids.push(n);
    stack.push(n);
  }
  function unclip() { stack.pop(); }

  function text(font, size, x, base, s, ink) {
    const f = face(font, size), p = top();
    top().kids.push({ k: "t", css: `left:${px(x - p.ox)};top:${px(base - f.up - p.oy)};font:${f.css};line-height:${px(f.up + f.down)};color:${color(ink, 1)};${manner(font, s)}`, text: s });
  }

  function line(x1, y1, x2, y2, width, ink) {
    const p = top(), last = p.kids[p.kids.length - 1];
    const l = [x1, y1, x2, y2, width, color(ink, 1)];
    if (last && last.k === "l") last.lines.push(l);
    else p.kids.push({ k: "l", lines: [l], ox: p.ox, oy: p.oy });
  }

  function picture(data, w, h, x, y, alpha) {
    if (kind_of(data) === "" && data.length !== w * h * 4) return;
    top().kids.push({ k: "p", css: place(x, y, w, h) + (alpha < 1 ? `opacity:${alpha};` : ""), data, w, h });
  }

  // ---- shapes and groups ----
  // What `how` of std.ui.draw says (see lib/std/ui/ui_shapes.h), as styles of
  // the page. The browser has no style for a mask that is painted, nor for tiles
  // of many things; those are painted on a canvas, which is then a picture.

  const NORMAL = 0, BLENDS = "normal multiply screen overlay darken lighten color-dodge color-burn hard-light soft-light difference exclusion hue saturation color luminosity plus-lighter".split(" ");
  const FILTERS = { l: "brightness", c: "contrast", g: "grayscale", i: "invert", o: "opacity", s: "saturate", e: "sepia" };
  const parts = (how) => how.match(/-?\d*\.?\d+(?:e[-+]?\d+)?|[A-Za-z|;]/g) || [];
  // Goes through letters and numbers.
  function reader(how) {
    const all = parts(how);
    let i = 0;
    return { more: () => i < all.length, next: () => all[i++], peek: () => all[i], num: () => Number(all[i++]), nums: (n) => { const out = []; while (n-- > 0) out.push(Number(all[i++])); return out; } };
  }
  const f3 = (v) => String(Math.round(v * 1000) / 1000);
  const device = () => (has_page && window.devicePixelRatio) || 1;

  // A path until `;` or its end, moved by (-ox, -oy): its text as SVG has it,
  // and the one box that it is, with its radii, when it is no more than that.
  function path_of(q, ox, oy, snap) {
    const k = device(), to = (v) => snap ? Math.round(v * k) / k : v;
    let d = "", box = null, n = 0;
    while (q.more()) {
      const c = q.next();
      if (c === ";") break;
      n++;
      if (c === "Z") d += "Z";
      else if (c === "M" || c === "L" || c === "C") {
        const v = q.nums(c === "C" ? 6 : 2);
        d += c + v.map((x, i) => f3(x - (i % 2 ? oy : ox))).join(" ");
      } else if (c === "R" || c === "E") {
        const [x0, y0, w, h] = q.nums(4), a = to(x0) - ox, b = to(y0) - oy, z = to(x0 + w) - ox, u = to(y0 + h) - oy;
        const e = c === "E" ? q.nums(8) : [0, 0, 0, 0, 0, 0, 0, 0];
        box = { x: a, y: b, w: z - a, h: u - b, r: e };
        const arc = (i, x, y) => e[i] > 0 && e[i + 1] > 0 ? `A${f3(e[i])} ${f3(e[i + 1])} 0 0 1 ${f3(x)} ${f3(y)}` : `L${f3(x)} ${f3(y)}`;
        d += `M${f3(a + e[0])} ${f3(b)}L${f3(z - e[2])} ${f3(b)}` + arc(2, z, b + e[3]) + `L${f3(z)} ${f3(u - e[5])}` + arc(4, z - e[4], u) + `L${f3(a + e[6])} ${f3(u)}` + arc(6, a, u - e[7]) + `L${f3(a)} ${f3(b + e[1])}` + arc(0, a + e[0], b) + "Z";
      }
    }
    return { d, box: n === 1 ? box : null };
  }

  // What fills a shape: its kind, its numbers and its stops.
  function shape_of(how) {
    const q = reader(how), out = { even: false, snap: false, blur: 0, kind: "s", ink: 0, at: [], repeats: false, stops: [], q };
    while (q.more()) {
      const c = q.next();
      if (c === "|") break;
      if (c === "e") out.even = true;
      else if (c === "n") out.snap = true;
      else if (c === "b") out.blur = q.num();
      else if (c === "s") out.ink = q.num();
      else {
        out.kind = c;
        out.at = q.nums(c === "c" ? 3 : 4);
        out.repeats = q.num() !== 0;
        for (let n = q.num(); n > 0; n--) out.stops.push(q.nums(2));
      }
    }
    return out;
  }

  // The same as a background of a box whose corner is at (x, y).
  function fill_css(s, x, y, w, h) {
    const last = () => `background-color:${color(s.stops[s.stops.length - 1][1] | 0, 1)};`;
    if (s.kind === "s") return `background-color:${color(s.ink | 0, 1)};`;
    const name = s.repeats ? "repeating-" : "", ink = (c) => color(c | 0, 1);
    if (s.kind === "l") {
      const dx = s.at[2] - s.at[0], dy = s.at[3] - s.at[1], long = Math.hypot(dx, dy);
      if (long < 1e-6) return last();
      const ux = dx / long, uy = dy / long, half = (Math.abs(w * ux) + Math.abs(h * uy)) / 2;
      const from = (s.at[0] - x - w / 2) * ux + (s.at[1] - y - h / 2) * uy + half;
      return `background-image:${name}linear-gradient(${f3(Math.atan2(dx, -dy) * 180 / Math.PI)}deg,${s.stops.map((t) => ink(t[1]) + " " + f3(from + t[0] * long) + "px").join(",")});`;
    }
    if (s.kind === "r") {
      if (s.at[2] < 1e-6 || s.at[3] < 1e-6) return last();
      return `background-image:${name}radial-gradient(${f3(s.at[2])}px ${f3(s.at[3])}px at ${f3(s.at[0] - x)}px ${f3(s.at[1] - y)}px,${s.stops.map((t) => ink(t[1]) + " " + f3(t[0] * 100) + "%").join(",")});`;
    }
    return `background-image:${name}conic-gradient(from ${f3(s.at[2])}deg at ${f3(s.at[0] - x)}px ${f3(s.at[1] - y)}px,${s.stops.map((t) => ink(t[1]) + " " + f3(t[0] * 360) + "deg").join(",")});`;
  }

  let next_at = [0, 0, 0, 0];
  function next_in(x, y, w, h) { next_at = [x, y, w, h]; }

  function shape(how, alpha) {
    const s = shape_of(how), soft = Math.ceil(s.blur * 3), x = next_at[0] - soft, y = next_at[1] - soft, w = next_at[2] + 2 * soft, h = next_at[3] + 2 * soft, p = path_of(s.q, x, y, s.snap), seen = alpha < 1 ? `opacity:${f3(alpha)};` : "";
    const b = p.box;
    let n;
    if (b) {
      const round = b.r.some((v) => v > 0) ? `border-radius:${[0, 2, 4, 6].map((i) => px(b.r[i])).join(" ")}/${[1, 3, 5, 7].map((i) => px(b.r[i])).join(" ")};` : "";
      n = { k: "s", css: place(x + b.x, y + b.y, b.w, b.h) + round + fill_css(s, x + b.x, y + b.y, b.w, b.h) + seen };
    } else {
      n = { k: "s", css: place(x, y, w, h) + `clip-path:path(${s.even ? "evenodd," : ""}"${p.d}");` + fill_css(s, x, y, w, h) + seen };
    }
    if (s.blur > 0) {
      // What clips comes after what blurs, so it is in an element of its own.
      const o = { k: "g", css: place(x, y, w, h) + `filter:blur(${f3(s.blur)}px);`, ox: x, oy: y, kids: [] };
      n.css = n.css.replace(/^left:[^;]*;top:[^;]*;/, `left:${px(b ? b.x : 0)};top:${px(b ? b.y : 0)};`);
      o.kids.push(n);
      n = o;
    }
    top().kids.push(n);
  }

  // Filters until `;`, as CSS has them.
  function filters_of(q) {
    const out = [];
    while (q.more()) {
      const c = q.next();
      if (c === ";") break;
      if (c === "b") out.push(`blur(${f3(q.num())}px)`);
      else if (c === "h") out.push(`hue-rotate(${f3(q.num())}deg)`);
      else if (c === "d") { const [x, y, soft, ink] = q.nums(4); out.push(`drop-shadow(${f3(x)}px ${f3(y)}px ${f3(soft)}px ${color(ink | 0, 1)})`); }
      else if (FILTERS[c]) out.push(`${FILTERS[c]}(${f3(q.num())})`);
    }
    return out.join(" ");
  }

  // What is painted now goes to a canvas: the commands, and in how many groups.
  let kept = null, deep = 0;
  const groups = [];

  function begin_group(how) {
    const at = next_at;
    if (kept) { deep++; kept.push(["begin_group", [how]]); return; }
    const first = parts(how)[0];
    if (first === "K" || first === "W") {
      kept = []; deep = 0;
      groups.push({ how, at });
      return;
    }
    // An element for each group; more when the order is another than that of
    // the styles: first what moves it, then what clips it.
    const q = reader(how), all = [];
    let g = null;
    const fresh = () => { g = { move: "", css: "", clip: "", box: null }; all.push(g); };
    fresh();
    while (q.more()) {
      const c = q.next();
      if (c === "T" || c === "Q") {
        if (g.clip) fresh();
        if (c === "T") g.move += `matrix(${q.nums(6).join(",")}) `;
        else { q.nums(4); g.move += `matrix3d(${q.nums(16).join(",")}) `; }
      } else if (c === "O") g.css += `opacity:${f3(q.num())};`;
      else if (c === "B") { const b = q.num(); if (b !== NORMAL) all[0].css += `mix-blend-mode:${BLENDS[b] || "normal"};`; }
      else if (c === "A") g.css += "isolation:isolate;";
      else if (c === "F") g.css += `filter:${filters_of(q)};`;
      else if (c === "G") g.behind = filters_of(q);
      else if (c === "P") {
        if (g.clip) fresh();
        const even = q.peek() === "e";
        if (even || q.peek() === "z") q.next();
        const p = path_of(q, at[0], at[1], true);
        g.clip = (even ? "evenodd," : "") + `"${p.d}"`;
        g.box = p.box;
      }
    }
    for (const one of all) {
      let [ox, oy, w, h] = at, more = one.css;
      if (one.behind && one.box) {
        // What is behind shows changed only inside the element's own box.
        const b = one.box;
        ox += b.x; oy += b.y; w = b.w; h = b.h;
        more += `backdrop-filter:${one.behind};-webkit-backdrop-filter:${one.behind};border-radius:${[0, 2, 4, 6].map((i) => px(b.r[i])).join(" ")}/${[1, 3, 5, 7].map((i) => px(b.r[i])).join(" ")};overflow:hidden;overflow:clip;`;
        one.clip = "";
      }
      const p = top();
      let css = place(ox, oy, w, h) + more;
      if (one.move) css += `transform-origin:${px(-ox)} ${px(-oy)};transform:${one.move.trim()};`;
      if (one.clip) css += `clip-path:path(${one.clip});`;
      const n = { k: "g", css, ox, oy, at, kids: [], masks: null };
      p.kids.push(n);
      stack.push(n);
    }
    groups.push({ n: all.length });
  }

  function end_group() {
    if (kept && deep > 0) { deep--; kept.push(["end_group", []]); return; }
    const g = groups.pop();
    if (!kept) { for (let i = 0; i < g.n; i++) stack.pop(); return; }
    const list = kept;
    kept = null;
    const q = reader(g.how);
    if (q.next() === "K") {
      const p = top();
      if (p.k === "g") (p.masks = p.masks || []).push({ how: q.next(), list });
      return;
    }
    const [x, y, w, h, sx, sy, X, Y, W, H] = q.nums(10), one = list.length === 1 ? list[0] : null;
    const n = { k: "w", list, w, h, sx, sy, url: "" };
    n.css = place(X, Y, W, H) + `background-repeat:repeat;background-position:${f3(x - X)}px ${f3(y - Y)}px;background-size:${f3(sx)}px ${f3(sy)}px;`;
    n.x = x; n.y = y;
    if (one && one[0] === "picture_in" && kind_of(one[1][0]) !== "" && Math.abs(sx - w) < 0.01 && Math.abs(sy - h) < 0.01) {
      const a = one[1];
      if (Math.abs(a[3] - x) < 0.01 && Math.abs(a[4] - y) < 0.01 && Math.abs(a[5] - w) < 0.01 && Math.abs(a[6] - h) < 0.01 && a[7] >= 1) {
        n.url = picture_url(a[0]);
        if (a[8]) n.css += "image-rendering:pixelated;";
      }
    }
    top().kids.push(n);
  }

  function picture_in(data, w, h, x, y, wide, high, alpha, nearest) {
    if (kind_of(data) === "" && data.length !== w * h * 4) return;
    top().kids.push({ k: "p", css: place(x, y, wide, high) + (alpha < 1 ? `opacity:${alpha};` : "") + (nearest ? "image-rendering:pixelated;" : ""), data, w, h });
  }

  // Text whose letters lean, are heavier, have other room between them, …
  function letters_of(how) {
    const q = reader(how), o = { lean: 0, bold: 0, soft: 0, letter: 0, word: 0, wide: 1, line: 0, ink: 0xFF000000 };
    while (q.more()) {
      const c = q.next();
      if (c === "k") o.lean = q.num();
      else if (c === "w") o.bold = q.num();
      else if (c === "b") o.soft = q.num();
      else if (c === "g") { o.letter = q.num(); o.word = q.num(); }
      else if (c === "z") o.wide = q.num();
      else if (c === "u") q.num();
      else if (c === "o") o.line = q.num();
      else if (c === "s") o.ink = q.num();
    }
    return o;
  }
  function letters(font, size, x, base, s, how, alpha) {
    const f = face(font, size), p = top(), o = letters_of(how);
    let css = `left:${px(x - p.ox)};top:${px(base - f.up - p.oy)};font:${f.css};line-height:${px(f.up + f.down)};${o.line ? `color:transparent;-webkit-text-stroke:${f3(o.line)}px ` : "color:"}${color(o.ink | 0, alpha)};${manner(font, s)}`;
    if (o.letter) css += `letter-spacing:${f3(o.letter)}px;`;
    if (o.word) css += `word-spacing:${f3(o.word)}px;`;
    if (o.lean || o.wide !== 1) css += `transform-origin:0 ${px(f.up)};transform:matrix(${f3(o.wide)},0,${f3(-o.lean * o.wide)},1,0,0);`;
    if (o.bold) css += `text-shadow:${f3(o.bold)}px 0 currentColor;`;
    if (o.soft) css += `filter:blur(${f3(o.soft)}px);`;
    p.kids.push({ k: "t", css, text: s });
  }

  // ---- on a canvas ----

  const images = new WeakMap();
  // The picture of some bytes, or null as long as the browser reads it; `then`
  // is called when it has.
  function image_of(data, w, h, then) {
    let i = images.get(data);
    if (!i) {
      if (kind_of(data) === "") {
        const c = document.createElement("canvas");
        c.width = w; c.height = h;
        c.getContext("2d").putImageData(new ImageData(new Uint8ClampedArray(data), w, h), 0, 0);
        i = { el: c, ready: true, then: [] };
      } else {
        i = { el: new Image(), ready: false, then: [] };
        i.el.onload = () => { i.ready = true; for (const f of i.then.splice(0)) f(); };
        i.el.src = picture_url(data);
      }
      images.set(data, i);
    }
    if (!i.ready && then) i.then.push(then);
    return i.ready ? i.el : null;
  }

  const channels = (c) => [(c >>> 16) & 255, (c >>> 8) & 255, c & 255, (c >>> 24) & 255];
  function between(a, b, t) {
    const p = channels(a), q = channels(b), al = p[3] + (q[3] - p[3]) * t;
    const v = [0, 1, 2].map((i) => al > 0 ? Math.round((p[i] * p[3] * (1 - t) + q[i] * q[3] * t) / al) : 0);
    return `rgba(${v.join(",")},${f3(al / 255)})`;
  }
  // The stops as a canvas takes them: between 0 and 1, and with more of them
  // where the alpha changes, as it does not mix colors with that.
  function paint_of(c, s, w, h) {
    if (s.kind === "s") return color(s.ink | 0, 1);
    let st = s.stops;
    if (s.repeats && s.kind !== "s") {
      const a = st[0][0], long = st[st.length - 1][0] - a;
      if (long > 1e-6) {
        const far = s.kind === "c" ? [0, 1] : (() => {
          const ts = [[0, 0], [w, 0], [0, h], [w, h]].map(([x, y]) => {
            if (s.kind === "r") return Math.hypot((x - s.at[0]) / s.at[2], (y - s.at[1]) / s.at[3]);
            const dx = s.at[2] - s.at[0], dy = s.at[3] - s.at[1];
            return ((x - s.at[0]) * dx + (y - s.at[1]) * dy) / (dx * dx + dy * dy || 1);
          });
          return [s.kind === "r" ? 0 : Math.min(...ts), Math.max(...ts)];
        })();
        const from = Math.floor((far[0] - a) / long), to = Math.min(from + 400, Math.ceil((far[1] - a) / long));
        const all = [];
        for (let i = from; i < Math.max(to, from + 1); i++) for (const t of st) all.push([t[0] + i * long, t[1]]);
        st = all;
      }
    }
    const lo = s.kind === "l" ? st[0][0] : 0, hi = s.kind === "c" ? 1 : Math.max(st[st.length - 1][0], lo + 1e-6);
    let g;
    if (s.kind === "l") {
      const dx = s.at[2] - s.at[0], dy = s.at[3] - s.at[1];
      g = c.createLinearGradient(s.at[0] + dx * lo, s.at[1] + dy * lo, s.at[0] + dx * hi, s.at[1] + dy * hi);
    } else if (s.kind === "r") g = c.createRadialGradient(s.at[0], s.at[1], 0, s.at[0], s.at[1], Math.max(s.at[2], 1e-6) * hi);
    else g = c.createConicGradient((s.at[2] - 90) * Math.PI / 180, s.at[0], s.at[1]);
    const put = (t, ink) => { const at = (t - lo) / (hi - lo); if (at >= 0 && at <= 1) g.addColorStop(at, ink); };
    st.forEach((t, i) => {
      const b = st[i + 1];
      put(t[0], between(t[1], t[1], 0));
      if (!b || b[0] <= t[0]) return;
      const steps = (t[1] >>> 24) !== (b[1] >>> 24) ? 8 : 1;
      for (let j = 1; j < steps; j++) put(t[0] + (b[0] - t[0]) * j / steps, between(t[1], b[1], j / steps));
      // What is outside of 0 and 1 still says what is at their edges.
      for (const edge of [lo, hi]) if (t[0] < edge && b[0] > edge) put(edge, between(t[1], b[1], (edge - t[0]) / (b[0] - t[0])));
    });
    return g;
  }

  // Plays commands on a canvas; false when a picture is still being read.
  function play(c, list, w, h, then) {
    let whole = true;
    const open = [];
    const fill = (path, s, k) => {
      c.save();
      if (s.blur > 0) c.filter = `blur(${f3(s.blur * k)}px)`;
      if (s.kind === "r" && s.at[2] > 0 && s.at[2] !== s.at[3]) {
        // A canvas has only round ones; the place is made wide instead.
        c.clip(path, s.even ? "evenodd" : "nonzero");
        c.translate(s.at[0], s.at[1]);
        c.scale(1, s.at[3] / s.at[2]);
        c.translate(-s.at[0], -s.at[1]);
        c.fillStyle = paint_of(c, { ...s, at: [s.at[0], s.at[1], s.at[2], s.at[2]] }, w, h);
        c.fillRect(-1e5, -1e5, 2e5, 2e5);
      } else {
        c.fillStyle = paint_of(c, s, w, h);
        c.fill(path, s.even ? "evenodd" : "nonzero");
      }
      c.restore();
    };
    const zoom = () => { const m = c.getTransform(); return Math.sqrt(Math.abs(m.a * m.d - m.b * m.c)); };
    let shades = [];
    for (const [name, a] of list) {
      if (name === "shape") {
        const s = shape_of(a[0]);
        c.save();
        c.globalAlpha *= a[1];
        fill(new Path2D(path_of(s.q, 0, 0, false).d), s, zoom());
        c.restore();
      } else if (name === "shadow") shades.push(a);
      else if (name === "box") {
        const [x, y, bw, bh, r, b, ink, from, to, alpha] = a;
        const round = (e, dx, dy) => new Path2D(path_of(reader(`E ${x + dx - e} ${y + dy - e} ${bw + 2 * e} ${bh + 2 * e} ${[0, 0, 1, 1, 2, 2, 3, 3].map((i) => r[i] > 0 ? Math.max(0, Math.min(r[i], bw / 2, bh / 2) + e) : 0).join(" ")}`), 0, 0, false).d);
        c.save();
        c.globalAlpha *= alpha;
        for (const s of shades) fill(round(s[4], s[1], s[2]), { kind: "s", ink: s[0], blur: s[3] / 2 }, zoom());
        shades = [];
        fill(round(0, 0, 0), from === to ? { kind: "s", ink: from } : { kind: "l", at: [x, y, x, y + bh], stops: [[0, from], [1, to]] }, 1);
        if (b.some((v) => v > 0)) {
          c.clip(round(0, 0, 0));
          const o = [[x, y], [x + bw, y], [x + bw, y + bh], [x, y + bh]], i = [[x + b[3], y + b[0]], [x + bw - b[1], y + b[0]], [x + bw - b[1], y + bh - b[2]], [x + b[3], y + bh - b[2]]];
          for (let e = 0; e < 4; e++) if (b[e] > 0) {
            c.fillStyle = color(ink[e], 1);
            c.beginPath();
            [o[e], o[(e + 1) % 4], i[(e + 1) % 4], i[e]].forEach((q, j) => j ? c.lineTo(q[0], q[1]) : c.moveTo(q[0], q[1]));
            c.fill();
          }
        }
        c.restore();
      } else if (name === "text" || name === "letters") {
        const o = name === "letters" ? letters_of(a[5]) : { lean: 0, bold: 0, soft: 0, letter: 0, word: 0, wide: 1, line: 0, ink: a[5] };
        c.save();
        c.font = face(a[0], a[1]).css;
        c.fillStyle = color(o.ink | 0, name === "letters" ? a[6] : 1);
        if (o.soft) c.filter = `blur(${f3(o.soft * zoom())}px)`;
        if (o.letter) c.letterSpacing = o.letter + "px";
        if (o.word) c.wordSpacing = o.word + "px";
        c.transform(o.wide, 0, -o.lean * o.wide, 1, a[2], a[3]);
        if (o.line) { c.strokeStyle = c.fillStyle; c.lineWidth = o.line; c.lineJoin = "round"; c.strokeText(ordered(a[4]), 0, 0); }
        else c.fillText(ordered(a[4]), 0, 0);
        if (o.bold) c.fillText(ordered(a[4]), o.bold, 0);
        c.restore();
      } else if (name === "line") {
        c.strokeStyle = color(a[5], 1);
        c.lineWidth = a[4];
        c.lineCap = a[4] > 1 ? "round" : "butt";
        c.beginPath(); c.moveTo(a[0], a[1]); c.lineTo(a[2], a[3]); c.stroke();
      } else if (name === "picture_in" || name === "picture") {
        const [data, pw, ph, x, y] = a, full = name === "picture", i = image_of(data, pw, ph, then);
        if (!i) { whole = false; continue; }
        c.save();
        c.globalAlpha *= full ? a[5] : a[7];
        c.imageSmoothingEnabled = !(!full && a[8]);
        c.drawImage(i, x, y, full ? pw : a[5], full ? ph : a[6]);
        c.restore();
      } else if (name === "clip") {
        c.save(); c.beginPath(); c.rect(...a); c.clip();
      } else if (name === "unclip") c.restore();
      else if (name === "begin_group") {
        const below = c, el = document.createElement("canvas"), m = below.getTransform();
        el.width = below.canvas.width; el.height = below.canvas.height;
        c = el.getContext("2d");
        c.setTransform(m);
        const g = { below, part: 1, blend: NORMAL, filter: "", mask: "" }, q = reader(a[0]);
        while (q.more()) {
          const k = q.next();
          if (k === "T") c.transform(...q.nums(6));
          else if (k === "Q") { q.nums(4); const t = q.nums(16); c.transform(t[0], t[1], t[4], t[5], t[12], t[13]); }
          else if (k === "O") g.part = q.num();
          else if (k === "B") g.blend = q.num();
          else if (k === "K") g.mask = q.next();
          else if (k === "F") g.filter = filters_of(q);
          else if (k === "G") filters_of(q);
          else if (k === "W") g.tile = q.nums(10);
          else if (k === "P") {
            const even = q.peek() === "e";
            if (even || q.peek() === "z") q.next();
            c.clip(new Path2D(path_of(q, 0, 0, false).d), even ? "evenodd" : "nonzero");
          }
        }
        open.push(g);
      } else if (name === "end_group") {
        const g = open.pop(), el = c.canvas;
        if (!g) continue;
        c = g.below;
        c.save();
        if (g.tile) {
          const [x, y, tw, th, sx, sy, X, Y, W, H] = g.tile;
          const m = c.getTransform(), k = zoom(), one = document.createElement("canvas");
          one.width = Math.max(1, Math.round(sx * k)); one.height = Math.max(1, Math.round(sy * k));
          const p = m.transformPoint({ x, y });
          one.getContext("2d").drawImage(el, p.x, p.y, Math.min(tw, sx) * k, Math.min(th, sy) * k, 0, 0, Math.min(tw, sx) * k, Math.min(th, sy) * k);
          c.beginPath(); c.rect(X, Y, W, H); c.clip();
          c.translate(x, y);
          c.scale(sx / one.width, sy / one.height);
          c.fillStyle = c.createPattern(one, "repeat");
          c.fillRect(-1e5, -1e5, 2e5, 2e5);
        } else {
          c.setTransform(1, 0, 0, 1, 0, 0);
          c.globalAlpha = g.part;
          if (g.filter) c.filter = g.filter;
          if (g.mask) { by_mask(c, el, g.mask); }
          else {
            c.globalCompositeOperation = g.blend === NORMAL ? "source-over" : BLENDS[g.blend] === "plus-lighter" ? "lighter" : BLENDS[g.blend];
            c.drawImage(el, 0, 0);
          }
        }
        c.restore();
      }
    }
    return whole;
  }

  // Leaves of `c` what a mask shows: `a` where it is full, `o` where it is
  // empty, `l` as light as it is.
  function by_mask(c, el, how) {
    if (how === "l") {
      const g = el.getContext("2d"), d = g.getImageData(0, 0, el.width, el.height), v = d.data;
      for (let i = 0; i < v.length; i += 4) v[i + 3] = Math.round((0.2126 * v[i] + 0.7152 * v[i + 1] + 0.0722 * v[i + 2]) * v[i + 3] / 255);
      g.setTransform(1, 0, 0, 1, 0, 0);
      g.putImageData(d, 0, 0);
    }
    c.globalCompositeOperation = how === "o" ? "destination-out" : "destination-in";
    c.setTransform(1, 0, 0, 1, 0, 0);
    c.drawImage(el, 0, 0);
  }

  let data_ids = 0;
  const data_names = new WeakMap();
  const sign_of = (list) => JSON.stringify(list, (k, v) => {
    if (v && v.buffer) { if (!data_names.has(v)) data_names.set(v, ++data_ids); return "#" + data_names.get(v); }
    return v;
  });
  const painted = new Map();
  // The picture that `draw` makes on a canvas for this place, as an address;
  // the same one again as long as `sign` is the same. "" while it waits.
  function painted_url(sign, x, y, w, h, draw) {
    const k = Math.min(device(), 4096 / Math.max(w, h, 1)), key = [k, x, y, w, h].join(" ") + sign;
    let url = painted.get(key);
    if (url !== undefined) return url;
    const el = document.createElement("canvas");
    el.width = Math.max(1, Math.round(w * k)); el.height = Math.max(1, Math.round(h * k));
    let c = null;
    try { c = el.getContext("2d"); } catch (e) { return ""; }
    if (!c) return "";
    c.setTransform(el.width / w, 0, 0, el.height / h, -x * el.width / w, -y * el.height / h);
    if (!draw(c)) return "";
    url = el.toDataURL();
    if (painted.size > 200) painted.clear();
    painted.set(key, url);
    return url;
  }

  function tile_css(el, n) {
    if (!n.url) n.url = painted_url(sign_of(n.list), n.x, n.y, n.sx, n.sy, (c) => {
      c.beginPath(); c.rect(n.x, n.y, Math.min(n.w, n.sx), Math.min(n.h, n.sy)); c.clip();
      return play(c, n.list, n.x + n.w, n.y + n.h, () => { if (el.$s === n) el.style.cssText = tile_css(el, n); });
    });
    return n.css + (n.url ? `background-image:url("${n.url}");` : "");
  }

  function mask_css(el, n) {
    const [x, y, w, h] = n.at;
    if (!(w > 0 && h > 0)) return n.css;
    const again = () => { if (el.$s === n) el.style.cssText = mask_css(el, n); };
    const url = painted_url(sign_of(n.masks), x, y, w, h, (c) => {
      let whole = true;
      c.save();
      c.setTransform(1, 0, 0, 1, 0, 0);
      c.fillRect(0, 0, c.canvas.width, c.canvas.height);
      c.restore();
      for (const m of n.masks) {
        const one = document.createElement("canvas");
        one.width = c.canvas.width; one.height = c.canvas.height;
        const g = one.getContext("2d");
        g.setTransform(c.getTransform());
        whole = play(g, m.list, x + w, y + h, again) && whole;
        c.save();
        by_mask(c, one, m.how);
        c.restore();
      }
      return whole;
    });
    return n.css + (url ? `mask:url("${url}") 0 0/${f3(w)}px ${f3(h)}px no-repeat;` : "visibility:hidden;");
  }

  // While commands are kept for a canvas, they paint nothing yet.
  const kept_too = (name, f) => (...a) => { if (kept) kept.push([name, a]); else f(...a); };
  const only = (f) => (...a) => { if (!kept) f(...a); };

  // A run of many plain boxes, as the shades of a color, is one drawing.
  const MANY = 64;
  function gather(n) {
    const out = [];
    for (let i = 0; i < n.kids.length;) {
      let j = i;
      while (j < n.kids.length && n.kids[j].flat) j++;
      if (j - i > MANY) {
        const all = n.kids.slice(i, j).map((b) => b.flat);
        const x = Math.min(...all.map((b) => b[0])), y = Math.min(...all.map((b) => b[1]));
        const w = Math.max(...all.map((b) => b[0] + b[2])) - x, h = Math.max(...all.map((b) => b[1] + b[3])) - y;
        out.push({ k: "d", css: `left:${px(x - n.ox)};top:${px(y - n.oy)};width:${px(w)};height:${px(h)};`, x, y, w, h, all, sign: all.join(";") });
        i = j;
      } else {
        out.push(n.kids[i++]);
      }
    }
    return out;
  }

  // ---- the page itself ----

  function make(n) {
    if (n.k === "f") {
      const tag = n.kind === "area" || n.kind === "typing" ? "textarea" : n.kind === "select" ? "select" : "input";
      const el = document.createElement(tag);
      const ghost = "ghost" in n.attrs;
      el.className = (ghost ? "ppl-ghost" : "ppl-field") + (n.kind === "checkbox" || n.kind === "radio" || n.kind === "range" || n.kind === "typing" ? " ppl-over" : "");
      if (tag === "input" && n.kind !== "text") el.type = n.kind;
      if (tag === "textarea") el.setAttribute("wrap", "off");
      if (n.kind === "typing") { el.setAttribute("autocapitalize", "off"); el.setAttribute("autocomplete", "off"); el.spellcheck = false; }
      return el;
    }
    if (n.k === "l") return document.createElementNS(SVG, "svg");
    const el = document.createElement(n.k === "e" ? n.tag : n.k === "t" ? "span" : n.k === "p" ? "img" : n.k === "d" ? "canvas" : "div");
    if (n.k === "t") el.className = "ppl-text";
    if (n.k === "c") el.className = "ppl-clip";
    if (n.k === "g" || n.k === "s" || n.k === "w") el.className = "ppl-shape";
    if (n.k === "p") { el.alt = ""; el.draggable = false; }
    return el;
  }

  function attributes(el, was, now) {
    for (const k in was) if (!(k in now)) el.removeAttribute(k);
    for (const k in now) if (was[k] !== now[k]) el.setAttribute(k, now[k]);
  }

  const NOT_ATTRIBUTES = new Set(["value", "sel", "hint", "mark", "marked", "ink", "paper", "pick", "line", "ghost", "options", "checked", "type", "disabled"]);
  function update_field(el, old, n) {
    el.$field = n;
    const a = n.attrs, b = old ? old.attrs : {};
    const plain = (o) => Object.fromEntries(Object.entries(o).filter(([k, v]) => !NOT_ATTRIBUTES.has(k) && !(k === "aria-label" && v === "")));
    attributes(el, plain(b), plain(a));
    if (n.kind === "text" && (b.type || "") !== (a.type || "")) el.type = a.type || "text";
    if (el.disabled !== "disabled" in a) el.disabled = "disabled" in a;
    if (n.kind === "select" && a.options !== b.options) {
      el.textContent = "";
      if (a.options !== "") for (const o of a.options.split("\u001f")) {
        const one = document.createElement("option");
        one.textContent = o;
        el.append(one);
      }
    }
    if ("pick" in a) picker = el;
    n.told = old ? old.told : "";
    show_field(el, n);
  }

  // Makes a control say what the program says, after the user changed it too.
  function show_field(el, n) {
    const a = n.attrs;
    if (n.kind === "text" || n.kind === "area") {
      if (el.$composing) return;
      let fresh = false;
      if (el.value !== a.value) { el.value = a.value; fresh = true; }
      if ((fresh || a.sel !== n.told) && document.activeElement === el) select_in(el, n);
    } else if (n.kind === "checkbox" || n.kind === "radio") {
      el.checked = a.checked === "true";
      el.indeterminate = a.checked === "mixed";
    } else if (n.kind === "select") {
      if (el.selectedIndex !== Number(a.value)) el.selectedIndex = Number(a.value);
    } else if (n.kind === "range") {
      if (el.value !== a.value) el.value = a.value;
    }
  }
  function select_in(el, n) {
    const [from, to] = n.attrs.sel.split(",").map((s) => to_js(el.value, Number(s)));
    n.told = n.attrs.sel;
    try { el.setSelectionRange(Math.min(from, to), Math.max(from, to), to < from ? "backward" : "forward"); } catch (e) { return; }
    if (n.kind === "area") {
      const high = Number(n.attrs.line), y = (el.value.slice(0, to).split("\n").length - 1) * high;
      if (y < el.scrollTop) el.scrollTop = y;
      else if (y + high > el.scrollTop + el.clientHeight) el.scrollTop = y + high - el.clientHeight;
    }
  }
  // Where the caret and the other end of the selection are, in characters.
  function selection(el) {
    const a = to_ppl(el.value, el.selectionStart || 0), b = to_ppl(el.value, el.selectionEnd || 0);
    return el.selectionDirection === "backward" ? b + "," + a : a + "," + b;
  }

  function update(old, n) {
    const el = n.el;
    if (n.k === "e") {
      n.css += n.own + (n.shade ? `box-shadow:${n.shade};` : "");
      const attrs = n.attrs;
      if (n.inner) attrs.class = (attrs.class ? attrs.class + " " : "") + "ppl-clip";
      attributes(el, old ? old.attrs : {}, attrs);
      el.$n = n;
    } else if (n.k === "f") {
      update_field(el, old, n);
    } else if (n.k === "t") {
      if (!old || old.text !== n.text) el.textContent = n.text;
    } else if (n.k === "p") {
      if (!old || old.data !== n.data) show_picture(el, n);
    } else if (n.k === "l") {
      draw_lines(el, n, old);
    } else if (n.k === "d") {
      if (!old || old.sign !== n.sign) draw_boxes(el, n);
    }
    if (n.k === "w" || n.masks) {
      el.$s = n;
      n.css = n.k === "w" ? tile_css(el, n) : mask_css(el, n);
    } else if (el.$s) el.$s = null;
    if (!old || old.css !== n.css) el.style.cssText = n.css;
  }

  function show_picture(el, n) {
    if (kind_of(n.data) !== "") { el.src = picture_url(n.data); return; }
    // Colors as a program made them.
    const c = document.createElement("canvas");
    c.width = n.w; c.height = n.h;
    c.getContext("2d").putImageData(new ImageData(new Uint8ClampedArray(n.data), n.w, n.h), 0, 0);
    el.src = c.toDataURL();
  }

  function draw_lines(el, n, old) {
    let x1 = Infinity, y1 = Infinity, x2 = -Infinity, y2 = -Infinity;
    for (const l of n.lines) {
      x1 = Math.min(x1, l[0], l[2]); y1 = Math.min(y1, l[1], l[3]); x2 = Math.max(x2, l[0], l[2]); y2 = Math.max(y2, l[1], l[3]);
    }
    n.css = `left:${px(x1 - n.ox)};top:${px(y1 - n.oy)};width:${px(Math.max(1, x2 - x1))};height:${px(Math.max(1, y2 - y1))};`;
    n.sign = n.lines.map((l) => [l[0] - x1, l[1] - y1, l[2] - x1, l[3] - y1, l[4], l[5]].join(" ")).join(";");
    if (old && old.sign === n.sign) return;
    if (!old) el.setAttribute("aria-hidden", "true");
    el.textContent = "";
    for (const l of n.lines) {
      const one = document.createElementNS(SVG, "line");
      const set = (k, v) => one.setAttribute(k, String(Math.round(v * 1000) / 1000));
      set("x1", l[0] - x1); set("y1", l[1] - y1); set("x2", l[2] - x1); set("y2", l[3] - y1); set("stroke-width", l[4]);
      one.setAttribute("stroke", l[5]);
      one.setAttribute("stroke-linecap", l[4] > 1 ? "round" : "butt");
      el.append(one);
    }
  }

  function draw_boxes(el, n) {
    const k = window.devicePixelRatio || 1;
    el.width = Math.ceil(n.w * k); el.height = Math.ceil(n.h * k);
    let g = null;
    try { g = el.getContext("2d"); } catch (e) { return; }
    if (!g) return;
    g.scale(k, k);
    for (const b of n.all) { g.fillStyle = b[4]; g.fillRect(b[0] - n.x, b[1] - n.y, b[2], b[3]); }
  }

  // Makes what is in `el` what `n` says, from what `old` made of it. An
  // element with a number keeps its place in the page's own state, as the
  // caret, also when it moves; the others are matched by kind, in their order.
  let numbers = new Map(), numbers_now = null;
  function patch(el, old, n) {
    n.el = el;
    const kids = gather(n);
    n.kids = kids;
    const pool = new Map(), left = new Set();
    if (old) for (const k of old.kids) {
      left.add(k);
      if (k.k === "e" && k.num) continue;
      const key = k.k + (k.kind || k.tag || "");
      if (!pool.has(key)) pool.set(key, []);
      pool.get(key).push(k);
    }
    for (const k of kids) {
      let was = null;
      if (k.k === "e" && k.num) {
        was = numbers.get(k.num) || null;
        if (was && was.tag !== k.tag) was = null;
        numbers.delete(k.num);
        numbers_now.set(k.num, k);
      } else {
        const all = pool.get(k.k + (k.kind || k.tag || ""));
        was = all && all.shift() || null;
      }
      if (was) left.delete(was);
      k.el = was ? was.el : make(k);
      k.was = was;
    }
    for (const k of left) if (k.el.parentNode === el) k.el.remove();
    let at = el.firstChild;
    for (const k of kids) {
      if (k.el === at) at = at.nextSibling;
      else el.insertBefore(k.el, at);
      update(k.was, k);
      if (k.kids) patch(k.el, k.was, k);
      k.was = null;
    }
  }

  let syncing = false, picker = null;
  function end() {
    const w = win;
    numbers = w.numbers;
    numbers_now = new Map();
    const tree = stack[0];
    syncing = true;
    patch(w.el, w.tree, tree);
    w.tree = tree;
    w.numbers = numbers_now;
    if (w.shown_ground !== w.ground) { w.el.style.backgroundColor = w.ground; w.shown_ground = w.ground; if (w.whole) document.documentElement.style.backgroundColor = w.ground; }
    give_focus(w);
    syncing = false;
    win = null;
    // Only as an answer to what the user does; else the list waits for them.
    if (picker) { const el = picker; picker = null; try { el.showPicker(); } catch (e) {} }
  }

  // The browser's focus goes where std.ui has it.
  function give_focus(w) {
    const n = w.focus;
    const el = n ? (n.field ? n.field.el : n.el) : w.el;
    const now = document.activeElement;
    if (now !== el && (n || w.el.contains(now)) && (active === 0 || active === w.id) && w.visible) {
      el.focus({ preventScroll: true });
      if (el.$field && (el.$field.kind === "text" || el.$field.kind === "area")) select_in(el, el.$field);
    }
    if (n) {
      if (w.mark) {
        if (!w.mark.el.id) w.mark.el.id = "ppl-line-" + (++ids);
        el.setAttribute("aria-activedescendant", w.mark.el.id);
      } else if (el.hasAttribute("aria-activedescendant")) {
        el.removeAttribute("aria-activedescendant");
      }
    }
  }

  // After the browser changed controls by itself: they show what the program
  // says, once it has seen the change.
  function settle(w) {
    if (!idle() || !w.tree) return;
    const walk = (n) => {
      if (n.k === "f") show_field(n.el, n);
      if (n.kids) n.kids.forEach(walk);
    };
    walk(w.tree);
  }

  // ---- windows ----

  function style_page() {
    if (document.getElementById("ppl-style")) return;
    const s = document.createElement("style");
    s.id = "ppl-style";
    s.textContent = CSS;
    (document.head || document.documentElement).append(s);
  }

  function open(title, width, height, resizable) {
    style_page();
    const w = { id: ++window_ids, tree: null, numbers: new Map(), visible: false, whole: false, w: width, h: height };
    const el = document.createElement("div");
    el.className = "ppl-window";
    el.tabIndex = -1;
    w.el = el;
    if (windows.size === 0) {
      const host = document.querySelector("[data-ppl]");
      w.host = host || document.body;
      w.whole = !host;
      if (host) {
        if (getComputedStyle(host).position === "static") host.style.position = "relative";
        if (host.clientHeight === 0) host.style.height = height + "px";
        el.style.inset = "0";
        el.setAttribute("role", "application");
        el.setAttribute("aria-label", title);
      } else {
        document.title = title;
        el.style.cssText = "position:fixed;inset:0";
      }
      el.style.visibility = "hidden";
      w.host.append(el);
      const size = () => { w.w = el.clientWidth || width; w.h = el.clientHeight || height; };
      size();
      const changed = () => {
        const a = w.w, b = w.h;
        size();
        if (a !== w.w || b !== w.h) send(RESIZE, w, { width: w.w, height: w.h });
      };
      if (typeof ResizeObserver === "function") { w.watch = new ResizeObserver(changed); w.watch.observe(el); }
      else window.addEventListener("resize", changed);
    } else {
      const f = document.createElement("div");
      f.className = "ppl-frame";
      f.setAttribute("role", "dialog");
      f.setAttribute("aria-label", title);
      const bar = document.createElement("div");
      bar.className = "ppl-title";
      const name = document.createElement("span");
      name.textContent = title;
      const x = document.createElement("button");
      x.type = "button";
      x.textContent = "×";
      x.setAttribute("aria-label", "Close");
      x.addEventListener("click", () => send(CLOSE, w, {}));
      bar.append(name, x);
      const body = document.createElement("div");
      body.className = "ppl-body";
      body.style.cssText = `width:${width}px;height:${height}px`;
      el.style.inset = "0";
      body.append(el);
      f.append(bar, body);
      f.style.visibility = "hidden";
      f.style.left = Math.max(0, (window.innerWidth - width) / 2) + "px";
      f.style.top = Math.max(0, (window.innerHeight - height - 30) / 3) + "px";
      document.body.append(f);
      w.frame = f; w.name = name; w.body = body;
      drag_by(bar, f, x);
    }
    windows.set(w.id, w);
    listen(w);
    return w.id;
  }

  function drag_by(bar, f, x) {
    let from = null;
    bar.addEventListener("pointerdown", (e) => {
      if (e.target === x) return;
      from = [e.clientX - f.offsetLeft, e.clientY - f.offsetTop];
      try { bar.setPointerCapture(e.pointerId); } catch (_) {}
    });
    bar.addEventListener("pointermove", (e) => {
      if (!from) return;
      f.style.left = Math.min(Math.max(e.clientX - from[0], 60 - f.offsetWidth), window.innerWidth - 60) + "px";
      f.style.top = Math.min(Math.max(e.clientY - from[1], 0), window.innerHeight - 30) + "px";
    });
    bar.addEventListener("pointerup", () => { from = null; });
  }

  function close(id) {
    const w = windows.get(id);
    if (!w) return;
    windows.delete(id);
    if (w.watch) w.watch.disconnect();
    (w.frame || w.el).remove();
    if (active === id) active = 0;
  }
  function show(id) {
    const w = windows.get(id);
    (w.frame || w.el).style.visibility = "";
    w.visible = true;
    active = id;
    syncing = true;
    if (w.focus) give_focus(w); else if (w.whole || w.frame) w.el.focus({ preventScroll: true });
    syncing = false;
  }
  function set_title(id, title) {
    const w = windows.get(id);
    if (!w) return;
    if (w.name) { w.name.textContent = title; w.frame.setAttribute("aria-label", title); }
    else if (w.whole) document.title = title;
  }
  function resize(id, width, height) {
    const w = windows.get(id);
    if (!w || !w.body) return;
    w.w = width; w.h = height;
    w.body.style.cssText = `width:${width}px;height:${height}px`;
    queue.push(Object.assign({ kind: RESIZE, window: id, button: 0, mods: 0, clicks: 0, repeat: false, x: 0, y: 0, dx: 0, dy: 0, code: 0, key: "", text: "" }));
  }

  // ---- what the user does ----

  const mac = has_page && /Mac|iPhone|iPad/.test(navigator.platform || "");
  const mods = (e) => (e.shiftKey ? 1 : 0) | (e.ctrlKey ? 2 : 0) | (e.altKey ? 4 : 0) | (e.metaKey ? 8 : 0);
  // The browser's own control that takes the mouse and the keys by itself.
  const own_field = (t) => t && t.$field && !t.disabled && (t.$field.kind === "text" || t.$field.kind === "area" || t.$field.kind === "select") ? t : null;
  const typing_field = (t) => t && t.$field && t.$field.kind === "typing" ? t : null;

  function listen(w) {
    const el = w.el;
    const at = (e) => { const r = el.getBoundingClientRect(); return { x: e.clientX - r.left, y: e.clientY - r.top, mods: mods(e) }; };
    const on = (name, f, how) => el.addEventListener(name, f, how);
    let pointer_click = false, menu_used = false, touch = null, held = 0;

    const press = (e, button) => {
      active = w.id;
      const p = at(e);
      p.button = button;
      send(MOVE, w, p);
      const taken = send(DOWN, w, p);
      if (button === 2) menu_used = taken;
      settle(w);
      return taken;
    };
    const release = (e, button) => {
      const p = at(e);
      p.button = button;
      send(UP, w, p);
      settle(w);
    };
    const draggable = (t) => { for (let x = t; x && x !== el; x = x.parentNode) if (x.$n && x.$n.drag) return true; return false; };
    const button_of = (e) => mac && e.button === 0 && e.ctrlKey ? 2 : e.button;

    on("pointerdown", (e) => {
      pointer_click = true;
      menu_used = false;
      if (e.pointerType === "touch") {
        touch = { id: e.pointerId, x: e.clientX, y: e.clientY, lx: e.clientX, ly: e.clientY, moved: false, pressed: false };
        if (own_field(e.target) || draggable(e.target)) { touch.pressed = true; press(e, 0); }
        else held = setTimeout(() => { if (touch && !touch.moved && !touch.pressed) { touch.menu = true; press(e, 2); release(e, 2); } }, 600);
        if (!own_field(e.target)) try { el.setPointerCapture(e.pointerId); } catch (_) {}
        return;
      }
      const b = button_of(e);
      const taken = press(e, b);
      if (own_field(e.target) && !taken) return;
      w.hold = true;
      try { el.setPointerCapture(e.pointerId); } catch (_) {}
    });
    on("mousedown", (e) => {
      // The focus goes where std.ui puts it, except in the browser's fields.
      if (!own_field(e.target) || w.hold) e.preventDefault();
      w.hold = false;
    });
    on("pointermove", (e) => {
      if (e.pointerType === "touch") {
        if (!touch || touch.id !== e.pointerId) return;
        if (touch.pressed) { send(MOVE, w, at(e)); settle(w); return; }
        if (!touch.moved && Math.hypot(e.clientX - touch.x, e.clientY - touch.y) < 8) return;
        clearTimeout(held);
        touch.moved = true;
        const p = at(e);
        p.dx = (e.clientX - touch.lx) / 40; p.dy = (e.clientY - touch.ly) / 40;
        touch.lx = e.clientX; touch.ly = e.clientY;
        if (!touch.menu) send(WHEEL, w, p);
        return;
      }
      send(MOVE, w, at(e));
    });
    on("pointerup", (e) => {
      if (e.pointerType === "touch") {
        clearTimeout(held);
        const t = touch;
        touch = null;
        if (!t || t.moved && !t.pressed || t.menu) return;
        if (!t.pressed) press(e, 0);
        release(e, 0);
        send(LEAVE, w, {});
        return;
      }
      release(e, button_of(e));
    });
    on("pointercancel", (e) => { clearTimeout(held); if (!touch || touch.pressed) release(e, 0); touch = null; });
    on("pointerleave", (e) => { if (e.pointerType !== "touch") send(LEAVE, w, {}); });
    on("contextmenu", (e) => {
      if (menu_used || touch) e.preventDefault();
      menu_used = false;
    });
    on("wheel", (e) => {
      const t = own_field(e.target);
      if (t && t.$field.kind === "area" && (e.deltaY < 0 ? t.scrollTop > 0 : t.scrollTop + t.clientHeight < t.scrollHeight - 1 || e.deltaX !== 0)) return;
      const k = (e.deltaMode === 1 ? 14 : e.deltaMode === 2 ? w.h : 1) / 40;
      const p = at(e);
      p.dx = -e.deltaX * k; p.dy = -e.deltaY * k;
      if (p.mods & 1 && p.dx === 0) { p.dx = p.dy; p.dy = 0; }
      if (e.ctrlKey) return;
      if (send(WHEEL, w, p)) e.preventDefault();
    }, { passive: false });
    // A press without a pointer: from a screen reader, or by the browser's own
    // keys, as the arrows among radios.
    on("click", (e) => {
      // The browser would open or close a section by itself.
      if (e.target.closest("summary,a")) e.preventDefault();
      if (pointer_click && e.detail !== 0) { pointer_click = false; settle(w); return; }
      const r = e.target.getBoundingClientRect(), o = el.getBoundingClientRect();
      if (own_field(e.target)) return;
      const p = { x: r.left - o.left + r.width / 2, y: r.top - o.top + r.height / 2, button: 0, mods: 0 };
      send(MOVE, w, p); send(DOWN, w, p); send(UP, w, p);
      settle(w);
    });
    on("focusin", (e) => {
      if (syncing) return;
      active = w.id;
      const n = number_at(e.target);
      if (n) { send(PAGE, w, { code: n, key: "focus" }); settle(w); }
    });
    on("beforeinput", (e) => {
      const t = own_field(e.target);
      if (t && t.$field.kind !== "select") {
        if (!e.isComposing && e.inputType.startsWith("insert") && typeof e.data === "string" && send(TEXT, w, { text: e.data })) e.preventDefault();
      } else if (typing_field(e.target) && !e.isComposing && e.cancelable) {
        e.preventDefault();
        if (typeof e.data === "string") send(TEXT, w, { text: e.data });
        else if (e.inputType === "deleteContentBackward") { send(KEY, w, { key: "Backspace" }); send(KEY_UP, w, { key: "Backspace" }); }
        else if (e.inputType === "insertLineBreak") { send(KEY, w, { key: "Enter" }); send(KEY_UP, w, { key: "Enter" }); }
      }
    });
    on("compositionstart", (e) => { e.target.$composing = true; });
    on("compositionend", (e) => {
      e.target.$composing = false;
      if (typing_field(e.target)) { e.target.value = ""; if (e.data) send(TEXT, w, { text: e.data }); }
      else tell(e.target);
    });
    const tell = (t) => {
      if (!t.$field) return;
      const n = t.$field, code = n.num_of;
      if (n.kind === "typing") { if (!t.$composing) t.value = ""; return; }
      if (n.kind === "text" || n.kind === "area") {
        const sel = selection(t);
        n.told = sel;
        send(PAGE, w, { code, key: "input", text: sel + ":" + t.value });
      } else if (n.kind === "range") send(PAGE, w, { code, key: "input", text: t.value });
      settle(w);
    };
    on("input", (e) => tell(e.target));
    on("change", (e) => {
      const n = e.target.$field;
      if (n && n.kind === "select") { send(PAGE, w, { code: n.num_of, key: "change", text: String(e.target.selectedIndex) }); settle(w); }
      else if (n && (n.kind === "checkbox" || n.kind === "radio")) settle(w);
    });
    on("dragstart", (e) => { if (!own_field(e.target)) e.preventDefault(); });
    on("scroll", (e) => { if (!own_field(e.target)) { e.target.scrollTop = 0; e.target.scrollLeft = 0; } }, true);
  }
  function number_at(t) {
    if (t.$field) return t.$field.num_of;
    for (let x = t; x; x = x.parentNode) if (x.$n && x.$n.num) return x.$n.num;
    return 0;
  }

  // The window that the keys go to.
  function key_window(e) {
    for (const w of windows.values()) if (w.el.contains(e.target)) return w;
    const on_page = e.target === document.body || e.target === document.documentElement || e.target === document;
    const w = windows.get(active);
    return on_page && w && (w.whole || w.frame) ? w : null;
  }

  if (has_page) {
    const down = new Set();
    let paste = null;
    const name = (e) => e.key.length === 1 ? e.key.toLowerCase() : e.key;
    const give_key = (w, e, about) => {
      const taken = send(KEY, w, about);
      if (taken) { down.add(e.code || e.key); e.preventDefault(); }
      return taken;
    };
    document.addEventListener("keydown", (e) => {
      const w = key_window(e);
      if (!w || e.isComposing || e.keyCode === 229 || e.key === "Process" || e.key === "Dead" || e.key === "Unidentified") return;
      const about = { key: name(e), mods: mods(e), repeat: e.repeat };
      const field = own_field(e.target);
      down.delete(e.code || e.key);
      if (!field && (e.ctrlKey || e.metaKey) && !e.altKey && about.key === "v") {
        // What is on the clipboard comes with the browser's own event.
        paste = { w, about };
        setTimeout(() => { if (paste) { const p = paste; paste = null; send(KEY, p.w, p.about); settle(p.w); } }, 100);
        return;
      }
      const taken = give_key(w, e, about);
      if (!field) {
        const alt_graph = e.getModifierState && e.getModifierState("AltGraph");
        if (e.key.length >= 1 && [...e.key].length === 1 && (alt_graph || !e.ctrlKey && !e.metaKey && !(e.altKey && !mac))) {
          send(TEXT, w, { text: e.key, mods: about.mods });
          if (e.key === " " || typing_field(e.target)) e.preventDefault();
        } else if (["ArrowUp", "ArrowDown", "PageUp", "PageDown", "Home", "End"].includes(e.key) && w.whole) {
          e.preventDefault();
        }
      }
      if (!taken || !field) settle(w);
    });
    document.addEventListener("keyup", (e) => {
      const w = key_window(e);
      // The browser presses a button when the key goes up.
      if (down.delete(e.code || e.key)) e.preventDefault();
      if (w && !e.isComposing) send(KEY_UP, w, { key: name(e), mods: mods(e) });
    });
    document.addEventListener("paste", (e) => {
      if (!paste) return;
      const p = paste;
      paste = null;
      clip_text = e.clipboardData ? e.clipboardData.getData("text/plain") : clip_text;
      if (!own_field(e.target)) e.preventDefault();
      send(KEY, p.w, p.about);
      settle(p.w);
    });
    document.addEventListener("selectionchange", () => {
      const t = own_field(document.activeElement);
      if (syncing || !t || t.$composing || t.$field.kind === "select") return;
      const sel = selection(t);
      if (sel === t.$field.told || t.value !== t.$field.attrs.value) return;
      t.$field.told = sel;
      for (const w of windows.values()) if (w.el.contains(t)) send(PAGE, w, { code: t.$field.num_of, key: "select", text: sel });
    });
    window.addEventListener("blur", () => { const w = windows.get(active); if (w) send(FOCUS_OUT, w, {}); });
    window.addEventListener("focus", () => { const w = windows.get(active); if (w) send(FOCUS_IN, w, {}); });
  }

  // ---- the rest ----

  function set_clipboard(s) {
    clip_text = s;
    if (has_page && navigator.clipboard) navigator.clipboard.writeText(s).catch(() => {});
  }
  function icon(data) {
    let l = document.querySelector("link[rel~=icon]");
    if (!l) { l = document.createElement("link"); l.rel = "icon"; document.head.append(l); }
    l.href = picture_url(data);
  }
  function open_url(url) {
    if (!/^(https?|mailto|tel):/i.test(url)) return false;
    window.open(url, "_blank", "noopener");
    return true;
  }
  // Files: what the user picks can be read, and what the program writes to the
  // name that it gets for saving is a download.
  function file_dialog(id, mode, code, filters, start, many) {
    const w = windows.get(id);
    if (mode === 1) {
      const plain = start.split("/").pop() || "file";
      const path = "/downloads/" + plain;
      $vfiles.saves.add(path);
      queue_later(() => send(DIALOG, w, { code, text: path }));
      return;
    }
    const pick = document.createElement("input");
    pick.type = "file";
    pick.multiple = many;
    if (mode === 2) pick.webkitdirectory = true;
    const kinds = filters.split("\n").map((l) => l.split("|")[1] || "").join(";").split(/[;, ]+/).filter((p) => p && p !== "*");
    if (kinds.length) pick.accept = kinds.map((p) => "." + p.replace(/^\*?\./, "")).join(",");
    pick.addEventListener("cancel", () => send(DIALOG, w, { code, text: "" }));
    pick.addEventListener("change", async () => {
      const paths = [];
      for (const f of pick.files) {
        const path = "/picked/" + (f.webkitRelativePath || f.name);
        $vfiles.all.set(path, new Uint8Array(await f.arrayBuffer()));
        paths.push(path);
      }
      send(DIALOG, w, { code, text: mode === 2 && paths.length ? paths[0].split("/").slice(0, 3).join("/") : paths.join("\n") });
    });
    pick.click();
  }
  let waking = false;
  const queue_later = (f) => setTimeout(f, 0);

  return {
    ready: () => has_page, open, close, title: set_title, resize, show,
    width: (id) => windows.has(id) ? Math.round(windows.get(id).w) : 0,
    height: (id) => windows.has(id) ? Math.round(windows.get(id).h) : 0,
    begin, end, enter: only(enter), leave: only(leave), field: only(field),
    clip: kept_too("clip", clip), unclip: kept_too("unclip", unclip), box: kept_too("box", box), shadow: kept_too("shadow", shadow), line: kept_too("line", line), text: kept_too("text", text), picture: kept_too("picture", picture),
    shape: kept_too("shape", shape), letters: kept_too("letters", letters), picture_in: kept_too("picture_in", picture_in), next_in, begin_group, end_group,
    cursor: (name) => { const w = windows.get(active) || windows.values().next().value; if (w && w.cursor !== name) { w.cursor = name; w.el.style.cursor = name; } },
    cursor_picture: (data, x, y, name) => $page.cursor(`url("${picture_url(data)}") ${x} ${y}, ${name}`),
    used: () => { used = true; }, next, number, word,
    ready_with: (code) => send(READY, null, { code }),
    // Calls that wait are one, as natively.
    wake: () => {
      if (waking) return;
      waking = true;
      queue_later(() => { waking = false; send(WAKE, null, {}); });
    },
    ticks: () => Math.round(performance.now()), id: () => ++ids, open_url,
    metric: (font, size, which) => {
      const f = face(font, size);
      if (which < 2) return which === 0 ? f.up : f.down;
      if (f.x === undefined) {
        const high = (s) => { if (!pen) return 0; pen.font = f.css; return pen.measureText(s).actualBoundingBoxAscent || 0; };
        f.x = high("x") || size * 0.5;
        f.cap = high("H") || size * 0.7;
      }
      return [f.x, f.cap, size * 0.1, size * 0.05, size * 0.26, size * 0.05][which - 2];
    },
    text_width, text_hit, font_with, ink_gaps,
    ink_below: (font, size, text) => { if (!pen) return 0; pen.font = face(font, size).css; return Math.max(0, pen.measureText(text).actualBoundingBoxDescent || 0); },
    clipboard: () => clip_text, give_clipboard: (s) => { clip_text = s; }, set_clipboard, icon, picture_size, file_dialog,
  };
})();
//# $docked
// The page that shows this program, for a program in a worker (std.ui.dock):
// its lines come as standard input, and those for it go out as output.
const $docked = (() => {
  const l = $host.link;
  let out = [], late = false;
  // All that is said until the program waits goes at once.
  function flush() { late = false; const all = $bjoin(out, $nob); out = []; $host.out(all); }
  return {
    open() {
      const id = $page.id();
      l.wake = () => $page.ready_with(id);
      if (l.input.length || l.ended) l.wake();
      return id;
    },
    send(b) { out.push(b); if (!late) { late = true; Promise.resolve().then(flush); } return true; },
    take() { const all = $bjoin(l.input, $nob); l.input = []; return all; },
    ended: () => l.ended && l.input.length === 0 ? 0 : -1,
  };
})();
//# pplx_std_ui_platform_page_apart
const pplx_std_ui_platform_page_apart = () => !!$host.link;
//# pplx_std_ui_platform_page_docked
const pplx_std_ui_platform_page_docked = () => $docked.open();
//# pplx_std_ui_platform_page_give_clipboard
const pplx_std_ui_platform_page_give_clipboard = (...a) => $page.give_clipboard(...a);
//# pplx_std_ui_platform_page_ready
const pplx_std_ui_platform_page_ready = (...a) => $page.ready(...a);
//# pplx_std_ui_platform_page_open
const pplx_std_ui_platform_page_open = (...a) => $page.open(...a);
//# pplx_std_ui_platform_page_close
const pplx_std_ui_platform_page_close = (...a) => $page.close(...a);
//# pplx_std_ui_platform_page_title
const pplx_std_ui_platform_page_title = (...a) => $page.title(...a);
//# pplx_std_ui_platform_page_width
const pplx_std_ui_platform_page_width = (...a) => $page.width(...a);
//# pplx_std_ui_platform_page_height
const pplx_std_ui_platform_page_height = (...a) => $page.height(...a);
//# pplx_std_ui_platform_page_resize
const pplx_std_ui_platform_page_resize = (...a) => $page.resize(...a);
//# pplx_std_ui_platform_page_show
const pplx_std_ui_platform_page_show = (...a) => $page.show(...a);
//# pplx_std_ui_platform_page_begin
const pplx_std_ui_platform_page_begin = (...a) => $page.begin(...a);
//# pplx_std_ui_platform_page_end
const pplx_std_ui_platform_page_end = (...a) => $page.end(...a);
//# pplx_std_ui_platform_page_enter
const pplx_std_ui_platform_page_enter = (...a) => $page.enter(...a);
//# pplx_std_ui_platform_page_leave
const pplx_std_ui_platform_page_leave = (...a) => $page.leave(...a);
//# pplx_std_ui_platform_page_field
const pplx_std_ui_platform_page_field = (...a) => $page.field(...a);
//# pplx_std_ui_platform_page_clip
const pplx_std_ui_platform_page_clip = (...a) => $page.clip(...a);
//# pplx_std_ui_platform_page_shape
const pplx_std_ui_platform_page_shape = (...a) => $page.shape(...a);
//# pplx_std_ui_platform_page_letters
const pplx_std_ui_platform_page_letters = (...a) => $page.letters(...a);
//# pplx_std_ui_platform_page_picture_in
const pplx_std_ui_platform_page_picture_in = (...a) => $page.picture_in(...a);
//# pplx_std_ui_platform_page_next_in
const pplx_std_ui_platform_page_next_in = (...a) => $page.next_in(...a);
//# pplx_std_ui_platform_page_begin_group
const pplx_std_ui_platform_page_begin_group = (...a) => $page.begin_group(...a);
//# pplx_std_ui_platform_page_end_group
const pplx_std_ui_platform_page_end_group = (...a) => $page.end_group(...a);
//# pplx_std_ui_platform_page_unclip
const pplx_std_ui_platform_page_unclip = (...a) => $page.unclip(...a);
//# pplx_std_ui_platform_page_box
const pplx_std_ui_platform_page_box = (...a) => $page.box(...a);
//# pplx_std_ui_platform_page_shadow
const pplx_std_ui_platform_page_shadow = (...a) => $page.shadow(...a);
//# pplx_std_ui_platform_page_line
const pplx_std_ui_platform_page_line = (...a) => $page.line(...a);
//# pplx_std_ui_platform_page_text
const pplx_std_ui_platform_page_text = (...a) => $page.text(...a);
//# pplx_std_ui_platform_page_picture
const pplx_std_ui_platform_page_picture = (...a) => $page.picture(...a);
//# pplx_std_ui_platform_page_cursor
const pplx_std_ui_platform_page_cursor = (...a) => $page.cursor(...a);
//# pplx_std_ui_platform_page_cursor_picture
const pplx_std_ui_platform_page_cursor_picture = (...a) => $page.cursor_picture(...a);
//# pplx_std_ui_platform_page_used_c
const pplx_std_ui_platform_page_used_c = (...a) => $page.used(...a);
//# pplx_std_ui_platform_page_next
function* pplx_std_ui_platform_page_next(ms) { return yield* $page.next(ms); }
//# pplx_std_ui_platform_page_number
const pplx_std_ui_platform_page_number = (...a) => $page.number(...a);
//# pplx_std_ui_platform_page_word
const pplx_std_ui_platform_page_word = (...a) => $page.word(...a);
//# pplx_std_ui_platform_page_wake
const pplx_std_ui_platform_page_wake = (...a) => $page.wake(...a);
//# pplx_std_ui_platform_page_ticks
const pplx_std_ui_platform_page_ticks = (...a) => $page.ticks(...a);
//# pplx_std_ui_platform_page_id
const pplx_std_ui_platform_page_id = (...a) => $page.id(...a);
//# pplx_std_ui_platform_page_open_url
const pplx_std_ui_platform_page_open_url = (...a) => $page.open_url(...a);
//# pplx_std_ui_platform_page_metric
const pplx_std_ui_platform_page_metric = (...a) => $page.metric(...a);
//# pplx_std_ui_platform_page_font_with
const pplx_std_ui_platform_page_font_with = (...a) => $page.font_with(...a);
//# pplx_std_ui_platform_page_ink_below
const pplx_std_ui_platform_page_ink_below = (...a) => $page.ink_below(...a);
//# pplx_std_ui_platform_page_ink_gaps
const pplx_std_ui_platform_page_ink_gaps = (...a) => $page.ink_gaps(...a);
//# pplx_std_ui_platform_page_text_width
const pplx_std_ui_platform_page_text_width = (...a) => $page.text_width(...a);
//# pplx_std_ui_platform_page_text_hit
const pplx_std_ui_platform_page_text_hit = (...a) => $page.text_hit(...a);
//# pplx_std_ui_platform_page_clipboard
const pplx_std_ui_platform_page_clipboard = (...a) => $page.clipboard(...a);
//# pplx_std_ui_platform_page_set_clipboard
const pplx_std_ui_platform_page_set_clipboard = (...a) => $page.set_clipboard(...a);
//# pplx_std_ui_platform_page_icon
const pplx_std_ui_platform_page_icon = (...a) => $page.icon(...a);
//# pplx_std_ui_platform_page_picture_size
const pplx_std_ui_platform_page_picture_size = (...a) => $page.picture_size(...a);
//# pplx_std_ui_platform_page_file_dialog
const pplx_std_ui_platform_page_file_dialog = (...a) => $page.file_dialog(...a);
//# $programs
// The programs that a page can start, for std.ui.task and std.ui.dock: those
// that `ppljs --program` put into it, by their names, and scripts among its
// files in memory. Each runs in a worker, with a copy of the files; what one
// changes the others get. A program with windows of its own runs in a tab.
const $programs = (() => {
  const peers = new Map(), blobs = new Map();
  let ids = 0, why = "", next_tab = null;
  // What stands before a program in its worker.
  const BEFORE = `
const l = { input: [], ended: false, wake: null, ready: false, go: null, flush: () => {}, take: () => {}, post: (m) => postMessage(m) };
const door = new MessageChannel();
l.look = (end) => { door.port2.onmessage = end; door.port1.postMessage(0); };
self.ppl_host = Object.assign(self.ppl_given, {
  link: l,
  out(b) { l.flush(); postMessage({ out: b }); },
  err(s) { l.flush(); postMessage({ err: s }); },
  exit(n) { l.flush(); postMessage({ exit: n }); close(); },
});
onmessage = ({ data: m }) => {
  if (m.files) l.take(m.files);
  if (m.input) l.input.push(m.input);
  if (m.end) l.ended = true;
  if (m.start) { l.ready = true; if (l.go) l.go(); }
  if ((m.input || m.end) && l.wake) l.wake();
};
const broken = (e) => { ppl_host.err(String(e && (e.stack || e.message) || e) + "\\n"); ppl_host.exit(101); };
addEventListener("error", (e) => { e.preventDefault(); broken(e.error || e.message); });
addEventListener("unhandledrejection", (e) => { e.preventDefault(); broken(e.reason); });
`;
  // And before one in a tab.
  const IN_TAB = `
const say = (what, x) => { if (opener) opener.postMessage({ ppl: ppl_given.id, what, x }, "*"); };
say("here");
window.ppl_host = Object.assign(window.ppl_given, { out: (b) => say("out", b), err: (s) => say("err", s), exit: (n) => say("exit", n) });
addEventListener("error", (e) => say("err", String(e.error && e.error.stack || e.message) + "\\n"));
addEventListener("unhandledrejection", (e) => say("err", String(e.reason && e.reason.stack || e.reason) + "\\n"));
`;
  const names = () => Array.from(document.querySelectorAll("script[data-ppl-program]"), (e) => e.dataset.pplProgram);
  function code_of(name) {
    if (blobs.has(name)) return blobs.get(name);
    const e = Array.from(document.querySelectorAll("script[data-ppl-program]")).find((x) => x.dataset.pplProgram === name);
    if (!e) return null;
    const b = new Blob([e.textContent]);
    blobs.set(name, b);
    return b;
  }
  const bytes = (x) => typeof x === "string" ? new TextEncoder().encode(x) : x;
  function told(p) {
    if (p.told) return;
    p.told = true;
    $page.ready_with(p.id);
  }
  function said(p, x) { p.came.push(bytes(x)); told(p); }
  function over(p, code) { if (p.code === null) { p.code = code; told(p); } }
  const quoted = (x) => JSON.stringify(x).replace(/</g, "\\u003c").replace(/\u2028|\u2029/g, " ");

  function start(command, dir, errors, more) {
    const name = command[0] || "", id = $page.id();
    const file = $tree.at(name), node = file && name.includes("/") ? $tree.nodes.get(file) : null;
    // The plugins of the compiler in a page seem to be files in `/ppl`.
    const code = node && node.data ? node.data : code_of(name.startsWith("/ppl/") ? name.slice(name.lastIndexOf("/") + 1) : name);
    why = "`" + name + "` is not a program of this page";
    if (!code) return 0;
    const p = { id, code: null, came: [], told: false, errors };
    const given = { args: command, env: Object.fromEntries(more.map((x) => [x.slice(0, x.indexOf("=")), x.slice(x.indexOf("=") + 1)])), cwd: dir === "" ? "/" : $path_abs(dir) };
    if (node && in_window(node.data) && !("PPL_UI_DOCK" in given.env)) return in_tab(p, given, node.data) ? id : 0;
    if (node) drop();
    try {
      const url = URL.createObjectURL(new Blob(["self.ppl_given = ", quoted(given), ";\n{", BEFORE, "}\n", code], { type: "text/javascript" }));
      p.worker = new Worker(url);
      setTimeout(() => URL.revokeObjectURL(url), 60000);
    } catch (e) { why = "this browser starts no programs for a page: " + e.message; return 0; }
    // Changes from here go to it, in one piece for all that belong together.
    const dirty = new Set();
    let late = false;
    p.flush = () => {
      late = false;
      if (dirty.size === 0) return;
      p.worker.postMessage({ files: Array.from(dirty, $tree.sent) });
      dirty.clear();
    };
    p.tell = (path) => {
      if (!$tree.is_shared(path)) return;
      dirty.add(path);
      if (!late) { late = true; Promise.resolve().then(p.flush); }
    };
    p.worker.onmessage = ({ data: m }) => {
      if (m.files) $tree.take(m.files, p.tell);
      if (m.out !== undefined) said(p, m.out);
      if (m.err !== undefined) { if (p.errors) said(p, m.err); else console.error(m.err); }
      if (m.exit !== undefined) { $tree.untell(p.tell); over(p, m.exit); }
    };
    p.worker.onerror = (e) => { said(p, String(e.message || "the program could not be read") + "\n"); $tree.untell(p.tell); over(p, 101); };
    p.worker.postMessage({ start: true, files: Array.from($tree.nodes.keys()).filter((x) => x !== "/" && $tree.is_shared(x)).map($tree.sent) });
    $tree.tell(p.tell);
    peers.set(id, p);
    return id;
  }

  // Whether a script opens windows: it has this part of the runtime.
  function in_window(data) {
    const text = new TextDecoder().decode(data);
    return text.includes("\nconst $page = (() => {");
  }
  // A tab for the next program with windows. A browser opens one only as an
  // answer to a key or a click, and the program may take a while to be built.
  function tab(title) {
    drop();
    let w = null;
    try { w = window.open("", "_blank"); } catch (e) { return false; }
    if (!w) return false;
    try { w.document.title = title; w.document.body.textContent = title; w.document.body.style.font = "14px sans-serif"; } catch (e) {}
    next_tab = w;
    return true;
  }
  function drop() { if (next_tab) next_tab.close(); next_tab = null; }
  function in_tab(p, given, data) {
    const w = next_tab && !next_tab.closed ? next_tab : window.open("", "_blank");
    next_tab = null;
    if (!w) { why = "the browser opened no tab for it. Allow pop-ups for this page, and run it again"; return false; }
    given.id = p.id;
    const name = given.args[0].slice(given.args[0].lastIndexOf("/") + 1).replace(/\.js$/, "");
    const code = new TextDecoder().decode(data).replaceAll("</script", "<\\/script").replaceAll("<!--", "<\\!--");
    const page = "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<title>" + name.replace(/&/g, "&amp;").replace(/</g, "&lt;") + "</title>\n</head>\n<body>\n<script>window.ppl_given = " + quoted(given) + ";\n{" + IN_TAB + "}</script>\n<script>\n" + code + "</script>\n</body>\n</html>\n";
    const url = URL.createObjectURL(new Blob([page], { type: "text/html" }));
    const write = () => { try { w.document.open(); w.document.write(page); w.document.close(); } catch (e) { said(p, "the tab did not take the program: " + e.message + "\n"); } };
    try { w.location.replace(url); } catch (e) { write(); }
    // A browser that does not show such an address gets the page as it is.
    setTimeout(() => { if (!p.here && !w.closed && p.code === null) write(); }, 3000);
    p.tab = w;
    p.url = url;
    p.hear = (e) => {
      const m = e.data;
      if (!m || m.ppl !== p.id) return;
      p.here = true;
      if (m.what === "exit") over(p, m.x); else if (m.what !== "here") said(p, m.x);
    };
    window.addEventListener("message", p.hear);
    p.look = setInterval(() => { if (w.closed) { clearInterval(p.look); over(p, 0); } }, 300);
    peers.set(p.id, p);
    return true;
  }

  function send(id, data) {
    const p = peers.get(id);
    if (!p || !p.worker || p.code !== null) return false;
    p.flush();
    p.worker.postMessage({ input: data.byteLength === data.buffer.byteLength ? data : data.slice() });
    return true;
  }
  function take(id) {
    const p = peers.get(id);
    if (!p || !p.came.length) { if (p) p.told = false; return $nob; }
    const all = p.came;
    p.came = [];
    p.told = false;
    if (all.length === 1) return all[0];
    const out = new Uint8Array(all.reduce((n, b) => n + b.length, 0));
    let at = 0;
    for (const b of all) { out.set(b, at); at += b.length; }
    return out;
  }
  function stop(id) {
    const p = peers.get(id);
    if (!p) return;
    peers.delete(id);
    if (p.worker) { $tree.untell(p.tell); p.worker.terminate(); }
    if (p.tab) { window.removeEventListener("message", p.hear); clearInterval(p.look); if (p.code === null) p.tab.close(); URL.revokeObjectURL(p.url); }
  }
  // -1 while it runs, or while there is output to read.
  const ended = (id) => { const p = peers.get(id); return !p ? 0 : p.code === null || p.came.length ? -1 : p.code; };
  return { names, start, send, take, stop, ended, tab, drop, why: () => why };
})();
//# pplx_std_ui_platform_page_start
const pplx_std_ui_platform_page_start = (...a) => $host.link ? 0 : $programs.start(...a);
//# pplx_std_ui_platform_page_start_error
const pplx_std_ui_platform_page_start_error = () => $host.link ? "a program in a page starts no others" : $programs.why();
//# pplx_std_ui_platform_page_send
const pplx_std_ui_platform_page_send = (id, data) => $host.link ? $docked.send(data) : $programs.send(id, data);
//# pplx_std_ui_platform_page_take
const pplx_std_ui_platform_page_take = (id, data) => $host.link ? $docked.take(data) : $programs.take(id, data);
//# pplx_std_ui_platform_page_ended
const pplx_std_ui_platform_page_ended = (id, data) => $host.link ? $docked.ended(data) : $programs.ended(id, data);
//# pplx_std_ui_platform_page_stop
const pplx_std_ui_platform_page_stop = (id) => { if (!$host.link) $programs.stop(id); };
//# $asking pplx_std_ui_fetch_begin pplx_std_ui_fetch_cancel_c pplx_std_ui_fetch_take
// The requests of std.ui.fetch: how to stop each, and then its answer.
const $asking = new Map();
function pplx_std_ui_fetch_begin(number, url, method, pairs, body, limit, max) {
  const stop = new AbortController();
  $asking.set(number, stop);
  $ask(url, method, pairs, body, limit, max, stop).then((r) => {
    if ($asking.get(number) !== stop) return;
    $asking.set(number, r);
    $page.ready_with(number);
  });
}
function pplx_std_ui_fetch_cancel_c(number) {
  const stop = $asking.get(number);
  $asking.delete(number);
  if (stop instanceof AbortController) stop.abort();
}
function pplx_std_ui_fetch_take(number) {
  $asked = $asking.get(number);
  $asking.delete(number);
  return $asked.kind;
}
// The amounts of styles that depend on what a percentage is of.
//# $sums
// Of what moves, whose sums are others in each frame, the last 4096 stay, with
// numbers from 2 ** 30 on.
const $sums = { all: [], of: new Map(), late: [], moves: false, next: 0, passed: 0 };
const $sum = (i) => i >= 2 ** 30 ? $sums.late[i - 2 ** 30] : $sums.all[i];
//# pplx_std_ui_css_sums_sum_moving
const pplx_std_ui_css_sums_sum_moving = (on) => { $sums.moves = on; };
//# pplx_std_ui_css_sums_sum_put
function pplx_std_ui_css_sums_sum_put(text, plain, part, more, share) {
  let i = $sums.of.get(text);
  if (i === undefined && $sums.moves) {
    i = 2 ** 30 + $sums.next;
    $sums.late[$sums.next] = { text, plain, part, more, share };
    $sums.next = ($sums.next + 1) % 4096;
    $sums.passed = ($sums.passed + 1) % 2 ** 30;
  } else if (i === undefined) {
    i = $sums.all.length;
    $sums.all.push({ text, plain, part, more, share });
    $sums.of.set(text, i);
  }
  return i;
}
//# pplx_std_ui_css_sums_sum_passed
const pplx_std_ui_css_sums_sum_passed = () => $sums.passed;
//# pplx_std_ui_css_sums_sum_get
const pplx_std_ui_css_sums_sum_get = (i) => ($sum(i) || { text: "0px" }).text;
//# pplx_std_ui_css_sums_sum_at
const pplx_std_ui_css_sums_sum_at = (i, of, otherwise, size) => { const s = $sum(i); return s && s.plain ? s.part * of + s.more + s.share * size : otherwise; };
