//! The logos of the databases, so that the explorer tells them apart at a glance. Those of Amazon Redshift and Oracle
//! are not free to use, so they have pictures of our own: a warehouse full of columns, and a temple.

use gpui_kit::{Hsla, component::Icon, rgb};
use ripgrip_db::Engine;

/// The logo, and its colour. That is the one of the brand, or a lighter one on a dark background,
/// where most of them could hardly be seen.
pub fn logo(engine: Engine, is_mariadb: bool, is_dark: bool) -> (Icon, Hsla) {
    let (picture, light, dark): (&[u8], _, _) = match engine {
        Engine::Postgres => (include_bytes!("../assets/logos/postgresql.svg"), 0x336791, 0x6fa3d4),
        Engine::Cockroach => (include_bytes!("../assets/logos/cockroachdb.svg"), 0x6933ff, 0xa58bff),
        Engine::Redshift => (include_bytes!("../assets/logos/redshift.svg"), 0xc2570c, 0xf0934a),
        Engine::Mysql if is_mariadb => (include_bytes!("../assets/logos/mariadb.svg"), 0x003545, 0xa8c3cc),
        Engine::Mysql => (include_bytes!("../assets/logos/mysql.svg"), 0x00618a, 0x4aa8d8),
        Engine::Sqlite => (include_bytes!("../assets/logos/sqlite.svg"), 0x0f80cc, 0x5cb4ec),
        Engine::DuckDb => (include_bytes!("../assets/logos/duckdb.svg"), 0x1a1a1a, 0xffe34d),
        Engine::ClickHouse => (include_bytes!("../assets/logos/clickhouse.svg"), 0x8a7600, 0xf5f04a),
        Engine::Oracle => (include_bytes!("../assets/logos/oracle.svg"), 0xa8371f, 0xe5836c),
        Engine::Redis => (include_bytes!("../assets/logos/redis.svg"), 0xd82c20, 0xe8604f),
        Engine::DynamoDb => (include_bytes!("../assets/logos/dynamodb.svg"), 0x4053d6, 0x7f8df2),
        Engine::SqlServer => (include_bytes!("../assets/logos/sqlserver.svg"), 0xcc2927, 0xf0706a),
        Engine::MongoDb => (include_bytes!("../assets/logos/mongodb.svg"), 0x3f9132, 0x62bb54),
    };
    (Icon::default().data(picture), rgb(if is_dark { dark } else { light }).into())
}
