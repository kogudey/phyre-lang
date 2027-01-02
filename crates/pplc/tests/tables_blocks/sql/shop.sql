create table person (
    id integer primary key,
    name text not null, -- type:human_name
    mail text, -- type:email
    boss_id integer references person(id),
    born date,
    type text not null default 'x'
);
create table item (
    id integer primary key,
    person_id integer not null references person(id),
    title varchar(80) not null,
    price decimal(8, 2),
    weight float,
    done boolean not null default 0,
    data blob,
    made datetime default '2026-12-24 10:00:00'
);
create table tag (
    item_id integer not null references item(id),
    word text not null,
    primary key (item_id, word)
);
