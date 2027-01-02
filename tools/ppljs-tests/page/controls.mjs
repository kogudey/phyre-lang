// One of each: the example ui_themes.
import { dir, done, ok, page } from "./browser.mjs";
const p = await page(dir + "ui_themes.js", { w: 900, h: 620 });
const prog = () => p.q("[role=progressbar]").getAttribute("aria-valuenow");
const at = (t, x) => { const r = t.getBoundingClientRect(); return { x: r.left + x, y: r.top + r.height / 2 }; };
// dropdown
const fruit = p.all("select")[1];
ok(fruit.options.length === 3 && fruit.selectedIndex === 1, "a real select with its options");
p.ptr(fruit, "pointerdown"); ok(p.ptr(fruit, "mousedown"), "the browser opens the list"); p.ptr(fruit, "pointerup");
ok(p.doc.activeElement === fruit, "it has the focus");
fruit.selectedIndex = 2; fruit.dispatchEvent(new p.win.Event("change", { bubbles: true }));
ok(p.all(".ppl-text").some((e) => e.textContent === "Quince"), "shows Quince"); ok(fruit.selectedIndex === 2, "select is at 2");
ok(p.key("ArrowDown"), "the arrows are the browser's");
// radio
const two = p.by("input[type=radio]", "Two"), one = p.by("input[type=radio]", "One");
p.click(two.parentNode); ok(two.checked && !one.checked, "radio");
one.click(); ok(one.checked && !two.checked, "radio by the browser");
// slider
const range = p.q("input[type=range]"), sl = range.parentNode;
let r = sl.getBoundingClientRect();
p.ptr(sl, "pointermove"); p.ptr(sl, "pointerdown", { x: r.left + r.width / 2, y: r.top + 5 }); p.ptr(sl, "pointermove", { x: r.left + r.width * 0.75, y: r.top + 5 }); p.ptr(sl, "pointerup", { x: r.left + r.width * 0.75, y: r.top + 5 });
ok(Math.abs(prog() - 75) < 2, "slider dragged: " + prog());
ok(Math.abs(range.value - prog()) < 1, "range has it: " + range.value);
range.value = "20"; range.dispatchEvent(new p.win.Event("input", { bubbles: true })); ok(Math.abs(prog() - 20) < 0.01, "range by the browser: " + prog());
ok(p.doc.activeElement === range, "range has the focus"); p.key("ArrowRight"); ok(prog() > 20, "arrow: " + prog());
// textarea
const ta = p.q("textarea.ppl-field");
ok(ta && ta.value.startsWith("Several lines"), "a real textarea");
p.click(ta); ta.setSelectionRange(0, 7); p.doc.dispatchEvent(new p.win.Event("selectionchange")); p.insert("Many");
ok(ta.value.startsWith("Many lines") && ta.selectionStart === 4, "edited: " + JSON.stringify(ta.value.slice(0, 12)) + " " + ta.selectionStart);
p.insert("\n"); ok(ta.value.startsWith("Many\n lines") && ta.selectionStart === 5, "a new line " + ta.selectionStart);
// disabled
ok(p.by("input", "Disabled").disabled, "disabled checkbox"); ok(p.by("button", "Disabled").getAttribute("aria-disabled") === "true", "disabled button");
// autocomplete
const town = p.by("input[placeholder='A town']", "") || p.q("input[placeholder='A town']");
p.click(town); p.type("an");
let opts = p.all("[role=option]").map((e) => e.getAttribute("aria-label")); ok(opts.join() === "Adana,Ankara,Antalya,İstanbul" || opts.length >= 3, "options: " + opts);
ok(town.getAttribute("aria-expanded") === "true" && town.getAttribute("role") === "combobox", "combobox");
p.key("ArrowDown"); p.key("ArrowDown"); ok(town.hasAttribute("aria-activedescendant"), "active: " + p.doc.getElementById(town.getAttribute("aria-activedescendant"))?.getAttribute("aria-label"));

p.key("Enter"); ok(["Ankara", "Antalya", "Adana"].includes(town.value) && town.selectionStart === town.value.length, "taken: " + town.value + " " + town.selectionStart);
p.key("Backspace"); ok(town.value.length === 5 || town.value.length === 6 || town.value.length === 4, "backspace: " + town.value); p.key("Escape");
// menu
p.click(p.by("[role=menuitem]", "File"));
ok(p.all("[role=menu]").length === 1, "menu opens"); 
let items = p.all("[role=menu] [role=menuitem]").map((e) => e.getAttribute("aria-label")); ok(items.includes("Recent"), "items: " + items);
p.ptr(p.by("[role=menuitem]", "Recent"), "pointermove"); ok(p.all("[role=menu]").length === 2, "submenu");

p.key("Escape"); p.key("Escape"); ok(p.all("[role=menu]").length === 0, "closed");
// dialog
const ask = p.by("button", "Dialog…"); p.click(ask);
const d = p.q("dialog"); ok(d && d.open && d.getAttribute("aria-label") === "Delete the file?", "a real dialog");
ok(p.doc.activeElement === p.by("dialog button", "Delete"), "focus on Delete: " + p.doc.activeElement.textContent);

p.key("Escape"); ok(!p.q("dialog"), "Escape closes it");
ok(p.doc.activeElement === ask, "focus is back: " + p.doc.activeElement.tagName);
// tree
const tree = p.q("[role=tree]"); p.click(p.by("[role=treeitem]", "work")); 
ok(p.by("[role=treeitem]", "work").getAttribute("aria-selected") === "true" && p.doc.activeElement === tree, "tree");
p.key("ArrowLeft"); ok(!p.by("[role=treeitem]", "main.ppl"), "closed by a key");
// tabs, table
p.click(p.by("[role=tab]", "Table")); ok(p.by("[role=tab]", "Table").getAttribute("aria-selected") === "true", "tab");
ok(p.all("tbody tr").length >= 15, "rows: " + p.all("tbody tr").length);
p.click(p.all("tbody tr")[5].querySelector("td")); ok(p.all("tbody tr")[5].getAttribute("aria-selected") === "true", "row picked");
p.ptr(p.q("tbody"), "pointermove");
p.q("tbody").dispatchEvent(new p.win.WheelEvent("wheel", { deltaY: 120, bubbles: true, cancelable: true, clientX: 200, clientY: 300 }));
const firstRow = p.all("tbody tr")[0].getAttribute("aria-rowindex"); console.log("     first row", firstRow, "of", p.all("tbody tr").length);

// theme
p.click(p.by("[role=radio]", "Windows 11")); p.click(p.by("[role=radio]", "Dark")); p.click(p.by("[role=tab]", "Controls"));

p.key("n", { ctrl: true });
ok(p.log.length === 0, "no errors: " + p.log.join("\n"));
done();
