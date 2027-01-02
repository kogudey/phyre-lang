package main

import (
	"fmt"

	"gorm.io/driver/sqlite"
	"gorm.io/gorm"
	"gorm.io/gorm/logger"
)

//---
type order struct {
	Name  string
	Total float64
}

func toCheck(db *gorm.DB, since string, large float64, text *string) error {
	q := db.Table("orders o").
		Select("u.name, o.total").
		Joins("join users u on u.id = o.user_id").
		Where("o.placed >= ?", since).
		Where(db.Where("o.total >= ?", large).
			Or(db.Where("u.email is null").Where("u.city <> ?", "Izmir")))
	if text != nil {
		q = q.Where(db.Where("u.name like ?", *text).
			Or("u.email like ?", *text))
	}
	var orders []order
	if err := q.Order("o.total desc").Scan(&orders).Error; err != nil {
		return err
	}
	for _, o := range orders {
		fmt.Println(o.Name, o.Total)
	}
	return nil
}
//---

func main() {
	db, err := gorm.Open(sqlite.Open(":memory:"), &gorm.Config{Logger: logger.Discard})
	if err != nil { panic(err) }
	for _, s := range []string{"create table users (id integer primary key, name text not null, email text, city text not null)", "create table orders (id integer primary key, user_id integer not null, total decimal(10,2) not null, placed date not null)", "insert into users (name, email, city) values ('Ada', 'ada@example.org', 'Izmir'), ('Bora', null, 'Ankara'), ('Cem', null, 'Izmir'), ('Derya', 'derya@example.org', 'Bursa')", "insert into orders (user_id, total, placed) values (1, 900, '2026-12-20'), (2, 40, '2026-12-22'), (3, 30, '2026-12-23'), (4, 700, '2026-12-24'), (2, 25, '2025-01-05')"} {
		if err := db.Exec(s).Error; err != nil { panic(err) }
	}
	if err := toCheck(db, "2026-12-01", 500, nil); err != nil { panic(err) }
	fmt.Println("--")
	der := "%der%"
	if err := toCheck(db, "2026-12-01", 500, &der); err != nil { panic(err) }
}
