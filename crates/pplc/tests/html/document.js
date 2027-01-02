// A very small stand-in for a browser's document, enough to run the
// JavaScript that the html plugin writes and to print the result.
"use strict";
const VOID = ["area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "track", "wbr"];
function enc(s) { return String(s).replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;"); }
function dec(s) { return s.replace(/&lt;/g, "<").replace(/&gt;/g, ">").replace(/&quot;/g, '"').replace(/&#39;/g, "'").replace(/&nbsp;/g, "\u00a0").replace(/&amp;/g, "&"); }
class Node {
  constructor(kind) { this.kind = kind; this.childNodes = []; this.parentNode = null; }
  appendChild(c) { return this.insertBefore(c, null); }
  insertBefore(c, ref) {
    if (c.kind === "fragment") { c.childNodes.slice().forEach((x) => this.insertBefore(x, ref)); return c; }
    if (c.parentNode) c.parentNode.removeChild(c);
    const i = ref ? this.childNodes.indexOf(ref) : this.childNodes.length;
    if (i < 0) throw new Error("insertBefore: the reference is not a child");
    this.childNodes.splice(i, 0, c);
    c.parentNode = this;
    return c;
  }
  removeChild(c) {
    const i = this.childNodes.indexOf(c);
    if (i < 0) throw new Error("removeChild: not a child");
    this.childNodes.splice(i, 1);
    c.parentNode = null;
    return c;
  }
  set textContent(s) { this.childNodes.slice().forEach((c) => this.removeChild(c)); this.appendChild(new Text(String(s))); }
  get html() { return this.childNodes.map((c) => c.html).join(""); }
}
class Text extends Node { constructor(s) { super("text"); this.data = s; } get html() { return this.raw ? this.data : enc(this.data); } }
class Comment extends Node { constructor(s) { super("comment"); this.data = s; } get html() { return this.data === "" ? "" : "<!--" + this.data + "-->"; } }
class HTMLElement extends Node {
  constructor(tag) {
    super("element");
    this.tagName = tag || registry.get(new.target);
    this.attrs = [];
    if (!tag) {
      // As in a browser: a custom element's constructor may not add
      // children or attributes; `sealed` is taken away after it.
      this.sealed = true;
    }
  }
  setAttribute(n, v) {
    if (this.sealed) throw new Error("an attribute was set in a custom element's constructor");
    const a = this.attrs.find((x) => x[0] === n);
    if (a) a[1] = String(v); else this.attrs.push([n, String(v)]);
  }
  insertBefore(c, ref) {
    if (this.sealed) throw new Error("a child was added in a custom element's constructor");
    const out = super.insertBefore(c, ref);
    if (this.tagName === "script" || this.tagName === "style") this.childNodes.forEach((x) => { x.raw = true; });
    return out;
  }
  set innerHTML(s) { this.value = dec(s); }
  get html() {
    const a = this.attrs.map(([n, v]) => " " + n + (v === "" && BARE.has(n) ? "" : '="' + enc(v).replace(/"/g, "&quot;") + '"')).join("");
    return "<" + this.tagName + a + ">" + (VOID.includes(this.tagName) ? "" : super.html + "</" + this.tagName + ">");
  }
}
const BARE = new Set(["disabled", "checked", "selected", "required", "hidden"]);
const registry = new Map();
const classes = new Map();
globalThis.HTMLElement = HTMLElement;
globalThis.customElements = { define(name, cls) { registry.set(cls, name); classes.set(name, cls); } };
globalThis.document = {
  createElement(tag) {
    const cls = classes.get(tag);
    if (!cls) return new HTMLElement(tag);
    const e = new cls();
    e.sealed = false;
    return e;
  },
  createTextNode(s) { return new Text(String(s)); },
  createComment(s) { return new Comment(s); },
  createDocumentFragment() { return new Node("fragment"); },
};
// Puts a node in a page: a custom element is told so.
globalThis.attach = function (n) {
  const page = new HTMLElement("body");
  page.appendChild(n);
  (function walk(x) { if (x.connectedCallback) x.connectedCallback(); x.childNodes.forEach(walk); })(page);
  return page;
};
