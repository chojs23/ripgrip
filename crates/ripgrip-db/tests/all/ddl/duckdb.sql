-- Written by hand, in the way that people write such files.
create type mood as enum ('sad', 'ok', 'it''s fine');
create type place as struct(x int, y numeric(10, 2));
create sequence order_numbers start with 100 increment by 5;

create table if not exists customers (
    id integer primary key,
    email varchar(200) not null unique,
    name text default 'nobody' not null,
    feeling mood default 'ok',
    lives place,
    tags text[] default [],
    created timestamptz not null default now(),
    height int check (height > 0 and height < 300),
    ratio float8 default 0.5,
    "Odd Name" bool default false
);
comment on table customers is 'who buys; and why';
comment on column customers.email is 'it''s unique';

create table orders (
    id bigint default nextval('order_numbers'),
    customer_id int not null references customers (id),
    total decimal(10, 2) not null default 0,
    twice numeric(12, 2) generated always as (total * 2) virtual,
    note text collate nocase,
    constraint orders_pk primary key (id),
    constraint positive check (total >= 0),
    unique (customer_id, note)
);
alter table orders add column state varchar(20) default 'new';
create index orders_customer on orders (customer_id);
create unique index orders_note on orders (note, total);

create table logs (made timestamp_ms not null, text text, primary key (made));

create view big_orders as
select o.id, o.total, c.email
from orders o
join customers c on c.id = o.customer_id
where o.total > 100;

create macro add_one(n, step := 1) as n + step;
create or replace macro latest(most) as table select * from logs order by made desc limit most;

create trigger logged after insert on orders
    referencing new table as fresh
    for each statement insert into logs select now(), 'new;' from fresh;
