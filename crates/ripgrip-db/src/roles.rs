//! The users and roles of a server: reads them, and writes the SQL that changes them.

use std::collections::{BTreeMap, BTreeSet};

use postgres_protocol::password::scram_sha_256;

use crate::{
    DbError, Engine, Result, Session, Value,
    catalog::{Row, optional, text},
    edit::literal,
    grants::Grantee,
};

/// Something that a role is or may do on the whole server.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Flag {
    Login,
    CreateDatabases,
    CreateRoles,
    Superuser,
    Replication,
    BypassRowSecurity,
    /// Has the rights of its roles without `SET ROLE`.
    Inherit,
}

impl Flag {
    const POSTGRES: [Self; 7] = [
        Self::Login,
        Self::CreateDatabases,
        Self::CreateRoles,
        Self::Superuser,
        Self::Replication,
        Self::BypassRowSecurity,
        Self::Inherit,
    ];

    pub fn all(engine: Engine) -> &'static [Self] {
        match engine {
            Engine::Postgres => &Self::POSTGRES,
            // Who may do everything is a member of `admin` there.
            Engine::Cockroach => &[Self::Login, Self::CreateDatabases, Self::CreateRoles, Self::BypassRowSecurity],
            // The others are rights there.
            Engine::Mysql | Engine::SqlServer => &[Self::Login],
            Engine::Redshift
            | Engine::Oracle
            | Engine::Sqlite
            | Engine::DuckDb
            | Engine::ClickHouse
            | Engine::Redis
            | Engine::DynamoDb
            | Engine::MongoDb => &[],
        }
    }

    /// What PostgreSQL calls it. With `NO` before it, it is the opposite.
    fn keyword(self) -> &'static str {
        match self {
            Self::Login => "LOGIN",
            Self::CreateDatabases => "CREATEDB",
            Self::CreateRoles => "CREATEROLE",
            Self::Superuser => "SUPERUSER",
            Self::Replication => "REPLICATION",
            Self::BypassRowSecurity => "BYPASSRLS",
            Self::Inherit => "INHERIT",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Role {
    pub grantee: Grantee,
    pub flags: BTreeSet<Flag>,
    /// The roles that it belongs to. One can be there twice, given by different users.
    memberships: Vec<Membership>,
    pub can_have_members: bool,
    /// Comes with the server, and stays as it is.
    pub is_builtin: bool,
    pub entrance: Entrance,
}

/// How a role gets into the database.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Entrance {
    /// By itself, if it may log in at all.
    #[default]
    Itself,
    /// A user of a database of SQL Server belongs to a login of the server, which has the password.
    Login(String),
    /// Never. It only has members.
    Closed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Membership {
    role: Grantee,
    /// Whom PostgreSQL has to be told to take it away again.
    given_by: Option<String>,
}

impl Role {
    pub fn member_of(&self) -> BTreeSet<Grantee> {
        self.memberships.iter().map(|membership| membership.role.clone()).collect()
    }
}

/// All roles of a server.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Roles {
    pub list: Vec<Role>,
    /// In MariaDB, a role is something else than a user, and has no host.
    without_host: bool,
    /// The logins of SQL Server that have no user in this database.
    pub logins: Vec<String>,
}

/// How a role should be. It has no `Debug`, as that would show the password.
#[derive(Clone, PartialEq, Eq)]
pub struct RoleDraft {
    pub grantee: Grantee,
    pub flags: BTreeSet<Flag>,
    pub member_of: BTreeSet<Grantee>,
    /// A new one. Empty if it stays as it is.
    pub password: String,
    pub is_new: bool,
    pub is_dropped: bool,
}

impl RoleDraft {
    pub fn new(engine: Engine) -> Self {
        let grantee = match engine {
            Engine::Mysql => Grantee::User { name: String::new(), host: "%".into() },
            _ => Grantee::Role(String::new()),
        };
        Self {
            grantee,
            flags: BTreeSet::from([Flag::Login, Flag::Inherit]),
            member_of: BTreeSet::new(),
            password: String::new(),
            is_new: true,
            is_dropped: false,
        }
    }
}

impl From<&Role> for RoleDraft {
    fn from(role: &Role) -> Self {
        Self {
            grantee: role.grantee.clone(),
            flags: role.flags.clone(),
            member_of: role.member_of(),
            password: String::new(),
            is_new: false,
            is_dropped: false,
        }
    }
}

/// Whether statements are to be shown or to be run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Passwords {
    Hidden,
    Real,
}

impl Passwords {
    fn literal(self, engine: Engine, password: &str) -> String {
        let text = match self {
            Self::Hidden => "********".to_owned(),
            // The server would keep nothing else either. This way, neither its log nor
            // `pg_stat_statements` can ever get to see the password.
            Self::Real if engine.is_postgres_like() => scram_sha_256(password.as_bytes()),
            Self::Real => password.to_owned(),
        };
        literal(engine, &Value::Text(text))
    }
}

impl Roles {
    /// The SQL that makes the roles what the drafts say.
    pub fn statements(&self, engine: Engine, drafts: &[RoleDraft], passwords: Passwords) -> Vec<String> {
        if engine == Engine::SqlServer {
            return self.mssql_statements(drafts, passwords);
        }
        let mut drafts = drafts.to_vec();
        for draft in drafts.iter_mut().filter(|draft| draft.is_new && self.without_host) {
            if let Grantee::User { name, .. } = &draft.grantee
                && !draft.flags.contains(&Flag::Login)
            {
                draft.grantee = Grantee::Role(name.clone());
            }
        }
        statements(engine, &self.list, &drafts, passwords)
    }

    fn mssql_statements(&self, drafts: &[RoleDraft], passwords: Passwords) -> Vec<String> {
        let engine = Engine::SqlServer;
        let mut statements = Vec::new();
        let before = |draft: &RoleDraft| self.list.iter().find(|role| !draft.is_new && role.grantee == draft.grantee);
        let password = |draft: &RoleDraft| {
            let password = (!draft.password.is_empty()).then(|| passwords.literal(engine, &draft.password));
            password.map(|password| format!("WITH PASSWORD = {password}"))
        };
        for draft in drafts.iter().filter(|draft| !draft.is_dropped) {
            let name = draft.grantee.sql(engine);
            let can_login = draft.flags.contains(&Flag::Login);
            match before(draft) {
                None if can_login => {
                    // Without a password, this is the user of a login that is there already.
                    statements.extend(password(draft).map(|password| format!("CREATE LOGIN {name} {password}")));
                    statements.push(format!("CREATE USER {name} FOR LOGIN {name}"));
                }
                None => statements.push(format!("CREATE ROLE {name}")),
                Some(role) => {
                    let (what, login) = match &role.entrance {
                        Entrance::Login(login) => ("LOGIN", Grantee::Role(login.clone()).sql(engine)),
                        _ => ("USER", name),
                    };
                    statements.extend(password(draft).map(|password| format!("ALTER {what} {login} {password}")));
                    if role.flags.contains(&Flag::Login) != can_login && what == "LOGIN" {
                        let change = if can_login { "ENABLE" } else { "DISABLE" };
                        statements.push(format!("ALTER LOGIN {login} {change}"));
                    }
                }
            }
        }
        // A role can only go when it is empty. A user leaves its roles by going.
        let is_role = |draft: &&RoleDraft| before(draft).is_some_and(|role| role.can_have_members);
        let gone: BTreeSet<_> = drafts.iter().filter(|draft| draft.is_dropped).map(|draft| &draft.grantee).collect();
        for draft in drafts.iter().filter(|draft| !draft.is_dropped || is_role(draft)) {
            let had = before(draft).map(Role::member_of).unwrap_or_default();
            let stays = |role: &&Grantee| !draft.is_dropped && !gone.contains(role);
            let wanted: BTreeSet<Grantee> = draft.member_of.iter().filter(stays).cloned().collect();
            let mut change = |roles: Vec<&Grantee>, what: &str| {
                let member = draft.grantee.sql(engine);
                statements
                    .extend(roles.iter().map(|role| format!("ALTER ROLE {} {what} MEMBER {member}", role.sql(engine))));
            };
            change(had.difference(&wanted).collect(), "DROP");
            change(wanted.difference(&had).collect(), "ADD");
        }
        // The login stays, as it can have users in other databases.
        let (roles, users): (Vec<_>, Vec<_>) = drafts.iter().filter(|draft| draft.is_dropped).partition(is_role);
        for (what, drafts) in [("USER", users), ("ROLE", roles)] {
            statements.extend(drafts.iter().map(|draft| format!("DROP {what} {}", draft.grantee.sql(engine))));
        }
        statements
    }
}

fn statements(engine: Engine, roles: &[Role], drafts: &[RoleDraft], passwords: Passwords) -> Vec<String> {
    let before = |draft: &RoleDraft| roles.iter().find(|role| !draft.is_new && role.grantee == draft.grantee);
    let mut statements = Vec::new();
    // All roles have to exist before the first one can become a member.
    for draft in drafts.iter().filter(|draft| !draft.is_dropped) {
        match (engine, before(draft)) {
            (_, None) => statements.push(create(engine, draft, passwords)),
            (Engine::Postgres | Engine::Cockroach, Some(role)) => {
                let mut changes: Vec<String> = Flag::POSTGRES
                    .into_iter()
                    .filter(|flag| role.flags.contains(flag) != draft.flags.contains(flag))
                    .map(|flag| option(flag, &draft.flags))
                    .collect();
                if !draft.password.is_empty() {
                    changes.push(format!("PASSWORD {}", passwords.literal(engine, &draft.password)));
                }
                if !changes.is_empty() {
                    statements.push(format!("ALTER ROLE {} WITH {}", draft.grantee.sql(engine), changes.join(" ")));
                }
            }
            (_, Some(role)) => {
                let user = draft.grantee.sql(engine);
                if !draft.password.is_empty() {
                    let password = passwords.literal(engine, &draft.password);
                    statements.push(format!("ALTER USER {user} IDENTIFIED BY {password}"));
                }
                let can_login = draft.flags.contains(&Flag::Login);
                if role.flags.contains(&Flag::Login) != can_login {
                    statements.push(format!("ALTER USER {user} ACCOUNT {}", if can_login { "UNLOCK" } else { "LOCK" }));
                }
            }
        }
    }
    for draft in drafts.iter().filter(|draft| !draft.is_dropped) {
        let member = draft.grantee.sql(engine);
        let role = before(draft);
        for membership in role.iter().flat_map(|role| &role.memberships) {
            if !draft.member_of.contains(&membership.role) {
                let giver = membership.given_by.as_ref().map(|giver| Grantee::Role(giver.clone()).sql(engine));
                let giver = giver.map(|giver| format!(" GRANTED BY {giver}")).unwrap_or_default();
                statements.push(format!("REVOKE {} FROM {member}{giver}", membership.role.sql(engine)));
            }
        }
        let had = role.map(Role::member_of).unwrap_or_default();
        statements
            .extend(draft.member_of.difference(&had).map(|role| format!("GRANT {} TO {member}", role.sql(engine))));
    }
    for draft in drafts.iter().filter(|draft| draft.is_dropped) {
        let what = if matches!(draft.grantee, Grantee::User { .. }) { "USER" } else { "ROLE" };
        statements.push(format!("DROP {what} {}", draft.grantee.sql(engine)));
    }
    statements
}

fn option(flag: Flag, flags: &BTreeSet<Flag>) -> String {
    format!("{}{}", if flags.contains(&flag) { "" } else { "NO" }, flag.keyword())
}

fn create(engine: Engine, draft: &RoleDraft, passwords: Passwords) -> String {
    let name = draft.grantee.sql(engine);
    let can_login = draft.flags.contains(&Flag::Login);
    if !engine.is_postgres_like() {
        return match can_login {
            true if draft.password.is_empty() => format!("CREATE USER {name}"),
            true => format!("CREATE USER {name} IDENTIFIED BY {}", passwords.literal(engine, &draft.password)),
            false => format!("CREATE ROLE {name}"),
        };
    }
    // A new role has none of them, except the last.
    let is_other = |flag: &Flag| draft.flags.contains(flag) != (*flag == Flag::Inherit);
    let mut options: Vec<String> =
        Flag::POSTGRES.into_iter().filter(is_other).map(|flag| option(flag, &draft.flags)).collect();
    if !draft.password.is_empty() {
        options.push(format!("PASSWORD {}", passwords.literal(engine, &draft.password)));
    }
    let with = if options.is_empty() { "" } else { " WITH " };
    format!("CREATE ROLE {name}{with}{}", options.join(" "))
}

/// Something that a role has.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Holding {
    /// It owns this, and so may do everything with it.
    Owner(String),
    /// The SQL that gave it a right, or denied it.
    Grant(String),
}

/// How many of them are read at most.
pub const MAX_HOLDINGS: usize = 1000;

fn flags(row: &Row, first: usize) -> BTreeSet<Flag> {
    let is_on = |index: &usize| text(row, first + index) == "1";
    (0..Flag::POSTGRES.len()).filter(is_on).map(|index| Flag::POSTGRES[index]).collect()
}

impl Session {
    pub async fn roles(&mut self) -> Result<Roles> {
        match self.engine() {
            Engine::Postgres | Engine::Cockroach => self.postgres_roles().await,
            Engine::Mysql => self.mysql_roles().await,
            Engine::SqlServer => self.mssql_roles().await,
            engine => Err(DbError::query(format!("{} has no users", engine.label()))),
        }
    }

    async fn postgres_roles(&mut self) -> Result<Roles> {
        let is_builtin = match self.engine() {
            Engine::Cockroach => "rolname IN ('admin', 'root', 'node')",
            _ => "rolname ~ '^pg_'",
        };
        let roles = format!(
            "SELECT rolname, ({is_builtin})::int, rolcanlogin::int, rolcreatedb::int, rolcreaterole::int,
                    rolsuper::int, rolreplication::int, rolbypassrls::int, rolinherit::int
             FROM pg_roles ORDER BY {is_builtin}, rolcanlogin DESC, rolname"
        );
        let mut roles: Vec<Role> = self
            .rows(&roles)
            .await?
            .iter()
            .map(|row| Role {
                grantee: Grantee::Role(text(row, 0)),
                flags: flags(row, 2),
                memberships: Vec::new(),
                can_have_members: true,
                is_builtin: text(row, 1) == "1",
                entrance: Entrance::Itself,
            })
            .collect();
        // Since version 16, several users can give the same membership, and each one has to be
        // taken away by itself. What a superuser does counts as done by the first of them.
        let members = "SELECT pg_get_userbyid(m.member), pg_get_userbyid(m.roleid),
                              CASE WHEN current_setting('server_version_num')::int >= 160000
                                        AND m.grantor <> CASE WHEN me.rolsuper THEN 10 ELSE me.oid END
                                   THEN pg_get_userbyid(m.grantor) END
                       FROM pg_auth_members m, pg_roles me WHERE me.rolname = current_user ORDER BY 1, 2";
        let members = self.rows(members).await?;
        let members = members.iter().map(|row| {
            let role = Grantee::Role(text(row, 1));
            (Grantee::Role(text(row, 0)), Membership { role, given_by: optional(row, 2) })
        });
        add_members(&mut roles, members);
        Ok(Roles { list: roles, ..Roles::default() })
    }

    /// The users and roles of the database. Only some users may see the logins, and so whether these are
    /// open. The others count as open.
    async fn mssql_roles(&mut self) -> Result<Roles> {
        let users = "SELECT p.name, p.type,
                            CASE WHEN p.is_fixed_role = 1
                                      OR p.name IN ('public', 'dbo', 'guest', 'sys', 'INFORMATION_SCHEMA')
                                 THEN 1 ELSE 0 END,
                            p.authentication_type, l.name, l.is_disabled
                     FROM sys.database_principals p LEFT JOIN sys.server_principals l ON l.sid = p.sid AND p.type <> 'R'
                     WHERE p.type <> 'A' ORDER BY CASE p.type WHEN 'R' THEN 1 ELSE 0 END, p.is_fixed_role, p.name";
        let roles = self.rows(users).await?;
        let mut roles: Vec<Role> = roles
            .iter()
            .map(|row| {
                let (name, is_role) = (text(row, 0), text(row, 1) == "R");
                let has_password = text(row, 3) == "2";
                let entrance = match optional(row, 4) {
                    Some(login) if !is_role => Entrance::Login(login),
                    _ if has_password => Entrance::Itself,
                    _ => Entrance::Closed,
                };
                let is_open = entrance != Entrance::Closed && text(row, 5) != "true";
                Role {
                    is_builtin: text(row, 2) == "1",
                    // Everybody is in this one, and nobody can leave it.
                    can_have_members: is_role && name != "public",
                    grantee: Grantee::Role(name),
                    flags: is_open.then_some(Flag::Login).into_iter().collect(),
                    memberships: Vec::new(),
                    entrance,
                }
            })
            .collect();
        let members = "SELECT USER_NAME(member_principal_id), USER_NAME(role_principal_id)
                       FROM sys.database_role_members ORDER BY 1, 2";
        let members = self.rows(members).await?;
        let members = members.iter().map(|row| {
            let role = Grantee::Role(text(row, 1));
            (Grantee::Role(text(row, 0)), Membership { role, given_by: None })
        });
        add_members(&mut roles, members);
        let logins = "SELECT name FROM sys.server_principals l
                      WHERE type IN ('S', 'U', 'G', 'E', 'X') AND name NOT LIKE '##%'
                            AND name NOT LIKE 'NT %\\%' AND name NOT LIKE 'BUILTIN\\%'
                            AND NOT EXISTS (SELECT 1 FROM sys.database_principals p WHERE p.sid = l.sid)
                      ORDER BY name";
        let logins = self.rows(logins).await?.iter().map(|row| text(row, 0)).collect();
        Ok(Roles { list: roles, logins, ..Roles::default() })
    }

    async fn mysql_roles(&mut self) -> Result<Roles> {
        let is_mariadb = self.is_mariadb().await?;
        // MariaDB shows neither in `mysql.user`, but keeps them as JSON since version 10.4.
        let users = match is_mariadb {
            true => {
                "SELECT User, Host, JSON_VALUE(Priv, '$.account_locked') <=> 'true' OR JSON_VALUE(Priv, '$.account_locked') <=> '1',
                        JSON_VALUE(Priv, '$.is_role') <=> 'true' OR JSON_VALUE(Priv, '$.is_role') <=> '1'
                 FROM mysql.global_priv ORDER BY 4, User, Host"
            }
            false => "SELECT User, Host, account_locked = 'Y', 1 FROM mysql.user ORDER BY 3, User, Host",
        };
        let rows = self.rows(users).await?;
        let mut roles: Vec<Role> = rows
            .iter()
            .map(|row| {
                let name = text(row, 0);
                let is_role = is_mariadb && text(row, 3) == "1";
                let is_builtin = name.starts_with("mysql.") || name == "mariadb.sys";
                Role {
                    is_builtin,
                    grantee: Grantee::of_mysql(name, text(row, 1)),
                    flags: (!is_role && text(row, 2) != "1").then_some(Flag::Login).into_iter().collect(),
                    memberships: Vec::new(),
                    can_have_members: is_role || (!is_mariadb && !is_builtin),
                    // The roles of MariaDB are no users that are locked, but something else.
                    entrance: if is_role { Entrance::Closed } else { Entrance::Itself },
                }
            })
            .collect();
        let members = match is_mariadb {
            true => "SELECT User, Host, Role, '' FROM mysql.roles_mapping ORDER BY 1, 2, 3",
            false => "SELECT TO_USER, TO_HOST, FROM_USER, FROM_HOST FROM mysql.role_edges ORDER BY 1, 2, 3, 4",
        };
        match self.rows(members).await {
            Ok(rows) => {
                let members = rows.iter().map(|row| {
                    let role = Grantee::of_mysql(text(row, 2), text(row, 3));
                    (Grantee::of_mysql(text(row, 0), text(row, 1)), Membership { role, given_by: None })
                });
                add_members(&mut roles, members);
            }
            // Version 5.7 has no roles.
            Err(_) => roles.iter_mut().for_each(|role| role.can_have_members = false),
        }
        Ok(Roles { list: roles, without_host: is_mariadb, ..Roles::default() })
    }

    /// What a role owns and may do, in this database.
    pub async fn holdings(&mut self, grantee: &Grantee) -> Result<Vec<Holding>> {
        let engine = self.engine();
        let role = grantee.sql(engine);
        if engine == Engine::Mysql {
            let rows = self.rows(&format!("SHOW GRANTS FOR {role}")).await?;
            return Ok(rows.iter().map(|row| Holding::Grant(without_hash(&text(row, 0)))).collect());
        }
        let Grantee::Role(name) = grantee else { return Ok(Vec::new()) };
        let name = literal(engine, &Value::Text(name.clone()));
        if engine == Engine::SqlServer {
            return self.mssql_holdings(&name, &role).await;
        }
        if engine == Engine::Cockroach {
            return self.cockroach_holdings(&name, &role).await;
        }
        let sql = format!(
            "WITH me AS (SELECT oid FROM pg_roles WHERE rolname = {name}), things (kind, name, owner, acl) AS (
                 SELECT 1, 'DATABASE ' || quote_ident(datname), datdba, coalesce(datacl, acldefault('d', datdba))
                 FROM pg_database WHERE NOT datistemplate
                 UNION ALL
                 SELECT 2, 'SCHEMA ' || quote_ident(nspname), nspowner, coalesce(nspacl, acldefault('n', nspowner))
                 FROM pg_namespace WHERE nspname !~ '^pg_' AND nspname <> 'information_schema'
                 UNION ALL
                 SELECT CASE relkind WHEN 'S' THEN 4 ELSE 3 END,
                        CASE relkind WHEN 'S' THEN 'SEQUENCE ' ELSE 'TABLE ' END || format('%I.%I', nspname, relname),
                        relowner, coalesce(relacl, acldefault(CASE relkind WHEN 'S' THEN 's' ELSE 'r' END::\"char\", relowner))
                 FROM pg_class JOIN pg_namespace n ON n.oid = relnamespace
                 WHERE relkind IN ('r', 'p', 'v', 'm', 'f', 'S') AND nspname !~ '^pg_' AND nspname <> 'information_schema'
                 UNION ALL
                 SELECT 5, 'ROUTINE ' || format('%I.%I(%s)', nspname, proname, pg_get_function_identity_arguments(p.oid)),
                        proowner, coalesce(proacl, acldefault('f', proowner))
                 FROM pg_proc p JOIN pg_namespace n ON n.oid = pronamespace
                 WHERE nspname !~ '^pg_' AND nspname <> 'information_schema')
             SELECT kind, name, NULL, 0 FROM things, me WHERE owner = me.oid
             UNION ALL
             SELECT kind, name, string_agg(a.privilege_type, ', ' ORDER BY a.privilege_type), a.is_grantable::int
             FROM me, things, aclexplode(acl) a WHERE a.grantee = me.oid AND owner <> me.oid GROUP BY 1, 2, 4
             ORDER BY 1, 2 LIMIT {MAX_HOLDINGS}"
        );
        let rows = self.rows(&sql).await?;
        let holding = |row: &Row| {
            let name = text(row, 1);
            match optional(row, 2) {
                None => Holding::Owner(name),
                Some(rights) => {
                    let option = if text(row, 3) == "1" { " WITH GRANT OPTION" } else { "" };
                    Holding::Grant(format!("GRANT {rights} ON {name} TO {role}{option}"))
                }
            }
        };
        Ok(rows.iter().map(holding).collect())
    }
}

impl Session {
    /// In this database. What everybody may do is in the answer of the server too, and left out here.
    async fn cockroach_holdings(&mut self, name: &str, role: &str) -> Result<Vec<Holding>> {
        let owned = format!(
            "WITH me AS (SELECT oid FROM pg_roles WHERE rolname = {name}), things (kind, name, owner) AS (
                 SELECT 1, 'DATABASE ' || quote_ident(datname), datdba FROM pg_database
                 UNION ALL
                 SELECT 2, 'SCHEMA ' || quote_ident(nspname), nspowner FROM pg_namespace
                 UNION ALL
                 SELECT CASE relkind WHEN 'S' THEN 4 ELSE 3 END,
                        CASE relkind WHEN 'S' THEN 'SEQUENCE ' ELSE 'TABLE ' END || format('%I.%I', nspname, relname),
                        relowner
                 FROM pg_class JOIN pg_namespace n ON n.oid = relnamespace WHERE relkind IN ('r', 'v', 'm', 'S')
                 UNION ALL
                 SELECT 5, 'ROUTINE ' || format('%I.%I(%s)', nspname, proname, pg_get_function_identity_arguments(p.oid)),
                        proowner
                 FROM pg_proc p JOIN pg_namespace n ON n.oid = pronamespace)
             SELECT kind, name FROM things, me WHERE owner = me.oid ORDER BY 1, 2 LIMIT {MAX_HOLDINGS}"
        );
        let mut holdings: Vec<Holding> =
            self.rows(&owned).await?.iter().map(|row| Holding::Owner(text(row, 1))).collect();
        let granted = format!(
            "SELECT upper(object_type)
                    || ' ' || CASE object_type
                        WHEN 'database' THEN quote_ident(database_name)
                        WHEN 'schema' THEN quote_ident(schema_name)
                        WHEN 'routine' THEN quote_ident(schema_name) || '.' || object_name
                        ELSE COALESCE(quote_ident(schema_name) || '.', '') || quote_ident(object_name) END,
                    string_agg(privilege_type, ', ' ORDER BY privilege_type), is_grantable::int
             FROM [SHOW GRANTS FOR {role}] WHERE grantee = {name}
             GROUP BY database_name, schema_name, object_name, object_type, is_grantable
             ORDER BY 1 LIMIT {MAX_HOLDINGS}"
        );
        holdings.extend(self.rows(&granted).await?.iter().map(|row| {
            let option = if text(row, 2) == "1" { " WITH GRANT OPTION" } else { "" };
            Holding::Grant(format!("GRANT {} ON {} TO {role}{option}", text(row, 1), text(row, 0)))
        }));
        Ok(holdings)
    }

    async fn mssql_holdings(&mut self, name: &str, role: &str) -> Result<Vec<Holding>> {
        let sql = format!(
            "SELECT TOP {MAX_HOLDINGS} * FROM (
                 SELECT 0 AS kind, 'SCHEMA ' + QUOTENAME(name) AS place, NULL AS right_name, NULL AS state
                 FROM sys.schemas WHERE principal_id = USER_ID({name})
                 UNION ALL
                 SELECT 0, QUOTENAME(OBJECT_SCHEMA_NAME(object_id)) + '.' + QUOTENAME(name), NULL, NULL
                 FROM sys.objects WHERE principal_id = USER_ID({name})
                 UNION ALL
                 SELECT p.class + 1,
                        CASE p.class
                            WHEN 0 THEN 'DATABASE::' + QUOTENAME(DB_NAME())
                            WHEN 1 THEN 'OBJECT::' + QUOTENAME(OBJECT_SCHEMA_NAME(p.major_id)) + '.'
                                        + QUOTENAME(OBJECT_NAME(p.major_id))
                                        + COALESCE(' (' + QUOTENAME(COL_NAME(p.major_id, NULLIF(p.minor_id, 0))) + ')', '')
                            WHEN 3 THEN 'SCHEMA::' + QUOTENAME(SCHEMA_NAME(p.major_id))
                            ELSE REPLACE(p.class_desc COLLATE DATABASE_DEFAULT, '_', ' ') + '::' + CAST(p.major_id AS nvarchar(20))
                        END, p.permission_name COLLATE DATABASE_DEFAULT, p.state COLLATE DATABASE_DEFAULT
                 FROM sys.database_permissions p WHERE p.grantee_principal_id = USER_ID({name})
             ) things ORDER BY kind, place, state, right_name"
        );
        let mut holdings = Vec::new();
        let rows = self.rows(&sql).await?;
        // All rights of one kind on the same thing stand next to each other.
        for same in rows.chunk_by(|a, b| [1, 3].iter().all(|column| a[*column] == b[*column])) {
            let place = text(&same[0], 1);
            let rights: Vec<String> = same.iter().filter_map(|row| optional(row, 2)).collect();
            let (verb, option) = match text(&same[0], 3).as_str() {
                "" => {
                    holdings.push(Holding::Owner(place));
                    continue;
                }
                "D" => ("DENY", ""),
                "W" => ("GRANT", " WITH GRANT OPTION"),
                _ => ("GRANT", ""),
            };
            holdings.push(Holding::Grant(format!("{verb} {} ON {place} TO {role}{option}", rights.join(", "))));
        }
        Ok(holdings)
    }
}

fn add_members(roles: &mut [Role], members: impl Iterator<Item = (Grantee, Membership)>) {
    let mut places: BTreeMap<Grantee, &mut Role> = roles.iter_mut().map(|role| (role.grantee.clone(), role)).collect();
    for (member, membership) in members {
        if let Some(role) = places.get_mut(&member) {
            role.memberships.push(membership);
        }
    }
}

/// MariaDB shows the hash of the password, which nobody needs to see.
fn without_hash(sql: &str) -> String {
    const START: &str = " IDENTIFIED BY PASSWORD '";
    let Some((before, after)) = sql.split_once(START) else { return sql.to_owned() };
    format!("{before}{}", after.split_once('\'').map_or("", |(_, rest)| rest))
}
