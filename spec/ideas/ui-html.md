# An idea: tables and forms that bring their server

This was the mode `html` of the `ui` block, and is no part of the specification. A `<:ui … :>` block runs in a browser as it is (`ppl.md`, ppljs), so a mode of its own is not needed. What may be worth taking up again is the table or form that knows its columns from the database, and brings the searching, the paging and the saving with it. It was never built.

## The old text

`ui` describes screens made of components, such as tables, forms and modals, and connects them to the database. A block without a mode makes elements of std.ui (Output of std.ui below). A mode names another output: `html`, which is not in the compiler yet and which this section describes first. The standard components come with the distribution, and a program can add its own (Components below).

```
fn contacts_page(connection db): std.html.dom {   // in contacts.ppl
    return <:ui:html
        panel [
            table contacts [
                url: "api/contacts"
                db [
                    connection: $db
                    source: contacts
                ]
                column name [
                    label: "Name"
                    dbref: name
                    sort: inc
                ]
            ]
        ]
    :>;
}
```

- **Output:** the mode names the output and is the only thing in the header. `<:ui:html … :>` gives an object of a class generated for the block, which extends `std.html.dom`, so it can be appended to a page like an html block (section 14.17). The class is named by the compiler (section 14.8), here `contacts_contacts_page_block`.
- **Server side:** the plugin also generates the standard logic behind each table and form, because it knows every column and input. A table answers searches with filtering, sorting and paging; a form loads a row, validates it and saves it. The block's object has a `handle` method for this (Server logic below).
- **Schema:** columns, keys, foreign keys, labels and types come from the sql plugin's generated classes (section 14.15). The dialect comes from the connection's type.

#### Components

```
namespace app.widgets;

@std.ui.style(file: "status-badge.css")
@std.ui.script(file: "status-badge.js")
class status_badge implements std.ui.component {
    construct(private string text, private string tone = "neutral") {}

    fn html(): std.html.dom {
        string text = this.text;
        string tone = this.tone;
        return <:html <span class="badge {tone}">{text}</span> :>;
    }
}

// in a ui block, in a file that imports app.widgets
status-badge [
    text: "Active"
    tone: "good"
]
```

- **Any class:** every class that implements `std.ui.component` can be used as a component in a ui block. The standard components are classes in `std.ui` that implement it too, so the same rules hold for them and for a program's own.
- **The interface:** `interface component { fn html(): std.html.dom; }`. The `html` mode calls it when the block is evaluated, to build that component's part of the page. The output of std.ui does not use it: its components are elements (Output of std.ui below).
- **Finding them:** the ui plugin lists `std.ui.component` in `scan`, so the compiler sends it every class that implements the interface, directly or through others, with its constructor and methods (section 14.8). The list is sent again whenever one changes.
- **Type names:** a block writes the class name with `-` for each `_`, so `status_badge` is `status-badge`. The name is found like a type named in the file's code, through its namespace and imports, and `std.ui` is always in scope. A name that fits two classes is an error; write it in full, as in `app.widgets.status-badge`. A reserved word always means the block's own entry, so a class named `db` must be written in full.
- **Properties:** each property is a named argument of the class's constructor, so the block above runs `new status_badge(text: "Active", tone: "good")`. A parameter without a default must be given, and a property the constructor does not take is an error.
- **Values:** a value must fit its parameter's type, and the type decides how a bare word is read: as a case of the parameter's enum, as the name of another component in the block, as in `popup: typehelp`, which passes that component's object, or, for a parameter of type `std.ui.callback`, as a callback name, as in `formatter: edit_link`. `$name` must have the parameter's type.
- **Children:** a component can hold children only when its class has a public method `add` that takes one component. The plugin creates each component with its properties, then passes its children to `add` in source order. When `add` takes a narrower type, such as `tab`, only components of that type may be nested in it. A child inside a class without `add` is an error.
- **Style and script files:** a class names its files with the attributes `std.ui.style` and `std.ui.script`, as above, one attribute per file and as many as it needs. A path is relative to the class's source file. The plugin reads the files at build time, so a missing file is an error at the class, and the language server reruns the plugin when one changes.
- **Inline tags:** a `<style>` or `<script>` element in the dom that `html` returns is taken out of the component's place and combined with the files in the same way.
- **Combining:** when the block is evaluated, it puts the style of every component it used into one `<style>` element at the start of its output, and their scripts into one `<script>` element at the end. A class's files appear once, however many times the class is used, and inline text that is the same is kept once. They go in the order each class is first used in the block, with a class's files before its inline text. The standard components bring theirs the same way.
- **Safe embedding:** a file whose text contains `</style` or `</script` would end the element early, so it is an error at build time, or at evaluation for inline text. Combining is per block, so two ui blocks on one page each carry their own copy.
- **Data components:** `table`, `form` and their data-columns stay the plugin's own, because the plugin generates their server logic. A program's component can sit anywhere a component can, a form included, but it is not a column and is not saved. A program can't add data-components or data-columns yet.
- **Checking:** all of this is checked when the block is expanded, and an error points at its line in the block.

#### The db block

```
db [
    connection: $db
    source: contacts
    alias users: creators
]
```

- **One per block:** a block holds at most one data-component and one `db` block. The `db` block goes in the root or in that data-component.
- **Fields:** `source`, the main table, and `connection` are required. `alias table: name` lets the same table be joined more than once, and is allowed only inside `db`.
- **url:** `url` sits on the table or form, not in `db`. A form, or a table with `use: fetch`, needs one. The address is written by hand, and the program routes it to the block's `handle` method.

#### Columns

- **Kinds:** a column has `dbref` or `dbexp`, never both. A column with neither is for display only: it is not selected, filtered or sorted.
- **dbexp:** `dbexp: first_name || ' ' || last_name` is SQL, passed through unchanged. It adds no joins and reads no variables.
- **Clashing names:** when two values share an SQL name, such as `types.label` and `roles.label`, each one is selected under its component's name.

The `dbref` forms, with `contacts` as the source:

```
dbref: email                                      // a source column
dbref: types.label@type_id                        // primary-key shortcut, inner join
dbref: types.label@types<->type_id                // target table
dbref: creators.name@creators.id<->created_by     // target column, through an alias
dbref: cusers.verified@cusers.contact_id<-id      // left join
dbref: contacts.name@contacts.id<->students.contact_id~students.booking_id<->bookings.id   // bridged, with bookings as the source
```

- **Join operators:** `<->` inner, `<-` left, `->` right, `<=>` full outer (not on MySQL), `<*>` cross.
- **Join rules:** the table before `.` must be the joined table. The right side of a join must be the source, or a table joined by a later hop or by another `dbref`.
- **Keys:** the shortcut and the target-table form use the primary key from the table's generated object. When it is missing or composite, use the target-column form.
- **One join per table:** each table or alias is joined once. Joining it again with a different condition is an error, so use an alias for that.

#### Fixed conditions

```
restrict: [
    [
        dbref: status
        eq: "active"
    ]
    [
        dbref: age
        ge: 18
    ]
]
```

- **Always applied:** the conditions are joined with AND and always applied, so a search can narrow the rows but never widen them.
- **Null:** `is: null` and `not: null` test for NULL.

#### Forms

- **Foreign keys:** an input whose `dbref` is a foreign key becomes a select of the referenced rows. The referenced table needs a display column, given by a `display:` table comment (section 14.15).
- **Validation:** an input takes the type of its column, so a value that breaks the rule of its type (section 3.12) is told beside it; nothing has to be asked for.
- **Required:** a column that is not nullable is a required input.
- **Saving:** a save finds the row by the source table's primary key and writes it with `db.update` (section 14.15), so only changed columns are sent.

#### Server logic

- **handle:** `handle(string request): !string` takes the JSON of one request, runs the table's search, or the form's load or save, and answers in JSON. Values from the request are always bound as parameters, and `restrict` is applied to every query.
- **formatter:** In `html` mode a callback is the name of a JavaScript function in the page, called with the row's values, that returns the cell's HTML.
- **Not specified yet:** the requests and answers of forms, paging fields and the shape of a table's answer.

A table's request holds a search, written the same way for every table:

```
search {
    type: ANY | ALL
    conditions: [ condition | search, … ]
    sort: { column: <instance name>, direction: INC | DEC }
}

condition {
    operator: eq | ne | lt | gt | le | ge | is | not | like | notlike
    arguments: [ argument, … ]
}

argument {
    type: field, column: <instance name>
  | type: expr,  expr: "<value>"
}
```

- **Combining:** `ALL` joins the conditions with AND and `ANY` with OR. A search in `conditions` is a nested group, so `(a or b) and c` is an `ALL` search holding an `ANY` search and a condition. The whole search is then joined to `restrict` with AND, so it can only narrow the rows.
- **Fields:** a `field` argument names a column by its instance name, as `sort` does, and the column must allow filtering. The plugin turns it into that column's `dbref` or `dbexp`, so a `dbexp` column can be searched too, and table and column names never reach the browser. Any other name is rejected, so a request cannot read data the table does not show.
- **Values:** an `expr` argument is a value, never SQL. It is bound as a parameter and converted to the field's type; a value that does not convert rejects the request.
- **Operators:** `eq`, `ne`, `lt`, `gt`, `le`, `ge`, `like` and `notlike` take two arguments. `is` and `not` take one field and test it for NULL. `like` patterns keep their `%` and `_`.
- **Sort:** `column` names a column by its instance name, and it must allow sorting. Without `sort`, the column's own `sort` setting in the block decides.
- A search may nest 8 levels deep and hold 100 conditions in all; a larger one is rejected.

#### Example

```
auto editor = <:ui:html
    panel [
        db [
            connection: $db
            source: contacts
        ]
        edit-button [
            text: "New contact"
            form: contact
        ]
        modal editor [
            title: "Contact"
            form contact [
                url: "api/contact"
                input first_name [
                    label: "First name"
                    dbref: first_name
                ]
                input email [
                    label: "Email"
                    dbref: email
                ]
                select type_id [
                    label: "Type"
                    dbref: type_id
                    button help [
                        label: "?"
                        popup: typehelp
                    ]
                ]
                button save [
                    label: "Save"
                    type: submit
                ]
            ]
            div typehelp [
                label [
                    text: "Clients buy from us, suppliers sell to us."
                ]
            ]
        ]
    ]
:>;
```

#### Checking

- **Schema:** every `dbref` is checked against the generated classes when the block is compiled, so a wrong table, column or key is an error at its line.
- **Queries:** the plugin builds the query of each table and form and checks it like an sql block (section 14.16). `dbexp` text is checked as part of that query.
- **Not specified yet:** the full list of standard components and their properties, and `select-create`.


