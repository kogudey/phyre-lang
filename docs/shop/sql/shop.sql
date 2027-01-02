-- timestamp: 2026-12-01 10:00
create table users (
    id integer primary key,
    name text not null,
    email text,
    city text not null default 'Izmir'
);

create table orders (
    id integer primary key,
    user_id integer not null references users (id),
    total decimal(10,2) not null,
    placed date not null
);
