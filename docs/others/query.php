<?php
require "/libs/vendor/autoload.php";
use Illuminate\Database\Capsule\Manager as DB;
$m = new DB; $m->addConnection(['driver' => 'sqlite', 'database' => ':memory:']); $m->setAsGlobal();
DB::statement("create table users (id integer primary key, name text not null, email text, city text not null)"); DB::statement("create table orders (id integer primary key, user_id integer not null, total decimal(10,2) not null, placed date not null)");
DB::insert("insert into users (name, email, city) values ('Ada', 'ada@example.org', 'Izmir'), ('Bora', null, 'Ankara'), ('Cem', null, 'Izmir'), ('Derya', 'derya@example.org', 'Bursa')"); DB::insert("insert into orders (user_id, total, placed) values (1, 900, '2026-12-20'), (2, 40, '2026-12-22'), (3, 30, '2026-12-23'), (4, 700, '2026-12-24'), (2, 25, '2025-01-05')");
//---
function toCheck(string $since, float $large, ?string $text): void {
    $orders = DB::table('orders as o')
        ->join('users as u', 'u.id', '=', 'o.user_id')
        ->where('o.placed', '>=', $since)
        ->where(function ($q) use ($large) {
            $q->where('o.total', '>=', $large)
              ->orWhere(function ($q) {
                  $q->whereNull('u.email')
                    ->where('u.city', '<>', 'Izmir');
              });
        })
        ->when($text !== null, function ($q) use ($text) {
            $q->where(function ($q) use ($text) {
                $q->where('u.name', 'like', $text)
                  ->orWhere('u.email', 'like', $text);
            });
        })
        ->orderByDesc('o.total')
        ->get(['u.name', 'o.total']);
    foreach ($orders as $o) {
        echo $o->name, ' ', $o->total, "\n";
    }
}
//---
toCheck('2026-12-01', 500, null); echo "--\n"; toCheck('2026-12-01', 500, '%der%');
