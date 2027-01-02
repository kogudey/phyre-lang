# Third-party parts

The Phyre Programming Language (PPL) has these parts by others in its sources. Each keeps
its own terms. All other code was written for PPL.

| Part | Where | Terms | In a built program |
| --- | --- | --- | --- |
| Tables from the Unicode Character Database | `lib/runtime/ppl_case.h`, `ppl_alpha.h`, `ppl_sigma.h`, the same in `crates/ppl_codegen_c/runtime`, `lib/std/regex/tables.ppl` | Unicode License v3, below | Letter tables in most programs, the others with `std.regex` |
| The order of letters from Unicode CLDR | `lib/std/collation/table.ppl` | Unicode License v3, below | With `std.collation` |
| Time zones of the IANA database | `lib/runtime/ppl_zones.c` | Public domain; its names for the zones of Windows are from Unicode CLDR | For Windows |
| stb_image 2.34 and stb_truetype 1.28, by Sean Barrett and others | `lib/std/ui/stb_image.h`, `stb_truetype.h` | Public domain or MIT, whichever you prefer; the text is at the end of each file | With `std.ui` |
| Noto Sans and Noto Sans Mono | `lib/std/ui/fonts/`, `lib/std/ui/ui_fonts.h` | SIL Open Font License 1.1, in `lib/std/ui/fonts/OFL.txt`, or `OFL.txt` beside this file | With `std.ui` |
| The dictionary and transforms of Brotli | `lib/std/ui/ui_woff2.h` | MIT, below | With `std.ui` |
| Hyphenation patterns of American English | `lib/std/ui/hyphens_en.ppl` | Notice below | With `std.ui` |

`selfhost/embed.ppl` and `selfhost/jsgen/embed.ppl` hold `lib/` again, so these parts are
in `pplc` itself too.

## Not in the sources

These are used only when they are installed, or put beside `pplc` by a script in `tools/`:

- **SDL3**, zlib license, for windows. `tools/linux_sdl.sh` and `tools/windows_sdl.sh` put
  its license beside it, as `SDL3-LICENSE.txt`. The library for `-static` programs on Linux
  also holds the client libraries of X11, which have licenses of their own.
- **SQLite**, public domain, for `std.sql.sqlite`.
- **OpenSSL**, Apache License 2.0, for `std.tls` on systems other than Windows.

## Unicode License v3

> UNICODE LICENSE V3
>
> COPYRIGHT AND PERMISSION NOTICE
>
> Copyright © 1991-2024 Unicode, Inc.
>
> NOTICE TO USER: Carefully read the following legal agreement. BY
> DOWNLOADING, INSTALLING, COPYING OR OTHERWISE USING DATA FILES, AND/OR
> SOFTWARE, YOU UNEQUIVOCALLY ACCEPT, AND AGREE TO BE BOUND BY, ALL OF THE
> TERMS AND CONDITIONS OF THIS AGREEMENT. IF YOU DO NOT AGREE, DO NOT
> DOWNLOAD, INSTALL, COPY, DISTRIBUTE OR USE THE DATA FILES OR SOFTWARE.
>
> Permission is hereby granted, free of charge, to any person obtaining a
> copy of data files and any associated documentation (the "Data Files") or
> software and any associated documentation (the "Software") to deal in the
> Data Files or Software without restriction, including without limitation
> the rights to use, copy, modify, merge, publish, distribute, and/or sell
> copies of the Data Files or Software, and to permit persons to whom the
> Data Files or Software are furnished to do so, provided that either (a)
> this copyright and permission notice appear with all copies of the Data
> Files or Software, or (b) this copyright and permission notice appear in
> associated Documentation.
>
> THE DATA FILES AND SOFTWARE ARE PROVIDED "AS IS", WITHOUT WARRANTY OF ANY
> KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
> MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT OF
> THIRD PARTY RIGHTS.
>
> IN NO EVENT SHALL THE COPYRIGHT HOLDER OR HOLDERS INCLUDED IN THIS NOTICE
> BE LIABLE FOR ANY CLAIM, OR ANY SPECIAL INDIRECT OR CONSEQUENTIAL DAMAGES,
> OR ANY DAMAGES WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS,
> WHETHER IN AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION,
> ARISING OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THE DATA
> FILES OR SOFTWARE.
>
> Except as contained in this notice, the name of a copyright holder shall
> not be used in advertising or otherwise to promote the sale, use or other
> dealings in these Data Files or Software without prior written
> authorization of the copyright holder.

## Brotli

> Copyright (c) 2009, 2010, 2013-2016 by the Brotli Authors. Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated documentation files (the "Software"), to deal in the Software without restriction, including without limitation the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, and to permit persons to whom the Software is furnished to do so, subject to the following conditions: The above copyright notice and this permission notice shall be included in all copies or substantial portions of the Software. THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.

## Hyphenation patterns

> Copyright (C) 1990, 2004, 2005 Gerard D.C. Kuiken. Copying and distribution of this
> file, with or without modification, are permitted in any medium without royalty provided
> the copyright notice and this notice are preserved.
