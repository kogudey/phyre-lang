# PPL: DSL blocks and plugins

The blocks that come with PPL, for regular expressions, shell commands, SQL and HTML, and the protocol for plugins of your own. How a block is written stands in language.md, sections 14.1 to 14.6. The blocks are frozen with 1.0; the protocol (sections 14.7 to 14.12, 14.20 and 14.21) may still change.

### 14.7 Plugin process

The compiler starts each plugin once per build, and the language server starts it once per editor session. It passes no command-line arguments. The two sides exchange JSON messages over standard input and output, and the compiler ends the session with `bye`.

- **Framing:** each message is one JSON object on one line, in UTF-8, ending with a newline. JSON escapes the newlines inside block text, so a plugin reads a line and parses it.
- **Requests and answers:** the compiler sends every request with an integer `id` and a `type`. The plugin answers each one with the same `id` and no `type`. A plugin never sends a message it was not asked for.
- **Growth:** both sides ignore fields they do not know, so either side can add fields without breaking the other. A change that older plugins could not handle raises the `protocol` number.
- **Positions:** lines and columns count from 1. Columns count Unicode characters, not bytes.
- **Standard error:** free text for logs. The compiler shows it with `--verbose` and never parses it.
- **Mapping generated code:** errors in generated code point back to the block line that produced them. The plugin marks this with `#line N` lines in its code, where N is a line inside the block; without them, errors point at the block's first line.
- `#line N C` says that the next line of the code, and only that one, is an exact copy of the block's text from line N, column C on. An error in it, its type on hover, go to definition and renaming then have their exact place in the block. For every other line the compiler shows the line of code as a note under the error.
- **Declared names:** a field that the generated code declares under a name marked with `#line N C`, as each named component of a `ui` block is, is declared there for the language server: the name in the block and every use of it can be renamed together, go to definition leads to the block, and completion after a dot offers it. A plugin that uses such a name again, as for a property that names another component, writes it as code with a mark of its own.
- The message and field names in section 14.8.

### 14.8 Messages

A session has these requests: `hello`, `generate`, `expand`, `offer`, `tip` and `bye`.

#### hello

The compiler sends it first.

```
{"id":1,"type":"hello","protocol":1,"compiler":"0.1.0","project_dir":"/home/k/app","project":"shop","name":"sql","purpose":"build","settings":{"dialect":"mysql","db":"sql"}}
```

| Field | Meaning |
| --- | --- |
| `protocol` | The protocol version, 1 for this specification |
| `compiler` | The compiler's version |
| `project_dir` | Absolute path of the project directory |
| `project` | The project's name in `project.ini`, or `""` |
| `name` | The name the plugin is registered under, so one executable can serve several DSLs |
| `purpose` | `build` or `editor` |
| `settings` | The plugin's settings from `project.ini` and `--dsl-set` (section 14.4), as an object of strings; empty when there are none |

The plugin answers with what it supports.

```
{"id":1,"protocol":1,"modes":[{"mode":"","type":"std.sql.block"},{"mode":"prep","type":"std.sql.block","live":true},{"mode":"reporting","combine":true}],"positions":["value"],"scan":[],"inputs":["sql/*.sql"],"generate":["from-source"],"tokens":true,"parallel":true}
```

| Field | Meaning |
| --- | --- |
| `protocol` | The version the plugin speaks. The compiler refuses a plugin that needs a newer one |
| `modes` | Every mode it accepts, marking with `"combine": true` each mode that sets no type and may be written beside other modes (section 14.1); `""` meaning no mode, each with the PPL type its value blocks produce (section 14.9). `"live": true` marks a mode whose block a variable stands for (section 14.9). `type` is `null` for a mode used only after `use`. |
| `positions` | `value`, `members` or both |
| `inputs` | The files it reads, as paths from the project directory with `*` in the last part, such as `sql/*.sql`; none when it reads no files |
| `generate` | Whether it writes source files (section 14.12): `true`, `false`, or the list of its generate parameters, the one to use when none is asked for first, as in `["from-source","from-list"]`. A plugin with no modes and only `generate` is allowed |
| `tokens` | Whether it can send editor tokens |
| `help` | Whether it answers `offer` and `tip` |
| `views` | What an editor can show beside its blocks (section 14.20); left out when there is nothing |
| `inserts` | The blocks that an editor offers to put into a text (section 14.21); left out when there are none |
| `parallel` | Whether it accepts several `expand` requests before answering |

A block whose mode or position the plugin did not list is a compile error at the block, and the plugin is not asked.

#### generate

Sent after `hello` and before any `expand`, on every build, when the plugin answered `generate` with `true` or a list (section 14.12).

```
{"id":2,"type":"generate","parameter":"from-source","inputs":["sql/orders.sql","sql/users.sql"]}
```

| Field | Meaning |
| --- | --- |
| `parameter` | The generate parameter to use, always one of those the plugin listed; left out for a plugin that answered `generate: true` |
| `inputs` | The plugin's input files after patterns are expanded, relative to the project directory, sorted |

The plugin answers with every file it generates, each time in full:

```
{"id":2,"files":[{"path":"user.ppl","code":"namespace app.db;\n\nrecord user {\n    int id;\n    string name;\n}\n"}],"errors":[]}
```

| Field | Meaning |
| --- | --- |
| `files` | Each with `path`, relative to the plugin's folder in `generated/`, and `code`, the whole file |
| `errors` | Each with `file` (an input file), `line`, `column`, `length`, `severity` and `message` |

Any entry with severity `error` means generation failed, and `files` is ignored.

#### expand

One request for each block.

```
{"id":7,"type":"expand","file":"src/users.ppl","line":42,"column":28,"mode":"","position":"value","target":null,"class":null,"revision":1,"tokens":false,"text":"select id, name from users where status=:status"}
```

| Field | Meaning |
| --- | --- |
| `file` | Source file, relative to the project directory |
| `line`, `column` | Where the block's text starts in that file. For a `src` block (section 14.1), `file` is the file that holds the text, and its text starts at line 1, column 1 |
| `mode` | The block's modes in the order written, joined with `:`, as in `prep:reporting`; `""` if none. `src` is never among them |
| `position` | `value` or `members` |
| `class` | For `members`, the name of the class or record as it is declared; otherwise `null` |
| `tokens` | Whether to send editor tokens |
| `translate` | `true` when the texts of the block are for translators, since its project or its library has a folder `po` (section 19.26): the plugin puts what people read into `__()`. Otherwise it is left out |
| `text` | The block text, unchanged |

The plugin answers:

```
{"id":7,"code":"new std.sql.query_of<_>(std.sql.pieces([…]), …)","type":"std.sql.query_of<_>","declares":"namespace shop;\n\nrecord _ {\n    int id;\n    ?string name;\n}\n","depends":[],"errors":[]}
```

| Field | Meaning |
| --- | --- |
| `code` | One PPL expression for `value`, or member declarations for `members`, with optional `#line N` lines |
| `type` | The block's own type when it is narrower than its mode's type; required when the mode's type contains `record` (section 14.9) |
| `declares` | PPL source of the record and class declarations the block needs, written like a generated file with its own `namespace` line. The compiler adds them before it checks types, so other files can use them. A type named `_`, or whose name starts with `_`, is named by the compiler (below) and declared in the namespace of the block's file; `_` in `code` and `type` refers to it |
| `depends` | Qualified names of the declarations this block used, so the block reruns only when one of them changes |
| `errors` | Each with `line`, `column`, `length`, `severity` (`error` or `warning`) and `message`, counted inside the block text. With `fix`, the text that puts it right in the place of those `length` characters, an editor offers that change; `title` says what it does, else it is "Change to …" |
| `tokens` | When asked: each with `line`, `column`, `length` and `kind`, counted inside the block text |

- Records from `declares` are not in declaration lists, so no `expand` answer depends on another. Two answers that declare the same qualified name must declare the same fields with the same types in the same order; otherwise both blocks fail.
- **Compiler names:** the compiler replaces a leading `_` with the file name, the function and the variable that holds the block, joined with `_`; a method adds its class name before its own. In `checkout.ppl`, `auto content = <:html … :>;` inside `fn show()` turns `_` into `checkout_show_content` and `_product` into `checkout_show_content_product`, and the names stay the same when lines are added above the block. Characters that a name may not hold become `_`. The variable is the one, or the field, whose initializer or assignment holds the block; a block that is returned or passed as an argument uses `block`. A block outside any function uses its class name, or nothing, in place of the function. When several blocks in one function get the same name, the later ones in source order add `_2`, `_3` and so on. A name already declared in that namespace is an error.

Any entry with severity `error` means the block failed, and `code` is ignored. Warnings are shown and the code is used.

- **What only a plugin's code may use:** a plugin does not know the variables and types around its block, so its code has two forms that a program cannot write. `__first(a, b, …, last)` is the first argument that names something, or else `last`: a plain name counts when a variable of that name is in scope, and `x.name` when `x` is a record or an object with a field `name`. And a block closure without `using (…)` takes the variables it uses, as a short closure does (section 10.4).

#### offer and tip

Only from the language server, and only to a plugin that answered `hello` with `help: true`: what fits at a place of a block, and what is there.

```
{"id":8,"type":"offer","mode":"","class":"login","line":2,"column":15,"typed":"","text":"\n    button ok [ cl ]"}
```

`line` and `column` are the place in the block's text, which may be wrong or not finished; the other fields are those of `expand`. `typed` is the sign that asks for the list, or `""` when a letter or the user did. The plugin answers `offer` with the words that can take the place of the letters around it, the likely ones first:

```
{"id":8,"words":[{"label":"click","insert":"click: ","detail":"handler","kind":"event"}],"names":[{"what":"classes","of":"std.ui.dom.element","after":" "}]}
```

| Field | Meaning |
| --- | --- |
| `words` | Each with its `label`, the text to `insert` (the label when it is empty), a `detail` to show beside it, and its `kind`: `component`, `property`, `event`, `value` or `name` |
| `at_once` | `true` when its one word is to come into the text without a list, as the end of a tag after `</`. The language server says it to an editor with `pplcAtOnce` in the item |
| `back` | How many characters before the place the words take the place of, for words with signs in them, as `background-color` or `--color`. Left out, or -1: the letters, digits and `_` there |
| `names` | Names that only the program has, which the compiler looks for. It writes `before` and `after` around each, and puts them after the words, or before them with `first` |

`what` says which names: `methods` of the class around the block, or of those it extends in the program, that take `takes`, a list of full class names; `fields`, the variables the block can use, of one of the types `takes` when it is not empty, where `"any value"` stands for numbers, texts, dates and times, enums with values, these with `null`, and arrays of them; `classes` with a name in the file that extend `of`; with `of`, `fields` are those of the class of that name; `parameters` of the constructor of the class `of`; and `members`, what the value before the dot has, by its type. For a block that is a value, the first two are the variables around it and the functions of the file.

`tip` is answered with `head`, a line of code, `about`, a text, and `line`, `column` and `length` for the part of the block that they are about; with none of them the language server shows what it knows itself, as for a handler.

#### bye

```
{"id":9,"type":"bye"}
```

The plugin answers `{"id":9}` and exits. A plugin still running 5 seconds after its answer is stopped.

### 14.9 Result types

Each mode states in `hello` the PPL type its value blocks produce, so the compiler checks a block's use before the plugin runs and checks the plugin's code after.

```
auto q = <:sql select id, name from user :>;                              // "" mode gives std.sql.block, this one query_of<…>
int n = <:sql select count(*) from user :>;                               // compile error: a query is not int
sql.query_of<reports_named> named = <:sql select id, name from user :>;  // in reports.ppl, outside any function: reports_named
```

- **Use site:** the mode's type must be assignable to the place the block is used, like any expression. This check needs no plugin run, so the editor shows the error at once.
- **Generated code:** the expression in `code` must have the mode's type, or the block's own type when given. A mismatch is reported as an error in the plugin, naming it, not as an error in the user's code.
- **Narrower types:** a block may report its own `type`, such as `ui.table` where the mode gives `ui.component`. It must be assignable to the mode's type, and the place of use is checked against it.
- **Several modes:** a block's type comes from its one mode without `combine`, or from the `""` mode when all of its modes combine, so `<:sql:prep:reporting … :>` gives the type of `prep`. Two modes without `combine` on one block are an error at the block.
- **Spelling:** types are written as PPL types with qualified names, such as `string`, `?std.sql.query_of<_>` or `std.ui.component`.
- **A variable that stands for its block:** for a mode that says `"live": true`, a variable whose first value is a block with that mode, as in `auto stmt = <:sql:prep … :>;`, holds nothing. Each use of the variable works the block out again, with the values that the block's variables have at that moment.
  - **Copies:** passed to a function, assigned to another variable, returned, or used in a closure, it is worked out there, once, and is then a value like any other. The value for a closure is taken when the closure is made.
  - **Names** in the block are those that are visible where the block stands. They need a value where the variable is used, not where the block stands; one that may have none is an error that names the line of the use.
  - **Types** are the declared ones, since what a test around the block or its use says of a variable may not hold at the next use. The block tests with its own directives.
  - The variable itself cannot be assigned.
- A block assigned to an `auto` variable gives it the block's own type if there is one, otherwise the mode's type.

### 14.10 Editor support

- The language server starts plugins with `purpose` set to `editor` and asks for tokens in `expand` when the plugin said `tokens: true`. It gives them to the editor as the answer to `textDocument/semanticTokens/full`, with the type names that the protocol has: `identifier` is `property` there, and the others keep their names.
- Errors and warnings from `expand` show as diagnostics at their place inside the block. For a `src` block, they show in the file that holds the text, at its own lines and columns.
- A plugin without tokens still works; its blocks show without highlighting.
- `kind` is one of `keyword`, `string`, `number`, `comment`, `identifier`, `operator`, `type`, `variable`.
- A token stays on one line, so a comment over three lines is three tokens. One without a place in the block, or that starts inside another, is left out.
- **Quick fixes:** a name that is not known is told with the closest one that is, as in "unknown name `coutn`; did you mean `count`?". This holds for variables, functions, types, fields, methods, parameters, enum cases and what a module has. The language server offers the change with `textDocument/codeAction`, and does the same for the `fix` of a plugin's message (section 14.8). For an extension method whose module is not imported (section 10.8) the change adds the `import` after the others.
- A name is close when one letter differs, or two in a name of six letters or more; two letters that changed places count as one. Of several names as close, the first in the alphabet is taken. A compiler message about code that a plugin wrote has a fix only where the block has that name itself.
- **Lists and tips:** a plugin that said `help: true` is asked `offer` for what fits at a place of a block, and `tip` for what is there (section 14.8). The language server answers completion and hover with it, also while the block has mistakes. The names of the program come from its last check, so the list does not wait for the next one. `plugins/protocol.ppl` asks a plugin whose class also implements `helpful`. All five plugins of the repository do so: `ui`, `css`, `html`, `regex` and `shell`.
- Signs that begin something in a block ask for a list too when they are typed, as `$`, a space, `\`, `<`, `-` and `/`; the plugin gets the sign and says whether it does. Outside of blocks they ask for nothing.
- **The shell plugin** offers the programs in the PATH of the computer it runs on, what the shell has itself, the usual options of common programs, and files, from the folder of the project on. The computer where the program will run may have others, so none of this makes an error.
- **While a block is written** it has mistakes most of the time, so a plugin sends tokens beside errors too. `plugins/protocol.ppl` asks a plugin whose class also implements `colored` for them, with `fn tokens(string mode, string text): array<token>`, and its class `marks` makes tokens of a kind for each character. All four plugins of the repository send them.

### 14.11 Running plugins

- **Caching:** the compiler keeps each block's answer by its text, mode, position, the plugin file, the plugin's inputs and the declarations listed in its `depends`. A change to any other declaration does not rerun the block. For a `src` block the text is the file's contents, so the file is an input of the build, and a change to it reruns only that block.
- **Parallel work:** a plugin that said `parallel: true` gets several `expand` requests at once and may answer in any order. Otherwise the compiler sends one at a time.
- **Time limit:** an `expand` with no answer in time counts as a hang. The compiler stops the plugin, reports that block and starts a new session for the remaining blocks. 30 seconds per block, changeable with `--dsl-time`.
- **Failures:** if the plugin exits early, every block still waiting fails with the plugin's name. A line that is not valid JSON, or an answer with an unknown `id`, counts the same way. The compiler restarts a failed plugin once per build; after a second failure, all its remaining blocks fail.
- **Trust:** plugins run with the user's own permissions, and only the ones named on the command line or in `project.ini`, and the installed ones (section 14.4), ever run. A build runs what `project.ini` names, as it compiles the project's code: both are the user's decision. Opening a project in an editor is no such decision. So the language server runs a plugin that the project's `project.ini` names only when the user trusts it. One from the command line or an installed one needs no answer, also when `project.ini` names the installed one by its path.
- **What is trusted** is the file, by its SHA-256, in every project. Another file at the same place, as after `git pull`, is asked about again. For a plugin that the user builds, the answer can hold for the place instead, whatever is there. The SHA-256 is that of the plugin's own file; a script may start others, and the question says when it is one.
- **The question** names each plugin with its full path, whether it lies in the folder of the project, its size, when it changed, its SHA-256, and whether another version of it was trusted before. All this is read from the file; nothing is run to find it out. Control characters and those that turn the direction of the text show as U+FFFD.
- Until the answer is yes, the first block of the plugin has an error that says that it did not run. The server asks with `window/showMessageRequest`, which every editor shows. An editor that sets `experimental.pplcTrust` in its capabilities, as pide does, gets the notification `pplc/untrusted` instead, with `root` and `plugins`, an array of `name`, `file`, `shown`, `sha256` and `about`. It is sent again when the list changes, also when it becomes empty. The request `pplc/trust` with `plugins`, each with `file`, `sha256` and `always`, trusts some of them; the server takes only those that it sent.
- **The panel of a plugin** (section 14.20) that the project brings is another file, so it needs an answer of its own. The editor asks when the user opens the panel, not before.
- `pplc trust [<project>]` shows the same on the command line and asks there: `--yes` answers, `--always` trusts the place, and `--forget` takes answers back. `--trusted-only` lets a build run a project's plugins only when they are trusted; pide builds with it. The answers are in `$XDG_CONFIG_HOME/pplc/trusted.json`, or else in `~/.config/pplc/`.

### 14.12 Generated files

A plugin can turn files such as SQL table definitions into PPL source files, so a record like `rows.user` exists as ordinary code that every file and every block can use.

```
project_dir/
    project.ini
    sql/users.sql
    generated/sql/ddl.ppl          // written by the sql plugin
    generated/sql/rows.ppl
```

```
// sql/users.sql
create table user (id int primary key, name varchar(100) not null);
```

```
// generated/sql/rows.ppl
// Made by pplc with the plugin `sql`. Do not edit: the next build writes it again.
namespace app;

public record user {
    undefined|int id;
    undefined|string name;
}
```

- **One step for all plugins:** generation is the first step of every build (section 15.9). `pplc` starts every plugin that has settings in `project.ini` (section 14.4) or a way in `--generate:<dsl>:<parameter>`, and asks for files when its `hello` said that it makes some; no plugin is ever run by hand, and one that only has blocks in the program is not asked.
- **Inputs:** the plugin names them in its answer to `hello`, as paths from the project's folder. `*` stands for any text in the last part of a path, as in `sql/*.sql`. The plugin gets the files in the order of their names. A folder or a file that is not there, and a path that leaves the project, are errors.
- **Only this step:** `pplc --generate <project dir or project.ini>` runs generation alone, to look at the files or to check them in CI.
- **Generate parameters:** a plugin may be able to generate in more than one way. Each way has a name, which the plugin lists in `hello` (section 14.8), and `--generate:<dsl>:<parameter>` picks one. `<dsl>` is the name the plugin is registered under. The compiler gives the names no meaning of its own, so every plugin has the parameters that suit it. The sql plugin has only `from-source`.

```
pplc --generate:sql:from-source shop               // generation alone
pplc -c main.ppl shop --generate:sql:from-source   // a whole build
```

- With no `-c`, `--generate:<dsl>:<parameter>` runs generation alone, as `--generate` does, and still for every plugin, because `generated/` is made again as a whole. The option may be given once for each plugin. A name that is not a registered plugin, and a parameter that the plugin does not list, are errors that name the ones there are.
- For a plugin that the command line does not mention, `generate = <parameter>` in its section of `project.ini` picks the parameter; without it the plugin's first one is used.
- **Every build:** every such plugin makes all of its files again on every build, and nothing from an earlier build is reused, so no stale file or class is left. A file that comes out the same is not written, so its time stays. This may become a cache later if it proves too slow in real use.
- **Own inputs only:** `generate` carries no declaration list, so no plugin's files depend on another plugin's files.
- **Ordinary source:** generated files are parsed, checked and compiled like written files. They show in declaration lists, may contain DSL blocks of any plugin, and go to definition opens them. A generated file's namespace is its folder path, such as `generated.sql`, unless its code declares one.
- Each plugin writes into `generated/<name>/` in the project directory, `name` being its registered name. A path that leaves that folder, through `..` or an absolute path, is an error in the plugin.
- **What is the compiler's:** every file that it writes starts with the comment `// Made by pplc with the plugin …`. In `generated/` it replaces and removes only files with that line: one of an earlier build that no plugin gave now goes away. A file without the line is the user's, and a plugin that wants to write one of its name gets an error. When a plugin has an error, nothing is written or removed. A change made by hand to a generated file is lost at the next build.
- An error from `generate` stops the build before parsing, so nothing is compiled against missing or old files. `--dsl-time` also limits each `generate` answer.
- The language server sends `generate` when an input file is saved, so new records show up without a build. What the plugin says is wrong shows in the input file. A plugin that the user does not trust (section 14.11) is not asked, and the files stay as they are.
- **Writing one:** `plugins/protocol.ppl` asks a plugin whose class also implements `file_maker` for its `ways()` and for `make(way, inputs)`, which gives files or problems with their place in an input; `told` gives it the project's folder, its name and its settings.
- **Version control:** whether `generated/` is committed is the project's choice; every build makes the files again.

### 14.13 The regex DSL

`regex` is one of the standard DSLs. A pattern is written exactly as the engine should see it, with no string escaping, and every block gives a `regex` object.

```
import std.regex.{regex, regex_match};

regex digits = <:regex \d+:>;
regex word = <:regex:i \bppl\b:>;
regex heading = <:regex:im ^#+ (.*)$:>;

if (digits.matches(input)) { … }
?regex_match m = heading.find(text);
```

- **Flags are modes:** `i` ignores case, `m` makes `^` and `$` match at each line, and `s` lets `.` match a newline. They combine, as in `:im`.
- Flag letters come in the order `i`, `m`, `s`, so the plugin lists eight modes, `""` included, and each gives `regex`.
- **Checked while compiling:** a pattern error is reported at its column inside the block. The pattern is built once, as a static initializer (section 13.2), so a block inside a loop is never compiled again.
- **No escaping:** `\d` is written as `\d`. A pattern that contains `:>` uses the `<:regex {{…}}:>` form, with no spaces inside the braces, because they would be part of the pattern.
- Because block text is not trimmed, a space before `:>` would be part of the pattern, so the plugin warns about a pattern that ends in unescaped whitespace. One that is meant is written `\x20` or `\n`.
- The engine uses RE2 syntax and always runs in time proportional to the input, so it is safe on text from users. It has no lookarounds or backreferences.
- **Methods of `regex`:** `matches(string s): bool`, `find(string s): ?regex_match`, `find_all(string s): array<regex_match>`, `replace(string s, string with): string` and `split(string s): array<string>`.
- **A match:** `regex_match` has `text`, `start` and `end`, plus `group(int n): ?string` and `named(string name): ?string`. A group that took no part in the match gives `null`.
- `matches` finds a match anywhere in `s`, as PHP's `preg_match` does, so a whole-string test uses `^` and `$`. `start` and `end` count characters, like `s[i]`. A replacement refers to groups as `$1` and `${name}`, to the whole match as `$0`, and writes `$` as `$$`; a group that took no part in the match, or that the pattern does not have, gives nothing.
- **Patterns from strings:** `regex.compile(string pattern, string flags = ""): !regex` builds a pattern while the program runs. A `txt` block also avoids escaping, as in `regex.compile(<:txt ("'\d+):>)`, but a mistake in the pattern then shows up only when the program runs. It is a `regex.bad_pattern`, with the place `at` and the `length` of the mistake in characters. `regex.escape(string s): string` gives a pattern that matches the text `s` itself, for putting text from a user into a pattern.

### 14.14 The shell DSL

`shell` builds a command line for a POSIX shell. Variables from the surrounding scope are written with `$`, and every value is quoted for the shell, so it always stays one word and is never expanded or run.

```
string user = "root";
string path = "sample.sql";
string password = '"something';
string command = <:shell mysql -u $user -p$password < $path:>;
// command holds:  mysql -u 'root' -p'"something' < 'sample.sql'
```

- **Variables:** `$name` and dotted paths such as `$cfg.db.user`, the same forms that string interpolation allows (section 3.2). `${name}` separates a name from letters that follow it, as in `${base}_backup.sql`.
- **Quoting:** each value becomes a string inside single quotes, with a `'` in it written as `'\''`. A value next to other text, as in `-p$password`, joins that text as one word.
- **Safe places only:** the quotes around a value protect it only where the shell reads words. Everywhere else a variable is an error: between quotes, as in `"$name"`, where the shell would run a `$(…)` in the value; after a `\` or an unescaped `$$`; in a comment, a here-document or its end word; between backquotes; and in `$$((…))`. Inside `$$(…)` words start afresh, also when it stands between double quotes, so `"$$(grep $name users)"` is fine. Text next to a value is joined to it without quotes, as in `'id='$id`.
- **What quoting does not cover:** a value is one word for the shell, but the command decides what it does with the word. `eval $x`, `sh -c $x` and `ssh host $x` read it as code, and a value that starts with `-` may be taken as an option, which `--` before it prevents, as in `rm -- $path`.
- **The rest is unchanged:** the text between variables, including pipes, redirections and wildcards, reaches the shell exactly as written. Only values are quoted.
- **Checked while compiling:** the plugin returns code such as `"mysql -u " + std.shell.quote(user) + " -p" + std.shell.quote(password) + …`, so the compiler checks that every variable exists and has a usable type.
- A value may be a string, a number, a `bool` or an `array<string>`. An array gives one quoted word for each element, separated by spaces, and an empty array gives nothing. Any other type, a union with `null` included, is an error at the variable.
- A value that holds the character with code 0 ends the program with a panic, because a command line cannot carry it.
- `$$` writes one `$`, so `$$HOME` leaves `$HOME` for the shell to expand. A `$` followed by anything other than a name, `{` or `$` is an error, so `$1` is written `$$1`.
- A block gives a `string` and has no modes; running the command belongs to the standard library. Quoting follows POSIX `sh`, and Windows `cmd` quoting is left for later.

### 14.15 The sql DSL: tables and rows

A project's tables are defined in `.sql` files, and nowhere else. The sql plugin reads them and writes two modules (section 14.12): `ddl`, with an object for each table that knows its columns, and `rows`, with a record for each table to write its rows with. A program names tables and columns through these, never by a string, so a wrong name is found when it is built. The SQL written inside `sql` blocks is specified in section 14.16. The plugin is `plugins/sql.ppl`, over the libraries `std.sql.schema` and `std.sql.ddl` (section 19.23). **Not there yet:** `display`.

```
[sql]
dialect = mysql
db = sql              ; the folder with the .sql files
```

```
-- sql/users.sql
-- timestamp: 2026-10-01 10:00
create table user (
    id int primary key,
    name varchar(100) null comment 'type:human_name',
    email varchar(240) not null comment 'type:email',
    age int comment 'type:app.types.adult_age',
    message varchar(100) default 'hello'
);
create table `order` (
    id int primary key,
    user_id int not null references user(id),
    total float
);

-- sql/users_alter_01.sql
-- timestamp: 2026-12-03 10:00
alter table user add column referer varchar(100);
alter table user add key (referer);
```

```
// generated/sql/ddl.ppl, the module shop.ddl
namespace shop;

public class user_table extends table_of<rows.user> {
    public readonly column id = new column(name: "id", sql_type: "int", kind: value_kind.whole, primary: true);
    public readonly column name = new column(name: "name", sql_type: "varchar(100)", kind: value_kind.text, nullable: true, max_length: 100);
    …
}

public class order_table extends table_of<rows.order> {
    public readonly column id = …;
    public readonly column user_id = new column(name: "user_id", sql_type: "int", kind: value_kind.whole, references: reference(table: "user", column: "id"));
    …
}

public static readonly user_table user = new user_table();
public static readonly order_table order = new order_table();
```

```
// generated/sql/rows.ppl, the module shop.rows
namespace shop;

public record user {
    undefined|int id;
    ??types.human_name name;
    undefined|types.email email;
    ??app_types.adult_age age;
    ??string message;
    ??string referer;
}
```

```
import shop.ddl;
import shop.rows;

rows.user u1 = rows.user();
u1.name = human_name("abc");
u1.email = email("xyz@xyz.net");
auto done = try db.insert(ddl.user, u1);

discard try db.update(ddl.user, rows.user(id: 7, name: human_name("Ada L.")));   // writes the name only
discard try db.delete(ddl.user, 7);

condition c = new condition(condition_operator.eq, ddl.user.name.name, "Ada");
```

- **Names** are the database's: table `user` is `ddl.user` and `rows.user`, and its column `name` is `ddl.user.name`. Nothing is made singular or plural.
- **What a table has beside its columns** starts with `__`, so that a column called `name` or `label` is not in the way: `ddl.user.__name`, `__label`, `__comment`, `__keys`, `__columns()`, `__column("name")` and `__primary()`.
- **Reserved words:** a column whose name PPL reserves, such as `type`, has a field with a `_` after it, `type_`. SQL still says `type`. So have the values `from` and `value` of an enum, and a table with the name of a built-in type or of something that the two modules use, such as `range` or `column`. A character that a name of PPL cannot have becomes `_`, so `first name` is `first_name`, and one that would begin with a digit gets a `_` before it. Two names that become the same are an error, such as a table `user_type` beside the enum of `user.type`; so is a column that starts with `__`.
- **The record is for writing.** Every field may be `undefined`, which means that nothing was said about the column, and that is what a field starts with; `null` is a value to write (section 3.4). A column that allows null has type `??T`. It is a record and not a class, so that it copies like any value and `if (u.email is string)` narrows it (section 7.2). Rows that a query gives have a record of their own, with plain types (section 14.16), so reading needs no test for `undefined`.
- **Defaults are not put into the record.** The database fills a column that an `insert` leaves out, and an `update` of the name alone must not write "hello" into `message`. A form reads the default from `ddl.user.message.default_value`.
- **References:** `ddl.order.user_id.references` is a `reference`, with the names `table` and `column`. It is a record of names and not the column itself, because two tables may refer to each other, as a department to its manager and the manager to the department. The plugin writes the names and checks them against the tables, so they are never wrong.

| Call (section 19.9) | Returns | What it does |
| --- | --- | --- |
| `db.insert(ddl.user, u)` | `!sql.done` | Inserts a row with the columns that are not `undefined`; the database fills the others. `last_id` is the key that it made |
| `db.update(ddl.user, u)` | `!int` | Writes the columns that are not `undefined` to the row with the primary key in `u`; gives the number of rows changed |
| `db.delete(ddl.user, 7)` | `!int` | Deletes the row with that primary key |

- **Where they are:** `std.sql` extends `sql.connection` with the three (section 10.8), beside `fetch_all` and `run`, so a file that imports it has them on the connection of any driver and on a `sql.connection`.
- **Checked when built:** the record must be the table's own, so `db.insert(ddl.user, rows.order(…))` is a compile error, and so are a table and a column that do not exist.
- **Checked before sending:** an `insert` without a column that allows no null, has no default and is not made by the database is an error that names it, such as "`user.email` is required"; so is an `update` or a `delete` without the primary key. An `update` with nothing but the key sends nothing and gives 0.
- **Primary key only:** these calls reach one row by its primary key. Other changes are written in an `sql` block, which is checked against the same tables. With a key of several columns, `delete` takes a record with those set. A table without a primary key has `insert` only.
- **Related rows:** a foreign key column is an ordinary field; writing a row writes no other row.
- **Order of the files:** by the `-- timestamp: 2026-10-01 10:00` that stands before a file's first statement, and by name where that is the same; files without one come first. The plugin applies `create table`, `alter table`, `create index`, `rename table` and `drop table` as it goes, so a folder of migration files works. Other statements, such as `insert`, are left alone. `dialect` is `mysql`, `postgres` or `sqlite`.
- **Files that have run** in a live database are not edited, formatted or renamed: a change is a new file, and only if it has to be, a statement at the end of an old one. `migrate` holds to it (section 19.40).
- **`-- always run`** in the line after the `-- timestamp:` is for a file that runs each time, after all others. The plugin reads such files last too.
- **Bringing a database up to date:** `ppl-sqlite migrate [db.ini] [--db:<name>] [<project>]`, and in the same way `ppl-mysql` and `ppl-pgsql`, runs the statements that have not run there yet, by the rules of section 19.40.
  - `--dry-run` says what it would run; `--mark-done` writes down that everything has run, for a database that was there before; `--strict` ends with 1 when the database differs from the files.
  - `--fresh` empties the database first, for one that is used while working. It names the database and its host and waits for the name to be typed.
- **In the program:** `generated/sql/migrations.ppl` has the texts of the files as `files`, for `migrate.run`. With several databases each has its own, as the other modules.
- **Mistakes in the files** are told at their place, as in "there is no table `users`; did you mean `user`?".
- **From a database:** `ppl-sqlite from-db [db.ini] [--db:<name>] [<project>]` and in the same way `ppl-mysql` and `ppl-pgsql` write the `.sql` file of a project that starts from a database that exists; the next build makes the classes from it. They are the programs of section 14.16, with the same `db.ini` or `connect`, so the plugin, a build, the editor and a build server never connect to a database. They read the definitions and no rows, and change nothing in the database. The file is source, and no part of `generated/`.

```
$ ppl-mysql from-db db.ini shop
sql/2026_12_25_shop.sql: 4 tables, 5 views
not written: 1 trigger, `tr1`
```

- **What is written:** each definition as the database gives it, below a `-- timestamp:` of now. SQLite gives them as they were typed, with their comments, in the order in which they were made: tables, indexes, views, triggers and virtual tables, but not the tables that a virtual table keeps for itself. MySQL gives tables, each after those that its foreign keys refer to, and then views; tables that refer to one another stand between `set foreign_key_checks = 0` and `= 1`. The next number of an `auto_increment` and the `definer` of a view are left out. PostgreSQL keeps no text of a table, so `ppl-pgsql` puts it together: for the first schema of the connection's `search_path` its enum types, tables, foreign keys, indexes, comments and views, in this order. Triggers and routines are named but not written, because a file with them needs the `delimiter` of a client.
- The file is in the folder of `db`, and its name is the date and the name of the database. A folder that is not there is made. When an `.sql` file in it defines tables already, nothing is written. A definition that the plugin could not read is told as a warning, and is in the file.
- **MariaDB** keeps a `json` column as `longtext` with a check, and its definition says so; the field is a `string` until the file says `json` again.
- A `connect` value that starts with `env:` names an environment variable, so passwords stay out of `project.ini`. With several databases, `connect.<name>` gives each its own connection.
- **Files and namespace:** `generated/sql/ddl.ppl` and `generated/sql/rows.ppl`, in the namespace of the project's name in `project.ini`. The rows' module is not called `sql`, because `shop.sql` and `std.sql` could not be imported together.
- **Several databases:** each has a name, as `db.main`, and its own folder.

```
[sql]
dialect = mysql
db.main = sql/main
db.log = sql/log
default = main               ; for blocks that name no database

dialect.log = sqlite         ; where one differs
connect.main = env:SHOP_DB   ; for the programs of section 14.16
connect.log = file=log.db
```

  - **Modules:** `shop.main.ddl`, `shop.main.rows`, `shop.log.ddl` and `shop.log.rows`, in `generated/sql/main/` and `generated/sql/log/`. With `db` alone they stay `shop.ddl` and `shop.rows`. A file that uses both imports one under another name, as in `import shop.log.ddl as log_ddl;`.
  - **Blocks** name theirs as a mode, `<:sql:log select …:>`; one without a name is for the `default`. Without `default`, a project with one database has that one, and one with several has none: a block must then name its own.
  - **The value of `db`** is a folder, which means the `.sql` files directly in it, or paths with `*`, as `sql/main/*.sql`, with spaces or commas between several. Foreign keys do not go from one database to another.
  - **Mistakes:** `db` beside `db.main`, a `default`, `dialect.x` or `connect.x` for a database that is not there, and a setting that is not known are errors. A database's name has lowercase letters, digits and `_`, begins with a letter, and is not `prep`, `src` or a keyword of PPL.
  - `namespace` in `[sql]` replaces the project's name in the modules' names.
- **Comments:** a column or table comment holds directives written `key:value` and separated by `;`, such as `comment 'label:E-mail; type:email'`, or in PostgreSQL `comment on column user.email is 'label:E-mail; type:email'`. Columns take `type` and `label`; tables take `label` and `display`, the column that a select of this table's rows shows (section 14.18). Any other text is an ordinary comment. Where the dialect cannot store column comments, as in SQLite, a `-- type:…` comment after the column counts instead. Without `label`, it is made of the name: `user_id` gives "User id".
- **Types of columns:** `type:` names a type of PPL for the column, so its field in the record is that type: `type:email` gives `undefined|email`. A plain name is a type of `std.types` (section 19.25), and a qualified one, such as `type:app.types.adult_age`, the program's own, with its module. A plain name that `std.types` does not have, and one with another base than the column's, are errors in the `.sql` file; a column with an enum of its own takes none. It is usually a type with a rule (section 3.12), and its base must be the type that the SQL type gives. A rule is then written once, in PPL, and changing it needs no `alter table`.
- **No tests when writing:** `insert` and `update` test no rules, because a value of such a type has passed them. A row that a query gives has the same types, so old data that breaks a new rule must be brought up to it first; until then reading it is an error that names the column.
- **SQL types:**

| SQL type | PPL type |
| --- | --- |
| `int`, `integer`, `smallint`, `bigint`, `year`, `bit` | `int` |
| `bigint unsigned` | `uint64`; a number above what an `int` holds is sent as text, which MySQL reads as the same number |
| `float`, `double`, `real` | `float` |
| `bool`, `boolean`, `tinyint(1)` | `bool` |
| `char`, `varchar`, `text` | `string` |
| `decimal`, `numeric` | `decimal` (section 5.13) |
| `blob`, `binary`, `varbinary` | `bytes` |
| `date`, `time`, `datetime`, `timestamp` | `std.time.date`, `clock_time`, `datetime` and `instant` (section 19.5); a `timestamp` of SQLite and one without a time zone of PostgreSQL is a `datetime` |
| `enum('a', 'b')`; in PostgreSQL a type made with `create type … as enum ('a', 'b')` | a generated PPL enum with these texts as its values |
| `set('a', 'b')` | `set<E>` of such an enum |
| `json` | `string` |

The type mapping above. SQLite has no decimals: a `decimal` column there is declared `text` (section 19.9), and the plugin warns where SQL calculates with one or compares its order, since SQLite would do that as a float or as text.

### 14.16 The sql DSL: blocks

The text of an `sql` block is plain SQL with two additions: `:name` binds a variable as a query parameter, and `%` directives add conditions and a loop. Everything else reaches the database as written, and there is no string interpolation. The plugin has all of this section.

```
fn contacts_query(?string search): sql.query_of<contacts_contacts_query_block> {   // in contacts.ppl
    return <:sql
        select id, name from contacts
        where deleted = 0
        %if (search is string) { and name like :search }
        order by name
    :>;
}

foreach (try db.fetch_all(contacts_query(search)) as row) {
    echo row.name;
}
int count = try db.get(<:sql select count(*) from contacts :>);
```

A block is a **query object**: the SQL text, the values and the type of what it gives. It runs nothing. A connection runs it (section 19.9):

| Call | Returns | |
| --- | --- | --- |
| `db.fetch_all(q)` | `!array<R>` | Every row |
| `db.fetch_one(q)` | `!?R` | The first row, or `null` |
| `db.get(q)`, `db.get(q, default)` | `!V` | The value of a query with one column. Without a row it is `default`, or an error when none is given |
| `db.stream(q)` | `!sql.cursor<R>` | The rows one at a time (section 19.9) |
| `db.run(q)` | `!sql.done` | For a statement that gives no rows: `affected` and `last_id` |

- **Classes**: `sql.query_of<R>` gives rows of type `R`; `sql.value_of<R, V>` extends it for a query with one column, of type `V`; `sql.change` gives no rows. All three extend `sql.block`. SQL as text becomes one of them with `sql.raw` (section 19.9).
- **Escape mode:** a block without `prep` gives one of these. The connection quotes each value with its own escaping when it runs the query, so a value can never change the query. Quoting needs the connection because MySQL's escaping depends on its character set and settings. It is one message to the server, where a prepared statement that runs once needs two.
- **How values travel is the connection's choice:** SQLite, which has no server and compiles every text, binds them instead. The result is the same.
- **Prepared mode:** `<:sql:prep … :>` is for a statement that runs many times on one connection. It gives the same types and takes the same calls; the server keeps the statement and gets only the values. See Prepared statements below.
- **Rows:** `R` is a record made for the block from the columns it selects, so a row is used like any record, as in `row.name`. `get` takes a query with one column only, so `get` of several columns is a compile error. See Typed results below.
- **Checked while building:** the plugin parses every block for the project's dialect and checks it against the database's tables and columns (section 14.15), as described under Checking below.
- `q.sql(sql.connection db): string` gives a query's text with its values quoted for that connection, for logs and debugging.

#### Modes

A block may have several modes, written one after another: `<:sql:prep … :>`, `<:sql:reporting … :>`, `<:sql:prep:reporting … :>` (section 14.1).

| Mode | Meaning |
| --- | --- |
| none | Escape mode |
| `prep` | Prepared mode |
| a database name | The database whose schema the block is checked against, such as `reporting` for `db.reporting` (section 14.15) |

- **Database names:** the plugin offers one mode for each named database in its settings, so a misspelled name is an error at the block. A block without one uses the `default` (section 14.15). `prep` cannot be a database name, because it is a mode.
- A block names at most one database; two are an error.

#### Texts in other languages

In a project with a folder `po` (section 19.26) every text of a block is for the translators by itself, and the program shows it in the user's language. Without the folder nothing changes.

```
auto page = <:html:string
    <p>Welcome to {shop}!</p>
    <p translate="no">Phyre Wolf</p>
:>;
```

- **One text is what stands between two tags,** with its values: the translator gets `Welcome to {shop}!` and may put `{shop}` in another place. A line break and its indentation are one blank in it, but in `pre` and `textarea`. Blanks around it, and a text without a letter, are not for translators.
- **Attributes that people read** are texts too: `alt`, `title`, `placeholder`, `abbr`, `label`, `aria-label` and the others of `aria` with a text, and the `value` of a button that is an `input`.
- **`translate="no"`,** HTML's own attribute, leaves out an element and all in it, and `translate="yes"` takes a part of that back in. It stays in the page, where browsers and services read it.
- `&copy;` and others stay as they are written, for the translator too. A translation has no tags: `<` in it is shown as it is.
- It is so in every mode. In the JavaScript modes the texts are in the language that the program has when it writes the script.

#### Reading the text

- **Literals and comments:** string literals, quoted identifiers and comments are found with the dialect's rules. Nothing inside them is a parameter, a directive or a brace, so `'10:30'`, `'50%'` and `'{}'` stay as written.
- **The `:` character:** outside literals and comments, `:` followed by a letter or `_` starts a parameter. `::` is always SQL text, so PostgreSQL casts such as `total::int` work, and any other `:` is SQL text too.
- **The `%` character:** `%` immediately followed by a directive name (`if`, `elseif`, `else`, `foreach`, `nocheck`) starts a directive. No space is allowed between them, and the name must be a whole word, so `%iffy` is SQL text. Any other `%` is SQL text, such as modulo in `a % 2` or PostgreSQL `pg_trgm` operators.
- **Braces:** `{` and `}` outside literals and comments always belong to a directive body and are never SQL text. A `}` with no matching `{`, or a `{` with no matching `}`, is an error. SQL that needs a brace outside a string, such as the ODBC escape `{fn now()}`, cannot be written in a block.

#### Parameters

```
int min_age = 18;
string city = "Izmir";
auto s = <:sql:prep
    select id, name from users where age >= :min_age and (city = :city or :city = '')
:>;
```

- **Allowed values:** parameters, conditions and loops may use only variables of type `int`, `float`, `string`, `bool`, `decimal`, `bytes`, `time.date`, `time.clock_time`, `time.datetime` or `time.instant`, a backed enum, any of these with `null` (such as `?string`), `array<int>` and `array<string>`. Any other type is an error at its place.
- **Names only:** `:name` names a local variable, a parameter or a loop variable of the scope where the block is written. Member access such as `:filter.city` or `:this.id` is not allowed: the value goes into a variable first. The compiler checks that each name exists and has an allowed type, and that the type fits what the parameter is compared with.
- **What a parameter has to be** follows from its place: beside a column in a comparison it has the column's type, without the column's rule, and `=`, `<>` and the like take no value that may be `null`, since the comparison would never be true; test it with an `%if` first. A value that is written to a column has the column's own type, with its rule, and may be `null` when the column may. In a `like` it is a `string`, and in a `limit` an `int`. A wrong one is an error at the name. An enum column takes its enum. Elsewhere any value goes. A `?` or `$1` is an error.
- **Repeats:** the same name may appear several times; each occurrence is its own placeholder with the same value behind it.
- **Loops:** inside a `%foreach` body, a parameter may name the loop variables.
- **Arrays:** an `array<int>` or `array<string>` is used only through a spread (below) or a `%foreach`.
- **When values are read:** a block copies its values, and works out its directives, when it is evaluated, so a query object can be returned and passed around like any value. A variable that holds a `prep` block is the one exception: see Prepared statements.
- **Escape mode values:** when the query runs, each value is written by the connection's own `quote` (section 19.9): an `int`, a `float` or a `decimal` as a number (a `decimal` as text for SQLite, which keeps it so), `null` as `NULL`, a `bool` as the dialect's true and false, a `string` as a string literal with the dialect's escaping, `bytes` as a literal such as `X'00FF'`, and a date or a time as the text SQL writes for it, in quotes; a `time.instant` in UTC.
- **Prepared mode values:** each value is bound as what its PPL type is, or as `NULL` when it holds `null`; a decimal, a date and a time as section 19.9 says for the driver.

#### Prepared statements

```
fn add_people(sql.connection db, array<person> people): !void {
    int id;
    string name;
    auto stmt = <:sql:prep insert into user (id, name) values (:id, :name) :>;
    foreach (people as p) {
        id = p.id;
        name = p.name;
        discard try db.run(stmt);
    }
}
```

- **Values at each run:** `stmt` stands for the block (section 14.9), so each `db.run(stmt)` takes the values that `id` and `name` have then, and works out the directives again. The block may also stand in the call itself, as `db.run(<:sql:prep … :>)`.
- **Kept by its text:** the first run prepares the statement on the server, and each later one with the same text on that connection sends only the values. The driver keeps up to 64 statements and closes the one used longest ago to make room (section 19.9). In the loop above the server prepares once. An `%if` or a `%foreach` that gives another text gives another statement.
- **Nothing to close:** no statement object exists, so there is no rule about how long one may live.
- **When to use it:** for the same statement many times. One that runs once needs two messages with it and one without.

#### Spread

`...:name` expands the array `name` into a comma-separated list of values, one for each element, for `in` lists:

```
array<int> ids = [3, 5, 8];
auto q = <:sql select * from users where id in (...:ids) :>;
```

- **Where:** a spread must be the whole list of an `in (…)` or `not in (…)` test. Anywhere else it is an error.
- **Empty arrays:** the plugin replaces the whole test, so `id in (...:ids)` becomes `1 = 0` and `id not in (...:ids)` becomes `1 = 1`.
- **Not with `prep`:** a list has another number of values each time, so it would be another statement each time.

#### Directives

| Directive | Form | Effect |
| --- | --- | --- |
| `%if` | `%if (cond) { body }` | include `body` when `cond` is true |
| `%elseif` | `%elseif (cond) { body }` | follows an `%if` or `%elseif` body |
| `%else` | `%else { body }` | follows an `%if` or `%elseif` body |
| `%foreach` | `%foreach (items as v) { body }` or `(items as k => v)` | include `body` once for each element |
| `%nocheck` | `%nocheck` | turn off checking for the whole block |

```
array<string> tags = ["new", "sale"];
auto q = <:sql
    select p.id, p.title from posts p
    where p.published = 1
    %foreach (tags as i => tag) {
        %if (i == 0) { and ( } %else { or }
        exists (select 1 from post_tags t where t.post_id = p.id and t.tag = :tag)
    }
    %if (tags.length > 0) { ) }
:>;
```

- **Conditions:** the part in parentheses after `%if`, `%elseif` and `%foreach` is a PPL expression over the variables in scope. It ends at the matching `)`, and parentheses inside string literals do not count. A condition must be `bool`, as in an `if` (section 6.2), with one exception below.
- **Null tests:** a condition is written as in PPL, so a variable that may be `null` is tested with `is`: `%if (id is int) { where id = :id }`. The compiler takes the body as the body of that `if`, so `:id` is an `int` there (section 7.3).
- **Kept simple:** a condition may use the allowed variables, literals, fields of them such as `f.active`, `.length` of an array or string, comparisons, `is`, `??`, `!`, `&&` and `||`. Calls, assignments, `echo` and `new` are not allowed, so building a query changes nothing.
- **Loop headers:** `%foreach` follows the PPL `foreach` header (section 6.3), and what it goes through is a variable or a field. The loop variables are in scope in the body, both in nested conditions and as parameters.
- **Bodies:** `%if`, `%elseif` and `%foreach` take a `( … )`, then a `{ … }` body. `%else` takes only a body and `%nocheck` takes neither. A body is block text, so it may hold SQL, parameters and nested directives.
- **Chains:** `%elseif` and `%else` must directly follow the closing `}` of the branch before them, with only whitespace between.
- **Common table expressions** are SQL's own: a block may begin with `with`.

#### Optional joins

An `%if` around a join makes it optional. A join that several conditions need has one `%if` with all of them:

```
select c.id, c.name
from customer c
%if (category is int || since is time.date) { join orders o on o.customer_id = c.id }
where 1 = 1
%if (since is time.date) { and o.ordered >= :since }
```

- **It is checked:** the plugin knows that `a || b` is true where `a` is (Checking below). When a condition uses the table and is missing at the join, that is an error which names the conditions: "no table here is called `o`; there are `c`; when `category is int` is false and `since is time.date` is true (1 of 4 ways)".
- **Its columns** in the select list go into an `%if` too.

#### Typed results

```
auto adults = <:sql select id, name, email from user where age >= :min_age :>;
foreach (try db.fetch_all(adults) as row) {
    echo row.name;
}

fn adults(sql.connection db, int min_age): !array<user_adults_block> {   // in user.ppl
    return try db.fetch_all(<:sql select id, name from user where age >= :min_age :>);
}
```

- **Row types:** a block whose SQL returns rows, such as a `select` or a statement with `returning`, gets a record type with one field for each column, in select order. A row is a plain value, so it can be copied, kept after the connection closes and passed to another thread. `select *` gives the columns that the table has when the program is built. To write a row, use the table's record (section 14.15).
- **Field names:** each field takes its column's name, or its `as` alias. It must be a valid PPL name and unique in the row, so `select u.id, o.id` is an error until one of them gets an `as`, and so is an expression column such as `count(*)` without one.
- **Field types:** a table column takes its type from the mapping in section 14.15. It becomes `?T` when the column allows null, or when it comes from the optional side of an outer join such as `left join`. An expression takes the dialect's type for it, such as `int` for `count(*)`. An expression the plugin cannot type is an error until it gets a cast, such as `cast(max(price) * 2 as decimal)`.
- **Columns on some paths:** when an `%if`, or an optional join changes which columns are selected, the rows have no record of their own: `R` is `sql.any_row`, and a program reads `row.text("name")` or `row.get("name")`. A directive elsewhere, as in the `where` part, changes nothing here.
- **Row type names:** the compiler names the row type from the file name, the function and the variable that holds it (section 14.8), so the block in `adults` above gives `user_adults_block`, and a function can take or return it. The record is declared in the file's namespace. A variable that holds the block, its result or one of its rows may also be declared with `auto` (section 14.9).
- **An expression column** such as `count(*)` needs no `as` when it is the only one; its field is then `value`.
- **Statements without rows:** an `insert`, `update` or `delete` without `returning` gives a `sql.change`, which only `db.run` takes. For one row by its key, `db.insert`, `db.update` and `db.delete` are shorter (section 14.15).
- Every row is read before `fetch_all` returns, so the rows may be gone through many times, with other queries in between. `db.stream(q)` reads them one at a time (section 19.9).

#### Checking

A path is one choice for every test in the conditions of the `%if` chains, with each loop body taken zero, one or two times. The plugin builds the SQL of each path and checks it.

- **Parse check:** each path is parsed for the dialect by `std.sql.parser` (section 19.22), and its tables, columns and parameter types are checked against the tables read for that database (section 14.15). An error names the path it came from, such as "when `search` is true".
- **How many paths:** when the paths number at most the limit, all of them are checked. Otherwise the plugin checks the one with every condition false, the one with every condition true, and for each condition the one where it alone is true.
- **Tables and columns that do not exist** are told at the name, with the closest name when there is one and the names that there are: "there is no table `productx`; did you mean `product`? The tables are …" and "table `product` has no column `imageUrlx`; did you mean `image_url`? Its columns are …". A name in double quotes that is no column is such a mistake too, also in SQLite, which would silently take it as a text.
- **One mistake, one message:** a mistake that several paths have is told once, with how many paths have it and the conditions of the first.
- **Conditions that begin with `and`:** when the `where` is in one `%if` and an `and` in the next, some path has no `where`. That is an error that names the conditions and says what helps: `where 1 = 1` before them.
- The limit is 1024, set by `paths` in `[sql]`.
- **Loops:** a test of the key, such as `i > 0`, and of the length of what a loop goes through, such as `tags.length > 0`, follows from how often the loop goes on that path. A test of the value is another choice in each turn. An `insert` whose rows a loop writes, as `values %foreach (names as i => n) { %if (i > 0) { , } (:n) }`, is not checked for an empty list, which gives no SQL that a database takes: the program tests the list first.
- **Tests:** `||`, `&&` and `!` are understood, so the paths are made of the single tests in them. The same test written twice is one choice, `!=` is the opposite of `==`, and two tests that exclude each other, such as `x is int` and `x is null` or `x == 1` and `x == 2`, are never both true. Paths that can never happen are not checked. Another connection between two tests, as between `n > 5` and `n > 3`, is not known, so one of those paths may be checked in vain.
- **`and` and `or` without parentheses** get a warning at the part that goes first, as at `b = 2 and c = 3` in `a = 1 or b = 2 and c = 3`. It is told once for a chain of them, and names the conditions when only some paths have both. Parentheses around that part, or around the `or`, say what is meant, and an editor offers the first. `xor` of MySQL counts too; the `and` of `between` does not. With `%nocheck` there is no such warning.
- **A wrong table or column is an error,** not a warning, because the type of the row's field comes from it. `%nocheck` turns the check off for a block; when something in it is not known then, its rows are `sql.any_row`.
- **With a real database:** `ppl-sqlite check`, `ppl-mysql check` and `ppl-pgsql check` try every path of every block of a project on a test database, for what the plugin's own parser may miss and for a database that is no longer as the `.sql` files say. They are programs of their own, so that neither the plugin nor a build needs a database or its driver.
  - **Use:** `ppl-sqlite check [db.ini] [--db:<name>] [--timeout:1h] [<project>]`. The blocks are read from every `.ppl` file in the folder of the project, without `generated/`, hidden folders and other projects in it. The files need not compile.
  - **Nothing is run or changed:** SQLite gets each text as `explain …`, MySQL as `prepare … from '…'`, which is never executed, and PostgreSQL is asked to read it without a run. A `?` stands for every value.
  - **Connection:** from the file given, or `connect` in the section `[sql]` of `project.ini`, which has the same keys in one line, as `socket=/run/mysqld/mysqld.sock user=root database=shop`. A `db.ini` of its own keeps the address out of the project's version control. A value that starts with `env:` names an environment variable. SQLite has `file`, meant from the folder of the file that names it, and in `connect` a lone path is one; a database that is not there is an error and is not made. MySQL and PostgreSQL have `host`, `port`, `socket`, `user`, `password`, `database`, `tls` and `tls_ca`.
  - **Which database:** one in each run: the one that `--db:` names, else the `default`, else the only one of the program's dialect. Blocks for the others are counted and not tried. In a `db.ini`, a section with the name of a database is for that one, and any other line for all.
  - **Paths:** all of them, or when there are more than `paths` the same choice as above.
  - **Time:** `--timeout:` is for the whole run, as `90s`, `10m` or `1h30m`. When it is up the rest is counted as not tried. 10 minutes, and 10 seconds for each answer of a server; one that does not answer in that time ends the run.
  - **Report:** a line for each block that is right, with how many paths it has. For each different mistake of a block, its place, the database's message, the conditions of the paths that have it, and the SQL of the first of them. The place is that of the name in the message, where the statement has it, or else the block's start.
  - **Exit code:** 0 when no mistake was found, also when some paths were not tried; 1 for mistakes, or when the time was over before anything was tried; 2 when it could not begin.

```
main.ppl:9:28: error: Unknown column 'title' in 'WHERE'; when `latest` is true (4 of 8 ways)
    select code, price from product
    where 1 = 1
    and price > :over
    and `title` like 'x%'
    order by price limit :most
main.ppl:12: 1 way, right
2 blocks, 9 statements: 1 mistake
```

#### Help while writing

What the plugin offers through `offer` and says through `tip` (section 14.8). It knows the tables of the project (section 14.15) and the select that the caret is in, also while the rest of the block has mistakes.

| Where | The list |
| --- | --- |
| After `from`, `join`, `update` and `insert into` | Tables, views and the names of a `with`; after `join`, first those that a foreign key connects to the tables that are there |
| After `join t on` | First whole conditions made of the foreign keys, in both directions, as `order_item.product_id = p.id`; then columns |
| After `select`, `where`, `and`, `order by`, `group by`, `set` | The columns of the tables of this select, also when `from` comes later in the text; with the alias in front where two tables have the name |
| After `p.` | The columns of that table alone |
| After `:` and `...:` | Variables of the program that a parameter may have |
| After `%` | The directives |
| Where a column is compared | For a column with an enum, its values |

- **Corrections:** a message with a name to put in place of another offers that as a quick fix (section 14.10), as `title` for `titel`.
- **Hover:** a table shows its columns, each with its type, whether it is the primary key, whether it allows null, and the column that it refers to. A column shows the same for itself, with its comment and its PPL type. An alias shows its table.

### 14.17 The html DSL

An html block is plain HTML. It has no control logic: elements marked with `prop` and values written `{name}` are the only parts that code can change, and every decision about what to show is made in PPL.

| Mode | Meaning |
| --- | --- |
| none | dom mode; the block gives an object of a class generated for it, which extends `std.html.dom` |
| `string` | the block gives a `string`: the HTML text with each value filled in and encoded |
| `js` | the block gives a `string` of JavaScript that builds the same tree in the browser |
| `js:ce` | the block gives a `string` of JavaScript that defines a custom element |

#### Dom mode

```
string sometext = "welcome";
auto content = <:html
<form id=product prop>
<div>
    <h1 prop=message></h1>
    <input type=text name=email prop=email />
    <input type=text name=password prop />
    <p>
    some text<span>{sometext}</span>
    </p>
    <button value="{title}"></button>
</div>
</form>
:>;

content.product.message.set("hello");
content.product.password.set("123");
content.product.title = "Save";
echo content.to_string();
```

- **Props:** an element with a `prop` attribute becomes a member of the nearest enclosing element that has one, or of the block's object when there is none. Its name is the `prop` value, else its `id`, else its `name` attribute, so the form above is `content.product` and the last input is `content.product.password`. A prop with none of the three is an error.
- **A prop is an element:** `set(string)` sets its text, or its value for `input`, `textarea` and `select`, and `get()` reads it. A prop cannot be assigned a string, because PPL has no setters. `append(…)` adds an element or a text at its end, `attr(name, value)` sets an attribute or takes it away with `null`, and `attr_of(name)` reads one.
- `set` on a `select` chooses the option whose `value`, or whose text when it has none, is that string.
- **Values:** in dom mode every `{name}` in text or in an attribute value becomes a `string` member of the nearest enclosing prop, or of the block's object, whether or not a variable of that name exists. When a local variable of that name exists, the member starts with its value; otherwise it starts as `""`. Setting it changes every place where that name appears under the same prop. The values are read when `to_string()` runs.
- A `{name}` in an attribute of a prop's own tag is a member of that prop. For a `?` or `!` prop, which has no members, it is a member of the prop around it.
- **Generated classes:** each block gets a class, declared through the plugin's answer (section 14.8), so `content.product.message` is checked by the compiler. Each prop that has child props or `{name}` values gets a class too; a prop with neither is a plain `std.html.dom`.
- **Class names:** the compiler names every class, so a function can take or return it. The block's class is named from the file, the function and the variable, as in `checkout_show_content` for `auto content = <:html … :>;` inside `fn show()` in `checkout.ppl` (section 14.8). A prop's class adds its path, as in `checkout_show_content_product`, and an item of `*products` is `checkout_show_content_products`. The classes are declared in the file's namespace, and copies are written to `generated/html/types/` (section 14.12).
- **Names:** two members of one prop with the same name are an error, so `{email}` beside `prop=email` in the same form is not allowed. A member's name is a PPL name that is not a keyword and not a member of `std.html.dom`, such as `tag` or `set`; an `id` like `product-list` needs a `prop=name` of its own.

#### Optional and repeated elements

A prop name may start with one of three marks:

| Mark | Meaning |
| --- | --- |
| `*name` | repeated: the element is a template that appears once for each item |
| `?name` | optional: the element appears only when the value is not null |
| `!name` | empty: the element appears only when the `*` or `?` prop of that name, under the same prop, has no items or is null |

```
auto list = <:html
<p prop=!products>no products</p>
<ul id="product-list">
    <li prop=*products>
        <span>{id}</span>
        <span>{name}</span>
    </li>
</ul>
<p prop=?notice></p>
:>;

foreach (products as p) {            // products: array<product>, as in the string mode example
    auto item = list.products.add();     // a new copy of the li, added at the end
    item.id = p.id.to_string();
    item.name = p.name;
}
list.notice = null;                      // hides the p
```

- **In dom mode:** a `*` prop is a list. `add()` appends a new copy of the element and returns it, with its own members; `clear()` removes every copy, and `length` counts them. A `?` prop has type `?string`: `null` hides the element, and a string shows it with that text. Each starts empty or null. The class of a list is named after its items, with `_list` added.
- The value of a `?` prop is the whole content of its element, so the element is written empty.
- **A `!` prop** must name a `*` or `?` prop under the same prop; anything else is an error. It has no member of its own.

#### String mode

```
record product { int id; string name; }

array<product> products = [product(id: 123, name: "abc"), product(id: 124, name: "def")];
?string notice = "something";
string abc = "321";
string page = <:html:string
<p prop=!products>no products</p>
<ul id="product-list">
    <li prop=*products>
        <span>{id}</span>
        <span title="{abc}">{name}</span>
    </li>
</ul>
<p prop=?notice></p>
:>;
```

- **Values:** `{name}` reads a local variable, a parameter or a loop variable when the block is evaluated, as in sql blocks. A name that does not exist is an error. Values may be `int`, `float`, `string`, `bool` or any of these with null; `null` writes nothing.
- **Marks read variables:** `*products` repeats the element once for each item of the array `products`, an array of records. Inside it, `{id}` reads the item's field first, then the scope, so `{abc}` above reads the local. `?notice` shows the element only when `notice` is not null and puts its value inside, and `!products` shows the element only when `products` is empty.
- **Plain props:** a `prop` without a mark has no effect in string mode.

#### JavaScript modes

- **`js`:** gives the source of a JavaScript function, written `function () { … }`, that builds the tree and returns its root element, with the same props and `{name}` members as dom mode, as JavaScript properties. A member whose local variable exists starts with that variable's value, written as a JavaScript literal.
- The root is the block's one top element when it has no `prop`; otherwise it is a `DocumentFragment` that holds the block's nodes.
- **Members in JavaScript:** setting a `{name}` member changes the page at once. A plain prop is its element. A `*` prop has `add()`, `clear()` and `length`, and a `?` prop is `null` or a string, as in dom mode.
- **`js:ce`:** gives JavaScript that defines a custom element. The root element's tag names it, so it must contain a `-`, as in `<product-card>`. Its props and `{name}` members become properties of the element.
- A custom element is the block's one top element and has no `prop`. Its members can be used as soon as it is made; its attributes and what is in it appear when it is put in a page, since a browser allows neither before.
- `ce` combines with `js` only; `<:html:ce … :>` alone is an error.

#### Encoding

- **Text and attributes:** every value is encoded for where it lands: `&`, `<` and `>` in text, and the quote character too in an attribute value. An unquoted attribute value such as `value={title}` is written quoted.
- **Addresses:** in `href`, `src`, `action` and `formaction`, a value that starts with a scheme other than `http`, `https` or `mailto` is written as `#`. A relative address is kept as it is.
- **Script and style:** braces inside `<script>` and `<style>` are plain text, so CSS and JavaScript need no escaping. No value is filled in there, and a `{name}` there gets a warning that says so.
- **Prop attributes:** `prop` attributes never reach the output.

#### Elements of the program

A class that extends `html.custom_element` is an element that other blocks show by its name. Its block after `use` is its content.

```
class user_card extends html.custom_element {
    use <:html
        <div class="card {tone}">
            <h3>{name}</h3>
            <slot>nothing yet</slot>
        </div>
    :>;
}

auto page = <:html
    <main>
        <user_card name="Ada" tone=dark prop=first><p>Hello</p></user_card>
    </main>
:>;
page.first.name = "Bo";
```

- **The tag** is the name of the class as the file knows it, also `cards.user_card`. A tag that HTML does not have, without a `-`, names a class of the program, so a wrong tag is an error too. One with a `-` stays an element that scripts define, and what stands in `<svg>` and `<math>` is left alone.
- **Values:** each `{name}` of its block is a field of the class, of the type `html.value`, "" at first. When the class has a field of that name itself, or a parameter of its constructor that is one, that is used, with its type. Props are members, as in any block.
- **Attributes** are its fields, by their names; one that it does not have, or a value of another type, is an error at its place. `{name}` alone is the value itself in string mode, and in dom mode the text that it has when `to_string()` runs. A number, `true` and `false` fit a field for them with quotes and without. An attribute without a value is `true`.
- **Content** goes in place of `<slot>`, whose own content shows when there is none. Without a `<slot>` it comes behind the element.
- **Props:** `prop=name` makes a member of the class's type. `prop=*name` is a list, whose `add()` gives a new one with the attributes that are written. In string mode it is repeated for each item, whose fields its attributes read. A `?` prop is an error, since its value would be the content.
- **Constructor:** a block makes it without arguments, so its constructor needs a default for each. `new user_card()` works in a program as well, and it is a `std.html.dom`: `append`, `to_string` and the others are there, and `inside` is its content.
- **Its own tag:** it has none, and shows what is in its block. With `parent.construct("section")` in its constructor there is a `<section>` around that.
- **Extending one:** a class that extends such a class, with a block of its own, shows that behind the other one.
- **JavaScript modes** do not have them, since the class runs in the program.

#### Reading the text

- **HTML rules:** attributes may be unquoted, and void elements such as `<input>` may be written with or without `/>`. Every other element must be closed, with `</…>` or with `/>`, and a closing tag that does not match is an error at the block.
- The output keeps the block's text as written. Tags are written again: every attribute value in double quotes, void elements without `/>`, and `<x/>` as `<x></x>`.

#### std.html

The code that the plugin writes uses `std.html`, and a program may use it too.

- `html.dom` is an element: `new dom("div")`, with `tag`, `set`, `get`, `append`, `attr`, `attr_of` and `to_string` as above.
- `html.encode(s)` encodes a text for between tags, and `html.encode_attr(s)` for between the double quotes of an attribute.
- `html.address(s)` gives `#` for an address that the Addresses rule refuses. Blanks and control characters in the scheme do not hide it.
- `html.text(v)` writes an `int|float|string|bool|null` as text, and `html.js(v)` as a JavaScript literal that can stand inside a `<script>`.
- `html.custom_element` is the base of the elements of a program (above).
- `std.html.tags` has the elements of HTML, their attributes and what these may be, with descriptions; `std.html.markup` reads a block into its parts with their places and changes its text. Both are for the plugin and its designer.
- **Braces:** outside `<script>` and `<style>`, `{` followed by a name and `}` is a value. Any other `{` or `}` is text.
- **Names only:** a value is a plain name, so `{user.name}` and `{card(u)}` are errors. Building values belongs in PPL.

### 14.20 Panels beside a block

A plugin can have something of its own to show in an editor, beside the text of a block: a designer for `<:ui`, or a view of a formula. The editor knows no DSL for that. It shows the panel of any plugin, and the two talk over the interface below. The text of the block is what counts; a panel keeps nothing beside it.

- **What a plugin says:** `views` in its answer to `hello`. With `plugins/protocol.ppl`, its class also implements `viewed`.

```
"views":[{"name":"designer","kind":"panel","title":"UI designer","program":"ui-view","modes":[""],"file":true,"files":true}]
```

| Field | Meaning |
| --- | --- |
| `name` | The name of the view, for the plugin |
| `kind` | `panel`, or `preview` for a program that draws blocks (below). A compiler or an editor leaves out a kind that it does not know |
| `title` | What the user sees |
| `program` | The name of the panel's program, a file beside the plugin's own, with links followed. Letters, digits, `-`, `_` and `.` only |
| `modes` | The modes of the blocks that it is for, `""` for a block without one; empty for all |
| `file` | Whether it needs the text of the file around the block |
| `files` | Whether it needs the project's folder and the texts of the open files |

- **A program of its own:** the panel is a program of std.ui, docked in the editor (section 19.15, Docking), and not the plugin itself. So a computer without a screen, or without SDL3, builds with the plugin alone, and a panel that crashes stops neither the editor nor the language server.
- **Where it stands** is the editor's choice and the user's: a plugin does not say left or right.
- **From the language server:** an editor that sets `experimental.pplcViews` in its capabilities gets the notification `pplc/views` with `root` and `views`: the fields above with `dsl`, and `program` as a full path; `there` is false when there is no such file. A view of a plugin that the project brings has `ask`, the fields of `pplc/untrusted` (section 14.11), until the user trusts it. It is sent when the list changes, which is after the first block of a DSL was checked.
- **The library:** `std.ui.plugin_panel` is the side of the panel and `std.ui.plugin_host` that of an editor with a `code_editor`. `std.ui.blocks` finds blocks, the class around one and its methods in a text.
- **Drawn in the text:** `e.show_inlays(all)` has the editor leave room for things that are not text, each an `inlay` with its `place`, its size and `id`. One on a line stands there in place of its text, with `base` on the baseline of the line; one over several lines stands at their right. The lines are as high as the higher of the two, also while one is not `shown`, so nothing moves when it comes and goes. `e.draw_inlay` draws them, `e.on_inlay` gets a double click. The arrow keys go over one as over a letter, and Backspace picks it before it deletes it. Edits move them along; `set_value` drops them.

```
import std.ui;
import std.ui.plugin_panel.{plugin_panel};
import std.ui.widget.{label};

ui.app app = new ui.app();
ui.window w = try app.open("Formula", 400, 300);
label shown = new label("");
w.body.append(shown);
plugin_panel side = new plugin_panel();
side.on_show(fn() {
    shown.text = side.shows?.text ?? "No formula here.";
} using (shown, side));
side.start(app, w);
try app.run();
```

- **Messages** are those of docked programs, each a name and a JSON object. Places in a block are characters from 0; rows and columns count from 0 too.

| To the panel | Meaning |
| --- | --- |
| `look` | How the editor looks: `dark`, `colors` of the theme, `smoothing`, `sheet` as css and `fonts` |
| `files` | `folder`, and `open` with the texts by path; at the start and after a file was saved |
| `show` | Another block or another text: `version`, `path`, `caret` in the block or -1, `block` with `name`, `modes`, `text`, `row` and `column` of its `<:`, and `file` with the text of the file. Without `block` the file has none for this panel |
| `caret` | The caret moved in the same text: `version`, `after`, `caret` |
| `renamed` | The end of a `rename`: `id`, `done` and `why` |

| To the editor | Meaning |
| --- | --- |
| `ready` | The panel is there; the editor answers with `look`, `files` and `show` |
| `edit` | Put `text` in place of the characters from `from` up to `to`; one step of Undo |
| `take_back` | Undo the panel's own last step, as while the user types in one field |
| `select` | Mark the characters from `from` up to `to` |
| `rename` | Give the name at `at` the new `name` in every file. `done` is false in the answer when the editor cannot do that; `why` says why it was not done |
| `method` | Go to the method `name` of the class around the block, or the function of the file without a class, and make it when it is not there; it takes `takes` of `module`, or nothing for `""` |

- **A panel changes its own block and nothing else.** For what is outside it asks, with `rename` and `method`, and the editor does it. Only names go from such a message into the text.
- **Steps on their way:** each message of the second table but `ready` has `version`, the number of the last `show`, and `after`, how many edits and steps back the panel made since. The panel goes on at once, without an answer. The editor takes a step only when nothing else changed the text; after the user typed, it refuses that step and those that build on it, and sends the text as it is with a new `show`. The panel is not told of its own steps, unless the block became another one by them, as with a `:>` in the text.
- **Which block:** the one at the caret, or else the one that showed, or the first one of the file that the view is for.
- **`ui-view`,** in `plugins/ui_view`, is the panel of the `ui` plugin: the UI designer (`spec/ide.md`). `tools/install.sh` puts it beside the plugin.

**Pictures in the text.** A view of the kind `preview` draws blocks, which the editor shows in the text: in a line in the place of the code, or beside the lines of a longer block. No plugin has to have one.

- **The program** is started with `--preview` and has no window. On each line of its standard input it gets one message of a panel, as `{"name":"show","value":{…}}`: `look`, `files` and `show`. `show` has two more fields, `most`, the width that there is, and `scale`, the pixels for 100 of the text.
- **For each `show` it writes a line:** `version` as it was in the message, `w` and `h`, the size in the text, `base`, how far the baseline is below the top, and the picture: `across` and `down`, its pixels, and `rgba`, these in base64, four bytes each. Without them there is nothing to see, as for a block with a mistake; the editor may keep the last picture then.
- **`base`** of 0 or more says that the picture is made for a line, as that of a formula, and stands there from the start. With -1 one in a line shows only when the user asks for it.
- **The library:** `std.ui.plugin_preview` has `serve` for the program, which draws on a window in memory (`app.open_canvas`), and `drawing_of` for the editor.
- **From the language server:** an editor sets `experimental.pplcPreviews` beside `pplcViews` to hear of these views.
- **`ui-view`** draws the blocks of the `ui` plugin as the designer shows them, in the look that programs have for this user.
- **`html-view`,** in `plugins/html_view`, is the panel of the `html` plugin and draws its blocks: the HTML designer (`spec/ide.md`). It shows a block with the engine of the browser, which is a project of its own, so `tools/install.sh` builds it when it finds the browser's sources in `../browser` or in `PPL_BROWSER`. It reads files of the program's own folder, nothing of the network, and runs no script.
- **An idea for later:** a kind of view that shows a block as a drawing in its line, as a formula (`notes/math-formulas.md`).

### 14.21 Blocks that an editor puts in

A plugin may offer its blocks to an editor, which has them in a menu and puts one in with a shortcut. It need not: like panels, colors and tips, this is something more that a plugin can do.

```
"inserts":[{"mode":"","title":"Part of a window","shortcut":"Shift+Alt+U"}]
```

| Field | Meaning |
| --- | --- |
| `mode` | The mode of the block, `""` or left out for none. An entry with a mode that is not in `modes` is left out |
| `title` | What the user reads in the menu; the name of the DSL when it is left out |
| `shortcut` | Keys, as `Shift+Alt+U`, or `""` |

- **In `plugins/protocol.ppl`** the plugin's class also implements `inserted`.
- **The shortcut is a proposal.** The editor's own keys come first, the user may choose others, and of two plugins with the same keys the first by name has them. A shortcut with Ctrl and Alt together has no effect, since that is AltGr, which writes signs such as `{` on many keyboards.
- **What comes into the text:** `<:name  :>`, or `<:name:mode  :>`, with the caret in it, or around what is selected. Not in another block.
- **From the language server:** an editor that sets `experimental.pplcInserts` in its capabilities gets the notification `pplc/inserts` with `root` and `inserts`: the fields above with `dsl`. It comes after the first check of a project and when the list changes, also for plugins of which no block is there: the server asks each once and ends it again. A plugin that the project brings is asked when the user trusts it (section 14.11).
