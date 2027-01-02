# Shop desk, a desktop program

Orders, products and customers of the website in [../shop](../shop), in a window. It uses the
same library for the database, so both have the same rules, and it can run while the website
does: a new order shows within seconds.

    pplc -c . --release -o shop_desk
    ./shop_desk                     # the database of ../shop, or shop.db here without one
    ./shop_desk /path/to/shop.db

    pplc test .                     # without a screen: SDL_VIDEODRIVER=offscreen

It needs SDL3 and SQLite, and the plugins `sql`, `css` and `ui` (`tools/install.sh`). Whoever
can read the file can use the program, so there is no password.

| | |
| --- | --- |
| `desk.ppl` | The window, with its menu and tabs |
| `orders_page.ppl`, `products_page.ppl`, `customers_page.ppl` | A page each, as a `<:ui` block and the code behind it |
| `product_form.ppl` | The dialog for a product |
| `styles.ppl` | How it looks |
