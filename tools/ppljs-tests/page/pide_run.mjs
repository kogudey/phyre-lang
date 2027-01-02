// pide in a page with the compiler as a program there: finds mistakes, builds,
// and runs a program with windows in a tab and one that prints in a worker.
import { ok, done } from "./browser.mjs";
import { open, out, workers, in_tab, texts, seen, until, open_line } from "./pide_page.mjs";
const p = await open();
await until(p, () => seen(p, "// A small program to begin with"));
const problems = () => texts(p).find((s) => /^Problems \(/.test(s)) ?? "";
const status = () => p.q(".ppl-text") && texts(p).join("\n");
// The compiler says what is wrong as one types, and that it is gone.
p.type("x"); p.key("Enter");
ok(await until(p, () => problems() !== "", 20000), "a mistake shows: " + problems());
p.key("z", { ctrl: true }); p.key("z", { ctrl: true });
ok(await until(p, () => problems() === "", 20000), "and goes with it");
// Runs in a tab, which opens at once.
let from = Date.now();
p.key("F5");
await p.wait(0);
ok(out.tabs.length === 1 && out.tabs[0].document.title === "Building hello…", "a tab opens with the key: " + out.tabs[0]?.document.title);
ok(await until(p, () => out.tabs[0]?.html, 20000), "the program goes there, after " + (Date.now() - from) + " ms");
if (!out.tabs[0]?.html) { console.log(status(), p.log.join("\n").slice(0, 3000)); done(); }
const t = await in_tab(out.tabs[0], p);
ok(t.doc.title === "Hello" && seen(t, "Not pressed yet"), "its window shows: " + t.doc.title + ": " + texts(t).join("; "));
t.click(t.by("button", "Press me")); await t.wait(50);
t.click(t.by("button", "Press me")); await t.wait(50);
ok(seen(t, "Pressed 2 times"), "and it works");
out.tabs[0].closed = true;
ok(await until(p, () => seen(p, "Ended (0)")), "pide sees that the tab closed");
// A mistake: no tab stays.
p.type("x"); p.key("Enter"); p.key("F5");
ok(await until(p, () => out.tabs.length === 2 && out.tabs[1].closed, 20000), "with a mistake the tab closes again");
ok(await until(p, () => seen(p, "expected `;`, found `import`")), "and pide says it");
p.key("z", { ctrl: true }); p.key("z", { ctrl: true });
// A new project, of a program that prints.
const item = (menu, text) => { p.click(p.all('[role="menubar"] [role="menuitem"]').find((e) => e.textContent.includes(menu))); return p.wait(50).then(() => p.click(p.all('[role="menuitem"]').find((e) => e.textContent.startsWith(text)))); };
await item("File", "New project…");
await until(p, () => seen(p, "Console program"));
p.type("sums");
p.click(p.by("button", "Create"));
if (await until(p, () => seen(p, "Don't save"), 500)) p.click(p.by("button", "Don't save"));
if (await until(p, () => seen(p, "Close anyway"), 500)) p.click(p.by("button", "Close anyway"));
ok(await until(p, () => p.doc.title === "● sums - pide" && texts(p).includes("main.ppl"), 20000), "a new project opens: " + p.doc.title);
from = Date.now();
p.key("F5");
ok(await until(p, () => seen(p, "Ended (0)"), 10000), "it runs, after " + (Date.now() - from) + " ms");
ok(out.tabs.length === 2, "without a tab");
if (process.env.SHOW) console.log(status().slice(-1200), workers.length);
ok(!p.log.length && !t.log.length, "no errors " + [...p.log, ...t.log].join("\n").slice(0, 1500));
done();
