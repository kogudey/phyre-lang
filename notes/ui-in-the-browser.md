# Idea: programs of std.ui in a browser

An idea for after everything else is complete. Nothing
here is decided or built. Rough prototypes of three ways ran in Chrome.

## What it is for

Programs that manage data, as contacts, products and orders. The native program
is the first choice: it is faster and takes less memory, and such programs stay
open all day. The browser is for a remote place, or a computer where nothing can
be installed.

## Why it can work

std.ui reaches the system only through `std.ui.platform`, and a frame is a list of
seven kinds of commands (`std.ui.draw`). A canvas can draw all of them but the
caret, which is for terminals.

## Three ways

| | ppl.js | WebAssembly | On the server |
| --- | --- | --- | --- |
| How | interprets the program in the page | the C that pplc writes, built with clang for wasm32 | the native program runs there, docked; the page draws its frames |
| First picture | 1.2 s | 0.2 s | 0.2 s |
| An event | 7 to 45 ms; scrolling a table 40 to 110 ms | 3 to 14 ms | 15 to 37 ms and the network |
| Memory of the tab (an empty one: 24 MB) | 214 MB | 61 MB | 41 MB, and 4 MB on the server |
| Files, databases, processes | no | no | yes |
| Tried with | the examples `ui`, `ui_edit`, `ui_settings` | `ui_edit`, `ui_settings` | pide, unchanged |

The native program of `ui_edit` took 7 MB of memory.

## Way 1: ppl.js

```
<script src="ppl.js"></script>
<script type="text/ppl-dsl" src="ppl/dsl/css.ppl"></script>
<script type="text/ppl-dsl" src="ppl/dsl/ui.ppl"></script>
<script type="text/ppl-tar" src="app.tar"></script>
```

- **What is good about it:** nothing has to be built. Change a file, load the page
  again.
- **Plugins from the page:** ppl.js runs its html, regex and shell plugins from their
  PPL source already, and the css and ui plugins are PPL programs too. They need
  `std.ui.css`, `std.ui.look`, `std.ui.markup` and `std.ui.markup_help`. A project's
  own plugins could come the same way.
- **Their own type:** `text/ppl` is a start file, which runs. A plugin must not run by
  itself, so it needs another type, as `text/ppl-dsl` here. Its file name is the name
  of the DSL.
- **`text/ppl-tar`:** the project's folder in one file, with its `project.ini`, which
  names the start file. Pictures and files for `@embed` come along. It would take the
  place of the bundle in `spec/ppljs.md`, and any tool can make one. A browser can
  unpack `.tar.gz` by itself.
- **std.ui in a file of its own,** so that pages without it do not load it.

What is missing in ppl.js:

- Its checker is of an older stage: `use <:ui` is not known.
- What may wait is found too carefully: a call through a function value or an
  interface counts as waiting when any function of that type waits. `element.focus`
  is refused for that. It was switched off in the prototype.
- `std.ui.platform` for a browser, as an overlay, and its functions on a canvas.
- Speed and memory: see the table.

## Way 2: WebAssembly

- `--target` in pplc, and the runtime without sockets, processes and signals.
- Waiting for an event needs JSPI (WebAssembly.Suspending). Chrome and Edge have it
  from 137 and Firefox from 153; Safari has to be looked at.

## Way 3: on the server

- `screen = browser` in `project.ini`, and ocak starts the program and passes on the
  lines of the protocol of docked programs (`spec/ppl.md` section 19.15).
- A login before the program starts, which hears who the user is; whoever has the page
  has the rights of the program.
- A session goes on after a short break of the connection and ends after some time
  without use. Dialogs for files become uploads and downloads.

## For all of them

Keyboards of phones and input methods for other scripts, the clipboard, pictures, and
screen readers, for which a canvas is empty.

## Beside it: native programs on Wayland

SDL shows pixels through OpenGL there, which loads the graphics driver: 108 MB instead
of 7 with the software driver of the test machine. On X11 std.ui goes around that
already.
