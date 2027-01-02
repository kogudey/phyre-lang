-- timestamp: 2026-12-03 10:00
alter table user add column last_order_id int null;
alter table user add constraint last_order foreign key (last_order_id) references `order`(id);
