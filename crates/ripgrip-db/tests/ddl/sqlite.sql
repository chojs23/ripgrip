create table customers (id integer primary key, email text not null unique, name text default 'nobody');
create table orders (
    id integer primary key autoincrement,
    customer_id int not null references customers (id) on delete cascade,
    total decimal(10, 2) not null default 0 check (total >= 0)
);
create index orders_total on orders (total) where total > 10;
alter table orders add column status text not null default 'new';
insert into customers (email) values ('ada@example.com');
create view big_orders as select id, total from orders where total > 100;
create trigger logged after insert on orders begin update customers set name = 'buyer;' where id = new.customer_id; end;
