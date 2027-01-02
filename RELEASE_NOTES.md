# PPL 1.0.0-alpha.1

This is the first public version of PPL, the Phyre Programming Language. It is an alpha: for
trying it out, for small programs, and for telling us what is wrong. Please do not put
anything on it yet that you cannot afford to lose.

PPL reads like PHP and compiles to one native program. Its compiler refuses code that
forgets a missing value, drops an error, misspells a column in SQL, or shares data between
threads without a lock. *Why PPL*, the first page of the documentation, shows this with the
same mistakes in other languages.

## What is in it

| | |
| --- | --- |
| **pplc** | The compiler with the standard library, a formatter, a test runner, a profiler, and a language server for your editor |
| **Plugins** | `<:sql`, `<:html`, `<:css`, `<:ui`, `<:regex` and `<:shell` blocks inside PPL code, checked while the program is compiled |
| **pide** | An IDE, with designers for windows and for HTML, and git |
| **ocak** | A web server for sites written in PPL: a user and limits of its own for each group of sites, and certificates from Let's Encrypt |
| **ocak-conf** | The settings of ocak in a window, also of one on a server, over SSH |
| **mdview** | Shows Markdown files |
| **Examples** | Small programs, and a shop as a website and as a desktop program that share one library |
| **Documentation** | Why PPL, a tutorial, and the reference of the language and the library |

The programs are written in PPL, the compiler too. The runtime and parts of the library are in C.

Phyre Wolf, a web browser, is there as source only, as a preview: it shows pages, and has no
scripts and no forms yet.

## Installing it

| System | What to take |
| --- | --- |
| Debian 13, Ubuntu 26.04 and later | the `.deb` files: `sudo apt install ./ppl_*.deb ./pide_*.deb` |
| Fedora, Enterprise Linux 10 | the `.rpm` files: `sudo dnf install ./ppl-1*.rpm ./pide-1*.rpm` |
| Any other Linux | the `.tar.gz`, which runs from its folder; `README.md` in it says more |
| Windows 10 and 11, 64 bits | the `-setup.exe`, or the `.zip` to install nothing |

- `ocak`, `ocak-conf` and `mdview` are packages of their own, and go in the same way.
- On Enterprise Linux, SDL3 for pide comes from EPEL.
- There are packages for x86-64 only. On ARM the compiler builds from source
  (`sh tools/bootstrap.sh`), which needs nothing but a C compiler.
- pplc makes C, so it needs a C compiler. The `.deb` and `.rpm` bring GCC along, and the
  installer for Windows downloads one (39 MB, 420 MB on the disk). With the `.tar.gz` and the
  `.zip` you install it yourself.
- Programs with SQLite need its headers to be built on Linux: `libsqlite3-dev`, or
  `sqlite-devel`. Programs that use TLS need those of OpenSSL: `libssl-dev`, or `openssl-devel`.
- **Windows warns that the publisher is unknown,** since the installer is not signed.
  `SHA256SUMS` has the checksums of all files.

## First steps

    pplc new desktop hello      # or console, web, library
    cd hello
    pplc -c . -o hello
    ./hello

The first build of a program with windows takes up to a minute, as the library is compiled
too; later ones take seconds.
In pide: File, New project…, and then F5.

## Before you rely on it

**The language may still change** where something turns out to be a mistake. Each project names
its edition, `language = 2027`. From 1.0 on, a program of an edition keeps its meaning.

**Nobody outside has checked its security.** ocak shuts each group of sites in, with a user, a
memory limit and a list of refused system calls, and builds what users upload without a network.
That was tested, but not by others. We would not put a server with strangers' sites on the
internet with this version.

**What is not there yet:**

- **macOS** was never tried.
- **On Windows** there are no websites: ocak runs on Linux only, and pide there writes web
  projects but does not build them. Threads are those of the system, and there are no C libraries
  made from PPL.
- **On Alpine** and other systems without glibc, the `.tar.gz` runs, except ocak, which has to be
  built from source.
- **ocak** speaks HTTP/1.1, and not HTTP/2. It does not redirect from HTTP to HTTPS by itself, does
  not compress answers, and gets no wildcard certificates. The mode `process` runs as `thread`.
- **pide** has no debugger, and shows no WebSockets when it runs a site.
- **Windows drawn by std.ui** are painted by the processor. Blurring large areas is slow on a 4K
  screen.
- **Libraries** are folders: there are no versions yet, and no place to get them from.
- **Memory:** on a computer that is fully busy, a program whose threads leave many objects in
  circles can use more memory for a while, since they are freed later.
- **The Irish translation** has not been checked by a speaker.

`spec/platforms.md`, also with the documentation, has what works on which system.

## Telling us

Mistakes go to <https://github.com/kogudey/phyre-lang/issues>, those of pide, ocak and the other programs too, if you
do not know where they belong. What helps most: the smallest program that goes wrong, what you expected, what `pplc --version`
says, and your system. A message of the compiler that did not help you is worth a report too.

PPL has the MIT license. Programs that you build with it need no notice of it. Parts by others
keep their own terms, in `THIRD-PARTY.md`.
