# pide, an IDE for PPL, and its tools

An IDE written in PPL with std.ui, for programs in PPL. The widgets that it
needs are part of std.ui (`ppl.md`, section 19.15), so other programs can use
them too.

## How it is made

- **The code editor is in std.ui**, not in the IDE.
- **pide knows no DSL.** What a block needs beside its text, its colors too,
  comes from its plugin, over one interface (`ppl.md`, sections 14.10 and
  14.20). The colors of PPL come from the editor.
- **Its own screens are `<:ui` blocks.** The syntax has brackets and is the same
  for every output. There is no code in a block: it names handlers that are
  PPL code, and nothing updates by itself.
- **It knows ocak**, the web server (`ocak.md`), and helps to put a web project
  on one.
- **Tools are programs of their own,** which run alone or docked in pide
  (`ppl.md`, section 19.15, Docking), such as `phyre-sqlite` and `phyre-mysql`.
- **Docked means a process, not a library:** the tool draws into pide over a
  pipe, so a tool that crashes takes nothing with it.
- **git is in pide itself,** and no tool: a branch or a pull changes the open
  files, and what is not saved has to be asked about before. `pide/git.ppl` runs
  git and knows no window.

## Not built

- A debugger and a terminal in a panel.
- Tools for PostgreSQL, for HTTP requests and for SFTP.
- Other languages: PHP, Rust and Java. A language server works the same way for
  each, so mostly the colors of the code differ. For PHP also opening a folder
  that is there, and running with php-fpm behind ocak.

## What pide does

In its own repository, [pide](https://github.com/kogudey/pide):
`pplc -c project.ini --release -o pide` there builds it, once the plugins are installed (`tools/install.sh`).

- **Start:** `pide [folder] [file…]`; without a folder it opens the last one,
  with the files, tabs and panes as they were left.
- **On the screen:** the files at the left with the outline below them,
  the open ones and the docked tools on tabs, and below them the panel with the output and the problems.
- **Files:** new, another name, delete (menu of the right button in the
  tree). Closing a tab, the window or the folder asks about changes.
- **Building:** Build and Run save everything first. The build reads
  `project.ini`; in a folder without one it checks the shown file, and
  Run runs it. The
  messages of pplc become a table, and Enter or two clicks lead to the place.
- **git:** the tab "Git" at the left (Ctrl+Shift+G) is there beside "Files". pide runs the `git` that is
  installed, so its settings, hooks and keys count.
  - **Changes:** each file has a box, and what is ticked is in the next commit, as `git add` puts it there. A line in the
    box: only a part of the changes is. A click shows them on a tab, two clicks open the file, and the right button has
    "Roll back…", which takes files back to the last commit and deletes those that no commit has. It asks before.
  - **Committing:** a message and Ctrl+Enter. When a file changed after it was ticked, pide asks which of the two it is.
  - **Branches:** a click on the name of the branch lists them all, the last used first, and after them those of the
    server that are not here. Typing leaves those that have what is typed; several words may be in any order. The one that
    is just that comes first, then those that start so. Enter or a click goes to it. The last line makes a new branch, with
    the name that was typed; "New branch…" is in the "…" menu too. Escape, or leaving the field, puts the name of the
    branch back.
  - **Pull** fetches first. When there are commits on both sides it does what `pull.rebase` says, or else asks: merge or
    rebase. **Push** makes the branch on the server when it is not there. Nothing is ever forced.
  - **Conflicts:** when git stops, the files with both sides are first in the list, and the page has Continue and Abort.
  - **History:** the commits of the branch, 200 at a time; a dot is before those that no server has. A click shows what a
    commit changed, in all files, and Enter there opens the file at the line.
  - **Reverting** takes back what one commit did, with the right button. When a server has the commit, a new one undoes it;
    else it is dropped, and those after it are made again. It is the commit that counts, not the branch: one that is not
    pushed yet is dropped also from a branch that was pushed before. When later commits changed the same places, pide says
    which files those are, and all stays as it was. What is not committed has to go first.
  - **Cherry-pick:** over the history one can choose another branch, with the same search, and sees the commits that are there and
    not here. The right button brings one or more over, the oldest first. When one does not fit, the page has Continue and
    Abort.
  - **Stashes:** "Put the changes aside…" with a title, with new files or without. Apply brings them back, with the ticks
    that there were; Pop takes them out of the list too, unless not all fits; Delete asks first.
  - **What is not saved** in the open files is asked about before a branch, a pull or a commit.
  - **Logins:** when a server wants one, pide asks once for the user and the password or token, and git goes on. Many
    servers take only a token; for those that pide knows, a button opens the page that makes one. When the login is wrong,
    pide asks again. Every repository of that server uses it.
    - **Where it is kept:** pide knows it until it ends. With "Remember it", it is in `logins.json` beside the settings
      once the server took it. Only this user can read that file (0600), but it is not encrypted. When git's settings name
      a store (`credential.helper`), git keeps it there and pide writes nothing.
    - **"Forget the login…"** in the "…" menu does away with the login of the branch's server, also in git's store, as
      when it has no right to push.
    - **SSH:** pide asks for the passphrase of a key and knows it until it ends; it is never written down. For a server
      that ssh never saw, pide shows its fingerprint and asks whether it is the right one.
    - **How:** git and ssh start `pide` for a question (`GIT_ASKPASS`, `SSH_ASKPASS`), which gets the answer over a socket
      that only this user can reach. No password is in a command, in the environment or in the address of the server. A
      program that the user set for this (`GIT_ASKPASS`, `core.askPass`) goes on asking in its place.
  - **Folders from elsewhere:** the settings inside a repository can name programs that git runs on its files. A clone brings
    none, but an unpacked folder can: pide shows them and looks at the files only when the user says so.
  - In the tree, files that changed and their folders have a color, and the line at the bottom has the branch.
- **Keys:** Ctrl+B build, F5 build and run, Shift+F5 stop, F8 next problem,
  Ctrl+F, F3 and Shift+F3 search, Ctrl+L go to a line, Ctrl+M the other
  bracket, Ctrl+E the files, Ctrl+Shift+G git, Ctrl+J the panel, Ctrl+S and Ctrl+Shift+S save.
- **The project:** two clicks on a `project.ini`, or Build, Project…, show its
  parameters in a window: name, version, kind (program, site or pages), start
  file and edition; memory and the limit of embedded files; and the plugins
  of its DSLs with their settings. It says what the compiler would refuse.
  - Only the lines that change are written: comments, the order and keys that
    the window does not know stay. A project without `language` gets the line.
  - "Edit as text" there, or "Open as text" in the menu of the tree, opens
    the file itself. When it is open on a tab, the window works on that text,
    with what is not saved yet, and Undo there takes its changes back.
  - Build, Project… makes the file in a folder without one.
- **New projects:** File, New project… (Ctrl+Shift+N) asks for the kind, a
  name and a folder, and shows the path that it will make. The folder is that
  beside the open project at first. `pplc new` writes the files, so the same
  projects can be made without pide. Then pide opens the project with the file
  to begin with. What is there already is never written over. For a program
  with a screen it also asks where that shows itself: in windows, in a terminal
  or in either (`screen` in `project.ini`).
  - The folder that "Browse…" gives is the project itself when it is empty,
    and else the project gets a folder of its name in it.
- **Library:** the tab "Library" below the code (Search, "In the library…",
  Shift+F1, with the word at the caret) has the modules of the project and of
  the library and the types of the language. Of the words in its field all have
  to fit, in any order: a name, its module, its description, or what it is
  called in other languages. Beside the list is the description. "Insert" puts
  the name in at the caret, with the import that it needs; two clicks do the
  same. "Show the source" opens it, that of the library only to read. It is
  what `pplc doc --json` says.
- **Insert block:** the menu of the right mouse button has the blocks of the
  plugins, where the caret is in none. One that is chosen there opens the
  designer of its plugin beside it, when that has one; the menu Insert and
  the shortcuts only put the block in.
- **Panels of plugins:** a DSL plugin can have a panel for its blocks
  (`spec/ppl.md` section 14.20), which shows beside the code. pide knows none
  of them by itself. The right mouse button in a block has those that fit, and
  View, with the title of the panel (Ctrl+Shift+U), opens the first one for the
  block at the caret, or else for the first block of the file that has one.
  - pide knows of a panel when `pplc lsp` has checked a file with such a block.
  - The line above it has its name, the file and the line of the block,
    "Without the code", which gives the panel all the room, and Close.
  - It is a program of its own: when it ends or crashes, a click there starts
    it again.
- **UI designer:** the panel of the `ui` plugin, in `plugins/ui_view`. It
  shows the screen that the block describes beside
  the code, with its outline. The text is what counts: the picture is made
  again after each change of it, also while the block has mistakes.
  - A click on a component, or on its line in the outline, marks it in the
    text; the caret in the text marks it in the picture. A tab or a dialog
    comes to the front when something in it is picked.
  - **Styles:** the `<:css` blocks of the project's files that use std.ui, and
    the default theme. Blocks with `$variables` are left out, and it says so.
  - **Classes of the program** show as their own `<:ui` block, or as the
    class of std.ui that they extend, else as a box with the name. What code
    adds, such as the columns of a table, does not show, and a `$variable`
    is its name.
  - **Properties:** the panel beside the outline has the name of the picked
    component, what it can be given where it stands, and its events. Those
    that the block gives are darker, and a grey text is what holds without
    one. A change rewrites only its place in the block; an empty field takes
    the property out.
    - `$title` in a field is a variable, `"$title"` in quotes the text, and
      `\n` an end of a line. A list has one text on each line.
    - Fields for texts change the block while the user types, all of it one
      step of Undo; others with Enter or when the field is left.
    - An event offers the methods of the class that can handle it. For a
      class of the program the panel has what its constructor takes.
    - Another name goes through the language server, so that the code that
      uses the component, as `this.login.email`, changes with the block in
      every file. One that cannot be, as a name that is taken, stays in the
      field with the reason. **Default:** a first name, taking the name away,
      and any where no server helps change only the block.
    - **To know:** a form matches its inputs with the fields of a record by
      their names while the program runs. After renaming an input, give it
      `field: "email"`, or rename the field of the record too.
  - **Adding:** the tab "Add" has the components, and the classes of the
    project that can stand in a screen. Two clicks or Enter put one into the
    picked component, or after it when that holds nothing; with the mouse it
    is dragged to its place in the picture, where a green line or frame shows
    where it would go. Escape gives it up.
  - **Moving:** a component is dragged in the picture in the same way, or goes
    up and down with Alt and the arrow keys. It is placed between others and
    not at a point: std.ui lays out by rows and columns.
  - **The menu** of a component, in the picture and in the outline, also has
    Duplicate (Ctrl+D), where the second one has no names, and Delete.
  - **Handlers:** two clicks on a component, or `→` beside an event, go to the
    method that handles it. When there is none, the block gets its name, as
    `click: save_clicked`, and the class an empty method at its end. **Default:**
    that is two steps of Undo, or three when `import std.ui;` was missing.
- **HTML designer:** the panel of the `html` plugin, in `plugins/html_view`.
  It works as the UI designer does, with the elements of HTML, and shows the
  block with the engine of the browser.
  - **Styles:** those that the block names itself with `<link>` and `<style>`.
    A part of a page takes them, and the attributes of `<html>` and `<body>`,
    from the block of the program that has a `<head>`: the one in the same
    file, else the one in the nearest folder. Addresses lead to the folder
    `public` of the program first, as on the site. Nothing comes from the
    network, and no script runs.
  - **What the program fills in** shows as its name in braces. What is there
    for each item, `prop=*name`, shows three times, and what is there only
    without items, `prop=!name`, only while it is picked.
  - **Width:** as wide as the panel, or as a phone, a tablet or a computer,
    made smaller to fit.
  - **Properties:** the text, `prop`, and the attributes that go with the
    element; "more" takes any other, as `data-id=5`. Another name for a
    `prop` changes the block alone, and the panel says so: code that uses
    the old one shows as wrong.
  - Two clicks on an element go to its text.
  - **Elements of the program:** classes that extend `html.custom_element`
    are at the top of "Add", from all files of the program. They show with
    what their blocks have, and their properties are the values that they
    take. The panel says which import the file needs for one.
- **What is dragged** in a designer has a sign with its name beside the mouse,
  with a green edge where it can be let go.
- **`</`** in an html block, and in a file of HTML or XML, gets the name of the
  tag that is open there and its `>`.
- **Language servers:** `pplc lsp` for `.ppl` files, and for others the one of
  the settings whose files fit, over standard input and output. A server
  starts with its first file and ends with the last one.
  - **While you type:** what is wrong is marked in the text and listed under
    Problems, without a build. What a build said about a file goes when the
    server has looked at it again.
  - **The status bar** says what a server works on, as "Checking pide…", with a
    mark that turns. **Default:** after half a second, so that it does not
    flicker while you type. The rows of Problems are paler meanwhile. A server
    that ended for good, or did not answer for 30 seconds, stays named there,
    and a click starts it again.
  - **The mouse on a word** shows what is wrong there and what it is.
  - **Words:** a list comes at the first letter of a word and after signs such
    as `.`; Ctrl+Space asks for it. pide does not wait for it: letters typed
    meanwhile choose in it.
  - **The tip of a call:** when a function or method that takes values is chosen
    from the list, a tip above its name shows its parameters while they are
    typed. It goes with the `)` that ends the call, with Escape, or when the
    caret leaves the row.
  - **F12** or Ctrl with a click goes to the declaration, and Alt+Left back.
  - **F2**, or Rename… in the menu of the text, asks for another name for what
    is at the caret and gives it that in every file, where the server allows
    it. Files that are not open come on tabs behind the one that shows, and
    nothing is saved, so that Undo works in each of them; Ctrl+Shift+S saves
    all. Nothing changes when one of the files cannot be opened, or when the
    text changed meanwhile. While it works, which takes seconds in a large
    project, a window with a moving bar says so and keeps the text as it is;
    Cancel or Escape stops it, and then nothing changes. **Default:** the
    window comes after 150 milliseconds, so that a quick one shows none. In
    the tree F2 renames the file, and in the UI
    designer it goes to the field with the name.
  - **Ctrl+.**, or Quick fix in the Edit menu, puts right the mistake at the
    caret or, when there is none, on its line: a misspelt name gets the one
    that was meant, and a missing `import` is added. It is done at once when
    there is one way; when there are more, a menu at the caret asks which.
    Nothing is saved, and Undo takes it back. Language servers of other
    languages can offer changes too; pide makes only changes of text and
    does not run a server's own commands.
  - **The outline** below the files shows what the file on the tab declares,
    and marks what the caret is in. A line that is picked shows its place in
    the text, and Enter or two clicks go there. What was closed stays so.
    View, Outline (Ctrl+Shift+E) hides it, which the folder remembers.
  - **Formatting:** Edit, Format the file (Shift+Alt+F) puts the file in the
    style of its language, for PPL that of `pplc fmt`, as one step of Undo.
    With the setting "Format files when they are saved", off by default, a
    file is saved, formatted and saved again, so that no server holds up
    saving. A file with mistakes stays as it is.
  - **Colors** of DSL blocks come from the server, and all colors of files that
    pide has none for.
  - One that ends by itself is started again three times. After a change of
    `project.ini` the servers start anew.
  - **In `<:ui` blocks** the list has the properties, events and components
    that fit at the caret, also the classes of the program. After a property
    is chosen the next list comes at once: the methods that can handle an
    event, `true` and `false`, components, and variables of the right type
    with their `$`. The mouse on a component, a property or an event shows
    what it is. The plugin of the DSL says all this (`spec/ppl.md` section
    14.10).
  - **In other blocks** it is the same: `css` offers properties, their words,
    colors, states and `--names`; `html` elements, attributes, their values,
    what is still open after `</`, and the program's variables in braces;
    `regex` what goes after a `\`, `(?` and `[:`; and `shell` programs, their
    options, files and variables.
  - **Not yet:** places in `std`, whose source is inside pplc.
- **Searching in all files:** Search, Find in all files… (Ctrl+Shift+F) opens
  the tab "Search" with what is picked in the text. The places come by files
  while the search goes on, in small steps, so that pide stays usable; Enter
  or two clicks go to one.
  - **What:** a text, in any case unless "Match case"; "Whole words"; or a
    pattern of `std.regex`, for one line at a time.
  - **Where:** all files of the folder, as they are on their tabs when they
    are open. The field for files takes `*.ppl docs/* !*_test.ppl`: a pattern
    with a `/` is for the whole path, and one with `!` takes files out. Names
    that start with a dot, links, files over 4 MB and files that are not text
    are left out, and it stops at 5000 places.
  - **Replacing** asks first and says how much. Delete takes a place, or a
    file, out of the list before. In a pattern's replacement `$1` is a group.
    Open files change on their tabs, each as one step of Undo, and are not
    saved; others are written at once. "Take back" undoes the last replacing,
    but not in files that changed since. A line that is another one by then
    is left alone.
- **Files that other programs change:** pide is told by the system when a
  file of the tree or of a tab changes, as after `git pull`, and sleeps until
  then (`std.fs.notify`; where the system tells nothing, it looks every
  second). Watched are the folders that were opened in the tree, not all below
  the project, so a large folder opens as fast as a small one. A file without changes here is read again, as one step
  of Undo with the caret where it was; for one with changes it asks.
- **pide in a terminal:** `pide -terminal`, or `pide` where there is no display.
  The terminal is a second screen for std.ui, over a library of its own
  (`std.terminal`) and not over ncurses or newt.
  All of pide is there, the UI designer too. Older terminals cannot tell Ctrl+Shift
  with a letter from Ctrl with it; the menus (F10) have all that those keys do.
- **Programs whose screen is a terminal** (`screen = terminal`) cannot run in
  Output. F5 opens them in a program that shows a terminal: the command in the
  settings, under Languages, or else the first one that is installed. pide in a
  terminal gives them its own until they end, also those with `screen = both`.
  Either way "Press Enter" comes at the end, so that what they wrote can be read.
- **On Windows** pide is the same program, for 64-bit Windows 10 and later. The
  installer of PPL (ppl.md, section 15.4) brings it and puts it into the Start
  menu. What differs there:
  - **Settings** are in `%APPDATA%\pide\settings.json`. Paths may be typed with
    `\` or `/`, and the ending `.exe` of a program may be left out.
  - **Programs whose screen is a terminal** open in a console window of their
    own, which waits for a key at the end; a command in the settings, such as
    that of another terminal, takes its place.
  - **Web projects** can be written, with mistakes, lists and tips as elsewhere,
    but not built, run or deployed: sites are not made for Windows, and
    deploying needs `std.net.ssh`.
  - **Files that other programs change** are looked for every second.
- **The ends of lines** stay as they are in a file: one whose first line ends with
  `\r\n` is saved so, on every system.
- **Web projects:** F5 builds the site (`pplc -c . --site`, as for ocak), starts
  a small server for it, and shows it in the browser. Each change that is saved
  builds it again, and the new library takes the place of the old one: no
  request is lost, and the address stays. F5 again shows the site in the
  browser, and Shift+F5 stops it.
  - **The server** is pide itself, started as `pide --serve <folder of the static
    files>` without a window, so a site that crashes does not take pide along. It
    ends when pide does. It is on this computer only, at port 8080 or the next
    free one, with one request for each connection and no TLS.
  - **As in ocak:** the site's code runs through the same boundary
    (`lib/runtime/ppl_site.h`), a route comes before a file of `public/` and that
    before the route `*`, and `init()` and `shutdown()` run. `public/` is read
    for each request, so a change there needs no build.
  - **What goes wrong:** a build that fails, or an `init()` that does, leaves the
    last site in place, with the mistakes in Problems. A panic answers its
    request with 500 and what happened, and the site starts again. What the site
    prints and logs is in Output.
  - **What is watched:** what is saved in pide, and `.ppl` files and
    `project.ini` that other programs change in a folder that was opened in the
    tree.
  - **Not yet:** WebSockets; a browser that shows a change by itself.
- **The memory report:** Build, View memory report saves all files, has `pplc` look at the project and opens the tab
  "Memory" with what `--memory-report` says (`spec/ppl.md` section 15.5). Nothing is built for it, and pide goes on
  meanwhile; "Stop", or Shift+F5, ends it.
  - **What shows:** the lines that make the compiler count objects, those of the project's own code first. Then come
    those of the library that concern objects of the project, and those of the library alone. In each part the ones with
    a check for cycles are on top, then the ones with more objects. In a line are how to avoid it and the objects.
  - **A click** goes to the line, as Enter does; Alt+ArrowLeft goes back. A file of the library is inside `pplc` and does
    not open.
  - **It is of the code as it was:** when a file changes, the tab says so, and the menu or "Make again" makes a new one.
  - **With mistakes** in the program there is no report; they are in Problems.
  - **Not in a page:** programs there are JavaScript, whose engine frees the objects.
- **Deploying:** Build, Deploy… puts a web project on a server with ocak
  (`spec/ocak.md`, On-demand compilation). It asks for the server and the name of the
  site there, saves all files, and goes on beside the window; Output shows each step.
  - **What happens:** pide logs in over SSH, zips the project, uploads the zip into
    the server's folder `deploy/`, waits for ocak's log of the build, shows it and
    waits for the log of the start. Mistakes of the compiler there are in Problems, at
    the place in the file here. It says "on" the server only when ocak has started
    the site; when the build or its `init()` fails, the server keeps the site it had.
    The zip is removed from the server after the build.
  - **An account for SFTP is enough,** as ocak's users have. Shift+F5 stops it; what
    was uploaded by then is built all the same.
  - **What stays here:** names that start with a dot (`.git`, `.env`),
    `node_modules`, links, databases (`.db`, `.sqlite`, `.sqlite3` and their `-wal`,
    `-shm`, `-journal`), `.log`, `.tmp`, `~`, and what was compiled (`.so`, `.o`,
    `.a`). Output names what was left out.
  - **The project remembers** its server and site in `deploy.ini`, as `server = My
    host` and `vhost = www.example.com`. ocak reads the second one. It has no address,
    user or password, so it may be in git; another computer needs a server of that name.
  - **The servers** are in `servers.json` beside the settings, for all projects. The
    file is for this user only (0600), as it may have a password. A password is
    written only with "Keep the password", not encrypted; else pide asks for it and
    knows it until it ends. Without a key or password, the keys that `ssh` finds and
    the agent are tried.
  - **A server that is new to this computer** shows the fingerprint of its key, and
    "Cancel" is what Enter does. One whose key changed is refused.
  - **The host must allow** the DSLs that the site has blocks of (`dsl_plugins` in
    ocak's `compile`); the project's own plugins do not run there.
- **Settings:** File, Settings… (Ctrl+,). What changes there shows at once,
  Cancel takes it back, and OK writes it down.

  | Tab | What it has |
  | --- | --- |
  | Look | The theme (as for all programs, or Haiku or Windows 11, each light or dark), the font and its size, and how letters are smoothed |
  | Editor | The font of code and its size, how wide a tab is, and whether Tab writes tabs |
  | Colors | 18 colors of the window and of code, for light and dark apart |
  | Languages | Where pplc is, which is the language server of `.ppl` files too, and the servers of other languages: the files, as `*.php *.phtml`, and the command |
  | DSLs | Plugins of DSL blocks that are not installed with pplc, by name |
  | Tools | The programs in the menu Tools |
  | Servers | The computers with ocak that sites are put on: a name, the address and port, the user, a private key or a password, and the folder for uploads |

- **Plugins that a project brings** in `[dsl]` of its project.ini do not run
  when the folder is only opened (`spec/ppl.md` section 14.11). A window shows
  each one: its path, whether it lies in the folder of the project, its size,
  when it changed, its SHA-256, and that it is not signed. "Do not run them" is
  what Enter and Escape do; "Trust and run them" holds until the file changes,
  or, with "I build it myself", for good. After a no, Build asks again and does
  not start without a yes.
- **Plugins of DSLs:** the ones installed with pplc need no setting (`spec/ppl.md`
  section 14.4). Those from the settings go to pplc with `-dsl:name`, for each
  one that the project's `project.ini` does not name in `[dsl]`.
- **The file** is JSON, in `$PIDE_SETTINGS`, or else `pide/settings.json` in
  `$XDG_CONFIG_HOME` or `~/.config`. It also has the folders of the last
  times and how they were left.
- **The window** opens as large as it was when pide was quit, and maximized if
  it was. Taking that back gives the size from before. It is one size for all
  folders. On a smaller screen than the last time the window is made to fit.
  Where it is on the screen is up to the window manager. In a terminal, the
  size of the terminal is not kept.
- **Default:** files are UTF-8; one that is not, or that holds zero bytes, is
  not opened.

## Open

- **Programs of std.ui in a browser:** an idea for after everything else
  (`notes/ui-in-the-browser.md`).
- **Deploying:** going back to an earlier build of a site from pide. ocak has it
  (`rollback`), but only for its admin.
