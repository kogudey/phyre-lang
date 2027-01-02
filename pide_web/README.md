# pide in a page

pide's own window, compiled by ppljs into one HTML file.

    pide_web/build.sh <pplc> pide.html

`<pplc>` is the compiler built from `selfhost/` of this folder. Then open
`pide.html`; it needs no server.

- **Files:** a project comes from a tar (File, Open tar…, Ctrl+O; also `.tar.gz`),
  is a folder in memory, and goes back into one (Save tar, Ctrl+Shift+S). `Save`
  (Ctrl+S) puts a file into that folder. The browser keeps the folder and the
  texts that are not saved, so a tab that closes loses nothing. A `●` in the
  title says that there are changes that no tar has.
- **What a tar keeps:** names, permission bits, times and links, as they came.
- **The compiler** is in the page too, with the plugins `regex`, `css` and `ui` in
  it. It shows mistakes while one types. Build (Ctrl+B) and Build and run (F5)
  make a script: a program with windows opens in a tab of its own, and one that
  prints shows that under Output. The browser may ask to allow the tab.
- **The UI designer** shows beside a `<:ui` block, with View, UI designer
  (Ctrl+Shift+U) or from the menu of the text.
- **One project at a time.** New project… makes a console program or one with a
  screen, in the place of the one that is open.
- **Not there:** the memory report (JavaScript frees objects by itself), web sites, other DSLs, C libraries, threads, git, tools, deploying, servers, language servers of other
  languages.

## Where things are

- `main.ppl` starts the window, `web_desk.ppl` has the project and the menus
- `compiler/` is the start of the compiler in a page, and what stands for the
  system there (`host.ppl`, in place of `../selfhost/cli/host.ppl`). `build.sh` puts
  the plugins of `../plugins` into it, and it into the page as the program `pplc`
- `std.page` (`lib/std/page.ppl`, `$programs` in `lib/js/page.js`): the programs of a
  page. `std.ui.task` starts them, each in a worker with a copy of the files
- `../plugins/ui_view`, the UI designer, is the program `ui-view` of the page, as it
  is: `std.ui.dock` shows it, and it runs in a worker
- `../../pide/tar.ppl` reads and writes tars; `../../pide/tar_test.ppl` tests it
- `std.fs.memory` (`lib/std/fs/memory.ppl`, `lib/js/std/fs/memory.ppl`, `$tree` and
  `$keeping` in `lib/js/std.js`): the files in memory, and the copy in the browser
- `../tools/ppljs-tests/page/pide.mjs` opens, edits and saves a tar in a
  simulated page, and `pide_run.mjs` finds mistakes, builds and runs, and
  `pide_view.mjs` uses the designer (`run.sh` there runs all three)
