// pide in a page: opens a tar, edits a file, closes the tab, and saves a tar,
// which the program tar unpacks.
import { ok, done } from "./browser.mjs";
import { open, out, folder as dir, texts, seen, until, open_line } from "./pide_page.mjs";
import { execSync } from "node:child_process";
import { writeFileSync, readFileSync } from "node:fs";
const sh = (c) => execSync(c, { cwd: dir, encoding: "utf8", shell: "/bin/bash" });
sh(`mkdir -p shop/lib shop/.hidden && printf 'echo 1;\\n' > shop/main.ppl && printf 'a\\nb\\n' > shop/lib/notes.txt && printf x > shop/.hidden/y && chmod 755 shop/lib/notes.txt && ln -s main.ppl shop/link && printf '[project]\\nname = shop\\nstart = main.ppl\\nlanguage = 2027\\n' > shop/project.ini && head -c 300000 /dev/urandom > shop/data.bin && tar -czf shop.tar.gz shop`);
let p = await open();
ok(await until(p, () => seen(p, "// A small program to begin with")), "the first project shows");
ok(p.doc.title === "hello - pide", "the title: " + p.doc.title);
// Open a tar.
out.picked = new File([readFileSync(dir + "/shop.tar.gz")], "shop.tar.gz");
p.key("o", { ctrl: true });
ok(await until(p, () => p.doc.title === "shop - pide"), "the tar opens: " + p.doc.title);
await p.wait(100);
ok(["shop", "lib", "data.bin", "main.ppl", "project.ini"].every((s) => texts(p).includes(s)) && !seen(p, ".hidden") && !seen(p, "small program"), "its files show");
console.log(p.log.join("\n").slice(0, 2000));
// Edit a file.
open_line(p, "main.ppl");
ok(await until(p, () => texts(p).includes("echo")), "a file opens on a tab");
p.type("// é "); p.key("Enter");
ok(await until(p, () => seen(p, "// é")), "typing shows");
await p.wait(900);
ok(p.doc.title === "shop - pide", "nothing is saved yet");
// The tab closes: the text comes back.
p = await open();
ok(await until(p, () => p.doc.title.includes("shop") && seen(p, "// é")), "after a closed tab the project and the text are there");
p.key("s", { ctrl: true });
ok(await until(p, () => p.doc.title === "● shop - pide"), "saved, and no tar has it yet: " + p.doc.title);
p.key("s", { ctrl: true, shift: true });
ok(await until(p, () => out.saved !== null), "a tar comes");
ok(out.saved?.name === "shop.tar" && p.doc.title === "shop - pide", "its name: " + out.saved?.name);
writeFileSync(dir + "/back.tar", Buffer.from(await out.saved.blob.arrayBuffer()));
sh("mkdir out && tar -C out -xf back.tar");
ok(sh("diff -r --no-dereference shop out/shop; true") === "diff -r --no-dereference shop/main.ppl out/shop/main.ppl\n0a1\n> // é \n", "tar unpacks it: only the edit differs");
ok(sh("stat -c '%a %Y' shop/lib/notes.txt") === sh("stat -c '%a %Y' out/shop/lib/notes.txt") && sh("readlink out/shop/link") === "main.ppl\n", "with its modes, times and links");
ok(!p.log.length, "no errors " + p.log.join("\n").slice(0, 1500));
done();
