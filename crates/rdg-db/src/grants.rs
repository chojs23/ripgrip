//! Who may do what: reads the rights on something in a database, and writes the SQL that
//! changes them.

use std::collections::BTreeMap;

use crate::{
    DbError, DbObject, Engine, ObjectKind, Result, Session, Value,
    catalog::{Row, text},
    change,
    complete::identifier,
    edit::{literal, quote},
};

/// Something that rights are given on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Securable {
    /// Everything that a server of MySQL has.
    Server,
    /// A database of PostgreSQL.
    Database(String),
    Schema(String),
    /// Every table and view that a schema of PostgreSQL has now. In MySQL, the rights on a
    /// schema are those on its tables.
    TablesOf(String),
    Object(DbObject),
}

/// Who gets rights.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Grantee {
    /// `PUBLIC` of PostgreSQL.
    Everyone,
    Role(String),
    /// MySQL tells users with the same name apart by where they come from.
    User {
        name: String,
        host: String,
    },
}

impl Grantee {
    pub(crate) fn of_mysql(name: String, host: String) -> Self {
        // Only the roles of MariaDB have no host.
        if host.is_empty() { Self::Role(name) } else { Self::User { name, host } }
    }

    /// Reads `'ada'@'%'`. Nothing in it is escaped.
    fn from_quoted(text: &str) -> Self {
        let inner = text.strip_prefix('\'').and_then(|text| text.strip_suffix('\'')).unwrap_or(text);
        let (name, host) = inner.rsplit_once("'@'").unwrap_or((inner, ""));
        Self::of_mysql(name.to_owned(), host.to_owned())
    }

    pub fn label(&self) -> String {
        match self {
            Self::Everyone => "PUBLIC".into(),
            Self::Role(name) => name.clone(),
            Self::User { name, host } => format!("{name}@{host}"),
        }
    }

    pub(crate) fn sql(&self, engine: Engine) -> String {
        match self {
            Self::Everyone => "PUBLIC".into(),
            Self::Role(name) => identifier(engine, name),
            Self::User { name, host } => {
                let text = |text: &str| literal(engine, &Value::Text(text.into()));
                format!("{}@{}", text(name), text(host))
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum Right {
    #[default]
    No,
    /// On some of the tables.
    Partly,
    Yes,
    /// May also give it to others. In MySQL, that is a right of its own.
    WithGrant,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Held {
    grantee: Grantee,
    privilege: String,
    right: Right,
    /// What stands after `ON`. MySQL only takes a right away from the name that it was given on.
    place: String,
}

/// Why someone may do something without a right of their own.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Through {
    Superuser,
    Everyone,
    /// A member has the rights of its role.
    Role(String),
    /// Someone else than the owner gave the right. Only they can take it away.
    GivenBy(String),
    /// A right on the whole server.
    Server,
    /// A right on the schema, or on all schemas with such a name.
    Schema(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Wider {
    grantee: Grantee,
    /// `None` for all.
    privilege: Option<String>,
    through: Through,
}

/// The rights on a [`Securable`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Grants {
    pub grantees: Vec<Grantee>,
    /// All that there are for this kind of thing.
    pub privileges: Vec<String>,
    pub owners: Vec<String>,
    held: Vec<Held>,
    wider: Vec<Wider>,
    place: String,
}

/// What somebody should be able to do from now on.
pub type Wishes = BTreeMap<(Grantee, String), Right>;

/// MySQL has it for a whole place instead of for each right.
const GRANT_OPTION: &str = "GRANT OPTION";

/// These come first in lists, as they are the ones that matter most.
const FIRST: [&str; 4] = ["SELECT", "INSERT", "UPDATE", "DELETE"];

const MYSQL_SCHEMA: [&str; 19] = [
    "SELECT",
    "INSERT",
    "UPDATE",
    "DELETE",
    "CREATE",
    "ALTER",
    "DROP",
    "INDEX",
    "REFERENCES",
    "CREATE VIEW",
    "SHOW VIEW",
    "TRIGGER",
    "EVENT",
    "EXECUTE",
    "CREATE ROUTINE",
    "ALTER ROUTINE",
    "CREATE TEMPORARY TABLES",
    "LOCK TABLES",
    GRANT_OPTION,
];

const MYSQL_TABLE: [&str; 13] = [
    "SELECT",
    "INSERT",
    "UPDATE",
    "DELETE",
    "CREATE",
    "ALTER",
    "DROP",
    "INDEX",
    "REFERENCES",
    "CREATE VIEW",
    "SHOW VIEW",
    "TRIGGER",
    GRANT_OPTION,
];

const MYSQL_ROUTINE: [&str; 3] = ["EXECUTE", "ALTER ROUTINE", GRANT_OPTION];

impl Grants {
    /// Whether a right can come with that of giving it to others.
    pub fn can_pass_on(engine: Engine) -> bool {
        engine == Engine::Postgres
    }

    /// The right that somebody has of their own.
    pub fn right(&self, grantee: &Grantee, privilege: &str) -> Right {
        self.held_by(grantee, privilege).map(|held| held.right).max().unwrap_or_default()
    }

    fn held_by<'a>(&'a self, grantee: &'a Grantee, privilege: &'a str) -> impl Iterator<Item = &'a Held> {
        self.held.iter().filter(move |held| held.grantee == *grantee && held.privilege == privilege)
    }

    /// Why somebody can do this in any case.
    pub fn through<'a>(&'a self, grantee: &'a Grantee, privilege: &'a str) -> impl Iterator<Item = &'a Through> {
        let is_about = move |wider: &&Wider| {
            wider.grantee == *grantee && wider.privilege.as_deref().is_none_or(|other| other == privilege)
        };
        self.wider.iter().filter(is_about).map(|wider| &wider.through)
    }

    /// Whether somebody has any right on this.
    pub fn has_any(&self, grantee: &Grantee) -> bool {
        self.held.iter().any(|held| held.grantee == *grantee)
    }

    /// The SQL for `wishes`. Those that are true already take none.
    pub fn statements(&self, engine: Engine, wishes: &Wishes) -> Vec<String> {
        // A right is first taken away, so that nobody has too many at any time. Each statement
        // has all the rights that go together.
        let mut taken: BTreeMap<(&Grantee, bool, &str), Vec<&str>> = BTreeMap::new();
        let mut given: BTreeMap<(&Grantee, bool, &str), Vec<&str>> = BTreeMap::new();
        for ((grantee, privilege), wish) in wishes {
            let now = self.right(grantee, privilege);
            if now == *wish {
                continue;
            }
            let known = self.held.iter().find(|held| held.grantee == *grantee);
            let place = known.map_or(self.place.as_str(), |held| held.place.as_str());
            match wish {
                Right::No | Right::Partly => {
                    for held in self.held_by(grantee, privilege) {
                        taken.entry((grantee, false, &held.place)).or_default().push(privilege);
                    }
                }
                // Without this, they could still give it to others.
                Right::Yes if now == Right::WithGrant => {
                    taken.entry((grantee, true, place)).or_default().push(privilege);
                }
                Right::Yes => given.entry((grantee, false, place)).or_default().push(privilege),
                Right::WithGrant => given.entry((grantee, true, place)).or_default().push(privilege),
            }
        }
        let list = |mut privileges: Vec<&str>| {
            privileges.sort_by_key(|privilege| self.privileges.iter().position(|known| known == privilege));
            privileges.join(", ")
        };
        let taken = taken.into_iter().map(|((grantee, only_option, place), privileges)| {
            let what = if only_option { "GRANT OPTION FOR " } else { "" };
            format!("REVOKE {what}{} ON {place} FROM {}", list(privileges), grantee.sql(engine))
        });
        let given = given.into_iter().map(|((grantee, with_option, place), privileges)| {
            let option = if with_option { " WITH GRANT OPTION" } else { "" };
            format!("GRANT {} ON {place} TO {}{option}", list(privileges), grantee.sql(engine))
        });
        taken.chain(given).collect()
    }

    /// Those that are only known by their rights, such as `pg_monitor`, come last.
    fn add_unlisted(&mut self) {
        for held in &self.held {
            if !self.grantees.contains(&held.grantee) {
                self.grantees.push(held.grantee.clone());
            }
        }
    }
}

fn text_of(value: &str) -> String {
    literal(Engine::Postgres, &Value::Text(value.into()))
}

fn number(row: &Row, index: usize) -> u64 {
    text(row, index).parse().unwrap_or(0)
}

impl Session {
    pub async fn grants(&mut self, on: &Securable) -> Result<Grants> {
        let mut grants = match self.engine() {
            Engine::Postgres => self.postgres_grants(on).await?,
            Engine::Mysql => self.mysql_grants(on).await?,
            engine => return Err(DbError::query(format!("{} has no users", engine.label()))),
        };
        grants.add_unlisted();
        Ok(grants)
    }

    async fn postgres_grants(&mut self, on: &Securable) -> Result<Grants> {
        let engine = Engine::Postgres;
        // `kind` is what `acldefault` calls it. An empty list of rights stands for the default.
        let tables = |filter: String| {
            format!(
                "SELECT relowner AS owner, coalesce(relacl, acldefault('r', relowner)) AS acl
                 FROM pg_class JOIN pg_namespace n ON n.oid = relnamespace
                 WHERE relkind IN ('r', 'p', 'v', 'm', 'f') AND {filter}"
            )
        };
        let (kind, things, place) = match on {
            Securable::Server => return Err(DbError::query("PostgreSQL has no rights on a whole server")),
            Securable::Database(name) => (
                'd',
                format!(
                    "SELECT datdba AS owner, coalesce(datacl, acldefault('d', datdba)) AS acl
                     FROM pg_database WHERE datname = {}",
                    text_of(name)
                ),
                format!("DATABASE {}", identifier(engine, name)),
            ),
            Securable::Schema(name) => (
                'n',
                format!(
                    "SELECT nspowner AS owner, coalesce(nspacl, acldefault('n', nspowner)) AS acl
                     FROM pg_namespace WHERE nspname = {}",
                    text_of(name)
                ),
                format!("SCHEMA {}", identifier(engine, name)),
            ),
            Securable::TablesOf(schema) => (
                'r',
                tables(format!("nspname = {}", text_of(schema))),
                format!("ALL TABLES IN SCHEMA {}", identifier(engine, schema)),
            ),
            Securable::Object(object) => {
                let (schema, name) = (text_of(&object.schema), text_of(&object.name));
                match &object.kind {
                    ObjectKind::Table(_) => (
                        'r',
                        tables(format!("nspname = {schema} AND relname = {name}")),
                        format!("TABLE {}", change::signature(engine, object)),
                    ),
                    ObjectKind::Routine { arguments, .. } => (
                        'f',
                        format!(
                            "SELECT proowner AS owner, coalesce(proacl, acldefault('f', proowner)) AS acl
                             FROM pg_proc JOIN pg_namespace n ON n.oid = pronamespace
                             WHERE nspname = {schema} AND proname = {name}
                               AND pg_get_function_identity_arguments(pg_proc.oid) = {}",
                            text_of(arguments)
                        ),
                        format!("ROUTINE {}", change::signature(engine, object)),
                    ),
                }
            }
        };

        // The server gives and takes in the name of the owner for all who may act as them. So what
        // others have given stays, and is only shown.
        let rights = format!(
            "WITH things AS ({things})
             SELECT coalesce(pg_get_userbyid(nullif(a.grantee, 0)), ''), a.privilege_type,
                    CASE WHEN a.grantor <> CASE WHEN pg_has_role(t.owner, 'USAGE') THEN t.owner
                                                ELSE current_user::regrole::oid END
                         THEN pg_get_userbyid(a.grantor) END AS giver,
                    count(DISTINCT t.number), count(*) FILTER (WHERE a.is_grantable), (SELECT count(*) FROM things)
             FROM (SELECT *, row_number() OVER () AS number FROM things) t, aclexplode(t.acl) a
             GROUP BY 1, 2, 3"
        );
        let mut grants = Grants { place, ..Grants::default() };
        for row in self.rows(&rights).await? {
            let grantee = match text(&row, 0) {
                name if name.is_empty() => Grantee::Everyone,
                name => Grantee::Role(name),
            };
            let (privilege, giver) = (text(&row, 1), text(&row, 2));
            if !giver.is_empty() {
                let through = Through::GivenBy(giver);
                grants.wider.push(Wider { grantee, privilege: Some(privilege), through });
                continue;
            }
            let (count, with_option, all) = (number(&row, 3), number(&row, 4), number(&row, 5));
            let right = match all {
                _ if with_option == all => Right::WithGrant,
                _ if count == all => Right::Yes,
                _ => Right::Partly,
            };
            grants.held.push(Held { grantee, privilege, right, place: grants.place.clone() });
        }

        let owners = format!("SELECT DISTINCT pg_get_userbyid(owner) FROM ({things}) things ORDER BY 1");
        grants.owners = self.rows(&owners).await?.iter().map(|row| text(row, 0)).collect();
        // The server knows best which rights its version has.
        let all = format!("SELECT privilege_type FROM aclexplode(acldefault('{kind}', 10)) WHERE grantee = 10");
        grants.privileges = self.rows(&all).await?.iter().map(|row| text(row, 0)).collect();
        grants.privileges.sort_by_key(|name| FIRST.iter().position(|first| first == name).unwrap_or(FIRST.len()));

        grants.grantees.push(Grantee::Everyone);
        let roles = "SELECT rolname, rolsuper::int FROM pg_roles
                     WHERE rolname !~ '^pg_' ORDER BY rolcanlogin DESC, rolname";
        for row in self.rows(roles).await? {
            let grantee = Grantee::Role(text(&row, 0));
            if text(&row, 1) == "1" {
                let through = Through::Superuser;
                grants.wider.push(Wider { grantee: grantee.clone(), privilege: None, through });
            }
            grants.grantees.push(grantee);
        }
        // Only a right on all of the tables is one that can be relied on.
        let inherited = format!(
            "WITH things AS ({things}), rights AS (
                 SELECT a.grantee, a.privilege_type FROM things, aclexplode(acl) a
                 GROUP BY 1, 2 HAVING count(*) >= (SELECT count(*) FROM things))
             SELECT r.rolname, a.privilege_type, coalesce(pg_get_userbyid(nullif(a.grantee, 0)), '')
             FROM rights a JOIN pg_roles r ON r.oid <> a.grantee AND NOT r.rolsuper AND r.rolname !~ '^pg_'
                  AND CASE WHEN a.grantee = 0 THEN true ELSE pg_has_role(r.oid, a.grantee, 'USAGE') END
             ORDER BY 1, 2, 3"
        );
        for row in self.rows(&inherited).await? {
            let through = match text(&row, 2) {
                role if role.is_empty() => Through::Everyone,
                role => Through::Role(role),
            };
            let grantee = Grantee::Role(text(&row, 0));
            grants.wider.push(Wider { grantee, privilege: Some(text(&row, 1)), through });
        }
        Ok(grants)
    }

    async fn mysql_grants(&mut self, on: &Securable) -> Result<Grants> {
        let engine = Engine::Mysql;
        let text_of = |value: &str| literal(engine, &Value::Text(value.into()));
        let mut grants = Grants { grantees: self.mysql_users().await?, ..Grants::default() };
        let names = |names: &[&str]| names.iter().map(|name| (*name).to_owned()).collect();

        // Rights on more than was asked for
        let server = self.mysql_rights("USER_PRIVILEGES", "TRUE", "''").await?;
        let schema = match on {
            Securable::Server => None,
            Securable::Database(name) | Securable::Schema(name) | Securable::TablesOf(name) => Some(name),
            Securable::Object(object) => Some(&object.schema),
        };
        let mut own = Vec::new();
        if let Some(schema) = schema {
            let is_object = matches!(on, Securable::Object(_));
            let spellings = [schema.clone(), escaped(schema)];
            for right in self
                .mysql_rights("SCHEMA_PRIVILEGES", &format!("{} LIKE TABLE_SCHEMA", text_of(schema)), "TABLE_SCHEMA")
                .await?
            {
                if is_object || !spellings.contains(&right.place) {
                    grants.wider.push(right.wider(Through::Schema));
                } else {
                    own.push(Held { place: format!("{}.*", quote(engine, &right.place)), ..right });
                }
            }
            grants.wider.extend(server.into_iter().map(|right| right.wider(|_| Through::Server)));
            grants.place = format!("{}.*", quote(engine, &escaped(schema)));
            grants.privileges = names(&MYSQL_SCHEMA);
        } else {
            own.extend(server.into_iter().map(|right| Held { place: "*.*".into(), ..right }));
            grants.place = "*.*".into();
            grants.privileges = self.mysql_privileges().await?;
        }

        if let Securable::Object(object) = on {
            let (schema, name) = (text_of(&object.schema), text_of(&object.name));
            let path = change::signature(engine, object);
            (grants.place, grants.privileges) = match object.kind {
                ObjectKind::Table(_) => {
                    let filter = format!("TABLE_SCHEMA = {schema} AND TABLE_NAME = {name}");
                    own = self.mysql_rights("TABLE_PRIVILEGES", &filter, "''").await?;
                    (path, names(&MYSQL_TABLE))
                }
                ObjectKind::Routine { kind, .. } => {
                    let kind = kind.keyword();
                    own = self
                        .mysql_routine_rights(&format!(
                            "Db = {schema} AND Routine_name = {name} AND Routine_type = '{kind}'"
                        ))
                        .await?;
                    (format!("{kind} {path}"), names(&MYSQL_ROUTINE))
                }
            };
            own.iter_mut().for_each(|held| held.place.clone_from(&grants.place));
        }
        grants.held = own;
        // A server can have rights that `SHOW PRIVILEGES` leaves out.
        for held in &grants.held {
            if !grants.privileges.contains(&held.privilege) {
                grants.privileges.push(held.privilege.clone());
            }
        }
        Ok(grants)
    }

    /// All users, or only those that this user may know of.
    async fn mysql_users(&mut self) -> Result<Vec<Grantee>> {
        let all = "SELECT User, Host FROM mysql.user
                   WHERE User NOT LIKE 'mysql.%' AND User <> 'mariadb.sys' ORDER BY User, Host";
        Ok(match self.rows(all).await {
            Ok(rows) => rows.iter().map(|row| Grantee::of_mysql(text(row, 0), text(row, 1))).collect(),
            Err(_) => {
                let known = "SELECT DISTINCT GRANTEE FROM information_schema.USER_PRIVILEGES ORDER BY 1";
                self.rows(known).await?.iter().map(|row| Grantee::from_quoted(&text(row, 0))).collect()
            }
        })
    }

    /// Reads one of the lists of rights in `information_schema`. They have the same columns.
    async fn mysql_rights(&mut self, list: &str, filter: &str, place: &str) -> Result<Vec<Held>> {
        let sql = format!(
            "SELECT GRANTEE, PRIVILEGE_TYPE, IS_GRANTABLE, {place} FROM information_schema.{list} WHERE {filter}"
        );
        let mut rights = Vec::new();
        for row in self.rows(&sql).await? {
            let (grantee, privilege, place) = (Grantee::from_quoted(&text(&row, 0)), text(&row, 1), text(&row, 3));
            let mut add = |privilege: String| {
                let held = Held { grantee: grantee.clone(), privilege, right: Right::Yes, place: place.clone() };
                if !rights.contains(&held) {
                    rights.push(held);
                }
            };
            if text(&row, 2) == "YES" {
                add(GRANT_OPTION.into());
            }
            // It stands for no right at all.
            if privilege != "USAGE" {
                add(privilege.to_uppercase());
            }
        }
        Ok(rights)
    }

    async fn mysql_routine_rights(&mut self, filter: &str) -> Result<Vec<Held>> {
        let rows = self.rows(&format!("SELECT User, Host, Proc_priv FROM mysql.procs_priv WHERE {filter}")).await?;
        let rights = rows.iter().flat_map(|row| {
            let grantee = Grantee::of_mysql(text(row, 0), text(row, 1));
            let names = text(row, 2);
            let names = names.split(',').filter(|name| !name.is_empty()).map(|name| match name.to_uppercase() {
                name if name == "GRANT" => GRANT_OPTION.to_owned(),
                name => name,
            });
            let held =
                |privilege| Held { grantee: grantee.clone(), privilege, right: Right::Yes, place: String::new() };
            names.map(held).collect::<Vec<_>>()
        });
        Ok(rights.collect())
    }

    /// The rights that this server has.
    async fn mysql_privileges(&mut self) -> Result<Vec<String>> {
        let mut names: Vec<String> = MYSQL_SCHEMA.iter().map(|name| (*name).to_owned()).collect();
        for row in self.rows("SHOW PRIVILEGES").await? {
            let name = text(&row, 0).to_uppercase();
            if name != "USAGE" && name != "PROXY" && !names.contains(&name) {
                names.push(name);
            }
        }
        Ok(names)
    }
}

impl Held {
    fn wider(self, through: impl Fn(String) -> Through) -> Wider {
        Wider { grantee: self.grantee, privilege: Some(self.privilege), through: through(self.place) }
    }
}

/// In a right on a schema, `_` and `%` stand for any letters.
fn escaped(schema: &str) -> String {
    schema.replace('_', "\\_").replace('%', "\\%")
}
