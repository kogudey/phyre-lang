use chrono::NaiveDate;
use diesel::prelude::*;

diesel::table! { users (id) { id -> Integer, name -> Text, email -> Nullable<Text>, city -> Text, } }
diesel::table! { orders (id) { id -> Integer, user_id -> Integer, total -> Double, placed -> Date, } }
diesel::joinable!(orders -> users (user_id));
diesel::allow_tables_to_appear_in_same_query!(users, orders);

//---
fn to_check(
    db: &mut SqliteConnection,
    since: NaiveDate,
    large: f64,
    text: Option<&str>,
) -> QueryResult<()> {
    let mut q = orders::table
        .inner_join(users::table)
        .filter(orders::placed.ge(since))
        .filter(
            orders::total.ge(large).or(users::email
                .is_null()
                .and(users::city.ne("Izmir"))),
        )
        .order(orders::total.desc())
        .select((users::name, orders::total))
        .into_boxed();
    if let Some(text) = text {
        q = q.filter(
            users::name.like(text).or(users::email
                .like(text)
                .assume_not_null()),
        );
    }
    for (name, total) in q.load::<(String, f64)>(db)? {
        println!("{name} {total}");
    }
    Ok(())
}
//---

fn main() {
    let mut db = SqliteConnection::establish(":memory:").unwrap();
    for s in ["create table users (id integer primary key, name text not null, email text, city text not null)", "create table orders (id integer primary key, user_id integer not null, total decimal(10,2) not null, placed date not null)", "insert into users (name, email, city) values ('Ada', 'ada@example.org', 'Izmir'), ('Bora', null, 'Ankara'), ('Cem', null, 'Izmir'), ('Derya', 'derya@example.org', 'Bursa')", "insert into orders (user_id, total, placed) values (1, 900, '2026-12-20'), (2, 40, '2026-12-22'), (3, 30, '2026-12-23'), (4, 700, '2026-12-24'), (2, 25, '2025-01-05')"] { diesel::sql_query(s).execute(&mut db).unwrap(); }
    let since = NaiveDate::from_ymd_opt(2026, 12, 1).unwrap();
    to_check(&mut db, since, 500.0, None).unwrap();
    println!("--");
    to_check(&mut db, since, 500.0, Some("%der%")).unwrap();
}
