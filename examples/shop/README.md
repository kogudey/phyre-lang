# Corner Shop, a website

A small shop: visitors look for products and fill a cart, sign up at the checkout, and see
their orders. The admin sends orders, changes products with their pictures, and sees the
customers. The desktop program in [../shop_desk](../shop_desk) works with the same database.

## Starting it

In pide: open this folder and press F5. Or with ocak, in this folder:

    sh run.sh            # http://localhost:8080/

The first start makes the database, with twelve products and an admin, `admin@example.org`.
The password is told once, in the log: in pide under Output, with `run.sh` in
`run/logs/shop/error.log`. All that the shop keeps is in `run/`; without that folder it
starts anew.

    sh ../shop_walk/test.sh   # starts a shop of its own and walks through it
    pplc test .               # in data/: the rules of the shop, without a website

It needs the headers of SQLite (`libsqlite3-dev` on Debian and Ubuntu, `sqlite-devel` on
Fedora), and the walk those of OpenSSL (`libssl-dev`, `openssl-devel`).

## Where things are

| | |
| --- | --- |
| `data/` | A library with the tables (`sql/`), all queries and the rules, such as that nobody buys the last cup twice. It knows no website |
| `base.ppl` | What every page has: the database, and the visitor's session; and two bases more, for pages of customers and of the admin |
| `parts.ppl` | HTML that several pages share, as elements: `<product_card>`, `<page_links>` |
| `home.ppl`, `product.ppl`, `cart.ppl`, `checkout.ppl`, `orders.ppl` | The pages for visitors and customers |
| `accounts.ppl` | Signing up, in and out |
| `admin/` | The pages of the admin |
| `errors.ppl` | What shows for a wrong address, or when somebody has to sign in first |
| `site.ppl`, `settings.ppl` | What runs before the first request, and where files are kept |
| `public/` | The style sheet and the pictures |

## What to look at

- **A query with conditions:** `search` in `data/products.ppl` is one block for every form of
  the search page, and the compiler checks each of them.
- **A transaction:** `buy` in `data/purchases.ppl` takes the whole cart or nothing of it.
- **A form:** the fields of `checkout.ppl` are called `to[name]`, `to[address]` and `to[city]`,
  so they fill the record `to`. It is `checkout_form|http.invalid`: a mistake shows the form
  again with what was typed. A file is a field like the others: `product[picture]` in
  `admin/products.ppl`.
- **Roles are types:** a page that extends `customer_page` has the account of its customer as
  `this.me`, never null, and who is not signed in does not come that far. `admin_page` goes on
  from there, and a customer gets the same answer as for a page that is not there. A page that
  forgets its base does not compile, since it has no `me`.

## On a server

`ocak` builds the folder when it is uploaded as a zip. There the shop keeps its files in
`/data` of the site, which has to be there, and its cookie goes over HTTPS only. As root, on a
server with the package of `ocak`:

    useradd -m shop                                  # the site runs as this user
    useradd --system --no-create-home shop-build     # and is built as this one
    mkdir -p /srv/web/shop
    install -d -o shop /srv/web/shop/public /srv/web/shop/data

`/etc/ocak/ocak.conf`:

    listen { http: 0.0.0.0:80, https: 0.0.0.0:443 }
    acme { terms: agreed  email: you@example.org }    // the terms of Let's Encrypt

`/etc/ocak/groups/shop.conf`:

    user_group shop {
        os_user: shop
        chroot: /srv/web/shop
        compile {
            dsl_plugins {
                html: /usr/libexec/pplc/dsl/html, sql: /usr/libexec/pplc/dsl/sql
            }
        }
        vhost { name: shop.example.org  tls: auto  static_root: /public  site: shop  max_body: 8mb }
    }

Then start it, and upload the shop, with pide (Build, Deploy…) or as a zip of this folder:

    systemctl enable --now ocak
    ocakctl deploy shop shop.example.org shop.zip

The password of the first admin is in `/var/log/ocak/shop/error.log`.
