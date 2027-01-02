# PPL in the browser: ppl.js design

PPL in a page by a script that reads and runs it. What is built differs from
this text in places, `std.ui` above all, and "Coupling with ocak" is not built.
Section numbers such as "spec 9.6" are those of the specification (`ppl.md`).

## Summary

A page adds one script, `ppl.js`, and then loads PPL files the way it loads
JavaScript files:

```
<script src="/_ppl/ppl.js"></script>
<script type="text/ppl" src="/_ppl/client/cart.ppl"></script>
```

`ppl.js` is a PPL implementation written in TypeScript and shipped as
JavaScript: a lexer, a parser, the full checker and an interpreter that walks
the checked tree, with the standard library inside. It reads the page's PPL scripts, fetches the
modules they import, checks the whole program with the same rules and the
same messages as `pplc`, and runs it. Memory is the JavaScript engine's
garbage collector; resources still close at the points the checker places.
An optional second file, `ppl-debug.js`, adds PPL stack traces with source,
value inspection and breakpoints in the browser's developer tools.

The language is exactly the language of `pplc`. What a browser cannot do
fails only when it is called: a standard function that returns an error
gives `unsupported_error`, `spawn` and channels run as light tasks inside
the interpreter, `lock` costs nothing until a task waits inside it, and
`extern c`, `unsafe` pointers and C-only types panic at the call.

The browser side and ocak are meant to be one ecosystem: modules shared by
server and browser, typed calls from the browser to controllers, a typed
WebSocket client for `wscontroller`, server-rendered html blocks that the
browser takes over, and ocak serving `.ppl` files and `ppl.js` itself. Those
parts are proposals in this document.

**Goals**

- A site can be written in PPL on both sides, with one language, one
  checker's rules and shared modules.
- A page needs two files at most, `ppl.js` and, while developing,
  `ppl-debug.js`. No WebAssembly, no build step for the page itself.
- `ppl.js` runs under a strict Content Security Policy: it never uses
  `eval`, `new Function` or other ways of turning text into JavaScript.
- Every PPL program that `pplc` accepts is accepted by `ppl.js`, and every
  program `pplc` refuses is refused with the same message at the same place.
  A program that runs under both prints the same output. A shared test suite
  keeps the two in step.
- Pages stay responsive: PPL code is written in PPL's blocking style, and
  the interpreter turns waits into browser events underneath.

**Non-goals**

- Speed close to compiled C. `ppl.js` is for page code: forms, lists,
  calls to the server, small computations. Heavy work belongs on the server.
- Replacing JavaScript libraries. PPL code calls them through `std.js`.
- Running a server in the browser. Listening sockets, processes, files and
  shared memory are not there.

**Not in the first version**

- Spawned tasks on Web Workers, for real parallel work; tasks share the
  page's one thread.
- Bytecode. The first release walks the checked tree; a bytecode machine
  comes later if pages need the speed.
- A precompiled form (`.pplb`) and a smaller `ppl.js` without the checker
  for production pages.
- Compiling PPL to JavaScript with source maps, for stepping through PPL
  lines in the developer tools' own debugger and for speed. It needs `eval`,
  so it could only ever be a development mode.
- `std.fs` over the browser's private file system (OPFS), IndexedDB in
  `std.storage`, and SQLite in the browser.
- `sql` and `ui` blocks and a project's own DSL plugins in browser code.
- Typed declarations of JavaScript functions (an `extern js` block); the
  first version has the dynamic `std.js` module.
- Scripts added to a page after it started joining the page's program;
  they run as programs of their own.
- Live reload, service workers and offline pages.

## Overview

| Topic | What |
| --- | --- |
| Purpose | Real websites: one ecosystem of ocak on the server and PPL in the browser |
| Engine | An interpreter written in JavaScript, in its own source tree; no WebAssembly |
| Files | `ppl.js`, and optionally `ppl-debug.js` for the browser's developer tools |
| Loading | Pages load `.ppl` files with script tags, like JavaScript files, once `ppl.js` is on the page |
| Language | Exactly the language of `pplc`, with the full checker |
| Memory | The JavaScript garbage collector frees all memory; records and collections copy on write |
| Ownership | The ownership pass stays in the checker, for the same errors as `pplc` and to place the `destruct` calls of resources |
| What fails | Standard functions that return `!T` give `unsupported_error`; `spawn` and channels are cooperative light tasks; `extern c`, `unsafe` pointers and C-only types panic at the call |
| Locks | A `lock` costs nothing unless a task waits inside it; then another task that reaches it waits. |
| Staying in step | `pplc`'s run and check tests are run by `ppl.js` under Node with the same expected results |
| `int` | 64 bits with overflow panics; JavaScript numbers in the safe range and `BigInt` past it |
| Interpreter | No bytecode in the first release: the interpreter walks the checked tree, with JavaScript generators where a call can wait |
| Controllers | No controllers pass in `ppl.js`; a controller in browser code is a compile error, and typed stubs come from `pplc` |
| Source language | TypeScript, built to plain JavaScript; the checker written by hand |
| Error name | `unsupported_error`, a built-in error record like `index_error` |
| One program per page | Every PPL script on the page is a start file of one program, checked together, with one set of statics |
| Run order | Like `defer`: after the document is read, in document order; each start file runs until it ends or first waits |
| Std in ppl.js | The standard library ships inside `ppl.js` as a compact checked tree; a table of JavaScript natives stands in for its `extern c` functions |
| DSL blocks | `txt`, `html`, `regex` and `shell` work in the browser; their plugins run inside the interpreter |
| New modules | `std.dom` and `std.storage`, marked browser only; `client.fetch` and the WebSocket client keep the server's API |
| Calling JavaScript | The dynamic `std.js` module now; a typed `extern js` block perhaps later |
| JavaScript calls PPL | An attribute, `@js.expose`, marks functions that page JavaScript may call; no new syntax |
| Browser-only modules | Importing one in a C build is a compile error at the import |
| Echo | `echo` writes to the console, a line at a time |
| html blocks in the page | A mounted block redraws once at the end of each turn; `refresh()` redraws at once |
| Browsers | Versions from 2023 on: Chrome and Edge 111, Firefox 119, Safari 16.4 |
| Node | `ppl.js` runs under Node for the tests only |
| Security | Same origin by default, honours the page's CSP nonce, `integrity` on script tags |
| Controller results | A controller method says what it sends with the attribute `@http.sends(of: "T")` and keeps returning `http.response`, so the stubs know the type (Typed calls to controllers). Not built |
| Coupling with ocak | `server/`, `client/` and `shared/` folders; ocak serves `/_ppl/`; checks browser code at deploy; typed controller stubs and a typed WebSocket client; html blocks rendered on the server and adopted in the browser |

## What exists to build on

- The checker exists twice, in Rust and in PPL (`selfhost/sema`). The PPL
  one is the source of truth that `ppl.js` follows: its passes are in
  separate files (`body.ppl`, `checker.ppl`, `ownership.ppl`, `joins.ppl`,
  `sharing.ppl` and others), and `pplc decls` prints the first two passes in
  a plain form that another implementation can be compared with line by
  line.
- The standard library is PPL source. Its modules reach the runtime through
  ordinary `extern c` blocks: `std.math` declares `sqrt` and `sin`,
  `std.time` declares `now_c` and `offset_c`, `std.json` declares a scanner.
  A browser implementation can keep the PPL source of every module and
  supply those functions in JavaScript.
- DSL plugins are PPL programs (`plugins/html.ppl`, `regex.ppl`,
  `shell.ppl`), each a class that implements the protocol's `dsl`
  interface. A browser implementation can run them inside its own
  interpreter, without a process and without JSON.
- The html plugin already has two JavaScript modes, `js` and `js:ce`, for
  pages that a server writes.
- The spec already plans a portable subset for the PHP output (spec 15.6),
  with modules marked portable or C only. The browser is a third target of
  the same kind.
- A measurement of the front end built to WebAssembly
  gives the weight of the parts: the checker is two thirds of
  the code, and checking the standard modules costs more than checking the
  page's own code (120 to 220 ms per page). Both shape this design.

## Loading

### The two files

| File | What it holds | Size (est.) |
| --- | --- | --- |
| `ppl.js` | Lexer, parser, checker, the tree-walking interpreter, the browser natives, and the standard library and the `html`, `regex` and `shell` plugins as checked trees | 155 to 230 KB with brotli |
| `ppl-debug.js` | Stack traces with source, console formatters for PPL values, breakpoints and stepping, load-time warnings | 20 to 40 KB with brotli |

The checker is most of `ppl.js`. The first estimate in the discussion, 40
to 70 KB, was for a lighter check of behaviour only. With the full checker,
the parser and the passes that report errors come to about 720 KB of PPL
source without comments, and a JavaScript port of them is not likely to be
much smaller.

| Part of `ppl.js` | With brotli (est.) |
| --- | ---: |
| Lexer and parser | 15 to 22 KB |
| Checker core: declarations, generics, bodies, narrowing, errors, extensions | 45 to 65 KB |
| Ownership: resources, moves, `@holds` | 12 to 18 KB |
| Other checks: fields set before read, statics, `static readonly`, effects | 30 to 40 KB |
| Thread checks: threads, the joining rule, sharing (10 to 15 KB, less the controllers pass, 3 to 5 KB) | 7 to 11 KB |
| Interpreter: the tree walker, its generator form, tasks | 12 to 20 KB |
| Browser natives and overlays | 8 to 15 KB |
| Standard library as checked trees | 20 to 30 KB |
| `html`, `regex` and `shell` plugins as checked trees | 5 to 8 KB |
| **Total** | **155 to 230 KB** |
| `ppl-debug.js` (a separate file) | 20 to 40 KB |

- Without bytecode there is no lowering step, which saves 8 to 12 KB (est.)
  that an earlier draft counted; the interpreter's own size stays about the
  same, since a tree walker and a bytecode loop are of a size.
- A checked tree is larger than bytecode for the same code, so the standard
  library is counted at 20 to 30 KB, not 15 to 25.

These figures are estimates.
For comparison, the WebAssembly front end was 481 to 655 KB.

`ppl.js` is one classic script (no module syntax), so it works from a
`<script src>` in the head or the body. It defines one global, `ppl`.

### Script tags

```
<script src="/_ppl/ppl.js" data-ppl-root="/_ppl/"></script>

<script type="text/ppl" src="/_ppl/client/cart.ppl"></script>
<script type="text/ppl">
    import client.cart;
    cart.show_count();
</script>
```

- **Type:** `type="text/ppl"`. The browser does not run or fetch a script of
  a type it does not know, so `ppl.js` does both. **Default:** the type is
  matched without regard to case, and `text/x-ppl` is accepted too.
- **`src`:** the start file's address. Inline text is a start file too.
- **`integrity`:** checked as for JavaScript, through `fetch`'s own
  `integrity` option, so a changed file is refused.
- **`nonce`:** see Security.
- **The root:** `data-ppl-root` on the `ppl.js` tag is the address that
  module names start from. **Default:** without it, the folder of `ppl.js`
  itself.

### Modules over HTTP

```
import client.cart;              // {root}client/cart.ppl
import shared.forms.{address};   // {root}shared/forms.ppl
import std.json;                 // inside ppl.js, never fetched
```

- A module's namespace is its folder path (spec 15.1), so the module
  `a.b.c` is the file `a/b/c.ppl` under the root. `std.*` is inside
  `ppl.js` and is never fetched.
- `pplc` finds a module whose `namespace` line differs from its folder by
  reading the whole project folder. A browser cannot list a folder, so such
  a module is found only through a module map or a bundle (below).
  **Default:** a fetched file whose `namespace` line names another
  namespace than its path is a compile error at that line.
- **Module map:** a page may name other roots for namespaces, as an import
  map does for JavaScript:

  ```
  <script type="application/ppl-map">
  {"vendor.mail": "/_ppl/vendor/mail-1.4/", "shared": "/_ppl/shared/"}
  </script>
  ```

  The longest namespace that matches wins.
- **Fetching:** the loader reads the start files, then fetches every module
  they import at once, then the modules those import, until none is new.
  Each level is one round trip, so a deep import tree costs latency on
  HTTP/1.1. A bundle removes it.
- **Bundles:** a bundle is one file that holds the sources of a program's
  modules, written by `pplc bundle` or by ocak at deploy (Coupling with
  ocak). `<script type="text/ppl" src="/_ppl/b/cart.3f9a.pplbundle">` loads
  the program in one request. **Default:** a bundle is plain text: a header
  line with the language version, then for each module its name, its size
  and its source.
- **Refused files:** a response that is not 200, or whose `content-type` is
  `text/html` (a server's "not found" page answered with 200), is a load
  error that names the module and the address.

### Order and timing

- **Default:** PPL scripts behave like `<script defer>`. Nothing runs before
  the document has been read. After `DOMContentLoaded`, `ppl.js` collects
  every PPL script on the page, loads and checks them as one program, runs
  the static initializers (spec 13.2), and then starts the start files in
  document order.
- Each start file runs until it ends or until it first waits (Async below);
  then the next one starts. A start file that waits for a long time, such as
  one that reads a WebSocket in a loop, does not hold up the others.
- `ppl.ready` is a Promise that settles when every start file has ended or
  is waiting; a page's JavaScript can wait on it before calling PPL.
- **Compile errors:** when the program does not check, no PPL code runs, as
  with `pplc`. Every message goes to the console as `pplc` prints it, with
  the file, line, column and the source line, and `window` gets a
  `ppl-error` event with the list.
- **Scripts added later:** a PPL script added to the document after the
  program started, or source given to `ppl.run(...)`, is checked and run as
  a program of its own, with its own statics. It may import modules the page
  program has, but it gets its own copy of their statics. **Default.**

### One program per page

All PPL scripts present when `ppl.js` starts form one program. The checker
needs the whole program anyway (effects, the joining rule, the order of
statics, reflection), and a module imported by two scripts should have one
set of statics, as a JavaScript module does.

- Only start files may hold top-level statements (spec 15.3), and each PPL
  script on the page is a start file. A module that is imported must hold
  declarations only.
- **Default:** two inline scripts are named `inline-1.ppl`, `inline-2.ppl`
  and so on in messages, and their namespace is that name.
- `return n;` at the top level ends that start file. A value other than 0 is
  written to the console. The page program goes on.
- An error that a top-level `try` passes up writes its message to the
  console and ends that start file, where the server would exit with 1
  (spec 8.3). The page program goes on.

### Caching

- Sources are cached by the browser's HTTP cache, as any file.
- **Checked programs:** after a program checks, `ppl.js` keeps its checked
  tree, in the same compact form as the standard library's, in IndexedDB, keyed by the SHA-256 of every source in it and by the
  version of `ppl.js`. The next load of the same page with the same sources
  skips parsing and checking. **Default:** at most 20 MB, the program used
  longest ago dropped first; a browser that refuses IndexedDB, as some
  private windows do, checks every time.
- The standard library never costs a check: it is inside `ppl.js` already
  checked (Architecture below). This removes the 120 to 220 ms that the
  WebAssembly measurement spent on std modules for each page.

### The `ppl` object

| Member | What it does |
| --- | --- |
| `ppl.ready` | A Promise that settles once every start file has ended or is waiting; it is rejected when the program does not check |
| `ppl.exports` | The functions marked `@js.expose` (JavaScript calls PPL, below) |
| `ppl.run(source or url)` | Checks and runs a separate program; gives a Promise |
| `ppl.status` | `"loading"`, `"running"`, `"failed"` (compile errors) or `"panicked"` |
| `ppl.version` | The version of `ppl.js` and the language version it implements |

## Keeping in step with pplc

`ppl.js` has its own source tree, so it and `pplc` can drift apart. Three
things keep them together.

**A shared test suite.** The compiler already has tests that fit:

| Tests | Where | What they say |
| --- | --- | --- |
| Run tests | `crates/ppl_codegen_c/tests/run` (96 programs) and `crates/pplc/tests/run_ppl` | Each program's output is in `name.out`; a first line `//! exit: 101` or `//! stderr: text` gives the exit code or text on standard error |
| Check tests | `crates/ppl_sema/tests/check` (50 files) | Each line that must fail carries `//~ message` |

- `ppl.js` runs under Node. Its test runner runs every run test and compares
  the output, the exit code and standard error, and checks every check test
  for the same messages on the same lines. Messages must match exactly.
- **Proposal:** the tests move to one folder in the compiler's tree,
  `tests/conformance/run` and `tests/conformance/check`, that both runners
  read. `ppl.js` pins a copy of that folder per compiler stage.
- A run test that cannot pass in a browser, because it calls C or starts a
  process, is listed in `conformance.skip` with its reason. It still gets a
  browser test of its own, that the call gives `unsupported_error` or
  panics as this design says.
- A program that passes under `pplc` and fails under `ppl.js` is a bug in
  `ppl.js` unless the skip list names it.
- **Later:** random programs run by both, with their outputs compared, as
  a fuzz test.

**Declarations compared.** `pplc decls` prints the declarations it checked.
`ppl.js` prints the same form, and a test compares the two for every file
in the compiler's tree. The standard library inside `ppl.js` is compared
the same way with `pplc`'s, so a module whose browser version replaces a
body (Standard library below) still declares exactly the same public API.

**File for file.** Each checker file of `ppl.js` names the file of
`selfhost/sema` it follows and the compiler stage it was last brought up
to, so a change in `pplc` can be followed to the file that needs it.

## Architecture

```
source → lexer → parser → checker → checked tree → interpreter (tree walker)
                                         ↑                  ↑
                    std and plugins, as checked trees    natives (JavaScript)
```

There is no bytecode and no lowering step in the first release. The
interpreter walks the tree that the checker leaves behind.

### Lexer and parser

The same tokens and the same syntax tree as `pplc` (`selfhost/syntax`).
DSL blocks are one token, as in the spec (spec 2.6). **Default:** columns
count characters, as `pplc`'s messages do, not UTF-16 units.

### The checker

The full checker, with every pass that can report an error: declarations
and generics, bodies and narrowing, extensions, `@holds`, resources and
ownership, threads, the joining rule and sharing, fields set before they
are read, statics and `static readonly` data. Messages, warnings and their
places are the same as `pplc`'s. It is written by hand in TypeScript,
following `selfhost/sema` file for file.

**Ownership stays**. Memory is not its job in the browser; the
JavaScript garbage collector frees everything. It stays for two reasons:

- **The same errors on both sides.** It refuses a resource used after a
  move, a resource with two owners, and a use of something an `@holds`
  value holds. Without it, a module in `shared/` could run in the browser
  and then fail to compile on the server.
- **Where `destruct` runs.** It decides the point at which each resource
  closes: the end of its owner's scope, `close`, a move into something that
  closes. In the browser that closes a WebSocket, a timer or a listener at a
  known time, which a garbage collector never does.

**Left out:**

- Passes that only serve the C output or editors: memory tiers (`owned`,
  `groups`), the name index for the language server and the restricted-build
  checks. The garbage collector frees memory, and browser code is not built
  on a shared host.
- **The controllers pass**. Controllers answer requests, so they
  only run on ocak. Browser code reaches them through typed stubs that
  `pplc` writes on the server (Coupling with ocak). In their place `ppl.js`
  has one small rule: a resource that implements `http.controller` or
  `http.wscontroller` in browser code is a compile error at its declaration,
  "controllers run only on the server". `pplc check --target browser` gives
  the same error. The rule is at the declaration, not at `import std.http`,
  because browser code imports `std.http` for its types, such as
  `http.method`.

**Default:** warnings, such as a name with an upper-case letter, are
written to the console only when `ppl-debug.js` is on the page, so a
production console stays clean. Errors are always written.

### The checked tree

The walker reads the checker's own result, as `selfhost/sema/hir.ppl` has
it: every name resolved, every expression typed. The checker also leaves on
each node what running it needs, so no second form is made:

- locals numbered as slots of their function, fields as indexes, calls with
  their target or the method table entry of a class method;
- named arguments and defaults in parameter order;
- for each scope and each move, the resources that close there, in order,
  from the ownership pass;
- for each `is`, `if (x is)` and `try`, the tag it tests;
- for each DSL block, the code its plugin returned, already checked;
- the line of each statement, and with `ppl-debug.js` its column and the
  names of the locals.

### The interpreter

A tree walker. Each PPL function has two forms, and the
checker picks which one runs.

- **The plain form** is ordinary JavaScript recursion: a function that
  takes a node and gives its value. Most PPL functions never wait, and they
  run this way, at the full speed a tree walker can reach.
- **The generator form** is the same walker written with JavaScript
  generators (`function*` and `yield*`). A function that may wait runs in
  this form. When a native has to wait for the browser, it yields a Promise;
  the yield goes up through the PPL calls to the task scheduler, which puts
  the task aside and goes back to the browser. When the Promise settles, the
  scheduler resumes the generators with the value, and to the PPL code the
  call simply returned it (Async below).
- **Which form:** the checker already works out what each function does
  through everything it calls (`effects`). A function may wait when it
  reaches a native that waits (`client.fetch`, `time.sleep`, a WebSocket's
  `receive`), `wait`, a channel operation or `select`, or calls through a
  function value or an interface. For a call through a function value or an
  interface, the whole program is known: if no function of that type that
  the program makes may wait, the call stays plain. So `array.map` with a
  closure that never waits costs nothing extra.
- **Tasks:** a start file, an event handler's run and each `spawn` is a task,
  that is, one chain of generators or one plain call. Switching tasks happens
  only where a task waits.

Why not the alternatives:

- **Async functions everywhere** would make every PPL call a Promise and a
  turn of the event loop, many times slower than generators, and generators
  are only used where a wait can happen.
- **Bytecode** would give its own frames, a cheap pause at any instruction,
  deep recursion and time slices, and a format for `.pplb`. It is a larger
  first step and is left for later, when pages need it (Not in the first
  version).
- **No eval:** neither form turns text into JavaScript, so a strict CSP is
  fine.

**Stack depth.** PPL calls are JavaScript calls here, so the browser's own
stack sets how deep PPL calls can go, and generators take more of it than
plain calls. **Default:** the interpreter counts PPL calls and panics at
3,000 nested calls, with the runtime's message for a stack overflow, so the
limit is the same in every browser (est.: what the smallest browser stack
allows in the generator form). A `RangeError` from the browser's stack is
turned into the same panic. The server allows far deeper recursion (8 MB
stacks), so a run test that recurses deeper goes on the skip list. A
program that walks deep trees on the page needs a loop and its own stack.

**Stack traces.** Each call also pushes its function and current node on a
small array of PPL frames, which panics, errors and `ppl-debug.js` read.
**Default:** the array holds only the function and the node; locals by
name are kept only with `ppl-debug.js`.

**No time slices.** A spawned task gives the thread back only where it
waits. A long computation holds the page as a long JavaScript loop does.
`ppl-debug.js` reports any task that ran for more than 200 ms.

### The standard library and plugins inside ppl.js

- The standard library and the `html`, `regex` and `shell` plugins are
  checked when `ppl.js` is built. `ppl.js` carries their checked trees in a
  compact form: a table of strings and an array of numbers for the nodes.
- **Default:** a module's tree is read from that form the first time a
  program imports it, so a page that uses three modules reads three.
- Checking a page uses the declarations of these modules as they are; their
  bodies are never checked in the browser. This removes the 120 to 220 ms
  that the WebAssembly measurement spent on std modules for each page.

### Size and speed targets

All of these are estimates, kept by CI after
that. Sizes are in the table under The two files.

| What | Target (est.) |
| --- | --- |
| `ppl.js` with brotli | at most 260 KB; it has 259.5 KB |
| Start of `ppl.js` before the first check | under 20 ms on a desktop |
| Checking 1,000 lines of page code | under 60 ms on a desktop, 2 to 4 times that on a phone |
| Load of a page whose program is cached | under 15 ms of PPL work before the first start file runs |
| Simple operations per second, plain form | 10 to 30 million on a desktop |
| The same in the generator form | 2 to 5 times fewer |
| Integer loop over an array of 1 million items, plain form | under 150 ms |

`pplc`'s output is C, so PPL code under `ppl.js` is likely 50 to 200 times
slower than the same code on the server (est.), and a bytecode machine
later could bring that to 20 to 50. That is enough for page logic: forms,
lists, calls to the server.

## What PPL values are in JavaScript

| PPL | In the interpreter |
| --- | --- |
| `bool` | `true`, `false` |
| `int`, `int64`, `uint64`, `duration` | A JavaScript number while the value is within ±(2^53 − 1), otherwise a `BigInt` |
| `int8` … `int32`, `uint8` … `uint32` | A JavaScript number, checked against its range after each operation |
| `float` | A JavaScript number |
| `float32` | A JavaScript number rounded with `Math.fround` after each operation |
| `string` | A JavaScript string, always well formed |
| `bytes` | A `Uint8Array` that is never changed |
| `null`, `undefined` | `null`, `undefined` |
| enum case | One frozen object per case |
| record, error record | A small array of fields with its type, copied on write |
| `array<T>`, `map<K, V>`, `set<T>` | A JavaScript array, `Map` or `Map` of keys, with its type, copied on write |
| class object | A JavaScript object with its class's method table |
| resource | A JavaScript object with its type and a closed flag |
| function value, closure | An object with the function and its captured values |
| `thread<T>`, `channel<T>`, `atomic<T>` | Objects of the task scheduler (Threads below) |

### Integers

- **One form for each value.** An `int` is a JavaScript number exactly when
  it lies within ±(2^53 − 1), and a `BigInt` otherwise. Every operation
  gives its result in that form, so `==` and map keys never meet the same
  value in two forms.
- **The fast path:** both operands are numbers and the exact result is in
  the safe range; most code never leaves it. Otherwise the operation is done
  again with `BigInt`, checked against the 64-bit range, and panics on
  overflow as `pplc`'s output does (spec 5.4). `uint64` goes up to
  2^64 − 1 the same way.
- **Division** is exact on integers: the remainder comes from `%`, which is
  exact for safe integers, and the quotient from it, never from a rounded
  float division. Division by zero panics.
- **Smaller widths** stay numbers and are checked after each operation;
  overflow panics, and a conversion that loses range panics (spec 3.11).
- **Checked methods** (`checked_add` and the others) give `overflow_error`
  as in the spec.
- `duration` is an `int` of nanoseconds, as on the server.

### Floats

- Arithmetic is the same IEEE 754 arithmetic as C.
- **Text:** PPL writes the shortest digits that give the number back, with
  `.0` after a whole number, `INF`, `-INF` and `NaN` (spec 19.3).
  JavaScript's own text differs (`1e+21`, `Infinity`), so the interpreter
  writes floats itself, by PPL's rule.
- **Known difference:** `std.math` functions other than `sqrt` are not
  correctly rounded in C's library or in JavaScript's, and the two can differ
  in the last bit. Conformance tests do not print those results with all
  their digits. **Default:** this is the only place where the same program
  may print differently.

### Strings

PPL strings are UTF-8 and count characters (code points); JavaScript strings
are UTF-16 and count units.

- A PPL string is kept as a JavaScript string, so joining, comparing for
  equality, map keys and DOM calls cost nothing extra.
- **Well formed:** text from the browser can hold a lone surrogate, which no
  UTF-8 string can. Every string that comes in from outside (the DOM,
  `std.js`, fetch, storage) has lone surrogates replaced by U+FFFD, as
  `pplc` does for bytes that are not UTF-8 (spec 19.4).
- **Positions:** `length`, `s[i]`, `slice` and `find` count characters.
  Text without characters above U+FFFF, which is nearly all text and every
  Turkish text, has one unit per character, so a position is a position.
  **Default:** the interpreter finds this with one scan and remembers the
  answer for strings longer than 32 units in a small cache keyed by the
  string; only text with emoji and other characters above U+FFFF pays for
  walking.
- **Order:** `<` on strings is byte order of UTF-8 (spec 5.5), which is code
  point order. JavaScript's `<` compares UTF-16 units, which puts characters
  above U+FFFF before U+E000 to U+FFFF. The interpreter compares by code
  point.
- `s.bytes()` and `string.from_utf8` use `TextEncoder` and a strict
  `TextDecoder`. `lower()`, `upper()` and the letter tests follow the spec's
  rules, not the browser's locale, through tables inside `ppl.js` where
  JavaScript's own functions differ.

### Records and collections

Records, arrays, maps and sets are values (spec 9.1 and 3.7).

- **Copy on write:** assigning, passing or capturing one marks it shared and
  hands over the same object. A change through a variable whose value is
  marked shared copies it first, one level deep, and marks what it holds as
  shared. A value that is never changed is never copied.
- `==` compares field by field and item by item; maps and sets inside a
  record compare without regard to order (spec 9.1).
- **Map keys and set items:** primitives, enums and records (spec 3.7). A
  record key is turned into a canonical text of its type and fields, and the
  JavaScript `Map` is keyed by that text. Insertion order is the `Map`'s own.
- Fixed-size arrays `T[N]` are arrays of length N inside the record.

### Classes, resources and memory

- **Memory** is the garbage collector's alone: values, objects, closures and
  the memory of closed resources are freed when nothing reaches them.
- **Classes** are JavaScript objects, compared by identity. The garbage
  collector frees them. Classes have no destructors (spec 9.2), so when
  that happens is invisible, as the spec already promises.
- **Resources** keep their single owner, which the ownership pass proves.
  Their
  `destruct` runs at the points the ownership pass marked in the checked
  tree: the end of the
  owner's scope, `close`, a move into a field that closes. A class that
  refers to a resource reads a closed flag and panics on use after close,
  as on the server (spec 9.2).
- **No memory managers:** `--memory`, the cycle pass and the memory report
  mean nothing here; the JavaScript engine frees cycles itself.
- **Statics** live as long as the program, which is as long as the page.
  **Default:** static resources are not closed when the page goes away; the
  browser frees everything, as after `process.exit` on the server.

### Unions, null and errors

- Values carry their type in JavaScript already: records, classes, enums and
  errors have a type pointer, and `null` and `undefined` are themselves.
- **Tags only where needed:** a union whose members share a JavaScript form,
  such as `int|float`, `int8|int16` or `int|duration`, stores its value with
  a tag. The checker knows these unions, so all others store the value as
  it is.
- `?T`, `??T`, `!T` and `~T` work as in the spec; `??` and narrowing are
  tag tests.
- **Error records** get `file`, `line` and `function` from constants that
  the checker records at the creation site. `wrap` and `cause` are as in the
  spec (spec 8).

### Generics, closures, interfaces and attributes

- **Generics:** one body serves every type argument. Where the body depends
  on its type arguments, such as `new T()`, `json.decode(text, T)`, equality
  of `T` or a tag for `T` in a union, the walker passes a type descriptor
  as a hidden argument, which the checker marks on the call. The checker has already checked every use.
- **Closures** hold their captured values, copied on write like any value;
  class objects are shared, as on the server (spec 10.4).
- **Class interfaces** go through the method table; **function interfaces**
  are function values.
- **Attributes** are constant data in the program's reflection tables, and
  `std.reflect` works in full (spec 13.3).

### Panics

A panic stops the whole program, as on the server (spec 8.5).

- The interpreter stops every task, removes every event listener PPL added
  and every timer it set, and writes to the console:
  `panic: <message>` and `at <file>:<line>`, then the PPL stack, one frame a
  line, as `cart.ppl:42 in add_item`. The message and its text are those of
  `pplc`'s runtime.
- `window` gets a `ppl-panic` event with the message, the file and the line,
  so a page can show its own "something went wrong" box. `ppl.status`
  becomes `"panicked"`.
- **Stack overflow:** nested calls past the limit (3,000 by default; The
  interpreter above) panic with the runtime's message, `stack overflow: the
  calls are nested too deeply, or never end`, with no line, as on the
  server.
- **Default:** resource destructors do not run after a panic, as on the
  server.
- A panic in a program started by `ppl.run` stops only that program.

### DSL blocks

| Block | In the browser |
| --- | --- |
| `txt` | Works; it is built into the compiler |
| `html` | Works, all four modes; dom mode is how browser code builds pages (std.dom below) |
| `regex` | Works; patterns are checked while the page's program is checked |
| `shell` | Works; it only builds a quoted string, and running it gives `unsupported_error` |
| `sql` | Refused at the block: it needs the project's schema and generated files, which a browser does not have |
| `ui` | Refused at the block, for the same reason |
| `css` | Works, for `std.ui`; a page that is html has the browser's own CSS |
| A project's own plugin | Refused at the block |

- The `html`, `regex` and `shell` plugins are PPL programs. `ppl.js` holds
  them as checked trees and calls their `expand` inside the same
  interpreter, with the protocol's records and no JSON. Their answers are
  checked like any code, as `pplc` does (spec 14.8).
- **Default:** a refused block is a compile error with the message "the
  `sql` DSL is not available in the browser", the same form as `pplc`'s
  message for a plugin that is not registered.
- With a precompiled form later, `pplc` expands every block at build time,
  and any plugin works in browser code.

## Async and waiting

PPL has no `async`; a call that waits just waits (spec 11.9). Browser APIs
answer later, through Promises and events. The interpreter joins the two.

- **A wait:** when PPL code calls something that waits, such as
  `client.fetch`, `time.sleep`, a channel's `receive` or `wait t`, the native
  starts the browser's work and the task is put aside. The page stays
  responsive, other events are handled, and the task continues where it
  stopped when the browser answers (the generator form; The interpreter
  above). To the PPL code, the call returned
  a value as usual.
- **Tasks:** a start file is a task, an event handler's run is a task, and
  `spawn` makes a task. Only one runs at a time. A task switch happens only
  where a task waits.
- **Between waits:** an event handler can run while another task waits. So
  a class object can change across a `fetch`, as in JavaScript code with
  `await`. Values, records and collections cannot, because they are copied.
- **Event handlers** run at once, inside the browser's dispatch, until they
  end or first wait. Before the first wait, `e.prevent_default()` and calls
  that need a user's click, such as opening a window or the clipboard,
  work. After it, the browser has moved on: `prevent_default()` does
  nothing, and `ppl-debug.js` warns.
- **Calls from JavaScript into PPL** (callbacks given to `std.js`, functions
  in `ppl.exports` called with `call_sync`) run at once. If such a call
  would wait, it panics with "a call from JavaScript that expects an
  answer at once cannot wait"; the asynchronous form `ppl.exports.name(...)`
  gives a Promise and may wait.
- **Deadlines:** `time.within(limit, body)` works: waits inside `body` end
  with `time.cancelled` when the deadline passes (spec 19.5).

## Threads, locks and channels in the browser

The page has one thread. The rules of spec 11 are checked in full, and the
constructs run as follows.

| Construct | In the browser |
| --- | --- |
| `spawn f(…)`, `spawn { … }` | A new task on the same thread; it starts at the next task switch |
| `wait t` | Waits until the task ends and gives its result |
| `channel<T>` | A queue in the scheduler; `send` waits while full, `receive` while empty |
| `select` | Waits on several channels and a timeout, with the same rules, random choice included |
| `atomic<T>` | A plain value; its methods need nothing more on one thread |
| `shared`, `lock` | See below |
| `lock nowait`, `lock wait d` | `acquired`, `busy` or `timed_out`, by the same rules |

**Locks**. A
task may wait inside a `lock` block, for a channel or a `fetch`, and with
no-op locks another task could then enter the same lock and see the data
half changed, which the spec promises never happens. So a lock is a flag and
a queue. Taking a free lock sets the flag and costs almost nothing; only a
task that reaches a lock held by a waiting task waits for it. A program that
never waits inside a lock sees no difference from no-ops. `shared` itself
needs nothing more on one thread. A lock taken again by the same task
panics, as on the server (spec 11.4).

- A panic in any task stops the whole program (spec 11.3).
- **Default:** a start file may `wait` for as long as it likes; the page
  stays live meanwhile. This is how a long-running reader stays open:

  ```
  import std.http.websocket;

  websocket.socket feed = try websocket.connect("wss://shop.example/stock");
  thread<!void> reader = spawn read_stock(feed);   // feed is lent to the task
  try wait reader;                                 // the start file waits; the page goes on
  ```

## What fails in the browser

The rules, from the decisions:

- **A standard function whose result type holds `error`** gives
  `unsupported_error` when it cannot work in a browser. Code handles it with
  `try` or `if (x is)` as any error.
- **A standard function whose result cannot hold an error** panics with
  "`<module>.<function>` is not available in the browser" at the call, unless
  the table below gives it a browser meaning.
- **`extern c` in the program's own code, `unsafe` pointer operations and
  C-only types** (`cint`, `cstring`, `cpointer`, `csize`) panic at the call
  or the operation, with "not available in the browser" and the line. The
  program still checks; only reaching them stops it.
- `export c fn` compiles and is never called.

`unsupported_error` is a built-in error record with a field
`feature`, the qualified name of the function, and a message such as
`net.connect_tcp is not available in the browser`. The name follows
`index_error`, `key_error` and `overflow_error`.

**How it is done.** Every standard module stays PPL source. Its
`extern c` functions are bound to JavaScript natives by a table inside
`ppl.js`. A function whose native exists works; one without a native
follows the two rules above. A few functions get a browser body of their
own (overlays, below). So the status of every standard function follows
from one table, and nothing is decided case by case at run time.

**Overlays.** Some modules are written over sockets or files on the server
but have a natural browser form: the WebSocket client, `client.fetch`, the
standard streams. For those, `ppl.js` holds a browser version of the
module whose public declarations must match `pplc`'s exactly; the
declarations test (Keeping in step) compares them.

### The standard modules

"Works" means the same results as on the server. "Browser-backed" means it
works through a browser API, with the differences noted.

| Module | Status | Notes |
| --- | --- | --- |
| `std.math` | Works | JavaScript's `Math`; see the known difference under Floats |
| `std.random` | Browser-backed | Seeds and `random.token` from `crypto.getRandomValues`; `random.seeded` uses the runtime's splitmix64, so a seeded generator gives the same numbers as on the server |
| `std.time` | Browser-backed | `now()` from `Date.now()` with the browser's coarse precision (often 0.1 to 1 ms), `monotonic()` from `performance.now()`; zones from `Intl`, with the IANA names; `sleep` and deadlines wait without blocking the page |
| `std.json` | Works | A native scanner that keeps 64-bit integers exact (not `JSON.parse`, which rounds them), with the same errors and paths |
| `std.regex` | Works | The engine is PPL code and runs as it is, in linear time, with the same results; not the browser's `RegExp`, whose rules differ |
| `std.html` | Works | `html.dom` is the same class; std.dom mounts it into the page |
| `std.encoding`, `std.hash`, `std.path`, `std.shell`, `std.reflect` | Works | `std.hash` in JavaScript, so it works on `http:` pages too, where the browser's crypto digests do not |
| `std.collation` | Works | The same module and table as pplc's, not `Intl.Collator`, so the order is the same everywhere |
| `std.condition` | Works | The same module |
| `std.data` | Works | The same module |
| `std.format` | Works | The same module, not `Intl.NumberFormat`, so numbers look the same everywhere |
| `std.log` | Browser-backed | `debug`, `info`, `warning` and `err` go to `console.debug`, `info`, `warn` and `error`, one line each; `set_sink` panics |
| `std.io` | Partly | `io.stdout` goes to `console.log` and `io.stderr` to `console.error`, a line at a time; `io.stdin` is at its end; `memory_reader` works; `file.open` and `wait_any` give `unsupported_error` |
| `std.fs` | Later | Every function that can fail gives `unsupported_error`; `exists` gives `false`; later over the browser's private file system |
| `std.env` | Browser-backed, empty | `get` gives `null`, `require` gives `env.missing`, `all()` is empty, `set` gives `unsupported_error`, `os()` and `arch()` give `other` |
| `std.process` | Mostly unsupported | `args()` is the start file's address alone; `exit(code)` ends the program, as a panic does but with no message; `run`, `output`, `shell` and `start` give `unsupported_error`; `on_stop` runs its handlers when the page is hidden for good, and they may not wait |
| `std.http` | Partly | The records and readers work (`request`, `response`, `cookie`, `parse_head`, the CGI head reader); `listen`, `serve_cgi`, `listen_fastcgi` and `sessions` give `unsupported_error`; `http.publish` panics |
| `std.http.client` | Browser-backed | `client.fetch` runs over the browser's `fetch` (overlay, below) |
| `std.http.websocket` | Browser-backed client | `connect` and `socket` use the browser's `WebSocket` (overlay); the frame codec works; `wss://` works here |
| `std.http.fastcgi` | Partly | The record codec works; `request` gives `unsupported_error` |
| `std.sql` | Works, no driver | `sql.value`, rows and the interface work; there is no driver in the browser |
| `std.iter` | Works | |
| `std.sql.sqlite`, `std.net`, `std.shm`, `std.tls` | Unsupported | Every function that can fail gives `unsupported_error` |
| `std.test` | Node only | `ppl.js test` under Node runs `test` blocks, as `pplc test` does; a page does not |
| `std.dom`, `std.storage`, `std.js` | New, browser only | Below |

`std.ui` runs in the browser too: it draws on a canvas, and `<:ui>` and `<:css>`
blocks work as in a window. Early hints (spec 19.12) belong to the server, and the copy of
`std.http` inside `ppl.js` does not have them.

## New browser modules

Three modules are new and only make sense in a browser. They get a third
mark beside portable and C only, **browser only**. `pplc check
--target browser` checks browser code with them; importing one in a C
build is a compile error at the import, as importing a C-only module in a
PHP build is (spec 15.6). The modules must exist in `pplc` too, so the
server's tools can check browser code before it is deployed.

### std.dom

```
import std.dom;

?dom.element save = dom.find("#save");
if (save is dom.element) {
    save.on("click", fn(dom.event e) {
        e.prevent_default();
        discard cart.save();
    });
}

dom.element row = dom.create("li");
row.set_text("Pen × 2");
row.add_class("item");
row.attr("data-id", "7");
dom.element items = try dom.find_or_fail("#items");
items.append(row);
```

**Finding and making elements**

| Call | Result | Notes |
| --- | --- | --- |
| `dom.find(string selector)` | `?dom.element` | The first match in the document; `null` when there is none |
| `dom.find_or_fail(string selector)` | `!dom.element` | `dom.not_found` with the selector when there is none |
| `dom.find_all(string selector)` | `array<dom.element>` | In document order |
| `dom.by_id(string id)` | `?dom.element` |  |
| `dom.create(string tag)` | `dom.element` | A new element, not yet in the page |
| `dom.body()`, `dom.document_element()` | `dom.element` |  |
| `dom.is_selector(string s)` | `bool` | Whether the text is a selector the browser accepts |

- **Default:** a selector the browser does not accept panics, as a bad
  index into a string does; selectors are almost always written in the
  code. Text from users is checked with `is_selector` first.

**dom.element**, a class, compared by identity:

| Method | Result | Notes |
| --- | --- | --- |
| `text()`, `set_text(string)` | `string`, `void` | The text inside; setting it replaces what is inside |
| `value()`, `set_value(string)` | `string`, `void` | For `input`, `textarea` and `select` |
| `checked()`, `set_checked(bool)` | `bool`, `void` | For check boxes and radio buttons |
| `attr(string name, ?string value)`, `attr_of(string name)` | `void`, `?string` | The same names as `html.dom`; `null` removes it |
| `add_class`, `remove_class`, `toggle_class`, `has_class` | `void`, `void`, `bool`, `bool` |  |
| `style(string property, ?string value)` | `void` | One CSS property; `null` removes it |
| `append(dom.element\|string)`, `prepend(…)` | `void` | A string becomes text, never HTML |
| `set_html(html.dom content)` | `void` | Replaces what is inside with an html block's content, encoded as html blocks always are |
| `set_raw_html(string html)` | `void` | Replaces what is inside with HTML text as it is; for HTML from a trusted source only |
| `remove()` | `void` | Takes it out of the page |
| `parent()`, `children()` | `?dom.element`, `array<dom.element>` |  |
| `find(string)`, `find_all(string)`, `closest(string)` | `?dom.element`, `array<dom.element>`, `?dom.element` | Inside this element, or this one and its parents |
| `focus()`, `blur()`, `scroll_into_view()` | `void` |  |
| `tag()`, `id()` | `string` | The tag in lower case |
| `on(string type, fn(dom.event): void handler)` | `dom.listener` | Adds an event listener |
| `on_try(string type, fn(dom.event): !void handler)` | `dom.listener` | The same, for a handler that returns an error; an error is written to the console with its place |

- **Safe by type:** `append` and `set_text` take text as text, and HTML
  goes in through an html block (`set_html`), which encodes every value.
  `set_raw_html` exists and says what it does in its name.
- **Attributes keep the html block's rules:** `attr` on `href`, `src`,
  `action` and `formaction` writes `#` for an address whose scheme is not
  `http`, `https` or `mailto`, as html blocks do (spec 14.17). An attribute
  whose name starts with `on` panics, because event handlers are added with
  `on`. `set_raw_html` is the one way around both.
- **Default:** with Trusted Types required by the page's CSP, `set_raw_html`
  passes through a policy named `ppl`, which the page must allow.

**Events**

```
dom.element q = try dom.find_or_fail("#q");
dom.listener l = q.on("input", fn(dom.event e) {
    ?dom.element field = e.target();
    if (field is dom.element) { search.update(field.value()); }
});
…
l.remove();
```

- `dom.event` is a class with `type()`, `target(): ?dom.element`,
  `prevent_default()`, `stop_propagation()`, and accessors that give
  `null` when the event has no such part: `key(): ?string`, `x(): ?float`,
  `y(): ?float`, `button(): ?int`, `ctrl(): bool`, `shift(): bool`,
  `alt(): bool`, `meta(): bool`.
- **How a closure becomes a listener:** `on` wraps the PPL function value in
  one JavaScript function and registers it with `addEventListener`. When the
  event comes, the wrapper starts a task that calls the function value with
  a `dom.event`, at once (Async above). The closure captures as any closure
  does: values are copied, class objects shared (spec 10.4).
- `dom.listener` is a class with `remove()`. **Default:** listeners stay
  until removed, the element is gone and collected, or the program panics.
- **Resources in handlers:** a closure cannot hold a resource except by
  `move`, which makes it a resource (spec 9.6). A handler reaches a resource
  through a class that refers to it (spec 9.2), or through a task that owns
  it and is fed by a channel.
- **Page events:** `dom.on_window(type, handler)` and
  `dom.on_document(type, handler)` for `resize`, `keydown`, `visibilitychange`
  and the rest.

**html blocks in the page**

An html block in dom mode gives an object whose class the compiler writes
(spec 14.17). In the browser it becomes live:

```
auto list = <:html
<p prop=!products>no products</p>
<ul><li prop=*products><span>{name}</span> <b>{price}</b></li></ul>
:>;

dom.element shop = try dom.find_or_fail("#shop");
dom.view v = dom.mount(list, shop);
foreach (products as p) {
    auto item = list.products.add();
    item.name = p.name;
    item.price = p.price.to_string();
}                                  // the page shows the items when this turn ends
```

- `dom.mount(html.dom content, dom.element into): dom.view` renders the
  object into the element and keeps the two linked. `v.remove()` takes it
  out again.
- A mounted object refreshes the page by itself. The
  interpreter marks it changed whenever one of its members or its props'
  members is written, or a method such as `set`, `add` or `clear` is
  called, and patches the page once, when the current task ends or waits.
  Only text, attributes and the copies of `*` and `?` props that changed are
  touched. `v.refresh()` forces it at once.
- The `js` and `js:ce` modes give a string of JavaScript as on the server.
  They are for pages that a server writes; browser code uses dom mode.

**Timers and frames**

| Call | Result | Notes |
| --- | --- | --- |
| `time.sleep(duration)` | `void` | Waits without blocking the page (std.time) |
| `dom.after(duration, fn(): void)` | `dom.timer` | Runs once, as a task |
| `dom.every(duration, fn(): void)` | `dom.timer` | Runs again and again until cancelled |
| `dom.next_frame()` | `duration` | Waits for the next animation frame and gives its time |

`dom.timer` has `cancel()`. **Default:** a handler of a timer that is still
running when its next turn comes is not started twice; that turn is
skipped.

**The page and its address**

- `dom.title()`, `dom.set_title(string)`.
- `dom.location(): string`, the page's address; `dom.go(string address)`,
  which leaves the page; `dom.push_state(string address)` and
  `dom.on_window("popstate", …)` for addresses inside one page.
- `dom.alert(string)`, `dom.confirm(string): bool`: they block the page, as
  in JavaScript, and are meant for quick tools.

### std.storage

| Call | Result | Notes |
| --- | --- | --- |
| `storage.local.get(string key)`, `storage.session.get(…)` | `?string` |  |
| `set(string key, string value)` | `!void` | `storage.full` when the browser's quota is reached |
| `remove(string key)`, `keys()`, `clear()` | `void`, `array<string>`, `void` |  |
| `get_json<T>(string key, type<T> target)` | `!?T` | Read and decoded as `json.decode` does |
| `set_json<T>(string key, T value)` | `!void` | Encoded as `json.encode` does |

- **Default:** a browser that refuses storage, as some private windows do,
  gives `unsupported_error` from `set` and `null` from `get`.
- Later: IndexedDB for larger data.

### client.fetch and the WebSocket client

The standard library has `client.fetch` in `std.http.client` (ocak.md, The
client). The browser keeps its API and its result type:

```
import std.http;
import std.http.client;
import std.json;

client.reply r = try client.fetch("/api/cart", method: http.method.post,
                                  headers: ["content-type" => "application/json"],
                                  body: (try json.encode(c)).bytes(), timeout: 10s);
cart_view v = try r.json(cart_view);
```

- It runs over the browser's `fetch`, so the browser's rules hold: same
  origin, or a server that allows the page through CORS; the page's
  cookies go with same-origin calls.
- **Errors:** a network failure or a call that CORS refuses is
  `client.fetch_failed` (the browser does not say which), a call past
  `timeout` is `net.timed_out`, the deadline of `time.within` is
  `time.cancelled`. **Default:** a status that is not from 200 to 299 is
  still a reply, as on the server; code reads `r.status`.
- Headers that the browser forbids a page to set, such as `cookie` or
  `host`, give `client.refused_header` with the name, instead of being
  dropped without a word.
- **The WebSocket client:** `websocket.connect(url)` gives a `socket`
  resource with `send`, `send_bytes` and `receive`, as on the server.
  `receive` waits for the next message; `null` means the server closed.
  The browser does not let a page add headers to the handshake, so
  `connect` with `headers` gives `unsupported_error`. Closing the resource
  closes the socket.

### std.js: calling JavaScript

PPL code calls JavaScript through one dynamic value class, in the way
`json.value` walks a JSON document (spec 19.6):

```
import std.js;

js.value chart_class = js.global("Chart");
js.value chart = try chart_class.create([try js.from("#sales"), try js.from(config)]);
try chart.call("update", []);

js.value answer = try js.global("navigator").get("clipboard").call("readText", []);
string text = try (try answer.wait()).as_string();   // wait settles a Promise
```

| Call | Result | Notes |
| --- | --- | --- |
| `js.global(string name)` | `js.value` | A property of `globalThis`; `undefined` kind when missing |
| `js.from<T>(T value)` | `!js.value` | PPL to JavaScript, as `json.encode` maps types. A `dom.element` is not taken yet; a library is given a selector instead |
| `js.from_string(string s)`, `js.from_bytes(bytes b)` | `js.value` | A JavaScript string; a `Uint8Array` |
| `js.callback(fn(array<js.value>): js.value f)` | `js.value` | A JavaScript function that calls `f` (it may not wait) |
| `v.get(string name)`, `v.at(int i)` | `js.value` | Property or item; a missing one has kind `undefined` |
| `v.set(string name, js.value x)` | `!void` |  |
| `v.call(string method, array<js.value> args)`, `v.invoke(args)`, `v.create(args)` | `!js.value` | `create` is JavaScript's `new`, since `construct` is a PPL keyword. A thrown exception is `js.thrown` with its message and name (`error` is a keyword too) |
| `v.wait()` | `!js.value` | Waits for a Promise; a rejected one is `js.thrown` |
| `v.as_string()`, `as_float()`, `as_int()`, `as_bool()` | `!T` | `js.type_mismatch` when the kind is wrong |
| `v.decode<T>(type<T> target)` | `!T` | As `json.decode` reads a document |
| `v.kind()` | `js.kind` | `undefined`, `nothing` (JavaScript's `null`), `boolean`, `number`, `bigint`, `string`, `object`, `function` |

- A `js.value` is a class that holds a JavaScript value; the garbage
  collector frees both.
- Typed wrappers are written in PPL over it, as a class with methods.
  Later, an `extern js` block could declare JavaScript functions with PPL
  types; that is a language addition for `pplc` too, so it waits until
  wrappers prove tedious.

### JavaScript calls PPL

```
import std.js;

@js.expose(name: "cartTotal")
fn total(array<cart_line> lines): float { … }
```

```
const t = await ppl.exports.cartTotal([{sku: "pen", count: 2}]);
const now = ppl.exports.cartTotal.call_sync(lines);
```

- `js.expose` is an attribute record (spec 4.8) in `std.js`, so this needs
  no new syntax. (`export` would read better, but it is a keyword.) At start, `ppl.js` lists the top-level functions that carry
  it through reflection and puts them in `ppl.exports`.
- Arguments are read from JavaScript values as `json.decode` reads a
  document, and the result is written as `js.from` writes it. Wrong
  arguments reject the Promise with a message that names the place, as
  `json.decode` does.
- Each exported function is called as a new task. `ppl.exports.name(...)`
  gives a Promise; `call_sync` gives the result at once and throws if the
  function waits or returns an error.
- **Default:** a function whose parameters or result `json.decode` cannot
  read, such as a class without a usable constructor or a resource, is a
  compile error at the attribute.

## Coupling with ocak

None of this is built. It assumes that the site is a PPL project that ocak builds (ocak.md).

### Project layout

```
shop/
    project.ini
    server/          controllers, pages, code that only the server runs
    client/          start files and modules for the browser
    shared/          modules both sides import: records, checks, html blocks
    public/          static files
    generated/client/   typed stubs written by pplc
```

- `server/` may import `shared/`; `client/` may import `shared/` and
  `generated/client/`; `shared/` imports neither and no module that is C
  only or browser only. `pplc check` enforces these lines, so a server
  secret cannot be imported into browser code by mistake.
- **Default:** a project with a `client/` folder checks it with `--target
  browser` as part of every build.
- Everything under `client/`, `shared/` and `generated/client/` is public:
  anyone can read it. The documentation says so in its first lines.

### ocak serves the browser side

- **At deploy:** the builder checks `client/` with the same `pplc`, then
  copies `client/`, `shared/` and `generated/client/` into the static root
  under `/_ppl/`, with `content-type: text/x-ppl; charset=utf-8`. A browser
  module that does not check fails the deploy, so visitors never see a
  compile error.
- **ppl.js itself:** ocak serves `/_ppl/ppl.js` and `/_ppl/ppl-debug.js` from
  its own install, the version that matches its `pplc`. The page's code was
  checked by that `pplc`, so the browser runs the same language version.
- **Bundles:** the builder writes one bundle for each start file in
  `client/`, named by the hash of its content (`/_ppl/b/cart.3f9a.pplbundle`)
  and served with `cache-control: immutable`. A page of `kind = pages` or a
  controller writes the bundle's address into its `<script>` tag through a
  function the builder writes, `ppl_bundle("client/cart.ppl")`.
- **Later:** the bundle holds the checked tree (`.pplb`), and the page loads a
  `ppl.js` without the checker.

### Typed calls to controllers

Today a controller method returns `http.response`, so the type of what it
sends is not known to the compiler. So a
method says what it sends with an attribute, `@http.sends(of:
"shared.shop.item")`, and keeps returning `http.response` or
`!http.response`, so it can still set headers and any status. The stub
decodes the reply into that type. The compiler cannot check that the
method sends what the attribute names, so a mismatch shows in the browser
as `json.type_mismatch`. The type is written as text because PPL has no
generic attribute records yet.

```
// server/products.ppl
resource product implements http.controller {
    const string route = '/products/{id}';
    @http.sends(of: "shared.shop.item")
    fn get(int id): !http.response { … }
    fn put(int id, shared.shop.item sent): !http.response { … }
    destruct {}
}
```

`pplc` then writes a stub module for the browser, `generated/client/`, with
one function for each method:

```
// browser code
import generated.client.product;

shared.shop.item it = try product.get(id: 7);     // GET /products/7
try product.put(id: 7, sent: it);                 // PUT /products/7 with JSON
```

- A stub sends the route's parts in the path and the other parameters as
  the server reads them (query string for GET, JSON for the rest), and
  decodes the answer into the declared type. The parameters and the result
  must be types declared in `shared/`, which the compiler checks.
- **Errors:** a status that is not 2xx is `client.status_error` with the
  `status` and the body's text; a body that does not fit the type is
  `json.type_mismatch` with the path.
- Methods that return `http.response` get a stub that gives the
  `client.reply` as it came.

### A typed WebSocket client for wscontroller

For each `wscontroller`, `pplc` writes a stub that connects to its route
with the route's parts and the query parameters that `on_open` takes:

```
import generated.client.chat;

chat.socket s = try chat.connect(room: "lobby", name: "ayşe");   // wss://…/chat/lobby?name=…
try s.send("merhaba");
?http.ws_message m = try s.receive();
```

- `chat.socket` is a resource over the browser's WebSocket, with `send`,
  `send_bytes`, `receive` and `close`. Messages are text or bytes, as on
  the server; a site that sends JSON decodes it with `json.decode`.
- **Later:** `send_json` and `receive_json<T>` on stubs, when the
  `wscontroller` says the type of its messages.

### Server-rendered html blocks

A block in dom mode can be written to HTML on the server and taken over in
the browser, so the first view comes with the page and the browser code
changes it later.

```
// shared/cards.ppl
fn product_card(): cards_product_card_block {          // the compiler's name for a returned block
    return <:html <div class=card prop=card><h3>{name}</h3><b>{price}</b></div> :>;
}

// server: the page holds the card's HTML, with marks
auto c = cards.product_card();
c.card.name = p.name;
echo c.to_marked_string();

// browser: the same object, bound to the elements that are already there
auto c = cards.product_card();
dom.element at = try dom.find_or_fail("#card-7");
dom.view v = try dom.adopt(c, at);
c.card.price = "12.50";            // the page changes; nothing is drawn twice
```

- **Proposal for `std.html`:** `to_marked_string()` writes what
  `to_string()` writes, plus a `data-ppl` attribute on each prop's element
  and a comment around each `{name}` value, so the browser can find them.
- `dom.adopt(content, element): !dom.view` binds the object to the existing
  elements. When the elements do not have the marks the object expects, it
  gives `dom.not_matching` with the first place that differs; the server
  and the browser use the same block, so this only happens when they are
  from different builds.

### Checks on both sides

A record and its checks in `shared/` run in both places: the form checks a
value in the browser before sending, and the controller checks it again,
with the same code and the same messages. This needs nothing new, only the
layout above.

## ppl-debug.js

`ppl-debug.js` is for development. A page loads it before `DOMContentLoaded`:

```
<script src="/_ppl/ppl-debug.js"></script>
<script src="/_ppl/ppl.js"></script>
```

**What it adds**

- **Stack traces with source.** A panic, an error that reaches the top of a
  start file and an error from an `on_try` handler show the PPL stack with
  each frame's file, line and column and the source line, and the chain of
  `wrap` causes (spec 8.4). Without `ppl-debug.js`, a panic still shows its
  message, its place and the frames, one short line each.
- **Values in the console.** It registers developer-tools formatters, so a
  PPL value logged to the console shows as PPL: `user_patch { email:
  undefined, name: "Ali" }`, maps with their keys, unions with their member.
  Chrome and Firefox show them once "custom formatters" is turned on in
  their settings. `$ppl.show(value)` gives the same text in any browser.
- **Breakpoints:** `$ppl.break("client/cart.ppl", 42)` in the console, or a
  page address with `#ppl-break=client/cart.ppl:42`. When a task reaches the
  line, the interpreter calls a function of `ppl-debug.js` that holds a
  `debugger;` statement, so the developer tools stop there. In the console,
  `$ppl.frame()` shows the PPL frame with its locals by name, and
  `$ppl.stack()` the stack.
- **Stepping:** while stopped, `$ppl.next()`, `$ppl.step()` or `$ppl.out()`
  sets how far to go, and the tools' Resume button goes on to the next PPL
  line, into a call, or out of it. The tools' own step buttons step through
  the interpreter's JavaScript, which is not what a PPL developer wants.
- **Load warnings:** `pplc`'s warnings; every call in the program that can
  only give `unsupported_error` or panic in a browser, with its line, so a
  developer sees them before running into them; a `prevent_default()` after
  a wait; an event handler that ran longer than 200 ms; a lock that a task
  waited for.
- **Echo with places:** each console line from `echo` or `std.log` starts
  with the file and line that wrote it.

**What it costs**

- 20 to 40 KB with brotli (est.).
- With it, `ppl.js` keeps a column table and the names of locals for every
  function, and the walker checks for a breakpoint at each statement that
  starts a new line, which is likely 10 to 30% slower (est.).
- Without it, `ppl.js` pays nothing but one test of a flag when a program
  starts.

**Later:** compiling PPL to JavaScript with source maps, as a development
mode, so the developer tools show `.ppl` files and their own breakpoints and
step buttons work on PPL lines. It needs `eval`, which a strict CSP forbids,
and it would be a second way of running PPL to keep in step.

## Security

- **Same origin by default.** A PPL script has the same power over the page
  as a JavaScript file. `ppl.js` fetches `src` addresses and modules from
  the page's own origin only. **Default:** another origin is allowed only
  when the `ppl.js` tag lists it, as in `data-ppl-origins="https://cdn.example"`,
  and its server answers with CORS headers.
- **CSP without `unsafe-eval`:** `ppl.js` never turns text into JavaScript,
  so `script-src 'self'` is enough, with no `unsafe-eval`.
- **Nonces:** a browser does not apply CSP to a script type it does not run,
  so an attacker who can inject `<script type="text/ppl">` into a page could
  get around a nonce policy through `ppl.js`. So when the `ppl.js` tag
  carries a nonce, `ppl.js` runs only PPL scripts that carry the same nonce,
  inline or `src`, and refuses others with a console error. A page without
  a nonce on `ppl.js` has no nonce policy, and an injected `<script>` would
  run there anyway.
- **Integrity:** `integrity` on a PPL script tag is checked; on the `ppl.js`
  tag the browser checks it itself.
- **No HTML from text by accident:** std.dom takes text as text, html blocks
  encode every value, addresses keep the html block's scheme rule, and
  attributes named `on…` are refused (std.dom above).
- **JavaScript values:** `std.js` reads properties with `Object.hasOwn`
  where it decodes, and builds objects without a prototype where it writes
  maps, so keys such as `__proto__` stay plain keys.
- **Errors stay in the page:** messages, files and lines of the visitor's
  browser go to the visitor's console only; `ppl.js` sends nothing anywhere.
- **Visible source:** browser code is public by nature, which the project
  layout says plainly. Keys and secrets stay in `server/`.
