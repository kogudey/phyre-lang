-- timestamp: 2026-10-01 10:00
create table user (
    id int primary key auto_increment,
    name varchar(100) null comment 'type:human_name',
    email varchar(240) not null unique comment 'label:E-mail; type:email',
    age int comment 'type:shop.app.rules.adult_age',
    type enum('customer', 'staff', 'from') not null default 'customer',
    message varchar(100) default 'hello',
    created timestamp not null default current_timestamp
);

create table `order` (
    id int primary key auto_increment,
    user_id int not null references user(id),
    ordered date not null,
    total decimal(12, 2)
);

create table order_item (
    order_id int not null references `order`(id),
    code varchar(20) not null,
    quantity int not null default 1,
    primary key (order_id, code)
);

create table `odd-names` (
    id int primary key,
    `first name` text,
    `value` bigint unsigned not null,
    marks set('new', 'in progress') null,
    double_id int generated always as (id * 2),
    data blob
) comment 'label:Odd ones';
create table `range` (id int primary key auto_increment, word text);
create table plain_log (line text);
