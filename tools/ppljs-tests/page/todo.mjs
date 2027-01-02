// What a user does, in the examples.
import { dir, done, ok, page } from "./browser.mjs";
{ // the to-do list
  const p = await page(dir + "ui.js", { w: 360, h: 320 });
  const f = p.q("input.ppl-field");
  ok(p.doc.title === "To do", "title");
  ok(p.doc.activeElement === f, "the field has the focus");
  p.type("Buy milk");
  ok(f.value === "Buy milk", "typed: " + f.value);
  const add = p.by("button", "Add");
  ok(!add.hasAttribute("aria-disabled"), "Add is on");
  p.key("Enter");
  ok(p.all("input[type=checkbox]").length === 4, "4 items");
  ok(f.value === "", "the field is empty: " + f.value);
  p.type("çay şeker 😀 x"); p.click(add);
  ok(p.all("input[type=checkbox]").length === 5, "5 items");
  ok([...p.all(".ppl-text")].some((e) => e.textContent === "çay şeker 😀 x"), "with its text");
  const b = p.by("input", "Buy milk");
  p.click(b.closest(".item").firstChild);
  ok(b.isConnected && b.checked, "checked with the mouse");
  ok(p.all(".footer")[0].textContent === "1 of 5 done", p.all(".footer")[0].textContent);
  b.click(); // a screen reader
  ok(!b.checked && p.all(".footer")[0].textContent === "0 of 5 done", "unchecked by a screen reader: " + p.all(".footer")[0].textContent);
  b.focus(); p.key(" ");
  ok(b.checked, "checked with Space");
  p.click(p.all("button").filter((x) => x.textContent === "Remove")[0]);
  ok(p.all("input[type=checkbox]").length === 4, "removed");
  p.key("Tab"); p.key("Tab");
  console.log("     focus:", p.doc.activeElement.tagName, p.doc.activeElement.getAttribute("aria-label") || p.doc.activeElement.textContent.slice(0, 30));
  // Editing in the middle keeps the caret.
  p.click(f); f.focus(); p.type("abc"); f.setSelectionRange(1, 1); p.doc.dispatchEvent(new p.win.Event("selectionchange")); p.type("X");
  ok(f.value === "aXbc" && f.selectionStart === 2, "in the middle: " + f.value + " " + f.selectionStart);
  ok(p.log.length === 0, "no errors: " + p.log.join("\n"));
}
done();
