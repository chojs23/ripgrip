CREATE TABLE customers (
    id INTEGER PRIMARY KEY, name TEXT NOT NULL, email TEXT UNIQUE, city TEXT, vip BOOLEAN NOT NULL DEFAULT 0, since DATE NOT NULL
);
CREATE TABLE products (id INTEGER PRIMARY KEY, name TEXT NOT NULL, price DECIMAL(8, 2) NOT NULL, stock INTEGER NOT NULL DEFAULT 0);
CREATE TABLE orders (
    id INTEGER PRIMARY KEY, customer_id INTEGER NOT NULL REFERENCES customers (id), status TEXT NOT NULL DEFAULT 'new',
    total DECIMAL(10, 2) NOT NULL, note TEXT, created_at TIMESTAMP NOT NULL
);
CREATE TABLE order_items (
    order_id INTEGER NOT NULL REFERENCES orders (id), product_id INTEGER NOT NULL REFERENCES products (id),
    quantity INTEGER NOT NULL DEFAULT 1, PRIMARY KEY (order_id, product_id)
);
CREATE TABLE stores (id INTEGER PRIMARY KEY, city TEXT NOT NULL, latitude REAL, longitude REAL);
CREATE INDEX orders_by_status ON orders (status, created_at);
CREATE VIEW open_orders AS SELECT * FROM orders WHERE status IN ('new', 'paid');
INSERT INTO customers (name, email, city, vip, since) VALUES
    ('Ada Park', 'ada@example.com', 'Seoul', 1, '2024-03-02'), ('Ben Ortiz', 'ben@example.com', 'Valencia', 0, '2024-05-19'),
    ('Chloe Roux', 'chloe@example.com', 'Lyon', 0, '2024-06-30'), ('Daan Vos', NULL, 'Utrecht', 1, '2024-09-11'),
    ('Emi Sato', 'emi@example.com', 'Osaka', 0, '2025-01-08'), ('Finn Berg', 'finn@example.com', 'Oslo', 0, '2025-02-14'),
    ('Grace Okoro', 'grace@example.com', 'Lagos', 1, '2025-04-01'), ('Hugo Lima', 'hugo@example.com', 'Porto', 0, '2025-04-27'),
    ('Ines Costa', NULL, 'Lisbon', 0, '2025-08-03'), ('Jonas Weber', 'jonas@example.com', 'Berlin', 1, '2025-10-22'),
    ('Kira Novak', 'kira@example.com', 'Prague', 0, '2025-11-05'), ('Liam Byrne', 'liam@example.com', NULL, 0, '2025-12-12');
INSERT INTO products (name, price, stock) VALUES
    ('Desk lamp', 39.90, 42), ('Floor lamp', 119.00, 7), ('Oak desk', 480.00, 5), ('Office chair', 219.50, 18),
    ('Notebook', 4.20, 310), ('Shelf', 74.00, 23), ('Wall clock', 28.00, 0), ('Lamp shade', 16.50, 64);
INSERT INTO stores (city, latitude, longitude) VALUES
    ('Seoul', 37.57, 126.98), ('Osaka', 34.69, 135.50), ('Lisbon', 38.72, -9.14), ('Berlin', 52.52, 13.40), ('Oslo', 59.91, 10.75),
    ('Lagos', 6.52, 3.38), ('Toronto', 43.65, -79.38), ('Austin', 30.27, -97.74), ('Melbourne', -37.81, 144.96);
WITH RECURSIVE n (i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 1240)
INSERT INTO orders (customer_id, status, total, note, created_at)
SELECT i * 7919 % 12 + 1, CASE WHEN i > 1180 THEN 'new' WHEN i % 17 = 0 THEN 'returned' WHEN i % 3 = 0 THEN 'paid' ELSE 'shipped' END,
    round((i * 104729 % 38000) / 100.0 + 4.2, 2), CASE i % 11 WHEN 0 THEN 'gift wrap' WHEN 5 THEN 'call first' END,
    datetime('2026-01-02 08:15:00', '+' || (i * 7) || ' hours', '+' || (i * 37 % 60) || ' minutes') FROM n;
INSERT OR IGNORE INTO order_items (order_id, product_id, quantity)
SELECT id, id * 31 % 8 + 1, id % 3 + 1 FROM orders UNION ALL SELECT id, id * 17 % 8 + 1, 1 FROM orders WHERE id % 2 = 0;
