# Other languages in yours

Programs are full of other languages: regular expressions, SQL, HTML, commands for the shell. In most languages they are texts in quotes. Nobody reads them before they run, a `\` has to be written twice, and a value from a user can change what they mean.

In PPL they are blocks, from `<:name` to `:>`.

```ppl
//! run
import std.regex.{regex};

regex date = <:regex (\d{4})-(\d\d)-(\d\d):>;
echo date.replace("Due on 2026-12-24.", "$3.$2.$1"), "\n";
```

What stands inside is written as the other language has it. A `\d` is a `\d`.

## Who reads it

For each language there is a **plugin**, a small program that the compiler asks: here is a block, what is it? The plugin answers with PPL code, or says what is wrong and where. So a mistake inside of a block is found like any other:

```ppl
//! error
import std.regex.{regex};

regex word = <:regex ([a-z]+:>;
```

An editor asks the same plugin, for colors, for what could come next, and for the meaning of the word under the mouse.

These come with PPL:

| Block | For | Gives |
| --- | --- | --- |
| `<:regex … :>` | Regular expressions | A `regex`, made once |
| `<:sql … :>` | Queries, [the next chapter](10-sql.html) | A query with typed rows |
| `<:html … :>` | Pages and parts of pages | Elements, or a text |
| `<:shell … :>` | Commands | A text, with every value in quotes |
| `<:css … :>`, `<:ui … :>` | [Windows](11-screens.html) | Styles and components |
| `<:txt … :>` | Long texts | A `string` |

## Values cannot break out

A block knows where a value stands. In the shell that matters more than anywhere:

```ppl
//! run
string file = "my notes; rm -rf ~.txt";
echo <:shell wc -l < $file:>, "\n";
```

The name stays one word, whatever is in it. In HTML it is the same idea with other signs:

```ppl
//! run
string name = "<script>alert(1)</script>";
string page = <:html:string <p>Hello, {name}!</p> :>;
echo page.trim(), "\n";
```

`:string` behind the name is a **mode**. It tells the plugin what you want from it. Without one, an `html` block gives objects that the program can change before it writes them:

```ppl
//! run
auto list = <:html <ul id=todo prop><li prop=*items>{what}</li></ul> :>;
foreach (["tea", "milk & honey"] as thing) {
    list.todo.items.add().what = thing;
}
echo list.to_string(), "\n";
```

`prop` marks what the program may reach, and `*` says that there can be many. `list.todo.items` is a name that the compiler knows, so a misspelled one does not compile.

## Your own

A plugin is a program that reads requests from its input and answers on its output. It can be written in PPL, and the one for `regex` is a few hundred lines. Plugins are programs that run on your computer while you build, so `pplc` asks before it runs one that it has not seen. [The reference](../reference/dsl-14.7.html) has the whole talk between the two.
