// A page without a browser, for the tests: jsdom, with real measures of texts,
// and with places from the styles, as every element says where it is.
import { JSDOM, VirtualConsole } from "jsdom";
import { createCanvas, GlobalFonts } from "@napi-rs/canvas";
import { readdirSync, readFileSync } from "node:fs";
const F = new URL("../../../lib/std/ui/fonts/", import.meta.url).pathname;
for (const f of readdirSync(F)) if (/\.ttf$/i.test(f)) GlobalFonts.registerFromPath(F + f);

// What the tests found.
let bad = 0;
export const ok = (good, what) => { if (!good) bad++; console.log((good ? "ok    " : "FAIL  ") + what); };
export const done = () => { console.log(bad ? bad + " failed" : "all passed"); process.exit(bad ? 1 : 0); };
// Where run.sh put the scripts.
export const dir = process.argv[2] + "/";

export async function page(js, { w = 900, h = 650, body = "", ask = fetch, before = null } = {}) {
  const vc = new VirtualConsole(), log = [];
  vc.on("jsdomError", (e) => log.push("ERR " + (e.cause?.stack || e.message)));
  for (const k of ["log", "error", "warn"]) vc.on(k, (...a) => log.push(k + " " + a.map((x) => x?.stack || x).join(" ")));
  const dom = new JSDOM(`<!DOCTYPE html><html><head></head><body>${body}</body></html>`, { runScripts: "outside-only", pretendToBeVisual: true, virtualConsole: vc, url: "https://example.test/" });
  const win = dom.window, doc = win.document;
  Object.defineProperty(win, "innerWidth", { value: w, writable: true }); Object.defineProperty(win, "innerHeight", { value: h, writable: true });
  Object.defineProperty(win.HTMLElement.prototype, "clientWidth", { configurable: true, get() { return this.classList.contains("ppl-window") ? (parseFloat(this.parentNode.style.width) || win.innerWidth) : parseFloat(this.style.width) || 0; } });
  Object.defineProperty(win.HTMLElement.prototype, "clientHeight", { configurable: true, get() { return this.classList.contains("ppl-window") ? (parseFloat(this.parentNode.style.height) || win.innerHeight) : parseFloat(this.style.height) || 0; } });
  win.HTMLCanvasElement.prototype.getContext = function () { return this.$c ??= createCanvas(this.width || 1, this.height || 1).getContext("2d"); };
  win.Element.prototype.getBoundingClientRect = function () {
    let x = 0, y = 0;
    for (let e = this; e && e.style && !e.classList.contains("ppl-window"); e = e.parentNode) {
      x += parseFloat(e.style.left) || 0; y += parseFloat(e.style.top) || 0;
      const p = e.parentNode;
      if (p?.style?.borderLeftWidth) { x += parseFloat(p.style.borderLeftWidth) || 0; y += parseFloat(p.style.borderTopWidth) || 0; }
    }
    const W = parseFloat(this.style?.width) || 0, H = parseFloat(this.style?.height) || 0;
    return { left: x, top: y, x, y, width: W, height: H, right: x + W, bottom: y + H };
  };
  // node's own, which jsdom does not have; it knows no other sites (CORS).
  Object.assign(win, { fetch: ask, Headers, AbortController });
  win.TextEncoder = TextEncoder; win.TextDecoder = TextDecoder; win.Uint8Array = Uint8Array;
  if (!win.URL.createObjectURL) win.URL.createObjectURL = (b) => { const u = "blob:x" + (++n); blobs.set(u, b); return u; };
  if (!win.URL.revokeObjectURL) win.URL.revokeObjectURL = () => {};
  let n = 0; const blobs = new Map();
  if (before) before(win, blobs);
  win.eval(readFileSync(js, "utf8"));
  const wait = (ms = 20) => new Promise((r) => setTimeout(r, ms));
  await wait(50);
  const p = {
    blobs, win, doc, log, wait,
    q: (s) => doc.querySelector(s), all: (s) => [...doc.querySelectorAll(s)],
    by: (tag, text) => [...doc.querySelectorAll(tag)].find((e) => e.textContent === text || e.getAttribute("aria-label") === text),
    // What a mouse does at the middle of an element, as a browser sends it.
    ptr(t, name, o = {}) {
      const r = t.getBoundingClientRect(), x = o.x ?? r.left + r.width / 2, y = o.y ?? r.top + r.height / 2;
      const P = win.PointerEvent || win.MouseEvent;
      const e = new (name.startsWith("pointer") ? P : win.MouseEvent)(name, { bubbles: true, cancelable: true, clientX: x, clientY: y, button: o.button || 0, detail: o.detail ?? (name === "click" ? 1 : 0), pointerType: o.type || "mouse", pointerId: 1, shiftKey: !!o.shift, ctrlKey: !!o.ctrl });
      return t.dispatchEvent(e);
    },
    click(t, o = {}) {
      p.ptr(t, "pointermove", o); p.ptr(t, "pointerdown", o);
      if (p.ptr(t, "mousedown", o)) { const f = t.closest("input,textarea,select,button,[tabindex]"); if (f) f.focus(); }
      p.ptr(t, "pointerup", o);
      if (o.button === 2) return p.ptr(t, "contextmenu", o);
      if (t.isConnected) { if (t.matches("input[type=checkbox],input[type=radio]")) t.click(); else p.ptr(t, "click", o); }
    },
    key(k, o = {}) {
      const t = doc.activeElement;
      const e = new win.KeyboardEvent("keydown", { key: k, code: k, bubbles: true, cancelable: true, ctrlKey: !!o.ctrl, shiftKey: !!o.shift, altKey: !!o.alt });
      const go = t.dispatchEvent(e);
      if (go && [...k].length === 1 && !o.ctrl && t.matches("input:not([type=checkbox]):not([type=radio]):not([type=range]),textarea")) p.insert(k);
      if (go && k === "Backspace" && t.value !== undefined && t.selectionStart !== null) { const a = t.selectionStart === t.selectionEnd ? t.selectionStart - 1 : t.selectionStart, b = t.selectionEnd; if (a >= 0) { t.setRangeText("", a, b, "end"); t.dispatchEvent(new win.InputEvent("input", { bubbles: true, inputType: "deleteContentBackward" })); } }
      doc.activeElement.dispatchEvent(new win.KeyboardEvent("keyup", { key: k, code: k, bubbles: true, cancelable: true }));
      return go;
    },
    insert(s) {
      const t = doc.activeElement;
      if (!t.dispatchEvent(new win.InputEvent("beforeinput", { bubbles: true, cancelable: true, data: s, inputType: "insertText" }))) return;
      t.setRangeText(s, t.selectionStart, t.selectionEnd, "end");
      t.dispatchEvent(new win.InputEvent("input", { bubbles: true, data: s, inputType: "insertText" }));
    },
    type(s) { for (const c of s) p.key(c); },
  };
  return p;
}
