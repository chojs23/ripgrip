//! The types that a column or a value can have.

use crate::Engine;

/// Those that most tables use, with the usual length.
pub fn common_types(engine: Engine) -> &'static [&'static str] {
    match engine {
        Engine::Postgres => &[
            "integer",
            "bigint",
            "text",
            "varchar(255)",
            "boolean",
            "numeric(10,2)",
            "double precision",
            "date",
            "timestamp with time zone",
            "timestamp without time zone",
            "uuid",
            "jsonb",
            "bytea",
        ],
        Engine::Cockroach => &[
            "bigint",
            "integer",
            "text",
            "varchar(255)",
            "boolean",
            "numeric(10,2)",
            "double precision",
            "date",
            "timestamp with time zone",
            "timestamp without time zone",
            "uuid",
            "jsonb",
            "bytea",
        ],
        Engine::Redshift => &[
            "bigint",
            "integer",
            "varchar(255)",
            "varchar(max)",
            "boolean",
            "numeric(10,2)",
            "double precision",
            "date",
            "timestamp",
            "timestamptz",
            "super",
            "varbyte(1024)",
        ],
        Engine::Mysql => &[
            "int",
            "bigint",
            "varchar(255)",
            "text",
            "tinyint(1)",
            "decimal(10,2)",
            "double",
            "date",
            "datetime",
            "timestamp",
            "json",
            "char(36)",
            "blob",
        ],
        Engine::Sqlite => &["INTEGER", "TEXT", "REAL", "NUMERIC", "BLOB"],
        Engine::DuckDb => &[
            "INTEGER",
            "BIGINT",
            "VARCHAR",
            "BOOLEAN",
            "DECIMAL(10,2)",
            "DOUBLE",
            "DATE",
            "TIMESTAMP",
            "TIMESTAMP WITH TIME ZONE",
            "UUID",
            "JSON",
            "VARCHAR[]",
            "BLOB",
        ],
        Engine::SqlServer => &[
            "int",
            "bigint",
            "nvarchar(255)",
            "nvarchar(max)",
            "bit",
            "decimal(10,2)",
            "float",
            "date",
            "datetime2",
            "datetimeoffset",
            "uniqueidentifier",
            "varbinary(max)",
        ],
        Engine::Oracle => &[
            "NUMBER",
            "NUMBER(10)",
            "NUMBER(10,2)",
            "VARCHAR2(255)",
            "NVARCHAR2(255)",
            "CHAR(1)",
            "CLOB",
            "DATE",
            "TIMESTAMP(6)",
            "TIMESTAMP(6) WITH TIME ZONE",
            "BINARY_DOUBLE",
            "RAW(16)",
            "BLOB",
        ],
        Engine::ClickHouse => &[
            "UInt64",
            "Int32",
            "String",
            "LowCardinality(String)",
            "Bool",
            "Decimal(10, 2)",
            "Float64",
            "Date",
            "DateTime",
            "DateTime64(3)",
            "UUID",
            "JSON",
            "Array(String)",
            "Map(String, String)",
        ],
        Engine::Redis | Engine::DynamoDb | Engine::MongoDb => &[],
    }
}

/// The others, for somebody who types the start of a name.
pub(crate) fn more_types(engine: Engine) -> &'static str {
    match engine {
        Engine::Postgres => {
            "int smallint real numeric varchar char json time timestamp timestamptz interval inet cidr macaddr serial \
             bigserial smallserial money xml tsvector tsquery point bit"
        }
        Engine::Cockroach => {
            "int smallint string real numeric decimal float varchar char time timestamp timestamptz interval inet \
             serial geometry geography"
        }
        Engine::Redshift => {
            "int smallint real numeric decimal varchar char time timetz geometry geography hllsketch varbyte"
        }
        Engine::Mysql => {
            "integer tinyint smallint mediumint varchar char decimal float bit time year binary varbinary tinytext \
             mediumtext longtext tinyblob mediumblob longblob geometry point"
        }
        Engine::Sqlite => "INT VARCHAR CHAR BOOLEAN DATE DATETIME DECIMAL DOUBLE FLOAT ANY",
        Engine::DuckDb => {
            "TINYINT SMALLINT HUGEINT UTINYINT USMALLINT UINTEGER UBIGINT FLOAT REAL DECIMAL TEXT TIME TIMESTAMPTZ \
             INTERVAL BIT"
        }
        Engine::SqlServer => {
            "tinyint smallint nvarchar varchar nchar char decimal numeric real money smallmoney time datetime \
             smalldatetime binary varbinary rowversion xml sql_variant hierarchyid geometry geography"
        }
        Engine::Oracle => {
            "INTEGER FLOAT VARCHAR2 NVARCHAR2 CHAR NCHAR NCLOB TIMESTAMP BINARY_FLOAT RAW ROWID XMLTYPE JSON BOOLEAN"
        }
        Engine::ClickHouse => {
            "UInt8 UInt16 UInt32 UInt128 UInt256 Int8 Int16 Int64 Int128 Int256 Float32 Date32 DateTime64 Decimal \
             FixedString Nullable Array Map Tuple IPv4 IPv6 Dynamic"
        }
        Engine::Redis | Engine::DynamoDb | Engine::MongoDb => "",
    }
}

/// What MySQL can turn a value into, which are not the types of its columns.
pub(crate) const MYSQL_CASTS: &str = "signed unsigned char decimal double float date datetime time year binary json";
