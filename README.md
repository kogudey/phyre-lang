# Phyre Programming Language (PPL)

This is `pplc`, the compiler of PPL, with the standard library.

What this version has, and what not yet, is in [RELEASE_NOTES.md](RELEASE_NOTES.md).

`docs/` has the documents for people: why PPL, a tutorial, the reasons for it, and the
reference book, which is made from `spec/` and the source of the library:

    pplc -c docs/tool --release -o book && ./book docs      # into docs/html
    python3 docs/tool/check_others.py                        # the pieces in other languages

Each example is compiled and run by it, and one that fails ends it with 1.

It has the MIT license, in [LICENSE](LICENSE). Programs that you build with `pplc` need no
notice of it. Parts by others keep their own terms, also in a built program: they are in
[THIRD-PARTY.md](THIRD-PARTY.md).

The compiler is written in PPL, in `selfhost/`. It follows the
specification in `spec/`.

## Building

A C compiler is enough, GCC or Clang, on Linux:

    sh tools/bootstrap.sh            # makes ./pplc, in half a minute to some minutes

`bootstrap/` has the C that `pplc` made of its own source at the last release. The
script compiles it to a first `pplc`, builds `selfhost/` with that, and then once
more with the result. `CC` names another C compiler, and `JOBS` how many run at once.

With a `pplc` that is there already:

    (cd selfhost && pplc -c . --release -o ../pplc-new)

`selfhost/` may use what the C in `bootstrap/` knows of the language. When it needs
something newer, and for each release, `sh tools/snapshot.sh` writes that C anew.

The compiler in `crates/`, written in Rust, came first. No build needs it any more.
The tests are programs in Rust beside it, and one of them still compares the two.

## Installing

    sudo sh tools/install.sh /path/to/pplc              # into /usr/local
    sh tools/install.sh --prefix=$HOME/.local /path/to/pplc

puts `pplc` into `<prefix>/bin` and the DSL plugins that belong to it into
`<prefix>/libexec/pplc/dsl`, built with that `pplc`. The UI designer and the
HTML designer go there too. Run it again for every new `pplc`. `pplc plugins`
shows what is installed. Programs with blocks, such as pide, ocak-conf and some
of the examples, need the plugins to be built.

One plugin alone is built and named like this:

    pplc build plugins/html.ppl -o html
    pplc run -dsl:html html program.ppl

`sh tools/packages/make.sh folder` makes the packages for others, in containers: a
`.tar.gz` with static programs, `.deb` and `.rpm` for Linux, and an installer and a `.zip`
for Windows.

## Layout

- `bootstrap/`: the C for the first build, written by `tools/snapshot.sh`
- `crates/ppl_syntax`: lexer, parser, syntax tree and printer,
  and the formatter in `src/format.rs`
- `crates/ppl_sema`: name resolution, type checking and narrowing
- `crates/ppl_codegen_c`: C output and the C runtime
- `crates/pplc`: the command line: projects, parallel builds and the
  test runner, and the language server in `src/lsp/`
- `crates/pplc/std/`: the standard library modules written in PPL, and
  `crates/ppl_codegen_c/runtime/ppl_std.c` for the C they call
- `plugins/`: the DSL plugins `regex` and `shell`, `html`, `css`
  and `ui`, written in PPL, and `protocol.ppl` for
  writing others
- `selfhost/`: the compiler written in PPL: `syntax/`, `sema/`,
  `cgen/`, `cli/`, and the language server in `lsp/`
- `lib/runtime` and `lib/std`: the C runtime and the standard library of the
  compiler in PPL. After a change, `pplc run tools/embed.ppl` puts them into
  `selfhost/embed.ppl`. The folders in `crates/` belong to the one in Rust.
- `selfhost/jsgen/` and `lib/js/`: ppljs, the compiler from PPL to JavaScript for
  a page, with std.ui as elements of the page (`spec/ppljs-compiler.md`)
- `spec/`: the PPL Language Specification (`ppl.md`) and the documents of ocak
  (`ocak.md`), ppl.js (`ppljs.md`) and pide (`ide.md`)
- `examples/`, `notes/` and `tools/`: example programs, design notes, and
  tools such as `tools/embed.ppl` and `tools/install.sh`

The other programs are repositories of their own:

- [pide](https://github.com/kogudey/pide): the IDE
- [ocak](https://github.com/kogudey/ocak): the web server, and [ocak-conf](https://github.com/kogudey/ocak-conf): its settings in a window
- [mdview](https://github.com/kogudey/mdview): a viewer for Markdown files
- [phyre-wolf](https://github.com/kogudey/phyre-wolf): a web browser, as a preview
- [pwm](https://github.com/kogudey/pwm): the Phyre Window Manager, for X11
- [language-tests](https://github.com/kogudey/language-tests): the tests of the language

None of them is needed to build and use `pplc`. A few things here look for one in the folder
beside this one, and leave something out without it: the HTML designer (`phyre-wolf`), some
tests, and `tools/packages`, which needs all but `pwm` and `language-tests`.

## Commands

    pplc run   file.ppl [args]      # compile and run
    pplc build file.ppl [-o out]    # compile a start file and the modules it imports
    pplc -c main.ppl . [-o out]     # compile every .ppl file of a project
    pplc -c .                       # the same, start file from project.ini
    pplc build file.ppl --memory-report      # which objects are counted, and why
    pplc check . --memory-report=json        # the same as JSON, without a build
    pplc build file.ppl --profile            # the program writes file.pplprof when it ends
    pplc profile file.pplprof                # where its time and memory went
    pplc test [. | project.ini | file.ppl] [--filter text] [-j n] [--test-timeout s] [--memory=m]
    pplc c     file.ppl             # print the generated C
    pplc lex  file.ppl              # tokens
    pplc parse file.ppl             # parse and print back as PPL
    pplc tree file.ppl              # same, with every expression in parentheses
    pplc check file.ppl [options]   # parse and type-check; prints errors only
    pplc check . [options]          # the same for a project
    pplc lsp                        # the language server, over stdin and stdout
    pplc plugins [dir]              # the DSL plugins here, installed or named
    pplc trust [dir]                # shows a project's own plugins and asks
    pplc fmt [--check] [paths]      # format .ppl files (default: this folder)
    pplc fmt -                      # format standard input to standard output
    pplc new [console|desktop|web] dir   # a new project
    pplc init                       # a project.ini in this folder
    pplc fix --edition 2027 [dir]   # move a project to an edition
    pplc tokens|ast [--count] file.ppl         # the lexer's and parser's own dumps
    pplc decls|bodies|names file.ppl           # the checker's own dumps

Build options: `-o out`, `-j n` (all cores by default), `--no-cache` (compile
every C file again), `--emit-c dir` to
keep the generated C, `--cc compiler`, `--release`, `--debug`,
`--memory=rc|tiered|check` (only `rc` in the Rust compiler), `--cycle-pass size`, and `--lib=static`,
`--lib=shared` or `--lib=static,shared` for a C library of the `export c`
functions. `--memory-report=all` also lists the objects that are not
counted. `--restricted`, `--no-threads` and `--reflect-allow namespace`
build code that someone else uploaded, also with `pplc check`,
and `--site` builds a site library.

`project.ini` names the edition with `language = 2027` under `[project]`; a project without it builds as 2027 with a warning. Under
`[build]` the compiler in PPL takes `memory` and `embed_max`, and refuses any other key. `kind = site` or `kind = pages`
marks a site. `[dependencies]` names libraries
written in PPL (spec section 15.13).

DSL plugins, for every command that checks a program: `-dsl:name path`,
`--dsl-set name.key=value`, `--dsl-time seconds` and `--verbose`, or the
`[dsl]` section of `project.ini`; settings are in a section with the
name of the plugin.

A build never writes over a `.ppl`, `.c` or `.h` file or one of its own
sources. `--emit-c` lists what it wrote in `.pplc-files` in the folder and
removes only those files the next time; a folder with anything else in it
is refused. Code may nest 1,000 levels deep, and one expression may chain
5,000 operators or calls; beyond that the parser reports an error.

Integer overflow panics in every build, also with `--release` (spec section
5.4). `@wrapping` before a statement or a block makes the numbers in it wrap
around; no option does.

## Editors

`pplc lsp` speaks the Language Server Protocol over standard input and
output (spec section 15.8). It gives:

- errors and warnings as you type, for every file of the program, a
  moment after the last key press; a file with a syntax error still gets
  its type errors checked in the other files
- hover: the type of a name where the cursor is, narrowed as the checker
  sees it there (`u: user` inside a `user:` arm of an `if (u is)`), or the
  declaration and its `///` comment
- go to definition, find references and highlighting of the same name,
  across files, for locals, parameters, functions, records and their
  fields, classes and their members, enum cases, named arguments and
  `with` fields
- rename, which checks the program with the new name first and refuses
  when that gives errors or when any name would then mean something else;
  methods that override one another are renamed together
- completion after `.` (members of the value's type, enum cases, statics,
  a module's declarations) and of names in scope, types and keywords
- the outline of a file

A file under a folder with a `project.ini` is checked with its whole
project; any other file is checked as a start file with the modules it
imports. Open files are read from the editor, saved or not.

Editors start it as a command. Neovim (0.11 or later):

    vim.lsp.config('ppl', { cmd = { 'pplc', 'lsp' }, filetypes = { 'ppl' },
                            root_markers = { 'project.ini', '.git' } })
    vim.lsp.enable('ppl')
    vim.filetype.add({ extension = { ppl = 'ppl' } })

Helix, in `languages.toml`:

    [language-server.pplc]
    command = "pplc"
    args = ["lsp"]

    [[language]]
    name = "ppl"
    scope = "source.ppl"
    file-types = ["ppl"]
    roots = ["project.ini"]
    language-servers = ["pplc"]

VS Code needs a small extension to start a language server; any generic
LSP client extension that runs a command will do, with `pplc lsp` as the
command and `*.ppl` as the files.

## Tests

They need `cargo`:

    cargo test -p pplc --test bootstrap          # the first build from C
    cargo test -p pplc --test selfhost           # both compilers on every .ppl file, and the one in PPL built with itself
    PPLC_TEST_BIN=$PWD/pplc cargo test -p pplc   # everything else, with the compiler written in PPL
    cargo test -p pplc --test spec_examples      # the examples of the specification
    sh tools/test-selfhost.sh                    # the tests of the compiler written in PPL
    PPLC_TEST_BIN=$PWD/pplc bash tools/test-ocak-as-root.sh <test program of ocak>   # ocak with its isolation

The tests of the language itself are in [language-tests](https://github.com/kogudey/language-tests), and
`sh bench/run.sh` prints how fast a program is in PPL and in C (`bench/README.md`).

What a program can be asked while it runs:

- `PPL_LEAKCHECK=1` prints `ppl leak check: N live` on standard error when it ends. The tests expect 0.
- `PPL_LIGHT=0` gives every `spawn` a thread of the system in place of a light thread.

While working on the library, `PPL_LIB_DIR=lib` makes `pplc` read `lib/` from disk in place of the copy inside it.
