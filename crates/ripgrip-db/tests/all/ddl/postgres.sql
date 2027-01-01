-- Written by hand, in the way that people write such files.
create type mood as enum ('sad', 'ok');
alter type mood add value 'happy' after 'ok';
create type place as (x int, y numeric(10,2));
create domain email as varchar(200) check (value like '%@%');

create table if not exists customers (
    id serial primary key,
    email email not null unique,
    name varchar(80) default 'nobody' not null,
    feeling mood default 'ok',
    tags text[] default '{}',
    created timestamptz not null default now(),
    height int check (height > 0 and height < 300),
    age int check (age between 1 and 150),
    country char(2) default 'KR' check (country in ('KR', 'US', 'JP')),
    ratio double precision default 0.5,
    "Odd Name" bool default false
);
comment on table customers is 'who buys; and why';
comment on column customers.email is 'it''s unique';

create table orders (
    id bigint generated always as identity,
    customer_id int not null references customers on delete cascade,
    parent_id bigint,
    total decimal(10, 2) not null default 0,
    twice numeric(12,2) generated always as (total * 2) stored,
    note text collate "C",
    constraint orders_pk primary key (id),
    constraint positive check (total >= 0),
    unique (customer_id, note),
    foreign key (parent_id) references orders (id) on update cascade deferrable initially deferred
);
create index on orders (customer_id);
create index orders_lower on orders (lower(note), total desc) where total > 10;
create unique index concurrently if not exists orders_note on orders using btree (note) include (total);
create index customers_tags on customers using gin (tags);
alter table orders add column state varchar(20) default 'new';
alter table orders alter column state set not null;
alter table orders add constraint known_state check (state <> '');
alter table orders rename column state to status;

create table logs (at timestamp(3) not null, text text, primary key (at)) partition by range (at);
create table logs_2024 partition of logs for values from ('2024-01-01') to ('2025-01-01');
create unlogged table scratch (id uuid default gen_random_uuid() primary key, data jsonb default '{}'::jsonb);

create sequence numbers start with 100 increment by 5 cache 3;

create view big_orders as
select o.id, o.total, c.email
from orders o
join customers c on c.id = o.customer_id
where o.total > 100;

create materialized view totals as select customer_id, sum(total) as total from orders group by customer_id;
create index on totals (customer_id);

create or replace function add_one(n int, step integer default 1) returns integer
    language sql immutable
as $$ select n + step $$;

create function log_it() returns trigger as $body$
begin
    insert into logs values (now(), 'new;');
    return new;
end;
$body$ language plpgsql;

create procedure clean_up(before date) language sql as $$ delete from logs where at < before $$;

create trigger logged after insert or update of total on orders
    for each row when (new.total > 5) execute procedure log_it();
