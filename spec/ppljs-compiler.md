# ppljs: PPL compiled to JavaScript

`ppljs` compiles a PPL program to one script for a web page. The language is
the one `pplc` compiles: both use the same parser and checker. `pplc` writes
C from the checked program, `ppljs` writes JavaScript. (`spec/ppljs.md` is an
earlier and different idea, an interpreter in the page.)

    ppljs build app.ppl                      # app.js
    ppljs build app.ppl -o app.js --page app.html   # and a page that loads app.js
    ppljs build app.ppl --page app.html      # a page with all of the script in it
    ppljs -c . -o app.js                     # every .ppl file of a project
    ppljs -c app --program check check.js --page app.html   # with another program in it
    ppljs run app.ppl                        # in node, for a program without a page
    ppljs test .                             # its `test` blocks, in node
    ppljs check app.ppl                      # what a browser cannot do is an error here

## Building ppljs

pplc and ppljs are one program: `selfhost/main.ppl` is the compiler for
browsers when its file name starts with `ppljs`, and pplc under any other name.

    cd selfhost
    pplc -c . -o ../ppljs

A copy of, or a link to, a pplc that is built from this source does the same.

After a change in `lib/js`, `pplc run tools/embed_js.ppl` puts the runtime
into `selfhost/jsgen/embed.ppl`. With `PPL_LIB_DIR` set to `lib/`, ppljs reads
the runtime from there instead, which saves that step while working on it.

## Where things are

- `selfhost/jsgen/reach.ppl`: which functions, classes and constants a
  program reaches, which functions wait, and which types are changed in place
- `selfhost/jsgen/gen.ppl`: the state, names, and how each type looks
- `selfhost/jsgen/expr.ppl`, `stmt.ppl`, `place.ppl`, `coll.ppl`, `prim.ppl`:
  expressions, statements, assignment, collections, and numbers and texts
- `selfhost/jsgen/count.ppl`: the variables that stay small
- `selfhost/jsgen/commands.ppl`: the command line; `tests.ppl`: `ppljs test`;
  `html.ppl`: the page of `--page`
- `selfhost/jsgen/program.ppl`: puts the script together
- `lib/js/rt.js`: the runtime. `lib/js/std.js`: the functions that the
  standard library calls. A line `//# name …` starts a part and lists what it
  defines; a script gets only the parts that it uses

- `lib/js/page.js` and `lib/js/std/ui/`: the windows of `std.ui` in a page
- `tools/ppljs-tests/`: `run.py` runs pplc's own test programs through ppljs
  and node, and `page/run.sh` tests `std.ui` in a page and
  `fetch/run.sh` tests `std.http.client`, and `fetch/window.sh` tests
  `std.ui.fetch`

## Values

| PPL | JavaScript |
| --- | --- |
| integers, `duration` | a number up to 2^53 - 1 in size, a BigInt past it |
| `float`, `float32` | a number; `float32` through `Math.fround` |
| `decimal` | an object with a BigInt and a scale |
| `string` | a string; positions count code points, as in PPL |
| `bytes` | a `Uint8Array` that is never changed |
| `bool`, `null`, `undefined` | the same |
| an enum | the number of the case |
| a record, an object | an object of a class made for the type |
| arrays, maps, sets | `Array`, `Map`, `Set` |
| a union | the value; in a `$B` with the type where two members look alike |

A whole number has one form only, so `===` compares two. Every sum that may
pass 2^53 is checked for the range of its type, and overflow is a panic as in
a program of `pplc`.

A variable that starts small and only goes up and down by one needs no such
check (`jsgen/count.ppl`): it would take days of steps to leave the numbers.

**Copies.** Arrays, maps, sets and records are values in PPL. A copy is made
when one of two holders changes it: `$` on the value says that it has more
than one holder. A type that nothing changes in place has no marks at all, and
the last read of a variable hands its value over (`cgen/plan.ppl` finds those
reads for both compilers).

**Waiting.** Code in a page must not block. A function that may wait, such as
one that sleeps or fetches, becomes a generator, and so does every function
that calls it. The compiler finds them; all the others are plain functions.

**Resources** close where the checker says, as in C. Memory is left to the
browser.

**Panics** end the program with the same text as `pplc` gives. In a page the
text goes to the console.

## What a program for a browser cannot do

An error at the place of use, and only when the program reaches it:

- `spawn`, `wait`, channels and `select`
- `extern c` functions, C memory and C libraries
- the parts of the standard library that need them

`lock` and `shared` do work: there is one thread, so only the program itself
can hold a lock.

Some things compile and give an error when they run, as they do natively where
the system says no: `std.fs` finds no file and writes none, and `std.process`
starts no program. So one source can do both, with its own answer to a missing
file.

## Fetch

`std.http.client` works in a page: the same `client.fetch`, `reply.header`,
`text` and `json`, over the browser's own fetch (`lib/js/std/http/client.ppl`,
in place of the module over `std.net` and `std.tls`).

    import std.http.client;

    client.reply r = try client.fetch("https://example.com/items.json");
    items all = try r.json(items);

It gives the answer whatever its status, and an error when none came;
`net.timed_out` when the time ran out. The browser decides some things that
differ from a native program:

- an answer from another site can be read only when that site allows it (CORS),
  and a page that is opened from a file has no site of its own
- redirects are followed
- an address may be one of the page's own site, as `/api/items`
- a `get` or `head` with a body is an error, and some headers, as `cookie`, are
  the browser's own

`fetch` waits for the answer, as it does natively. The page itself stays alive,
but a window handles its next event after that, so show first that something
loads and ask in `app.after(0ms, …)`: the window is drawn in between. Or ask
with `std.ui.fetch`, which does not wait: it returns at once, and runs a
function when the answer is there, while the window handles clicks and keys.

    import std.http.client;
    import std.ui.fetch;
    import std.ui.fetch.{fetch};

    fetch.request r = fetch(app, "https://example.com/items.json", fn(!client.reply r) {
        // … on the app's thread, between events
    });
    r.cancel();

It takes the arguments of `client.fetch` and gives the same answers and errors
(spec 19.15). In a page it is `lib/js/std/ui/fetch.ppl`, over the browser's own
fetch; natively, threads ask while the window goes on.

## Files and programs in a page

`std.fs.memory` gives a page files: `memory.mount("/")` puts a folder tree into
memory, and `std.fs`, `std.path` and the watcher of `std.fs.notify` work on it.
`memory.keep(name)` reads what the browser kept under that name and keeps every
change from there on (IndexedDB), but for what is in `/tmp`, `/run` and `/ppl`.
Without a mount a program has no files, and says so. `$tree` and `$keeping` in
`lib/js/std.js` are behind it.

A page can hold other programs, made by ppljs too:

    ppljs -c app --program check check.js --page app.html

`std.ui.task` starts one by its name (`task.start(["check", "a.ppl"])`), or a
script among the files by its path. It runs in a worker, with a copy of the files;
its changes come back, and its output and standard input go as they do natively. A
script that opens windows runs in a tab instead: `std.page.tab` opens that while
the program is still being built, since a browser opens one only for a key or a
click.

`std.ui.dock` shows such a program as well. In the worker `std.ui` paints as in a
window of a system (`platform.in_page()` is false there) and sends each frame to the
page with the lines of section 19.15, so a panel is the same program in both. One
line more goes to it, `clipboard`, before the key that pastes, since a worker
cannot ask and wait. It measures its texts with an `OffscreenCanvas`.

The compiler itself is such a program in `pide_web/`, with the plugins in it.

## std.ui in a page

A program with windows needs no change: `std.ui` has the same elements,
widgets, styles and events. Its tree, cascade, layout and events are the same
code as in a desktop window, so a page looks as the window does. ppljs only
takes another module in place of `std.ui.platform`, which talks to SDL3
natively: `lib/js/std/ui/platform.ppl`, with `lib/js/page.js` behind it.
(`rules.modules` in `sema/restricted.ppl` names such modules.)

**Real elements.** Every element of `std.ui` is an element of the page, placed
where the layout put it. Its own background, border and shadow are CSS, and
its texts are texts.

| std.ui | page |
| --- | --- |
| `button`, `label`, `table`, `tr`, `td`, `th`, `details`, `summary`, `dialog`, and tags such as `h1` or `section` | the same tag |
| `input`, `autocomplete` | `<input>`; `type=password` for a `secret` one |
| `textarea` | `<textarea>` |
| `dropdown` | `<select>`, so the browser shows its own list |
| `checkbox`, `radio`, `slider` | an `<input>` of that type for the keyboard and screen readers, with `std.ui`'s drawing under it |
| `image`, icons | `<img>` |
| `tabs`, `tree`, `toggle`, menus, lists, `progress` | elements with the ARIA role |
| lines, as in a check mark | SVG |
| more than 64 plain boxes in a row, as the ramps of `color_control` | one canvas |

A text field of the browser does its own caret, selection, clipboard, undo,
menu and spelling, and phones show their keyboard. `events.text` still comes
before a text goes in, and `prevent_default` keeps it out. The code editor and
the search in `multi_select` draw their text themselves; a hidden field takes
what is typed.

**Widgets of a program** work as they are: what `paint_content` draws becomes
elements. `page_about` tells more about one, such as its role, and
`painter.part` puts a part of the drawing in an element of its own. Natively
both do nothing.

**Where it shows.** The first window fills the page, or the element with the
attribute `data-ppl` when the page has one. Other windows show over it with a
title bar.

**A frame** is made as a tree of plain objects first, and only what differs
from the one before is changed in the page.

**What differs from a desktop window:**

- fonts: Noto Sans where the system has it, else another sans-serif, so widths
  can differ a little; a font file that a style names is not used
- `picture.load` finds no file; a picture inside the program works
- `open_file` gives files that `std.fs` can read; what is written to the path
  of `save_file` is a download
- pasting with the mouse in the code editor gives only what was copied in the
  program; Ctrl+V gives all
- some shortcuts belong to the browser, such as Ctrl+N and Ctrl+W
- no docks, terminals or windows in memory
