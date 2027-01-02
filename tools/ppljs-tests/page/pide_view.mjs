// The UI designer beside a <:ui block, in a worker, as pide in a page docks it.
import { ok, done } from "./browser.mjs";
import { open, workers, texts, seen, until } from "./pide_page.mjs";
const p = await open();
await until(p, () => seen(p, "// A small program to begin with"));
// The caret goes into the block.
for (let i = 0; i < 8; i++) p.key("ArrowDown");
// The compiler has not said yet that there is a panel: it opens when it does.
p.key("u", { ctrl: true, shift: true });
ok(await until(p, () => workers.length === 2, 20000), "the panel starts");
ok(await until(p, () => seen(p, "button  “Press me”"), 20000), "it shows the block: its outline");
ok(texts(p).filter((s) => s === "Press me").length === 1 && texts(p).includes("Not pressed yet"), "and its picture");
// Clicks on a text of the panel: what it is in takes the mouse.
const text = (s) => p.all(".ppl-text").filter((e) => e.textContent === s).at(-1);
const press = async (s, detail = 1) => {
  const r = text(s).getBoundingClientRect(), o = { x: r.left + 4, y: r.top + 6, detail };
  let t = text(s).parentNode;
  p.click(t, o);
  await p.wait(400);
};
await press("button  “Press me”");
ok(seen(p, "All events") && seen(p, "main.ppl 10,"), "a click picks a part: its properties show, and the caret goes there");
await press("Press me");
p.key("a", { ctrl: true });
for (const c of "Go on") { p.key(c); await p.wait(30); }
p.key("Enter");
ok(await until(p, () => texts(p).includes('"Go on"')), "a changed property is in the text");
ok(await until(p, () => texts(p).filter((s) => s === "Go on").length === 2 && seen(p, "button  “Go on”")), "and in the picture");
// The other way: the text changes, and the panel follows.
await p.wait(300);
const line = p.all(".ppl-text").find((e) => e.textContent === '"Not pressed yet"');
const r = line.getBoundingClientRect();
p.click(line.parentNode, { x: r.left + 10, y: r.top + 6, detail: 1 });
p.type("Now ");
ok(await until(p, () => texts(p).filter((s) => /^[^"]*Now /.test(s)).length >= 1, 4000), "typing shows in the panel: " + texts(p).filter((s) => s.includes("Now ")).join(" | "));
// A part from the menu Add.
await press("Add");
await until(p, () => texts(p).includes("Texts and buttons"));
await press("delayed_button");
ok(await until(p, () => seen(p, "delayed_button")), "Add puts a part into the block");
ok(!p.log.length, "no errors " + p.log.join("\n").slice(0, 1500));
done();
