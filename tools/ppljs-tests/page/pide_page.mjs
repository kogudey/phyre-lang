// The page of pide for the tests, in jsdom, with what jsdom does not have: a
// database, files from the disk and to it, workers, and tabs.
import { page } from "./browser.mjs";
import "fake-indexeddb/auto";
import { Worker as Thread } from "node:worker_threads";
import { createRequire } from "node:module";
import { mkdtempSync, writeFileSync, readFileSync, readdirSync } from "node:fs";
import { tmpdir } from "node:os";

export const folder = mkdtempSync(tmpdir() + "/pide-page-");
const html = readFileSync(process.argv[2] + "/pide.html", "utf8");
const last = html.lastIndexOf("<script>\n");
const plain = (code) => code.replaceAll("<\\/script", "</script").replaceAll("<\\!--", "<!--");
writeFileSync(folder + "/pide.js", plain(html.slice(last + 9, html.lastIndexOf("</script>"))));
const body = html.slice(html.indexOf("<body>") + 6, last);

const canvas = createRequire(import.meta.url).resolve("@napi-rs/canvas");
const place = new URL("../../../lib/std/ui/fonts/", import.meta.url).pathname;
const fonts = readdirSync(place).filter((f) => /\.ttf$/i.test(f)).map((f) => place + f);

// A worker as a browser has it: a thread whose script sees nothing of node.
const INSIDE = `
const { parentPort, workerData: { code, canvas, fonts } } = require("node:worker_threads"), node = process, exit = process.exit.bind(process), hears = {};
globalThis.self = globalThis;
globalThis.postMessage = (m) => parentPort.postMessage(m);
globalThis.close = () => setTimeout(() => exit(0), 0);
globalThis.addEventListener = (k, f) => { hears[k] = f; };
parentPort.on("message", (data) => globalThis.onmessage && globalThis.onmessage({ data }));
node.on("uncaughtException", (error) => hears.error ? hears.error({ error, message: error.message, preventDefault() {} }) : console.error(error));
const { createCanvas, GlobalFonts } = require(canvas);
globalThis.OffscreenCanvas = class { constructor(w, h) { for (const f of GlobalFonts.families.length < 3 ? fonts : []) GlobalFonts.registerFromPath(f); return createCanvas(w, h); } };
for (const k of ["process", "require", "module"]) globalThis[k] = undefined;
(0, eval)(code);
`;
export const workers = [];
export const out = { saved: null, picked: null, tabs: [], may_open: true };

function setup(win, blobs) {
  win.indexedDB = globalThis.indexedDB;
  win.structuredClone = structuredClone;
  win.Blob = Blob;
  win.HTMLAnchorElement.prototype.click = function () { if (this.download) out.saved = { name: this.download, blob: blobs.get(this.href) }; };
  win.HTMLInputElement.prototype.click = function () {
    if (this.type !== "file" || !out.picked) return;
    Object.defineProperty(this, "files", { value: [out.picked] });
    out.picked = null;
    this.dispatchEvent(new win.Event("change"));
  };
  win.Worker = class {
    constructor(url) {
      this.waiting = [];
      workers.push(this);
      blobs.get(url).text().then((code) => {
        if (this.over) return;
        this.thread = new Thread(INSIDE, { eval: true, workerData: { code, canvas, fonts }, resourceLimits: { stackSizeMb: 1 } });
        this.thread.on("message", (data) => this.over || this.onmessage?.({ data }));
        this.thread.on("error", (e) => this.onerror?.(e));
        for (const m of this.waiting) this.thread.postMessage(m);
      });
    }
    postMessage(m) { m = structuredClone(m); if (this.thread) this.thread.postMessage(m); else this.waiting.push(m); }
    terminate() { this.over = true; this.thread?.terminate(); }
  };
  win.open = () => {
    if (!out.may_open) return null;
    const tab = { closed: false, document: { title: "", body: { textContent: "", style: {} } }, close() { this.closed = true; }, location: { replace(url) { tab.html = blobs.get(url).text(); } } };
    out.tabs.push(tab);
    return tab;
  };
}
export const open = (size = {}) => page(folder + "/pide.js", { w: 1000, h: 680, body, before: setup, ...size });

// The program in a tab, in a page of its own that says to pide what it writes.
export async function in_tab(tab, p, size = {}) {
  const text = await tab.html, scripts = [...text.matchAll(/<script>([\s\S]*?)<\/script>/g)].map((m) => plain(m[1]));
  writeFileSync(folder + "/tab.js", scripts.join("\n"));
  return page(folder + "/tab.js", { w: 320, h: 160, ...size, before: (win) => { win.opener = { postMessage: (data) => p.win.dispatchEvent(new p.win.MessageEvent("message", { data })) }; } });
}

export const texts = (p) => p.all(".ppl-text").map((e) => e.textContent);
export const seen = (p, s) => texts(p).join("\n").includes(s);
export const until = async (p, f, ms = 3000) => { const end = Date.now() + ms; while (Date.now() < end) { if (f()) return true; await p.wait(20); } return false; };
export function open_line(p, name) {
  const line = p.all('[role="treeitem"]').find((e) => e.getAttribute("aria-label") === name);
  p.click(line, { detail: 1 }); p.ptr(line, "pointerdown", { detail: 2 }); p.ptr(line, "pointerup");
}
