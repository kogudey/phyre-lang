# PPL VERSION for Linux

PPL, the Phyre Programming Language, with its compiler, its IDE and its web server. This
is an alpha: the language is meant to stay as it is, but mistakes in it may still be
put right before 1.0.

`share/doc/ppl/RELEASE_NOTES.md` says what does not work yet.

## Trying it

It runs from this folder, without installing anything:

    bin/pplc run share/ppl/examples/hello.ppl
    bin/pide

`pplc` makes C, so it needs a C compiler: `gcc` or `clang`, with the headers of the C
library (`libc6-dev` on Debian and Ubuntu, `glibc-devel` on Fedora).

## Installing it

    sudo ./install.sh                     # into /usr/local
    ./install.sh --prefix=$HOME/.local    # for you alone

`./install.sh --remove`, with the same `--prefix`, takes it away again.

## What is in it

| | |
| --- | --- |
| `bin/pplc` | The compiler, with the library in it |
| `bin/pide` | The IDE |
| `bin/ocak`, `bin/ocakctl` | The web server. `share/ppl/systemd/ocak.service` starts it with the computer |
| `bin/ocak-conf` | Its settings, in a window |
| `bin/mdview` | Shows Markdown files |
| `bin/ppl-sqlite`, `ppl-mysql`, `ppl-pgsql` | Check the SQL of a project with a real database, and bring its tables up to date |
| `libexec/pplc` | The plugins of the compiler, and the designers of pide |
| `share/ppl/examples` | Small programs, and a shop as a website and as a desktop program |
| `share/doc/ppl/html/index.html` | Why PPL, a tutorial, and the reference book |

The programs need no other library and run on every Linux with this kind of processor.
Windows are those of X11, which desktops with Wayland show too. Only `ocak` uses the C
library of the system, 2.27 or newer, since it loads the library of each site; on Alpine
and others without glibc it has to be built from the source.

Programs that you build with SQLite, OpenSSL or SDL3 need that library, as in any language,
and to build them its headers: `libsqlite3-dev` and `libssl-dev` on Debian and Ubuntu,
`sqlite-devel` and `openssl-devel` on Fedora. SDL3 needs none.

PPL has the MIT license. Parts by others keep their own: `share/doc/ppl`.
