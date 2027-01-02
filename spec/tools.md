# PPL: tools

The compiler, the project file, tests, the language server and C. The project file and the rules for C are frozen with 1.0; options, messages, the C that is made and speed carry no promise.

### 15.4 Command line

```
pplc -c main.ppl project_directory
pplc -c main.ppl project.ini
pplc run main.ppl
```

| Command or option | Meaning |
| --- | --- |
| `pplc -c <start file> <project dir or project.ini>` | Compile a project |
| `pplc run <file> [args]` | Compile and run like a script; runs nothing if compilation fails. DSL options stand before the file |
| `pplc check <file, project dir or project.ini>` | Parse and type-check only, and make nothing; takes the options of section 15.11 and `--memory-report` (section 15.5) |
| `-dsl:<name> <path>` | Register a DSL plugin (section 14.4) |
| `pplc plugins [<project dir or project.ini>]` | List the DSL plugins that a project names and the installed ones, without running them (section 14.4) |
| `pplc trust [<project dir or project.ini>]` | Show the plugins that a project names and ask whether to trust them; `--yes`, `--always`, `--forget` (section 14.11) |
| `--trusted-only` | Run the plugins that a project names only when the user trusts them (section 14.11) |
| `pplc --version` | The version, and the build number that installed plugins are compared with (section 14.4) |
| `--dsl-set <name>.<key>=<value>` | Set or override a plugin setting (section 14.4) |
| `--verbose` | Show what plugins write to their standard error (section 14.7) |
| `pplc build <start file>` | Compile a start file and the modules it imports |
| `--lib=static`, `--lib=shared`, `--lib=static,shared` | Make a C library of the `export c fn` functions instead of a program (section 15.6) |
| `-static` | Make a program with all of its libraries in it (below) |
| `--target=windows` | Make a program for Windows, an `.exe` (below); a `pplc` on Windows always does |
| `pplc --generate <project dir or project.ini>` | Run only the plugins' file generation (section 14.12) |
| `--generate:<dsl>:<parameter>` | Pick how a plugin generates, as in `--generate:sql:from-source` (section 14.12) |
| `--memory=<name>` | Choose the memory manager: `rc`, `tiered` or `check` (section 12.7) |
| `--profile` | The program writes where its time and memory went when it ends (section 15.12) |
| `pplc profile <file>` | Read such a profile; `--top <n>`, `--json`, `--folded` (section 15.12) |
| `--restricted`, `--no-threads`, `--reflect-allow <namespace>` | Build code that someone else uploaded (section 15.11); also for `pplc check` |
| `--site` | Build a project of `kind = site` or `kind = pages` as a site library, a shared library with the entry points of section 19.12; also for code built with `--restricted` |
| `pplc prepare [<dir>]` | Compile the standard library once for all programs (section 15.9) |
| `pplc new [console\|desktop\|web\|library] <dir>`, `pplc init` | Make a new project of a kind, `console` without one, or a `project.ini` in the current folder. The new project can be built as it is: a program that prints a line, a window with a `<:ui` block, a site of controllers for ocak (`kind = site`) with a page and a `public/` folder, or a library (section 15.13) with a module and its test. A folder with something in it stays as it is, and that is an error; both write `language` with the newest edition (section 1.4) |
| `pplc pot [<project dir or project.ini>]` | Write the list of the project's texts for translators, `po/<name>.pot`, without building (section 19.26) |
| `pplc fix --edition <year>` | Rewrite a project for another edition and change its `language` (section 1.4) |
| `pplc test` | Run `test` blocks |
| `pplc doc [<word>…]` | Say what there is in the library and in the types of the language: all modules, or what fits all of the words, also under the names of other languages, as `rand` or `explode`. `--json [<project dir>]` gives all of it, with the project, to an editor, and `--source <module>` the text of a module. The description of a declaration is the comment above it, `///` or `//` |
| `pplc fmt` | Format source files |
| `pplc lsp` | Start the language server |

These further options and names: `-o <output>`, `-j <n>` for how many programs the compiler runs at the same time, for the C compiler, `pplc test` and `pplc fmt` (as many as there are CPU cores unless set), `--release` and `--debug`, `--no-cache` to compile every C file again (section 15.9), `--cc <compiler>` for the C compiler, `--emit-c <dir>` to keep the generated C, `--cycle-pass <size>`, `--dsl-time <s>`, and `--memory-report`.

- **Progress:** while it builds, the compiler shows on one line of the terminal what it is doing (reading files, checking, generating C, compiling C with a bar and how many files of how many are done, linking), and takes the line away before it prints anything else and when it ends. Only when standard error is a terminal and `TERM` is not `dumb` and `CI` is not set, so pipes, files, tests and CI logs get nothing; `PPLC_PROGRESS=0` turns it off and `PPLC_PROGRESS=1` turns it on anywhere.

- **Static programs:** with `-static`, for `pplc build` and `pplc -c`, the program holds the C library and every library that its `extern c` blocks name, so it needs no shared library and runs on another Linux of the same kind of processor, also in an empty container.
  - **What it needs:** the static form of each library, its `.a` file. OpenSSL and SQLite come with one in the packages for development of Debian and Ubuntu. A library that is named by a path to a `.so` is an error.
  - **Only programs:** with `--lib` and `--site` it is an error; `--lib=static` makes a static library. macOS has no static programs, so it is an error there.
  - **Windows of std.ui** need SDL3, which is opened while the program runs otherwise. For a static program `sh tools/linux_sdl.sh` of pplc's sources makes one once that goes into it, with what it needs of X11, and puts it beside pplc (`libexec/pplc/linux/libSDL3.a`); without it `-static` is an error that says so. With `screen = terminal` it is not needed.
    - The windows are those of X11, which desktops with Wayland show too. The program is about 11 MB, with its fonts.
    - It does not ask the desktop for a file dialog: zenity shows it where that is installed, else the program's own.
    - Letters beyond those of Western Europe need X11's files for languages (`/usr/share/X11/locale`), which each system with X11 programs has, but an empty container has not.
    - What a program opens itself while it runs, as pide does with the sites it builds, still needs the same glibc on the computer. The linker's warning says so.
  - **Host names** are read from `/etc/hosts` and asked of name servers. With glibc, other sources of `/etc/nsswitch.conf`, such as LDAP, are read only where the same glibc is installed. With `--cc musl-gcc`, or on a system with musl, the program is smaller and has no such case, but the libraries that it uses must be made for musl too.
  - **What stays outside:** time zones come from `/usr/share/zoneinfo`, and the certificates for TLS from the system: where OpenSSL looks, or else where Debian, Fedora, SUSE and Alpine have them, or in `SSL_CERT_FILE`.
  - The linker's warnings that a static program needs shared libraries are left out for host names, SQLite and OpenSSL, and shown for everything else.

- **Programs for Windows:** `--target=windows`, for `pplc build` and `pplc -c`, makes an `.exe` for 64-bit Windows 10 and later, on whatever system `pplc` runs. The program needs no other file: all but the system's own libraries is in it.
  - **What it needs:** the C compiler mingw-w64, as the package `gcc-mingw-w64-x86-64` of Debian and Ubuntu, or one that `--cc` names. Microsoft's own compiler is not supported. SQLite is a library that mingw-w64 does not have: `tools/windows_sqlite.sh` of `pplc`'s sources downloads SQLite's source, makes it and puts it into `<prefix>/libexec/pplc/windows`, where `pplc` finds it, as in `~/.local/libexec/pplc/windows`; a program that needs it where it is missing is an error that says so. SDL3, for the windows of std.ui, is made the same way by `tools/windows_sdl.sh`, from SDL3's sources.
  - **What is not there** is a compile error where a program uses it; `platforms.md` has the list.
  - **What is the same:** paths with `/` and in UTF-8, also those longer than 260 characters; a file can be renamed and removed while it is open; a program has a stack of 8 MB for each thread, and one that is used up ends it with the same message; a console shows and takes all of Unicode.
  - **What is not:** `spawn` starts a thread of the system, as there are no light threads. Permissions, owners and `umask` mean nothing: a file is one that can be written or not. Names cannot end with a blank or a dot, and the folder that the program stands in cannot be removed. `notify` compares files (section 19.4). Sockets and TLS differ in the points of section 19.11.
  - **Programs with windows** have SDL3 in them, 1.2 MB, so they too are one file. One with `screen = desktop`, the default, opens no console window; what it writes goes to the console that it was started from, if any. One with `screen = both` lets go of a console that was opened for it alone when it shows windows. Sizes and the mouse are in CSS pixels, by the scale that Windows has for the screen. While the user drags the edge of a window, the window shows its last picture, and is laid out anew when the button is up.
  - **In a console,** `std.terminal` needs the one of Windows 10 or later, or Windows Terminal, and no `TERM`. Keys and the mouse are read from Windows itself, so Ctrl+Shift+A and Ctrl+A are two keys. `stop` does nothing, as no program of Windows goes on after a stop. `copy` uses the clipboard of Windows.
  - **In the library:** a module of `std` can have a form of its own for Windows, with the same public names, in a file beside it that ends in `_windows.ppl`, as `std.tls` has.
  - **In a program:** a module of a program can have such a form too. Beside `client/sys.ppl`, the file `client/sys_windows.ppl` is the module `client.sys` in a build for Windows, and no module at all in any other build; it declares what the other file declares for the rest of the program. A file that ends in `_windows.ppl` with no such file beside it is a module like any other. It is for what differs by nature, such as the C libraries that a module names; code that differs in a few lines asks `env.os()`.
  - The program gets the ending `.exe` when its name has none.
- **`pplc` on Windows** is the same compiler, with the same commands.
  - **The installer,** `ppl-<version>-windows-x86_64-setup.exe`, is one file. It puts `pplc`, its plugins and the designers, pide, mdview, `ppl-sqlite`, `ppl-mysql`, `ppl-pgsql`, `ppl-tester`, the libraries for programs with windows and SQLite, the examples and the book into `%LOCALAPPDATA%\Programs\PPL`, or the folder that the user names, for this user alone and without an administrator; adds its `bin` to the user's `PATH`, unless told not to; puts pide, mdview and the book into the Start menu; and makes a first program as a test. With `--quiet [<folder>] [--no-path]` it does so without a window. `uninstall.exe` in the folder, which the list of installed apps starts, removes what the installer put there and leaves anything else. The same files are in a `.zip` of that name, for those who install nothing. `sh tools/packages/make.sh <folder> windows` makes both, on Linux.
  - **The C compiler:** when there is no mingw-w64 for 64 bits on the `PATH`, the installer downloads w64devkit 2.4.0, 39 MB, into the folder `mingw64` beside `bin`, where it takes 420 MB. Its size and SHA-256 are written in the installer, which runs no other. `pplc` takes what `--cc` names, else the one in `mingw64`, else `x86_64-w64-mingw32-gcc`, `gcc` or `clang` on the `PATH`, the last ones only if they make programs for 64-bit Windows with mingw-w64.
  - **Paths** in arguments and in `project.ini` may have `\` or `/`; messages and `--json` have `/`. The cache is in `%LOCALAPPDATA%\pplc\cache`, the answers of `pplc trust` where section 14.11 says, under the user's folder. Plugins and tools end in `.exe`, which `[dsl]` and `-dsl:` may leave out.

### 15.5 project.ini

`project.ini` names the project, its start file, its dependencies and its DSL plugins.

```
[project]
name = shop
version = 0.1.0
language = 2027
start = main.ppl

[dependencies]
mail = ../mail

[dsl]
sql = tools/sqltranspiler

[sql]
dialect = mysql
db = sql

[build]
memory = tiered
embed_max = 256mb
```

- `language` under `[project]` names the project's edition (section 1.4). An edition this compiler does not know, or a value that is not one, is a compile error that names the editions it knows. A project without the key is built as the newest edition the compiler knows, with a warning that suggests the line, so projects from before editions keep building.
- `embed_max` under `[build]` caps the total size of the files embedded with `@embed` (section 13.1). It is a number of bytes, or a number with `kb`, `mb` or `gb` right after it, in units of 1024, as in `256mb`. No cap when it is left out; a host such as Ocak may set one for the sites it builds.
- `kind` under `[project]` is `site` (a site of controllers), `pages` (a site of pages), `library` (section 15.13) or `program`, the default. A library has no `start` and is not built on its own. A site has no `start` and is built with `--site` (section 19.12).
- **Translations** need no setting: a project whose texts are to be translated has a folder `po` beside its `project.ini`, and its `name` is that of the `.pot` file in there (section 19.26).
- `screen` under `[project]` says where a program of std.ui shows itself: `desktop`, in windows, which is the default; `terminal`; or `both` (section 19.15, In a terminal).
- The section and key names above, the folder `generated/` for plugin files (section 14.12), and that command-line options override `[build]` settings and plugin settings.
- `--memory-report` lists the objects that are counted: for each `new`, its tier (section 12.2), the line that keeps it out of tiers 1 to 3, and a way to avoid that. Those that also need the cycle check come first. Only the first reason found is shown, so another may appear once that one is gone.
- `--memory-report=all` also lists the objects on the stack, those in an arena, with the objects that share it, and those freed at a known point.
- `--memory-report=json`, or `all,json`, writes the report as JSON for other tools: one line on standard output. With `pplc check` it comes without a build, for a file or a project; when the program has errors there is none, and the exit code is 1.
  - `reasons`: the lines that make the compiler count objects, in the order of the text. Each has `file`, `line` and `column` as messages have them, from 1; `std`, whether the file is one of the standard library; `reason` and `avoid`, the words of the text, `avoid` empty when there is no advice; `cycles`, whether an object also needs the cycle check; and `objects`. A reason that has no place has no `file`, `line`, `column` and `std`.
  - `objects`: each `new` whose objects are counted for that reason, with `file`, `line`, `column`, `std`, its `class` and its `tier`, `counted` or `cycles`.
  - `totals`: how many `new`s there are, as `all`, and in each tier: `stack`, `arena`, `point`, `counted` and `cycles`.
  - `others`, with `all`: the `new`s that are not counted, as in `objects`; one in an arena has the places that share it in `together`.
  - Later versions may add names, which a tool leaves aside.
- An object that a DSL block makes is at the place in the block that its plugin gives.
- The report is advice, never an error or a warning, and it does not change the program. It says where counting happens, not how often a line runs, and it says so itself. Strings, arrays, maps and sets come into it when the compiler gives them tiers.

### 15.6 Backends and C interop

The compiler emits readable C, one `.c` and `.h` pair per module, through a typed middle layer so an LLVM backend can replace the C step later without touching the front end. `#line` directives point C debuggers and sanitizers back at the PPL source.

| Construct | Generated C |
| --- | --- |
| Union types (`!int`, `??string`) | A struct with a small type tag and a C `union`; `?T` of a class or an interface is the pointer alone, `NULL` for `null` |
| Records | Plain structs, passed by value, or by pointer when large and only read (section 9.1). In a field of an object one of more than 256 bytes is a pointer to a counted block, copied when it is written to while another field has it too; not when it can hold an object, a function or a resource, or is an error |
| Classes | Heap structs with a header for counting and a method table |
| Generics | One copy per concrete type (`cache__string__int`) |
| Strings | Pointer, length and shared buffer |
| Names | `package__module__name`, so modules never clash |

Calling C:

```
extern c library "sqlite3" header "sqlite3.h" {
    fn sqlite3_open(readonly cstring path, out cpointer db): cint;
    fn sqlite3_close(mutates cpointer db): cint;
    noresource fn sqlite3_libversion(): cstring;
}
```

- C-only types (`cint`, `cstring`, `cpointer`, `csize`) are allowed only in `extern c` blocks and in modules marked `unsafe`, so ordinary code never sees raw pointers.
- Declaring a C function's behavior is the developer's job, and a C call without declared effects is a compile error. Every pointer parameter carries one of `readonly`, `mutates`, `out` or `keeps` (C keeps the pointer after the call); a C function is assumed to touch resources unless marked `noresource`.
- C declarations are trusted, unchecked facts.
- **C files of std modules:** a standard library module may name its own `.c` file and headers, as std.ui.platform names `ui_sys.c` (section 19.15). The compiler carries them, as it carries the module's PPL source, and writes those of the module's folder of `lib/std` into the build folder, which is also where their headers are looked for. With `PPL_LIB_DIR`, which is for working on the compiler, they are read from that folder's `std/` instead.
- A C handle is wrapped in a resource whose `destruct` calls the C close function; that is how files, sockets and database handles become safe.
- A function interface value that captures nothing can be passed to C as a function pointer.
- `export c fn` makes a function callable from C, so PPL can also produce C libraries:

```
pplc build geo.ppl --lib=static            // libgeo.a and libgeo.h
pplc build geo.ppl --lib=shared            // libgeo.so and libgeo.h
pplc -c main.ppl geo --lib=static,shared   // both, with one header
```

- **C libraries:** `--lib` works with `pplc build` and `pplc -c`, and needs at least one `export c fn`. The header declares the exported functions. A library has no `main`: the start file's top-level statements run once, at the first call from C. A program that uses the library links with `-pthread -lm`, and with the libraries that its `extern c` blocks name when it is static.
- **Only exports are seen:** a library shows C the names of its `export c fn` functions and no other name of the compiled PPL code, so several PPL libraries, static or shared, can be used in one program. Each has its own memory and static variables.
- **Allocator:** the header also declares `<name>_set_allocator`, with which a C program gives the library its own functions for allocating, resizing and freeing memory, each called with a pointer of the program's choice. It must be called before any other function of the library; after that, or with only some of the functions, it changes nothing and returns `false`. Without it, the library uses `malloc`.
- **Panics:** the header also declares `bool <name>_set_panic_hook(void (*hook)(const char *message, const char *trace, void *ctx), void *ctx)` and `bool <name>_panicked(void)`. With a hook set, before any other call, a panic in a call from C ends only that call: the hook gets the message and where it happened, on the calling thread, and the C function returns the zero value of its type (0, `false` or `NULL`). `<name>_panicked()` tells the thread that its call panicked. That thread must not run the library's code again, and its later calls return the zero value at once; other threads go on. What the call's PPL code held is not freed, and a lock it held stays held. A panic in a call that C code made from inside the library goes back to the outermost call, past that C code. Without a hook, a panic ends the program (section 8.5). a stack overflow and running out of memory still end the program.
- **End of a library:** the header also declares `<name>_end`. It closes the library's static resources, in reverse order of creation, and frees everything the library still holds, so the C program can then give up the memory behind its own allocator. It must be the last call into the library, made while no other thread uses it; a later call of an exported function panics. Calling it is optional: without it static resources are never closed, as after `process.exit`, and the system takes the memory back when the program ends. They do not close when the start file's statements have run.
- The files are `lib<name>` and the ending of their kind, `<name>` being the project's name or the start file's. `-o` names the file itself, or with `static,shared` both files without their ending. `--lib` alone makes a static library, or a shared one when the name after `-o` ends in `.so`.
- **Memory through a pointer:** in an `unsafe` module a `cpointer` has `p.read_T(i)` and `p.write_T(i, v)`, where `T` is a number type, `bool`, `pointer` (a `cpointer`) or the name of a record whose layout C shares (see Structs and arrays below), and `i` counts items of `T` as in C's `p[i]`. `p.read_point(i)` reads a whole `point` struct and `p.write_point(i, v)` writes one; the record is named as it is in scope, so a record from another module is imported by name first. `p.offset(n)` is the pointer `n` bytes further on, for struct fields. `p.read_bytes(n)` copies `n` bytes into a `bytes`, and `p.write_bytes(b)` copies `b` out. A null pointer panics; nothing else is checked. `cpointer(0)` is the null pointer, and `int64(p)` and `cpointer(n)` convert an address to a number and back.

```
fn by_value(cpointer a, cpointer b): cint {
    return cint(a.read_int32(0) - b.read_int32(0));
}
qsort(buf, csize(n), csize(4), by_value);
```
- **Structs and arrays:** a C function may take a fixed-size array `T[N]` or a record whose layout C shares: numbers, `bool`, `cstring` and `cpointer`, records of these and fixed-size arrays of numbers, `bool` and such records, with no strings, enums, unions or error records. Fields keep their order and C's alignment, so a record matches the C struct with the same fields. C gets a pointer to the value for the call, so the parameter is marked `readonly`, `mutates` or `out`, never `keeps`. A `readonly` argument may be any value; a `mutates` or `out` argument is a variable, a field or an element whose index is proven, which C changes in place. A C function cannot return a record or an array; it fills one through `out`.
```
record point { int32 x; int32 y; }
extern c header "geo.h" {
    fn point_scale(mutates point p, cint k);
}
point p = point(x: 1, y: 2);
point_scale(p, 3);
```
- **Numbers and bytes by pointer:** an `out` number gets a pointer to a local variable that C fills; a `mutates` number gets a pointer to a local that already holds a value, which C reads and changes, as zlib does with a buffer's length. A `readonly bytes` parameter gets a pointer to the data, valid during the call only, so the length is passed separately; `bytes` takes no other modifier.
- **Struct layout:** in an `unsafe` module, a record whose layout C shares has `r.c_size()`, `r.c_align()` and `r.c_offset("path")`, C's `sizeof`, alignment and `offsetof` for the matching struct, as `int`. A path names fields joined by `.`, with `[k]` for an element of a fixed-size array, as in `poly.c_offset("pts[2].y")`. They are worked out by the C compiler, so they always match C, and they are not constant expressions. Together with `p.offset(n)` they reach a field inside C memory, such as an element of an array of structs: `p.offset(i * point.c_size() + point.c_offset("y")).read_int32(0)`.

#### PHP output (planned)

C comes first. A second backend, planned for later, emits PHP, so a program can run wherever PHP runs. It reads the same typed middle layer as the C step, so the front end and the DSL plugins work unchanged.

- **Choosing it:** `--target php` gives one `.php` file per module. The target is `c`, and the PHP output needs PHP 8.2 or later.
- **A subset:** a PHP build may not use threads, `spawn`, locks, `shared` values, `select` over channels, `extern c`, `export c`, `unsafe` code, C-only types, fixed-size arrays `T[N]` or `uint64`. The compiler reports each use with its line and stops, so the subset is checked, never guessed.
- **std modules:** each module in section 19 is marked portable or C only, and importing a C-only module in a PHP build is an error at the import.
- **Records:** become PHP objects that are copied when assigned or passed, so they keep value semantics. Arrays, maps and sets become PHP arrays, which already copy on write and keep insertion order.
- **Integers:** PHP turns an `int` into a float when it overflows, so the generated code checks arithmetic and follows section 5.4 as the build says. The smaller integer types are cut to their width after each operation.
- **Strings:** PHP strings are bytes, so character positions use PHP's multibyte functions. `string` and `bytes` both become PHP strings, but stay separate types at compile time.
- **Resources:** a resource's `destruct` becomes PHP's `__destruct`. A resource has one owner, so it runs at the same point as in C.
- **Panics:** a panic throws a PHP exception that the program never catches; errors stay values, as in C.
- **Memory options:** the cycle options of section 15.4 do nothing, because PHP collects cycles itself.

### 15.7 Tests, documentation and formatting

- `test "patch keeps undefined fields" { assert(…); }` declares a test next to the code; `pplc test` runs them. Tests may appear in any file. Section 19.8 describes `std.test` and how tests run.
- Comments above declarations become documentation with `pplc doc` (section 15.4). A message about an unknown function, type or module says where the library has one of that name, or what PPL has for a name of another language, and an editor offers the import.
- `pplc fmt` formats source files in one style with no options, like Go's `gofmt`, so code style never needs to be argued. `pplc fmt --check` changes nothing and fails when a file is not formatted, for use in CI, and the language server formats with the same rules.

**Only the tests that a change can touch.** `ppl-tester [<project>]` runs the tests whose result can be another one than when they last passed, and says how many it left out. It is a program of its own beside `pplc`, which `tools/install.sh` and the installer for Windows bring; `pplc test` still runs them all.

- **What counts** is the C that `pplc` writes for a test and for everything that it reaches: the functions that it names, what those name, the methods that may take the place of others, the constants, and the statics of the modules whose statics it uses. So a change in a function runs the tests of all that call it, and so does one in a generic, a default value, the standard library or `pplc` itself where the C is another one. Comments, formatting, lines that move, and anything new that a test does not use change nothing.
- **Outside of the program,** the files, folders and variables of the environment that a test asked for through `std` count, with their content. A test that starts another program always runs, unless `--programs=file` says that the file of that program is enough, and so does one that connects to anything but itself. **Not seen:** what C code of the program itself reads, the headers of the system that it names with `#include <…>`, the time, random numbers, the C compiler and its options; `--all` runs every test.
- **Only what passed is remembered,** so a test that failed or was skipped runs the next time. Of each test the last eight versions that passed are kept, so nothing runs when a change is taken back. They are beside the compiled C, in `~/.cache/pplc/tests`, and hold no values of variables, only their SHA-256.
- **Options:** `--why` says for each test why it runs, `--filter` is as for `pplc test`, `--pplc` names another compiler, and `-dsl:`, `--memory=`, `-j`, `--cc` and `--test-timeout` go to `pplc test`. The exit code is that of `pplc test`.
- **For programs like it:** `pplc test --choose <program>` starts the program with the folder of the generated C when that is written, and before it is compiled. `tests.txt` there has a line for each test, `test`, its number, its file and its name with tabs between them, and `c` with the path for each C file and header of the program's own, and for the headers that those name with `#include "…"`. The program writes the numbers of the tests to run into `run.txt`, one on each line; with none the build ends there. `--results <file>` writes `pass 3`, `fail 4` or `skip 5` for each test that ran, and `note 3 f /etc/hosts` for what test 3 looked at: `f` a file, `e` a variable, `p` a program, `l` a port or socket that it listened on and `n` one that it connected to; the number -1 stands for before the first test.

### 15.8 Language server

The language server is built into `pplc` and shares the compiler's cached work.

- Diagnostics, completion, hover, go to definition, rename, the outline of a file and formatting.
- A rename is refused, with the reason, when the program would have more errors with the new name, or when any name in it would mean something else.
- A text is checked once: the check that a request made also gives the diagnostics, unless files may be new, as after saving.
- Hover shows the narrowed type, for example `email: string` inside an arm of `if (x is)`.
- The slow whole-program steps run in the background, so typing stays fast and memory warnings arrive a moment later.
- DSL plugins that send tokens (section 14.10) add highlighting inside their blocks, and their errors and warnings show as diagnostics.
- The plugins that a project names run only when the user trusts them (section 14.11).
- The server speaks LSP over standard input and output.
- **Work that takes long** is told with the protocol's progress messages, to an editor that sets `window.workDoneProgress` in its capabilities: "Checking" with the name of the project's folder or of the start file, and "Running the sql plugin" while a plugin is asked something. It is told after 0.4 seconds, so most checks after an edit say nothing, and then again at least about every second until it ends, so that a long check can be told from a server that hangs.

### 15.9 Compilation pipeline

The compiler is a set of cached queries, so builds and the language server share the same work. The steps marked as parallel may use several CPU cores. The result never depends on how many are used.

1. Delete `generated/` and run file generation for every plugin that can generate, writing all of their files again (section 14.12). Parallel per plugin.
2. Parse each file. Parallel per file.
3. Collect the declaration lists that plugins asked for from the written and generated code, then run DSL plugins on their blocks. Parallel per block, cached by input and by the declarations each block used.
4. Resolve names and imports across the project.
5. Type-check and narrow unions. Parallel per module, following the import order.
6. Fold constants and attribute arguments, and order the static initializers (section 13.2).
7. Whole-program analysis: memory tiers and per-parameter behavior data. Mostly sequential; split per call-graph component where possible.
8. Generate C. Parallel per module.
9. Run the C compiler. Parallel per file, the largest first, and a new file starts as soon as another ends. Then link.

A module with more than about 400,000 characters of C gets several C files, so that one large module does not hold up the build. With `--release` a module stays in one file, because the C compiler can then build its functions into each other.

Steps 2, 5 and 8 may run on one core.

Step 1 runs in full on every build.

**Compiled C files are kept.** A build keeps the compiled form of each C file and the next one takes it when the file is the same, so an edit compiles again only the C that it changed.

- **What an entry depends on:** the text of the C file, the options, the C compiler (its file, with size and time), the runtime, and every header that the C compiler read, of the system or of a C library of the program, by size and time. A file that includes a header of a C library, and the C files of such libraries themselves, depend on the C files of the standard library as well, and on the folders in which the headers are looked for; a module's file without such a header is compiled without those folders.
- **One file, what it needs:** each C file holds the declarations it uses and no others, in an order that only they decide, and what a module declares is named by the module and numbered within it (section 15.10). So a new function or type in a module changes the C of that module, of those that use it, and of the start file, which holds the program's tables. Generic code of the standard library that is made for the program's types, as `json.encode` is, may change with them.
- **From one program to the next:** the file of a module is the same text in every program (section 15.10), and the header of a C library is included only by the files of the module that names it and of those that call its functions. So a second program takes the standard library's compiled files from the first, whatever its own modules and C libraries are, when both are built with the same options.
- **Files that come with pplc:** `pplc prepare` compiles the standard library once, for all programs, into `libexec/pplc/compiled` beside pplc, or into the folder that it is given. `tools/install.sh` does so. A build looks there, and in the folder `compiled` of each library (section 15.13), for what its own folder does not have. These files may be from another computer: the name of one has what the C compiler says of itself, `--version` and `-dumpmachine`, in place of its file's time, and the note beside it has a fingerprint of each system header, so one that does not fit is not used. They are for programs built without `--release`, whose C depends more on the program (section 15.10), and not for Windows.
- **Where:** the folder that `PPLC_CACHE` names, else `pplc` in `XDG_CACHE_HOME` or `~/.cache`. `PPLC_CACHE=off` or the option `--no-cache` turns it off. The folder can be deleted at any time, and several builds can use it at once.
- Above 1 GB, the entries not used for longest are removed.
- It is not used with `--debug`, with a C compiler that is neither GCC nor Clang, or for a restricted build or a site (section 15.11) unless `PPLC_CACHE` names a folder, since the code there comes from others.
- **The same program:** a build gives the same bytes with the cache as without it.

The items of an array literal with more than about 400 expressions are made by several C functions, as a long run of statements is, because the time a C compiler takes grows with the square of what one function holds.

### 15.10 The same C for a module in every program

The C that is generated for a module does not depend on the program around it, so the compiled files that a build keeps (section 15.9) serve every program that has the module: the standard library is compiled once for all of them.

- **Names:** a function, record, class, enum or constant is `f`, `r`, `c`, `e` or `k` with the module's name and its count in that module, as in `fstd__time_48_instant_since`. What the compiler adds to a module (a function made from a generic one, a closure, a use of a generic class, a record of the language such as `overflow_error`) has `x` and twelve letters there, from what it is: its name with the types it was made for, or for a closure the function it is written in and its place among that one's closures. A count would depend on the order in which a program came to them.
- **Numbers:** a type that is made of others (`array<T>`, a union, a function type) has a number from a hash of what it is, between 256 and 2^30, and the number of an error record has the bit 2^30 as well, which is how `error` is told from the other members of a union. An interface and a source file have such numbers too; a place in the code is the file's number and the line. Two types with the same number in one program are one in a thousand million: the second takes the next free number, and only then the text depends on the program.
- **Inside a function:** what it keeps on the stack is counted in that function.
- **Declarations:** a module's file has the declarations it needs in an order that only they decide, and includes the header of a C library only when its own module names the header or the file calls a function that the header declares. Only such a file is compiled with the folders of the program's C libraries.
- **In the start file alone:** the tables over the whole program: the names of the error records for `ppl_err_fields` and `ppl_err_trace`, the files, the tables of each class.
- **Threads:** without `--release`, every program with a module of the standard library or of another library has the C of one with threads. It asks a variable of the start file whether there are any, and counts without atomics when there are none, which costs such a program about 3 in 100 of its time. With `--release` a program without threads has C of its own, and nothing is asked.
- **What still depends on the program:** the functions made from a generic one for the program's own types, which are in the generic's module (`std.json` for the records a program encodes); the lists of `std.reflect`; the texts of a program with translations; and with `--release` what the passes over the whole program found (section 12.7).
- **A library's files** (section 15.13) are named by the library where a program that runs says a place, as in `mail/smtp.ppl:6`, and not by the folder they are in. Messages of the compiler give the path.
- **Libraries of compiled PPL code were tried and left out.** The plan was one file that a project is built into, with its object files, which a program links without compiling the project's code again. It was built as far as that (not in the compiler): the file also had to carry the project's source, since the passes over a whole program (sections 11.4, 12.2 and 12.4) read it and generic code is compiled for each use, and its own code had to count every object as `--memory=rc` does (section 12.7), since the tiers come from those passes. To give a library its tiers, the passes would have to take the worst wherever a program can reach in: every public function, every method that can be replaced, every function value. That is much to get right for what it saves once this section holds: the compiled files of a module are kept from one program to the next anyway.

### 15.11 Restricted builds

A host that compiles code other people upload builds it with these options, and anyone can use them to check a program before uploading it. `spec/ocak.md` has the web server they belong to.

**`--restricted`** refuses, each with an error at its line:

| Refused | Why |
| --- | --- |
| `unsafe;` and `extern c` | No calls to C, so no memory and no system calls the host did not plan for |
| `export c` | The compiler writes the only way into the code itself |
| The import of a standard module without the mark `@hosting_safe;` | A module can be used from uploaded code only once someone has decided that it is safe |

and for a project (`pplc -c`), before any file is compiled:

| Refused | Why |
| --- | --- |
| A DSL of `project.ini` whose plugin is not given on the command line with `-dsl:<name> <program>` | A plugin is a program; only those the host names run, and the host's program is used, never the project's |
| A file whose name ends with `.c`, `.h`, `.o`, `.a` or `.so`, or holds `.so.` | Nothing but PPL is compiled or linked |

- **Functions a marked module still refuses:** a function of the standard library marked `@hosting_refused` cannot be called from a restricted build, which tells the call at its line, by any name the file's imports give it. Marked are `net.listen_tcp`, `net.listen_unix`, `net.bind_udp`, `http.listen`, `http.listen_fastcgi`, `http.serve_cgi`, `io.wait_any` and `log.set_sink`: the host listens, waits and keeps the logs for the site; and `http.site_init`, `http.site_handle` and `http.run_page`, which only the code that the compiler writes for a site calls (section 19.12). Only the standard library may carry the mark.
- The standard library itself is not looked at: its modules are part of the compiler, and they may call C. The mark is the line `@hosting_safe;` in a module of the standard library, after any `unsafe;` and before the imports. A program's own file cannot carry it.
- The marked modules are `std.collation`, `std.condition`, `std.csv`, `std.data`, `std.encoding`, `std.format`, `std.fs`, `std.gzip`, `std.hash`, `std.html`, `std.http`, `std.http.client`, `std.http.fastcgi`, `std.http.websocket`, `std.ini`, `std.io`, `std.iter`, `std.json`, `std.log`, `std.mail`, `std.math`, `std.net`, `std.net.stun`, `std.password`, `std.path`, `std.random`, `std.reflect`, `std.regex`, `std.rule`, `std.sql`, `std.sql.ddl`, `std.sql.mysql`, `std.sql.parser`, `std.sql.pgsql`, `std.sql.schema`, `std.sql.sqlite`, `std.sql.tokens`, `std.sql.tree`, `std.tar`, `std.time`, `std.tls`, `std.types`, `std.url`, `std.uuid`, `std.xml` and `std.zip`. Not marked: `std.env`, `std.fs.notify`, `std.mail.smtp`, `std.net.ssh`, `std.options`, `std.os.linux`, `std.os.unix`, `std.os.windows`, `std.process`, `std.shell`, `std.shm`, `std.terminal`, and `std.ui` with its modules.
- Files in folders whose names start with `.`, and in the folder `public` at the top of the project, are not looked at: `public` holds a site's static files, which are served and never compiled.
- The translations in the project's folder `po` are read, and one that is a link is refused; its `.pot` file is not written (section 19.26).
- The settings of a plugin in `project.ini` are still read. The `[build]` section has no setting that changes the C compiler or its options, so nothing of it is refused.
- The modules that the code of a DSL block needs are imported by the file that holds the block, so those imports are checked like any other.

**`--no-threads`** refuses `spawn`, `wait`, `shared`, `lock`, `select`, and the types `thread`, `atomic` and `channel`, each at its line. A web server already runs requests side by side, so site code starts no threads of its own. It can be used with or without `--restricted`.

**`--reflect-allow <namespace>`** limits what reflection (section 13.3) lists to the namespaces named. `shop` is that namespace alone, `shop.*` is it and every namespace below it, and `*` is every namespace; the option can be given several times, also as `--reflect-allow=shop.*`.

- `reflect.classes()`, `reflect.records()`, `reflect.functions()` and what is built on them give only what the allowed namespaces declare. A function value comes only from that data, so calls through reflection stay inside those namespaces with nothing checked while the program runs.
- `reflect.of(T)` with a type outside them is a compile error.
- Without the option, every namespace of the program is listed. The standard library is never listed.
- The start file's namespace is the name of the file, so `main` allows what `main.ppl` declares.

### 15.12 Profiles

```
pplc build shop.ppl --release --profile     // or: pplc -c . --release --profile
./shop                                      // writes shop.pplprof when it ends
pplc profile shop.pplprof
```

A program built with `--profile` writes where its time and its memory went when it ends, and `pplc profile` reads that.

- **What the program does:** each of its functions says at its start that it runs, on a list of its thread, and takes itself off at its end, by whatever path. A timer of the processor time that the program uses looks at the list of the thread it comes to, 1000 times a second, and counts the path of calls that it finds. Nothing is read from the C compiler's own notes, so the profile names the functions of the PPL source, with their modules and classes, also in a build with `--release`.
- **Threads:** every thread has a list of its own, a light thread too (section 11.10), which takes it along to another OS thread. A path starts at the function that the thread was started with.
- **Objects:** for each `new` of the program, how often it ran and how its objects are freed: on the stack, in an arena, at a known point, counted, or counted and checked for cycles (section 12.2), as the build decided it; with `--memory=rc` every object is counted. The memory report (section 15.5) says why a `new` is counted and how to avoid it, and this says how many objects that is about, so the two are read together: a `new` that is counted and runs once at the start matters little, one that runs a million times much. `pplc profile` lists the counted ones by how often they ran, and `--json` has all of them in `objects`, each with `class`, `file`, `line`, `tier` (0 for `rc`, else 1 to 5) and `count`.
- **Counts:** for each function, how often it was called; the blocks of memory and the bytes that were asked for while it was on top of its list, for its objects, strings, arrays, maps and sets, with the growth of one that got longer; and how often an array, a map or a set that two places held was copied there because one of them changed it (section 3.7). For the whole program, the cycle passes (section 12.3) and the time they took. The memory report (section 15.5) says which objects are counted and why; the profile says how often a line that it names runs.
- **The file** is written when the program ends: at the end of the start file, by `process.exit`, and after a panic. A stack that is used up and a signal that ends the program write none. It is the program's name with `.pplprof`, in the folder that the program was started in, and the program says so on standard error. `PPL_PROFILE_OUT` names another file and leaves out that line; `%p` in it is the number of the process, for a program that runs as several. `PPL_PROFILE_HZ` sets the looks in a second, from 1 to 10000.
- **`pplc profile <file> [--top <n>]`** prints the functions by the time in themselves and with what they call, by the memory they asked for and by their copies, then the cycle passes and the paths that were found most often. 25 lines of each; `--top` sets it.
- **`--json`** gives one line of JSON for other tools: `program`, `hz`, `wall_ns`, `cpu_ns`, `samples`, `outside` (looks that found no function of the program), `lost`, `cycle_checks` with `count` and `ns`, `outside_memory`, `functions`, each with `name`, `file`, `line`, `calls`, `self`, `total`, `blocks`, `bytes` and `copies`, and `stacks`, each with `count` and the numbers of its `functions`, the outermost first. Later versions may add names, which a tool leaves aside.
- **`--folded`** gives one line for each path, its functions with `;` between them and then the count, as the tools that draw flame graphs read it.
- **What it measures:** processor time, so a program that waits for a file or the network shows little of that wait. Time in a C function or in the runtime counts for the PPL function that called it. Calls nested deeper than 192 are counted and their paths are cut there.
- **What it costs:** two writes at the start of every function and one at its end, and a count for each block of memory, so a program with many small calls runs slower, and the C compiler builds fewer functions into their callers. The counts of calls and of memory are not locked: where two threads raise one at the same moment, one of the two may be lost.
- The profile has room for 65,536 different paths and four million functions in them; looks beyond that are counted as lost.
- Where it does not work it is an error (`platforms.md`).

### 15.13 Libraries

A library is a folder with PPL source that other projects use:

```
mail/
    project.ini          // kind = library, name = mail, version = 1.0
    message.ppl
    smtp.ppl
    smtp_test.ppl
```

```
[dependencies]           ; in the project.ini of a program
mail = ../mail
```

```
import mail.smtp;
```

- **A dependency is a folder,** given as a path with a `/` in it, from the folder of the project. The name on the left is the one that the program uses. A value without a `/` is kept for versions, and an error today.
- **It is source code.** The compiler sees the whole program, so generic types, memory and the checks work as in the program's own files.
- **Only what is `public` can be used from outside** (section 15.2). Its files name each other without the name of the library, so a module `config` of the library and one of the program do not meet.
- **The name** in the library's own `project.ini` is the one it has in messages, and no two libraries of a program have the same: the error says who wants which folder and version. It begins with a letter or `_`, and only letters, digits and `_` follow.
- **In the library itself** a module is `import smtp;`, or `import mail.smtp;` as in a program, unless the library has a folder with its own name.
- **A library may use others.** One that several name is in the program once. Each names those it uses in its own `[dependencies]`: a program cannot import a library that only its library uses.
- **Only what is imported is read:** of a library, the modules that the program names and those that they name. Its tests run with `pplc test` in its own folder, and not with the program's.
- **One name, one meaning:** a folder of the program with the name of a library that it uses is an error, since `mail.smtp` could then be either. The library itself may lie inside the project's folder; its files are not the project's.
- **A restricted build** (section 15.11) takes only libraries inside the project's folder, without plugins of their own.
- **Plugins:** a library whose files have blocks names the plugins in its own `[dsl]`. One that it brings along needs the user's trust, as in any project (section 14.11).
- **`language`** in its `project.ini` names its edition, which may be another one than the program's (section 1.4).
- **Commands:** `pplc new library <dir>` makes one, `pplc check`, `pplc test` and `pplc build` work on its folder, and `pplc doc` and the tab Library of pide show it.
- **Compiled files** may lie beside the source, in `compiled/`, where `pplc build <library>` puts them. They only save time: one is taken when its checksum says that it was made from the same C, by the same C compiler, with the same options and system headers, and otherwise the source is compiled (section 15.9). No program needs them, and their form may change. They are code as the source is, and nothing shows that they were made from it: who does not trust the library's author deletes them. A module that names a C header has none, a restricted build refuses the folder, and `pplc build` leaves a folder alone that has other files in it.
