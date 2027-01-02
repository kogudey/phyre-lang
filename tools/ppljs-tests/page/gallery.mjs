import { dir, done, ok, page } from "./browser.mjs";
const p = await page(dir + "gallery.js", { w: 700, h: 700 });
const said = () => p.doc.getElementById("said").textContent;
const inp = (id) => p.q(`#${id} input,#${id} textarea`);
await p.wait(260); ok(said() === "ready +timer", "a timer: " + said());
ok(inp("secret").type === "password", "a password field"); p.click(inp("secret")); p.type("abc"); p.key("Enter"); ok(said() === "secret 3", said());
p.click(inp("digits")); p.type("1a2b"); ok(inp("digits").value === "12", "a handler keeps letters out: " + inp("digits").value);
p.click(inp("caps")); p.type("ab"); ok(inp("caps").value === "AB" && inp("caps").selectionStart === 2, "a handler writes another text: " + inp("caps").value + inp("caps").selectionStart);
const caps = inp("caps"); caps.setSelectionRange(1, 1); p.doc.dispatchEvent(new p.win.Event("selectionchange")); p.type("x"); ok(caps.value === "AXB" && caps.selectionStart === 2, "in the middle: " + caps.value + caps.selectionStart);
// composition, as for ş on some keyboards
caps.dispatchEvent(new p.win.CompositionEvent("compositionstart", { bubbles: true })); caps.setRangeText("ş", 2, 2, "end"); caps.dispatchEvent(new p.win.InputEvent("input", { bubbles: true, isComposing: true, inputType: "insertCompositionText", data: "ş" }));
ok(caps.value === "AXşB", "left alone while composing: " + caps.value);
caps.dispatchEvent(new p.win.CompositionEvent("compositionend", { bubbles: true, data: "ş" })); ok(caps.value === "AXŞB", "then the handler's: " + caps.value);
// multi select, which std.ui draws
const many = p.q("#many"); p.click(many); ok(p.all("[role=option]").length === 4, "options: " + p.all("[role=option]").length);
p.type("e"); ok(p.all("[role=option]").length === 4 || p.all("[role=option]").length === 3, "searched: " + p.all("[role=option]").map((e) => e.getAttribute("aria-label")));
p.type("ll"); ok(p.all("[role=option]").length === 1, "one: " + p.all("[role=option]").map((e) => e.getAttribute("aria-label"))); p.click(p.q("[role=option]")); p.key("Escape"); ok(said() === "many 1", said());
p.click(p.q("summary")); ok(p.q("details").open && p.all(".ppl-text").some((e) => e.textContent === "inside"), "details open");
const mh = p.all("label").find((e) => e.textContent === "menu here"); ok(p.click(mh, { button: 2 }) === false, "its own menu, not the browser's");
p.click(p.by("[role=menuitem]", "Copy it")); ok(said() === "copied", said());
ok(p.click(p.doc.getElementById("said"), { button: 2 }) === true, "no menu: the browser's");
ok(p.click(inp("secret"), { button: 2 }) === true, "the browser's in a field");
p.click(p.by("button", "Window")); ok(said() === "opened" && p.q(".ppl-frame"), "a second window"); 
const i2 = p.q(".ppl-frame input"); ok(i2 && i2.value === "in it", "with a field"); p.click(i2); p.type("!"); ok(i2.value === "in it!", i2.value);
p.q(".ppl-frame button").click(); ok(!p.q(".ppl-frame"), "closed");
p.click(inp("digits")); p.type("5"); ok(inp("digits").value === "125", "the first goes on: " + inp("digits").value);
// files
let picked = null; const real = p.win.HTMLInputElement.prototype.click; p.win.HTMLInputElement.prototype.click = function () { if (this.type === "file") picked = this; else real.call(this); };
p.click(p.by("button", "Pick")); ok(picked, "asks for a file");
Object.defineProperty(picked, "files", { value: [{ name: "a.txt", arrayBuffer: async () => new TextEncoder().encode("içerik").buffer }] }); picked.dispatchEvent(new p.win.Event("change")); await p.wait(30); ok(said() === "read /picked/a.txt: içerik", said());
let down = null; p.win.HTMLAnchorElement.prototype.click = function () { down = this; }; p.win.URL.revokeObjectURL = () => {};
p.click(p.by("button", "Export")); await p.wait(30); ok(down && down.download === "notes.txt" && said().startsWith("saved"), "download: " + down?.download + " " + said());
await p.wait(1100); const slow = p.all("button").find((b) => b.textContent.startsWith("Slow")); ok(slow.textContent === "Slow", "counted down: " + slow.textContent); p.click(slow); ok(said() === "slow", said());
const img = p.q("img"); ok(img && img.src.startsWith("blob:"), "a real picture");
// clipboard
let wrote = null; Object.defineProperty(p.win.navigator, "clipboard", { value: { writeText: async (s) => { wrote = s; } }, configurable: true });
p.click(p.q("#log")); p.key("a", { ctrl: true }); p.key("c", { ctrl: true }); ok(wrote === "one\ntwo\nthree", "copied: " + JSON.stringify(wrote));
p.click(p.by("button", "Pick").closest(".ppl-window"), { x: 5, y: 690 });

ok(p.log.length === 0, "no errors: " + p.log.join("\n")); done();
