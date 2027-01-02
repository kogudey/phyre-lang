import datetime, decimal
from sqlalchemy import *
meta = MetaData()
users = Table("users", meta, Column("id", Integer, primary_key=True), Column("name", String, nullable=False), Column("email", String), Column("city", String, nullable=False))
orders = Table("orders", meta, Column("id", Integer, primary_key=True), Column("user_id", ForeignKey("users.id"), nullable=False), Column("total", Numeric(10, 2), nullable=False), Column("placed", Date, nullable=False))
db = create_engine("sqlite://").connect()
meta.create_all(db)
db.execute(text("insert into users (name, email, city) values ('Ada', 'ada@example.org', 'Izmir'), ('Bora', null, 'Ankara'), ('Cem', null, 'Izmir'), ('Derya', 'derya@example.org', 'Bursa')")); db.execute(text("insert into orders (user_id, total, placed) values (1, 900, '2026-12-20'), (2, 40, '2026-12-22'), (3, 30, '2026-12-23'), (4, 700, '2026-12-24'), (2, 25, '2025-01-05')"))
sought = text
#---
def to_check(db, since, large, text):
    u, o = users.c, orders.c
    q = (
        select(u.name, o.total)
        .join_from(orders, users)
        .where(
            o.placed >= since,
            or_(
                o.total >= large,
                and_(u.email.is_(None), u.city != "Izmir"),
            ),
        )
        .order_by(o.total.desc())
    )
    if text is not None:
        q = q.where(or_(u.name.like(text), u.email.like(text)))
    for name, total in db.execute(q):
        print(name, total)
#---
to_check(db, datetime.date(2026, 12, 1), decimal.Decimal(500), None)
print("--")
to_check(db, datetime.date(2026, 12, 1), decimal.Decimal(500), "%der%")
