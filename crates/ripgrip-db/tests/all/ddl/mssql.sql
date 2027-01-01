CREATE TYPE dbo.short_name FROM nvarchar(40) NOT NULL;
GO
CREATE TABLE [dbo].[customers] (
    [id] INT IDENTITY(1,1) NOT NULL,
    [email] NVARCHAR(200) NOT NULL,
    [name] dbo.short_name CONSTRAINT df_name DEFAULT ('nobody'),
    [active] BIT NOT NULL DEFAULT 1,
    [height] INT NULL CHECK (height > 0 AND height < 300),
    [country] CHAR(2) DEFAULT 'KR' CHECK (country IN ('KR', 'US', 'JP')),
    [created] DATETIME2 NOT NULL DEFAULT getdate(),
    [notes] NVARCHAR(MAX),
    CONSTRAINT [customers_pk] PRIMARY KEY CLUSTERED ([id] ASC),
    CONSTRAINT [customers_email] UNIQUE ([email])
);
GO
create table orders (
    id bigint identity primary key,
    customer_id int not null constraint orders_customer references customers (id) on delete cascade,
    parent_id bigint references dbo.orders,
    total decimal(10, 2) not null default 0,
    twice as (total * 2) persisted,
    note varchar(50) collate Latin1_General_BIN2,
    constraint positive check (total >= 0),
    unique (customer_id, note)
)
create index orders_total on orders (total desc) include (note) where total > 10
create nonclustered index orders_note on dbo.orders (note)
alter table orders add status varchar(20) not null constraint df_status default 'new', extra int
alter table orders alter column extra bigint not null
create table logs (at datetime2(3) not null default sysdatetime(), text nvarchar(max))
create sequence numbers as int start with 100 increment by 5
GO
EXEC sp_addextendedproperty N'MS_Description', N'who buys', N'SCHEMA', N'dbo', N'TABLE', N'customers';
EXEC sys.sp_addextendedproperty @name = N'MS_Description', @value = N'it''s unique', @level0type = N'SCHEMA',
    @level0name = N'dbo', @level1type = N'TABLE', @level1name = N'customers', @level2type = N'COLUMN', @level2name = N'email';
GO
create view big_orders as
select o.id, o.total, c.email
from orders o
join customers c on c.id = o.customer_id
where o.total > 100
GO
create function dbo.add_one(@n int) returns int as begin return @n + 1 end
GO
create or alter procedure clean_up @before date as delete from logs where at < @before
GO
create trigger logged on orders after insert, update as
begin
    insert into logs (text) select concat('new;', id) from inserted
end
GO
