# PPL examples

Small programs that use the standard library. Each one compiles and runs
with the compiler in this repository; `cargo test --test examples` checks
that they still do.

Two of them are whole programs, and a good place to see how the parts fit together:

| Project | What it is |
| --- | --- |
| [`shop/`](shop/README.md) | A website with products, a cart, customers and an admin: `<:html` and `<:sql` blocks, sessions, roles, forms and pictures |
| [`shop_walk/`](shop_walk/test.sh) | A test that walks through that website over HTTP, as a visitor, a customer and the admin |
| [`shop_desk/`](shop_desk/README.md) | A desktop program for the same shop, with `<:ui` blocks and the same library for the database |

The others each show one thing.

| File | Shows |
| --- | --- |
| `hello.ppl` | A first program: records, text, errors with `if (x is)` |
| `collections.ppl` | String, array, map and set methods |
| `files.ppl` | `std.fs`, `std.io` streams and `std.path` |
| `programs.ppl` | Running programs with `std.process`, settings with `std.env` |
| `dates.ppl` | `std.time`: zones, dates, durations, formats |
| `json_demo.ppl` | `std.json`: typed decode and encode, and `json.value` |
| `numbers.ppl` | Number methods, `std.math` and `std.random` |
| `reflection.ppl` | Attributes and `std.reflect` |
| `sqlite_basics.ppl` | SQLite: tables, `?` parameters, plain rows |
| `sqlite_records.ppl` | SQLite: rows as records, a transaction, errors |
| `todo.ppl` | A to-do app in a SQLite file, with a JSON export |
| `echo_server.ppl` | A TCP server and client with `std.net` |
| `testing.ppl` | `test` blocks and `std.test` |
| `dsl/` | A project with `<:regex …:>` and `<:shell …:>` blocks and their plugins |
| `sql/` | A project with `<:sql …:>` blocks and tables from a `.sql` file: a search with many conditions, a tree of categories, window functions, stock taken only when there is enough, an export with chosen columns. It needs the sql plugin (`tools/install.sh`) |
| `terminal/` | A screen in the terminal: colors, frames, keys, the mouse and pastes: std.terminal |
| `ui_table/` | 20,000 rows of an SQLite query in a table, searched, filtered, sorted and edited, with each row written to the database when the user leaves it: std.ui and std.sql |
| `ui_edit/` | A table of the program's own rows that the user edits, with Save and Undo and filters in the heads: texts, dates, money, choices, suggestions and checkboxes |
| `ui_contacts/` | A text field that finds one of 5,000 contacts, one that takes only what its list has, and a list to choose several from: `autocomplete` and `multi_select` |
| `ui_editor/` | A small text editor: a menu bar with shortcuts, a text area with scrollbars, a search, and files opened and saved |
| `ui_settings/` | A window of settings: tabs, a list with colors, a color control, dropdowns, a group and a slider |
| `ui_themes/` | One of each control, with the look changed while it runs: Haiku or Windows 11, light or dark, and the accent color: `look.of` |
| `ui_transition/` | What moves with `transition`: curves beside each other that say when they are there (`transitionend`) or turned around (`transitioncancel`), cards under the mouse, and a note that goes and comes slowly |
| `ui_animation/` | What moves by itself with `@keyframes`: a spinner, dots, a caret, a bar without an end, and a note that drops in and shakes |
| `ui_smooth/` | A list that glides to a place (`scroll-behavior: smooth`), and panels that open to the height of their text (`interpolate-size`, `calc-size()`) |
| `ui_choices/` | A form with toggles that fill a record, dividers, and a button that counts down |
| `ui_fetch/` | A form that is filled with what a server answers, while the window goes on, also as a page with ppljs: `std.ui.fetch` and `form.fill` |
| `ui_icons/` | Icons in a toolbar, menus, a table and the taskbar, and a menu for the right mouse button, with the PNG files inside the program |
| `ui_files/` | The folders and files of the disk in a tree, each folder read when it opens: `tree` |
| `ui/` | A to-do list in a desktop window: std.ui and `<:css …:>` blocks |

Run one with `pplc run examples/sqlite_basics.ppl`, or the tests with
`pplc test examples/testing.ppl`. The SQLite examples need the SQLite
library and its header (`libsqlite3-dev` on Debian and Ubuntu).

`todo.ppl` keeps `todo.db` in the current folder:

    pplc build examples/todo.ppl -o todo
    ./todo add "Buy milk"
    ./todo add "Write the report" 2026-12-18
    ./todo list
    ./todo done 1
    ./todo export todo.json

`dsl/` names its two plugins in project.ini, as a project does with plugins
of its own; without those lines it would use the installed ones. They are PPL
programs too. Build them once, then the project:

    cd examples/dsl
    mkdir -p plugins
    pplc build ../../plugins/regex.ppl -o plugins/regex
    pplc build ../../plugins/shell.ppl -o plugins/shell
    pplc -c .
    ./log_report

`html/` needs the html plugin, and the compiler written in PPL:

    cd examples/html
    mkdir -p plugins
    pplc build ../../plugins/html.ppl -o plugins/html
    pplc -c .
    ./shop_page

`ui/` is a to-do list in a window, with std.ui. It needs the css plugin, which
`tools/install.sh` installs with pplc, the compiler written in PPL, and SDL3
with its headers where it is built (`libsdl3-dev` on Debian and Ubuntu,
`sdl3` in Homebrew):

    cd examples/ui
    pplc -c . -o todo
    ./todo

`ui_edit/` is a table to edit, without a database. It is built in its folder
as `ui/` is.

`ui_table/` shows the 20,000 rows of an SQLite query in a table. It is built
in its folder as `ui/` is, and also needs SQLite with its header
(`libsqlite3-dev`); it writes `members.db` in the folder it runs in.

`ui_contacts/` offers the contacts of an SQLite query while the user types.
It is built as `ui_table/` is, and writes `contacts.db`.

`ui_editor/` edits a text file, `./editor notes.txt`, with undo, line
numbers and colors for PPL. Its window is a `<:ui` block, so it needs the ui
plugin too, which is installed with the css plugin. The rest is as for
`ui_table/`.

`ui_dock/` shows other programs of std.ui on its tabs, as
`./ui_dock ../ui_editor/editor`. It needs no plugin: `pplc -c . -o ui_dock`.

`ui_settings/`, `ui_choices/`, `ui_icons/`, `ui_themes/`, `ui_transition/`, `ui_animation/`, `ui_smooth/` and `ui_files/` are built as `ui_table/` is.

`ui_fetch/` needs the css and the ui plugin, OpenSSL and a network. The top of
its `main.ppl` says how to build it, as a program and as a page.

`http/` is a small web server: controllers, a page from the html plugin and
data from SQLite. It needs the html plugin, the compiler written in PPL,
and SQLite with its header where the program is built:

    cd examples/http
    mkdir -p plugins
    pplc build ../../plugins/html.ppl -o plugins/html
    pplc -c .
    sqlite3 shop.db "create table products(id integer primary key, name text not null, price integer not null, stock integer not null, note text); insert into products values (1, 'Pen & ink', 250, 12, null), (2, 'Notebook <A5>', 400, 3, 'last ones');"
    ./shop_server shop.db 8080

Then open http://127.0.0.1:8080/ in a browser; `/product/2` gives one
product as JSON.
