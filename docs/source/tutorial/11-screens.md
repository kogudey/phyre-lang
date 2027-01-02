# Windows and web pages

Both need nothing beyond what comes with PPL.

## A web page

A controller answers requests for an address. What its methods take comes from the request, and is tested against its type before the method runs.

```ppl
//! check
import std.http;

resource greeting implements http.controller {
    const string route = '/hello/{name}';

    fn get(string name, int times = 1): http.response {
        return http.response.html(<:html:string <p>Hello, {name}!</p> :>.repeat(times));
    }

    destruct {}
}

http.server s = try http.listen("127.0.0.1:8080");
try s.serve();
```

`/hello/Ada?times=3` gives three greetings, and `/hello/Ada?times=many` is answered with an error that names `times`. There is a server in the library for your own computer and for small sites. **ocak** is the one for many sites with TLS.

`pplc new web mysite` begins a site with a page, a layout and a style sheet.

## A window

A window is made of elements with styles, as a web page is. But it is drawn by the program itself, without a browser inside.

```ppl
//! check
import std.ui;
import std.ui.dom.{element};
import std.ui.widget.{button, label};

class counter extends element {
    private int n = 0;

    use <:ui
        label shown [ text: "0" ]
        button more [
            text: "One more"
            click: add
        ]
    :>;

    fn add(ui.mouse_event e) {
        this.n++;
        this.shown.text = "" + this.n;
    }
}

ui.app app = new ui.app();
ui.window w = try app.open("Counter", 240, 120);
w.body.append(new counter());
try app.run();
```

`shown` and `more` are names in the block, and members of the class. So `this.shown.text` is checked, and so is the name of the method behind `click`.

Colors and sizes are CSS, in a `<:css` block or a file, and the compiler reads that too. The same program runs in a terminal when `project.ini` says `screen = terminal`.

`pplc new desktop myapp` begins one. **pide**, the editor that comes with PPL, is written like this, and has a designer that shows a `ui` block while you write it.
