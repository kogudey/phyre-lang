# The PPL specification

PPL, the Phyre Programming Language, is a statically typed language that reads like PHP, compiles the whole program to C, and manages memory without a tracing garbage collector. Its specification has these documents. A section has one number in all of them, so "section 9.6" is found by this table.

| Document | Sections | What it is | After 1.0 |
| --- | --- | --- | --- |
| [language.md](language.md) | 1 to 13, 14.1 to 14.6, 15.1 to 15.3, 16 | The language | Frozen: only a new edition changes a rule (section 1.4) |
| [library.md](library.md) | 19, without 19.15 | The standard library | Frozen, and new things may come |
| [dsl.md](dsl.md) | 14.7 to 14.17, 14.20, 14.21 | The blocks `regex`, `shell`, `sql` and `html`, and plugins | The blocks are frozen, the protocol may change |
| [ui.md](ui.md) | 14.18, 14.19, 19.15 | Windows and styles | May change |
| [tools.md](tools.md) | 15.4 to 15.12 | Compiler, project file, tests, C | The project file and the rules for C are frozen |
| [platforms.md](platforms.md) | | What works on which system | Changes with each release |
| [status.md](status.md) | | What is still to be built | Empty at 1.0 |
| [ocak.md](ocak.md) | | The web server | Its own document |
| [ide.md](ide.md) | | pide, the editor | Its own document |
| [ppljs.md](ppljs.md), [ppljs-compiler.md](ppljs-compiler.md) | | PPL in the browser | Their own documents |

`ideas/` holds what may come one day. It is not part of the specification.
