PPL VERSION for Windows
=======================

PPL, the Phyre Programming Language, with its compiler and its IDE, for 64-bit
Windows 10 and later. This is an alpha: the language is meant to stay as it is, but
mistakes in it may still be put right before 1.0. What does not work yet is in
share\doc\ppl\RELEASE_NOTES.md.

The installer, ppl-VERSION-windows-x86_64-setup.exe, does all of what follows by itself.
It needs no administrator. This folder is for those who do not want to install anything.

The C compiler
--------------

pplc makes C, so it needs the C compiler mingw-w64. Get w64devkit-x64 from
https://github.com/skeeto/w64devkit/releases, unpack it, and put its folder beside
`bin` here under the name `mingw64`, so that there is mingw64\bin\gcc.exe. A mingw-w64
for 64 bits that is on the PATH will do as well.

Trying it
---------

    bin\pplc run share\ppl\examples\hello.ppl
    bin\pide

What is in it
-------------

    bin\pplc.exe                    the compiler, with the library in it
    bin\pide.exe                    the IDE
    bin\mdview.exe                  shows Markdown files
    bin\ppl-sqlite.exe, ppl-mysql.exe, ppl-pgsql.exe
                                    check the SQL of a project with a real database, and
                                    bring its tables up to date
    bin\ppl-tester.exe              runs the tests that a change can touch
    libexec\pplc                    the plugins of the compiler, the designers of pide, and
                                    SDL3 and SQLite for the programs that you make
    share\ppl\examples              small programs, and a shop as a desktop program
    share\doc\ppl\html\index.html   why PPL, a tutorial, and the reference book

The web server ocak is for Linux, so the shop as a website runs there.

PPL has the MIT license. Parts by others keep their own: share\doc\ppl.
