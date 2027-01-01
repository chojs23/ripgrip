CREATE TABLE IF NOT EXISTS `customers` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `email` varchar(200) NOT NULL COMMENT 'it''s unique',
  `name` varchar(80) DEFAULT 'nobody' NOT NULL,
  `feeling` enum('sad','ok','happy') DEFAULT 'ok',
  `active` boolean DEFAULT true,
  `height` integer unsigned DEFAULT NULL,
  `price` decimal(10, 2) NOT NULL DEFAULT 0,
  `created` timestamp NOT NULL DEFAULT CURRENT_TIMESTAMP ON UPDATE CURRENT_TIMESTAMP,
  `day` datetime DEFAULT now(),
  `notes` text,
  PRIMARY KEY (`id`),
  UNIQUE KEY `customers_email` (`email`),
  KEY (`name`, `height` DESC)
) ENGINE=InnoDB AUTO_INCREMENT=57 COMMENT='who buys';

create table orders (
    id bigint unsigned not null auto_increment primary key,
    customer_id int not null,
    parent_id bigint unsigned,
    total numeric(10, 2) not null default 0,
    twice decimal(12,2) generated always as (total * 2) stored,
    note varchar(50) unique,
    code char(5) character set latin1 collate latin1_bin,
    constraint positive check (total >= 0),
    constraint orders_customer foreign key (customer_id) references customers (id) on delete cascade,
    foreign key (parent_id) references orders (id)
) comment 'what they buy';

create index orders_total on orders (total);
create unique index orders_both on orders (customer_id, note(10));
alter table orders add column status varchar(20) not null default 'new' after total, add index (status);
alter table orders modify status varchar(30) not null default 'new';
alter table orders change code short_code char(6) character set latin1 collate latin1_bin;

create table logs (id int auto_increment primary key, text text, at datetime(3) default current_timestamp(3));

create view big_orders as
select o.id, o.total, c.email
from orders o
join customers c on c.id = o.customer_id
where o.total > 100;

delimiter //
create function add_one(n int) returns int deterministic
begin
    return n + 1;
end //

create procedure clean_up(in before_day date)
begin
    delete from logs where at < before_day;
end //

create trigger logged after insert on orders for each row
begin
    insert into logs (text) values (concat('new;', new.id));
end //
delimiter ;
