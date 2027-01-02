//! Who may do what: reads the rights on something in a database, and writes the SQL that
//! changes them.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::{
    DbError, DbObject, Engine, ObjectKind, Result, RoutineKind, Session, Value,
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
    /// A database of PostgreSQL or SQL Server.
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
    /// `PUBLIC` of PostgreSQL and SQL Server.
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
            // It is a role like any other there, and a database can care about large letters.
            Self::Everyone if engine == Engine::SqlServer => "public".into(),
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
    /// Only in SQL Server. It is stronger than any right that they have in another way.
    Denied,
    #[default]
    No,
    /// On some of the tables, or some of the columns.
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
    /// A right on the whole database.
    Database,
    /// A right on the schema, or on all schemas with such a name.
    Schema(String),
    /// Only for some of its columns.
    Columns,
    /// Why they may not do it, whatever else they have.
    Denied(Box<Through>),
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
const FIRST: [&str; 5] = ["SELECT", "INSERT", "UPDATE", "DELETE", "EXECUTE"];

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

const COCKROACH_DATABASE: [&str; 6] = ["CONNECT", "CREATE", "DROP", "BACKUP", "RESTORE", "ZONECONFIG"];
const COCKROACH_SCHEMA: [&str; 2] = ["USAGE", "CREATE"];
const COCKROACH_TABLE: [&str; 9] =
    ["SELECT", "INSERT", "UPDATE", "DELETE", "CREATE", "DROP", "BACKUP", "CHANGEFEED", "ZONECONFIG"];

const MYSQL_ROUTINE: [&str; 3] = ["EXECUTE", "ALTER ROUTINE", GRANT_OPTION];

impl Grants {
    /// Whether a right can come with that of giving it to others.
    pub fn can_pass_on(engine: Engine) -> bool {
        engine.is_postgres_like() || engine == Engine::SqlServer
    }

    /// Whether a right can be denied, which is more than not to give it.
    pub fn can_deny(engine: Engine) -> bool {
        engine == Engine::SqlServer
    }

    /// The right that somebody has of their own.
    pub fn right(&self, grantee: &Grantee, privilege: &str) -> Right {
        let rights = || self.held_by(grantee, privilege).map(|held| held.right);
        rights().find(|right| *right == Right::Denied).or_else(|| rights().max()).unwrap_or_default()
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

    /// To give the same rights again.
    pub(crate) fn wishes(&self) -> Wishes {
        let held = self.held.iter().map(|held| (held.grantee.clone(), held.privilege.clone()));
        held.map(|(grantee, privilege)| (self.right(&grantee, &privilege), (grantee, privilege)))
            .map(|(right, of)| (of, right))
            .collect()
    }

    /// The SQL for `wishes`. Those that are true already take none.
    pub fn statements(&self, engine: Engine, wishes: &Wishes) -> Vec<String> {
        // A right is first taken away, so that nobody has too many at any time. Each statement
        // has all the rights that go together.
        let mut taken: BTreeMap<(&Grantee, bool, &str), Vec<&str>> = BTreeMap::new();
        let mut given: BTreeMap<(&Grantee, bool, &str), Vec<&str>> = BTreeMap::new();
        let mut denied: BTreeMap<(&Grantee, &str), Vec<&str>> = BTreeMap::new();
        for ((grantee, privilege), wish) in wishes {
            let now = self.right(grantee, privilege);
            if now == *wish {
                continue;
            }
            let known = self.held.iter().find(|held| held.grantee == *grantee);
            let place = known.map_or(self.place.as_str(), |held| held.place.as_str());
            match wish {
                Right::Denied => denied.entry((grantee, place)).or_default().push(privilege),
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
        // SQL Server wants to hear that those who got it from them lose it too.
        let cascade = |grantee: &Grantee, privileges: &[&str]| {
            let passes_on = privileges.iter().any(|privilege| self.right(grantee, privilege) == Right::WithGrant);
            if engine == Engine::SqlServer && passes_on { " CASCADE" } else { "" }
        };
        let list = |mut privileges: Vec<&str>| {
            privileges.sort_by_key(|privilege| self.privileges.iter().position(|known| known == privilege));
            privileges.join(", ")
        };
        let taken = taken.into_iter().map(|((grantee, only_option, place), privileges)| {
            let what = if only_option { "GRANT OPTION FOR " } else { "" };
            let cascade = cascade(grantee, &privileges);
            format!("REVOKE {what}{} ON {place} FROM {}{cascade}", list(privileges), grantee.sql(engine))
        });
        let denied = denied.into_iter().map(|((grantee, place), privileges)| {
            let cascade = cascade(grantee, &privileges);
            format!("DENY {} ON {place} TO {}{cascade}", list(privileges), grantee.sql(engine))
        });
        let given = given.into_iter().map(|((grantee, with_option, place), privileges)| {
            let option = if with_option { " WITH GRANT OPTION" } else { "" };
            format!("GRANT {} ON {place} TO {}{option}", list(privileges), grantee.sql(engine))
        });
        taken.chain(denied).chain(given).collect()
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
            Engine::Cockroach => self.cockroach_grants(on).await?,
            Engine::Mysql => self.mysql_grants(on).await?,
            Engine::SqlServer => self.mssql_grants(on).await?,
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
                    ObjectKind::Other { .. } => {
                        return Err(DbError::query("Only tables, views and routines have permissions here"));
                    }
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

    /// It has the lists of PostgreSQL, but nothing in them, and never tells who gave a right. `SHOW GRANTS` would
    /// tell the rest in one way for all, but goes through the members of each role for it. That takes seconds on a
    /// server with many users, so only databases, which are quick, are asked like this.
    async fn cockroach_grants(&mut self, on: &Securable) -> Result<Grants> {
        let engine = Engine::Cockroach;
        let owners =
            |of: &str, filter: String| format!("SELECT DISTINCT pg_get_userbyid({of}) FROM {filter} ORDER BY 1");
        let relation = |filter: String| {
            owners("relowner", format!("pg_class JOIN pg_namespace n ON n.oid = relnamespace WHERE {filter}"))
        };
        let mut tables = 1;
        let (known, place, rights, owners): (&[&str], _, _, _) = match on {
            Securable::Server => return Err(DbError::query("CockroachDB has no rights on a whole server")),
            Securable::Database(name) => (
                &COCKROACH_DATABASE,
                format!("DATABASE {}", identifier(engine, name)),
                format!("(SELECT * FROM [SHOW GRANTS ON DATABASE {}])", identifier(engine, name)),
                owners("datdba", format!("pg_database WHERE datname = {}", text_of(name))),
            ),
            Securable::Schema(name) => (
                &COCKROACH_SCHEMA,
                format!("SCHEMA {}", identifier(engine, name)),
                format!("information_schema.schema_privileges WHERE table_schema = {}", text_of(name)),
                owners("nspowner", format!("pg_namespace WHERE nspname = {}", text_of(name))),
            ),
            Securable::TablesOf(schema) => {
                let is_table = format!("nspname = {} AND relkind IN ('r', 'v', 'm')", text_of(schema));
                let names = format!(
                    "SELECT relname FROM pg_class JOIN pg_namespace n ON n.oid = relnamespace WHERE {is_table}"
                );
                tables = self.rows(&names).await?.len();
                (
                    &COCKROACH_TABLE,
                    format!("ALL TABLES IN SCHEMA {}", identifier(engine, schema)),
                    format!(
                        "information_schema.table_privileges
                         WHERE table_schema = {} AND table_name IN ({names})",
                        text_of(schema)
                    ),
                    relation(is_table),
                )
            }
            Securable::Object(object) => {
                let (schema, name) = (text_of(&object.schema), text_of(&object.name));
                let path = change::signature(engine, object);
                match &object.kind {
                    ObjectKind::Other { .. } => {
                        return Err(DbError::query("Only tables, views and routines have permissions here"));
                    }
                    ObjectKind::Table(_) => (
                        &COCKROACH_TABLE,
                        format!("TABLE {path}"),
                        format!(
                            "information_schema.table_privileges WHERE table_schema = {schema} AND table_name = {name}"
                        ),
                        relation(format!("nspname = {schema} AND relname = {name}")),
                    ),
                    ObjectKind::Routine { kind, arguments } => {
                        let routine = format!(
                            "pg_proc JOIN pg_namespace n ON n.oid = pronamespace
                             WHERE nspname = {schema} AND proname = {name}
                               AND pg_get_function_identity_arguments(pg_proc.oid) = {}",
                            text_of(arguments)
                        );
                        (
                            &["EXECUTE"],
                            format!("{} {path}", if *kind == RoutineKind::Function { "FUNCTION" } else { "PROCEDURE" }),
                            format!(
                                "information_schema.role_routine_grants WHERE routine_schema = {schema}
                                 AND specific_name IN (SELECT proname || '_' || pg_proc.oid::text FROM {routine})"
                            ),
                            owners("proowner", routine),
                        )
                    }
                }
            }
        };

        // Some versions have more rights than others.
        let mut privileges: Vec<String> = known.iter().map(|&name| name.to_owned()).collect();
        // How many of the tables somebody has a right on, and may give to others.
        let mut held: BTreeMap<(String, String), (usize, usize)> = BTreeMap::new();
        if tables > 0 {
            // One says `t`, the others `YES`.
            let rights = format!(
                "SELECT grantee, privilege_type, (is_grantable::text IN ('true', 't', 'YES'))::int FROM {rights}"
            );
            let rows = self.rows(&rights).await?;
            let named = rows.iter().map(|row| text(row, 1)).filter(|name| name != "ALL");
            let more: BTreeSet<String> = named.filter(|name| !privileges.contains(name)).collect();
            privileges.extend(more);
            for row in &rows {
                let (grantee, privilege, passes_on) = (text(row, 0), text(row, 1), text(row, 2) == "1");
                let all = privileges.iter().filter(|name| privilege == "ALL" || **name == privilege);
                for privilege in all {
                    let (count, with_option) = held.entry((grantee.clone(), privilege.clone())).or_default();
                    *count += 1;
                    *with_option += usize::from(passes_on);
                }
            }
        }
        let mut grants = Grants { place, privileges, ..Grants::default() };
        grants.owners = self.rows(&owners).await?.iter().map(|row| text(row, 0)).collect();

        // The members of each role, also through others.
        let members = "SELECT pg_get_userbyid(roleid), pg_get_userbyid(member) FROM pg_auth_members";
        let mut members_of: HashMap<String, Vec<String>> = HashMap::new();
        for row in self.rows(members).await? {
            members_of.entry(text(&row, 0)).or_default().push(text(&row, 1));
        }
        let roles =
            "SELECT rolname, rolsuper::int FROM pg_roles WHERE rolname <> 'node' ORDER BY rolcanlogin DESC, rolname";
        let roles = self.rows(roles).await?;
        let is_super = |name: &str| roles.iter().any(|row| text(row, 0) == name && text(row, 1) == "1");
        grants.grantees.push(Grantee::Everyone);
        for row in &roles {
            let (name, is_super) = (text(row, 0), text(row, 1) == "1");
            let grantee = Grantee::Role(name);
            if is_super {
                let through = Through::Superuser;
                grants.wider.push(Wider { grantee: grantee.clone(), privilege: None, through });
            }
            grants.grantees.push(grantee);
        }
        for ((name, privilege), (count, with_option)) in held {
            let right = match tables {
                _ if with_option == tables => Right::WithGrant,
                _ if count == tables => Right::Yes,
                _ => Right::Partly,
            };
            let (heirs, through) = if name == "public" {
                (roles.iter().map(|row| text(row, 0)).collect(), Through::Everyone)
            } else {
                let mut heirs: Vec<String> = Vec::new();
                let mut open = vec![name.clone()];
                while let Some(role) = open.pop() {
                    for member in members_of.get(&role).into_iter().flatten().filter(|member| **member != name) {
                        if !heirs.contains(member) {
                            heirs.push(member.clone());
                            open.push(member.clone());
                        }
                    }
                }
                (heirs, Through::Role(name.clone()))
            };
            // Only a right on all of the tables is one that can be relied on.
            for heir in heirs.into_iter().filter(|heir| count == tables && !is_super(heir)) {
                let (grantee, through) = (Grantee::Role(heir), through.clone());
                grants.wider.push(Wider { grantee, privilege: Some(privilege.clone()), through });
            }
            let grantee = if name == "public" { Grantee::Everyone } else { Grantee::Role(name) };
            grants.held.push(Held { grantee, privilege, right, place: grants.place.clone() });
        }
        Ok(grants)
    }

    async fn mssql_grants(&mut self, on: &Securable) -> Result<Grants> {
        let engine = Engine::SqlServer;
        let text_of = |value: &str| literal(engine, &Value::Text(value.into()));
        // `class` is what the catalog calls the kind of thing, and `schema` the one that it is in.
        let (class, id, schema, place) = match on {
            Securable::Server => return Err(DbError::query("Only rights in a database can be shown")),
            Securable::Database(name) => (0, "0".into(), "NULL".into(), format!("DATABASE::{}", quote(engine, name))),
            Securable::Schema(name) | Securable::TablesOf(name) => {
                (3, format!("SCHEMA_ID({})", text_of(name)), "NULL".into(), format!("SCHEMA::{}", quote(engine, name)))
            }
            Securable::Object(object) => {
                let path = format!("{}.{}", quote(engine, &object.schema), quote(engine, &object.name));
                let schema = format!("SCHEMA_ID({})", text_of(&object.schema));
                (1, format!("OBJECT_ID({})", text_of(&path)), schema, format!("OBJECT::{path}"))
            }
        };
        let mut grants = Grants { place, ..Grants::default() };

        let facts = format!(
            "SELECT RTRIM(o.type), USER_NAME(COALESCE(o.principal_id, s.principal_id, 1)) FROM (SELECT 1) one (n)
             LEFT JOIN sys.objects o ON {class} = 1 AND o.object_id = {id}
             LEFT JOIN sys.schemas s ON s.schema_id = CASE WHEN {class} = 3 THEN {id} ELSE {schema} END"
        );
        let facts = self.rows(&facts).await?;
        let kind = facts.first().map(|row| text(row, 0)).unwrap_or_default();
        grants.owners = facts.iter().map(|row| text(row, 1)).collect();
        // The server names all that there are for any object, but not which fit to a view, for example.
        let (scope, unfit) = match (class, kind.as_str()) {
            (0, _) => (
                "DATABASE",
                "SELECT 'CREATE DATABASE' WHERE DB_NAME() <> 'master'
                 UNION ALL
                 SELECT name FROM (VALUES ('ADMINISTER DATABASE BULK OPERATIONS'), ('KILL DATABASE CONNECTION'),
                                          ('ALTER ANY DATABASE EVENT SESSION')) azure (name)
                 WHERE SERVERPROPERTY('EngineEdition') <> 5",
            ),
            (3, _) => ("SCHEMA", ""),
            (_, "U" | "S") => ("OBJECT", "'EXECUTE', 'RECEIVE'"),
            (_, "V" | "IF") => ("OBJECT", "'EXECUTE', 'RECEIVE', 'UNMASK', 'VIEW CHANGE TRACKING'"),
            (_, "TF" | "FT") => {
                ("OBJECT", "'INSERT', 'UPDATE', 'DELETE', 'EXECUTE', 'RECEIVE', 'UNMASK', 'VIEW CHANGE TRACKING'")
            }
            _ => ("OBJECT", "'SELECT', 'INSERT', 'UPDATE', 'DELETE', 'RECEIVE', 'UNMASK', 'VIEW CHANGE TRACKING'"),
        };
        let unfit = if unfit.is_empty() { "''" } else { unfit };
        let all = format!(
            "SELECT permission_name FROM sys.fn_builtin_permissions('{scope}')
             WHERE permission_name NOT IN ({unfit}) ORDER BY permission_name"
        );
        grants.privileges = self.rows(&all).await?.iter().map(|row| text(row, 0)).collect();
        grants.privileges.sort_by_key(|name| FIRST.iter().position(|first| first == name).unwrap_or(FIRST.len()));

        grants.grantees.push(Grantee::Everyone);
        let users = "SELECT name FROM sys.database_principals
                     WHERE is_fixed_role = 0 AND type <> 'A'
                           AND name NOT IN ('public', 'dbo', 'guest', 'sys', 'INFORMATION_SCHEMA')
                     ORDER BY CASE type WHEN 'R' THEN 1 ELSE 0 END, name";
        grants.grantees.extend(self.rows(users).await?.iter().map(|row| Grantee::Role(text(row, 0))));

        let who = |name: String| if name == "public" { Grantee::Everyone } else { Grantee::Role(name) };
        // What the owner or this user has given can also be taken away again.
        let rights = format!(
            "SELECT USER_NAME(p.grantee_principal_id), p.permission_name, p.state, p.minor_id,
                    CASE WHEN USER_NAME(p.grantor_principal_id) <> {owner}
                              AND p.grantor_principal_id <> DATABASE_PRINCIPAL_ID()
                         THEN USER_NAME(p.grantor_principal_id) END
             FROM sys.database_permissions p WHERE p.class = {class} AND p.major_id = {id} ORDER BY 1, 2",
            owner = text_of(grants.owners.first().map_or("dbo", String::as_str))
        );
        for row in self.rows(&rights).await? {
            let (grantee, privilege) = (who(text(&row, 0)), text(&row, 1));
            let right = match (text(&row, 2).as_str(), text(&row, 3).as_str()) {
                (_, column) if column != "0" => Right::Partly,
                ("D", _) => Right::Denied,
                ("W", _) => Right::WithGrant,
                _ => Right::Yes,
            };
            if right == Right::Partly && text(&row, 2) == "D" {
                let through = Through::Denied(Box::new(Through::Columns));
                let known = Wider { grantee: grantee.clone(), privilege: Some(privilege.clone()), through };
                if !grants.wider.contains(&known) {
                    grants.wider.push(known);
                }
            }
            let giver = text(&row, 4);
            if !giver.is_empty() {
                let through = Through::GivenBy(giver);
                let through = if right == Right::Denied { Through::Denied(Box::new(through)) } else { through };
                grants.wider.push(Wider { grantee, privilege: Some(privilege), through });
                continue;
            }
            grants.held.push(Held { grantee, privilege, right, place: grants.place.clone() });
        }

        // What roles have here, and what they or the users themselves have on more than this. Some roles
        // come with the server, and no list tells what they may do.
        let wider = format!(
            "WITH belongs (member, role) AS (
                 SELECT member_principal_id, role_principal_id FROM sys.database_role_members
                 UNION ALL
                 SELECT b.member, m.role_principal_id FROM belongs b
                 JOIN sys.database_role_members m ON m.member_principal_id = b.role),
             holders (who, holder) AS (
                 SELECT principal_id, principal_id FROM sys.database_principals
                 UNION SELECT member, role FROM belongs
                 UNION SELECT principal_id, 0 FROM sys.database_principals WHERE principal_id <> 0),
             rights (who, right_name, state, via, class) AS (
                 SELECT h.who, p.permission_name, p.state, CASE WHEN h.who <> h.holder THEN h.holder END, p.class
                 FROM holders h JOIN sys.database_permissions p ON p.grantee_principal_id = h.holder
                 WHERE p.minor_id = 0
                       AND (p.class = {class} AND p.major_id = {id} AND h.who <> h.holder
                            OR {class} = 1 AND p.class = 3 AND p.major_id = {schema}
                            OR {class} <> 0 AND p.class = 0)
                 UNION ALL
                 SELECT b.member, f.right_name, f.state, b.role, 0 FROM belongs b
                 JOIN (VALUES ('db_owner', 'CONTROL', 'G'), ('db_datareader', 'SELECT', 'G'),
                              ('db_datawriter', 'INSERT', 'G'), ('db_datawriter', 'UPDATE', 'G'),
                              ('db_datawriter', 'DELETE', 'G'), ('db_denydatareader', 'SELECT', 'D'),
                              ('db_denydatawriter', 'INSERT', 'D'), ('db_denydatawriter', 'UPDATE', 'D'),
                              ('db_denydatawriter', 'DELETE', 'D')) f (role, right_name, state)
                      ON f.role = USER_NAME(b.role))
             SELECT DISTINCT u.name, r.right_name, CASE WHEN r.state = 'D' THEN 1 ELSE 0 END, USER_NAME(r.via),
                    CASE WHEN r.via IS NULL THEN r.class END
             FROM rights r JOIN sys.database_principals u ON u.principal_id = r.who
             WHERE u.is_fixed_role = 0 ORDER BY 1, 2, 3 DESC, 4, 5"
        );
        for row in self.rows(&wider).await? {
            let through = match (text(&row, 3), text(&row, 4).as_str()) {
                (role, _) if role == "public" => Through::Everyone,
                (role, _) if !role.is_empty() => Through::Role(role),
                (_, "3") => match on {
                    Securable::Object(object) => Through::Schema(object.schema.clone()),
                    _ => continue,
                },
                _ => Through::Database,
            };
            let through = if text(&row, 2) == "1" { Through::Denied(Box::new(through)) } else { through };
            // This stands for all others.
            let privilege = Some(text(&row, 1)).filter(|name| name != "CONTROL");
            grants.wider.push(Wider { grantee: who(text(&row, 0)), privilege, through });
        }
        let known = std::mem::take(&mut grants.wider).into_iter();
        grants.wider = known.filter(|wider| grants.grantees.contains(&wider.grantee)).collect();
        Ok(grants)
    }

    async fn mysql_grants(&mut self, on: &Securable) -> Result<Grants> {
        let engine = Engine::Mysql;
        let text_of = |value: &str| literal(engine, &Value::Text(value.into()));
        let mut grants = Grants { grantees: self.mysql_users().await?, ..Grants::default() };
        let names = |names: &[&str]| names.iter().map(|name| (*name).to_owned()).collect();

        // Rights on more than was asked for
        let mut server = self.mysql_rights("USER_PRIVILEGES", "TRUE", "''").await?;
        server.extend(self.mariadb_role_rights(&grants.grantees).await?);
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
                ObjectKind::Other { .. } => {
                    return Err(DbError::query("Only tables, views and routines have permissions here"));
                }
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

    /// The rights of the roles of MariaDB on the whole server, which `information_schema` leaves out.
    async fn mariadb_role_rights(&mut self, grantees: &[Grantee]) -> Result<Vec<Held>> {
        let roles: Vec<&String> = grantees
            .iter()
            .filter_map(|grantee| match grantee {
                Grantee::Role(name) => Some(name),
                _ => None,
            })
            .collect();
        if roles.is_empty() || !self.is_mariadb().await? {
            return Ok(Vec::new());
        }
        let mut rights = Vec::new();
        for role in roles {
            let name = quote(Engine::Mysql, role);
            // The answer also has what the role gets from others.
            let end = format!(" ON *.* TO {name}");
            let rows = match self.rows(&format!("SHOW GRANTS FOR {name}")).await {
                // Somebody has dropped the role since the list of them was read.
                Err(error) if error.message.contains("[1141]") => continue,
                rows => rows?,
            };
            for row in rows {
                let grant = text(&row, 0);
                let (grant, can_pass_on) = match grant.strip_suffix(" WITH GRANT OPTION") {
                    Some(grant) => (grant, true),
                    None => (grant.as_str(), false),
                };
                let Some(names) = grant.strip_prefix("GRANT ").and_then(|grant| grant.strip_suffix(&end)) else {
                    continue;
                };
                let mut names: Vec<String> = match names {
                    "USAGE" => Vec::new(),
                    "ALL PRIVILEGES" => self.mysql_privileges().await?,
                    names => names.split(", ").map(str::to_owned).collect(),
                };
                names.retain(|name| name != GRANT_OPTION);
                names.extend(can_pass_on.then(|| GRANT_OPTION.to_owned()));
                rights.extend(names.into_iter().map(|privilege| Held {
                    grantee: Grantee::Role(role.clone()),
                    privilege,
                    right: Right::Yes,
                    place: String::new(),
                }));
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
