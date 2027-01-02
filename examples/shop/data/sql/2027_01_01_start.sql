-- timestamp: 2027-01-01 10:00
create table account (
    id integer primary key,
    email text not null unique, -- type:email
    name text not null, -- type:human_name
    password text not null,
    is_admin bool not null default false,
    joined datetime not null default current_timestamp
);

create table category (
    id integer primary key,
    name text not null unique
);

-- Money is in cents, a whole number.
create table product (
    id integer primary key,
    category_id int not null references category (id),
    name text not null,
    about text not null default '',
    price int not null check (price >= 0),
    stock int not null default 0 check (stock >= 0),
    picture text not null default '',
    on_sale bool not null default true
);
create index product_category on product (category_id);

create table purchase (
    id integer primary key,
    account_id int not null references account (id),
    name text not null,
    address text not null,
    city text not null,
    status text not null default 'open' check (status in ('open', 'sent', 'delivered', 'cancelled')),
    total int not null,
    placed datetime not null default current_timestamp
);
create index purchase_account on purchase (account_id);

-- The name and the price are those of the day of the purchase.
create table purchase_line (
    purchase_id int not null references purchase (id),
    product_id int not null references product (id),
    name text not null,
    price int not null,
    amount int not null check (amount > 0),
    primary key (purchase_id, product_id)
);
