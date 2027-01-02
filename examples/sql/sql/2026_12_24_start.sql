-- timestamp: 2026-12-24 10:00
create table category (
    id integer primary key,
    parent_id integer references category(id),
    name text not null
);
create table customer (
    id integer primary key,
    name text not null, -- type:human_name
    email text not null unique, -- type:email
    country text not null default 'TR', -- type:country_code
    blocked boolean not null default 0
);
create table product (
    id integer primary key,
    category_id integer not null references category(id),
    title text not null,
    price float not null
);
create table orders (
    id integer primary key,
    customer_id integer not null references customer(id),
    status text not null default 'new',
    ordered date not null
);
create table order_item (
    order_id integer not null references orders(id),
    product_id integer not null references product(id),
    quantity integer not null default 1,
    price float not null,
    primary key (order_id, product_id)
);
create table stock (
    product_id integer primary key references product(id),
    amount integer not null,
    changed datetime not null default current_timestamp
);
