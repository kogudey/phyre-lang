import { dir, done, ok, page } from "./browser.mjs";
{ const p = await page(dir + "ui_editor.js", { w: 700, h: 500 });
  p.type("fn main() {"); p.key("Enter"); p.type("x = 1;");
  const lines = () => p.all("codeeditor .ppl-text, .ppl-text").map((e) => e.textContent).join("|");
  ok(lines().includes("main") && lines().includes("x = 1") || /x/.test(lines()), "code typed: " + lines().slice(0, 200));
  p.key("Backspace"); ok(p.doc.activeElement.tagName === "TEXTAREA", "writes into a field for phones: " + p.doc.activeElement.tagName);
  // paste
  const go = p.key("v", { ctrl: true }); ok(go, "the browser pastes"); const e = new p.win.Event("paste", { bubbles: true, cancelable: true }); e.clipboardData = { getData: () => " + y" }; p.doc.activeElement.dispatchEvent(e);
  ok(lines().includes("y"), "pasted: " + lines().slice(0, 200)); ok(p.log.length === 0, "no errors: " + p.log.join("\n")); }
{ const p = await page(dir + "ui_edit.js", { w: 900, h: 400 });
  const td = (r, c) => p.all("tbody tr")[r].querySelectorAll("td")[c];
  p.click(td(1, 0)); p.key("Enter"); let f = p.q("tbody input.ppl-field"); ok(f && p.doc.activeElement === f, "a cell opens a field: " + f?.value + " " + f?.selectionStart + "-" + f?.selectionEnd);
  p.insert("Ayla"); p.key("Enter"); ok(td(1, 0).textContent === "Ayla", "cell: " + td(1, 0).textContent);
  p.click(td(0, 1)); p.type("0"); f = p.q("tbody input.ppl-field"); ok(f && f.value === "0" && f.selectionStart === 1, "typing begins: " + f?.value); p.type("5.05.2020"); p.key("Tab"); ok(td(0, 1).textContent === "05.05.2020", "date: " + td(0, 1).textContent);
  const c = td(1, 5); const b = c.querySelector("input[type=checkbox]"); const was = b.checked; p.click(b.parentNode); ok(td(1, 5).querySelector("input").checked !== was, "switch");
  p.click(p.all("th")[4]); const sal = p.all("tbody tr").map((r) => r.querySelectorAll("td")[4].textContent); ok(p.all("th")[4].getAttribute("aria-sort") === "ascending", "sorted: " + sal);
  p.ptr(p.q("tbody"), "pointermove");
  const h = p.all("th")[0], r = h.getBoundingClientRect(); p.ptr(h, "pointermove", { x: r.right - 1, y: 12 }); p.ptr(h, "pointerdown", { x: r.right - 1, y: 12 }); p.ptr(h, "pointermove", { x: r.right + 59, y: 12 }); p.ptr(h, "pointerup", { x: r.right + 59, y: 12 }); ok(Math.abs(p.all("th")[0].getBoundingClientRect().width - r.width - 60) < 2, "a column made wider");
  ok(p.log.length === 0, "no errors: " + p.log.join("\n"));
  const t0 = performance.now(); for (let i = 0; i < 100; i++) p.ptr(p.q("tbody"), "pointermove", { x: 100 + i, y: 40 + i }); console.log("     100 moves over a table:", Math.round(performance.now() - t0), "ms");
}
done();
