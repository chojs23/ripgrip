use std::collections::HashMap;

use super::{Kind, Object, Part, PartKind, Place, Structure};
use crate::{
    Engine, Result, Session, Value,
    catalog::{optional, text},
    ddl::{postgres_column, postgres_index},
    edit::literal,
};

/// Triggers that do not run as usual, and constraints whose own triggers do not. A partition is only named if it
/// differs from its parent.
pub(super) fn states(schema: &str, table: Option<&str>) -> String {
    let quoted = |text: &str| literal(Engine::Postgres, &Value::Text(text.to_owned()));
    let of_table = table.map(|table| format!(" AND c.relname = {}", quoted(table))).unwrap_or_default();
    format!(
        "SELECT DISTINCT format('%s of %s on %s', CASE t.tgenabled WHEN 'D' THEN 'disabled state' ELSE 'replication mode' END,
                COALESCE('constraint ' || k.conname, 'trigger ' || t.tgname), c.relname)
         FROM pg_trigger t JOIN pg_class c ON c.oid = t.tgrelid JOIN pg_namespace n ON n.oid = c.relnamespace
         LEFT JOIN pg_constraint k ON k.oid = t.tgconstraint AND t.tgisinternal
         LEFT JOIN pg_trigger p ON p.oid = (to_jsonb(t) ->> 'tgparentid')::oid
         WHERE t.tgenabled <> 'O' AND t.tgenabled IS DISTINCT FROM p.tgenabled
             AND n.nspname = {}{of_table} ORDER BY 1",
        quoted(schema)
    )
}

impl Session {
    /// PostgreSQL has functions for the parts of most things. They leave out the schemas
    /// that the session looks into, so this one has to be in the search path.
    pub(super) async fn postgres_structure(&mut self, structure: &mut Structure) -> Result<()> {
        let schema = literal(Engine::Postgres, &Value::Text(structure.schema.name.clone()));
        // What an extension has made comes back with the extension.
        let own = |id: &str, class: &str, namespace: &str| {
            format!(
                "{namespace} = (SELECT oid FROM pg_namespace WHERE nspname = {schema}) AND NOT EXISTS (
                     SELECT 1 FROM pg_depend x
                     WHERE x.classid = '{class}'::regclass AND x.objid = {id} AND x.deptype = 'e')"
            )
        };
        let own_class = own("c.oid", "pg_class", "c.relnamespace");
        let own_type = own("t.oid", "pg_type", "t.typnamespace");
        let own_routine = own("p.oid", "pg_proc", "p.pronamespace");

        self.postgres_types(&own_type, structure).await?;
        self.postgres_sequences(&own_class, structure).await?;
        self.postgres_tables(&own_class, structure).await?;

        let routines = format!(
            "SELECT p.proname, oidvectortypes(p.proargtypes), p.prokind = 'p', pg_get_functiondef(p.oid),
                    format(' %I.%I(', {schema}, p.proname), format(' %I(', p.proname)
             FROM pg_proc p WHERE p.prokind <> 'a' AND {own_routine} ORDER BY 1, 2"
        );
        for row in self.rows(&routines).await? {
            let kind = if text(&row, 2) == "true" { Kind::Procedure } else { Kind::Function };
            let sql = text(&row, 3).trim_end().replacen(&text(&row, 4), &text(&row, 5), 1);
            structure.objects.push(Object { arguments: text(&row, 1), ..Object::new(kind, text(&row, 0), sql) });
        }

        let left_out = format!(
            "SELECT format('aggregate %s', p.proname) FROM pg_proc p WHERE p.prokind = 'a' AND {own_routine}
             UNION ALL
             SELECT format('rule %s on %s', r.rulename, c.relname)
             FROM pg_rewrite r JOIN pg_class c ON c.oid = r.ev_class WHERE r.rulename <> '_RETURN' AND {own_class}
             UNION ALL
             SELECT format('row security policy %s on %s', y.polname, c.relname)
             FROM pg_policy y JOIN pg_class c ON c.oid = y.polrelid WHERE {own_class}
             UNION ALL
             SELECT format('statistics %s', s.stxname) FROM pg_statistic_ext s WHERE {}
             UNION ALL
             SELECT format('operator %s', o.oprname) FROM pg_operator o WHERE {}
             ORDER BY 1",
            own("s.oid", "pg_statistic_ext", "s.stxnamespace"),
            own("o.oid", "pg_operator", "o.oprnamespace"),
        );
        structure.left_out.extend(self.rows(&left_out).await?.iter().map(|row| text(row, 0)));
        Ok(())
    }

    pub(crate) async fn postgres_types(&mut self, own: &str, structure: &mut Structure) -> Result<()> {
        let types = format!(
            "SELECT t.typname, CASE t.typtype
                 WHEN 'e' THEN format('CREATE TYPE %I AS ENUM (%s)', t.typname, (
                     SELECT string_agg(quote_literal(enumlabel), ', ' ORDER BY enumsortorder)
                     FROM pg_enum WHERE enumtypid = t.oid))
                 WHEN 'c' THEN format('CREATE TYPE %I AS (%s)', t.typname, (
                     SELECT string_agg(format('%I %s', attname, format_type(atttypid, atttypmod)), ', ' ORDER BY attnum)
                     FROM pg_attribute WHERE attrelid = t.typrelid AND attnum > 0 AND NOT attisdropped))
                 WHEN 'r' THEN format('CREATE TYPE %I AS RANGE (SUBTYPE = %s%s%s)', t.typname, (
                     SELECT format_type(rngsubtype, NULL) FROM pg_range WHERE rngtypid = t.oid), (
                     SELECT format(', COLLATION = %s.%I', l.collnamespace::regnamespace, l.collname)
                     FROM pg_range g JOIN pg_collation l ON l.oid = g.rngcollation JOIN pg_type b ON b.oid = g.rngsubtype
                     WHERE g.rngtypid = t.oid AND l.oid <> b.typcollation), (
                     SELECT format(', SUBTYPE_DIFF = %s', rngsubdiff) FROM pg_range
                     WHERE rngtypid = t.oid AND rngsubdiff::oid <> 0))
                 ELSE format('CREATE DOMAIN %I AS %s', t.typname, format_type(t.typbasetype, t.typtypmod))
                     || COALESCE((
                         SELECT format(' COLLATE %s.%I', l.collnamespace::regnamespace, l.collname)
                         FROM pg_collation l JOIN pg_type b ON b.oid = t.typbasetype
                         WHERE l.oid = t.typcollation AND l.oid <> b.typcollation), '')
                     || COALESCE(' DEFAULT ' || t.typdefault, '') || CASE WHEN t.typnotnull THEN ' NOT NULL' ELSE '' END
                     || COALESCE((
                         SELECT string_agg(format(' CONSTRAINT %I %s', conname, pg_get_constraintdef(k.oid, true)), ''
                                           ORDER BY conname)
                         FROM pg_constraint k WHERE k.contypid = t.oid AND k.contype = 'c'), '')
                 END
             FROM pg_type t LEFT JOIN pg_class r ON r.oid = t.typrelid
             WHERE (t.typtype IN ('e', 'd', 'r') OR t.typtype = 'c' AND r.relkind = 'c') AND {own} ORDER BY 1"
        );
        let types = self.rows(&types).await?;
        structure.objects.extend(types.iter().map(|row| Object::new(Kind::Type, text(row, 0), text(row, 1))));
        Ok(())
    }

    /// Those of identity columns belong to their table.
    pub(crate) async fn postgres_sequences(&mut self, own: &str, structure: &mut Structure) -> Result<()> {
        let sequences = format!(
            "SELECT c.relname, quote_ident(c.relname),
                    format('AS %s INCREMENT BY %s MINVALUE %s MAXVALUE %s START WITH %s CACHE %s %s',
                           format_type(s.seqtypid, NULL), s.seqincrement, s.seqmin, s.seqmax, s.seqstart, s.seqcache,
                           CASE WHEN s.seqcycle THEN 'CYCLE' ELSE 'NO CYCLE' END),
                    o.owner, (SELECT v.last_value FROM pg_sequences v
                              WHERE v.schemaname = n.nspname AND v.sequencename = c.relname),
                    quote_literal(quote_ident(c.relname))
             FROM pg_sequence s
             JOIN pg_class c ON c.oid = s.seqrelid
             JOIN pg_namespace n ON n.oid = c.relnamespace
             LEFT JOIN LATERAL (
                 SELECT format('%s.%I', d.refobjid::regclass, a.attname) AS owner, d.deptype
                 FROM pg_depend d JOIN pg_attribute a ON a.attrelid = d.refobjid AND a.attnum = d.refobjsubid
                 WHERE d.classid = 'pg_class'::regclass AND d.objid = c.oid
                     AND d.refclassid = 'pg_class'::regclass AND d.deptype IN ('a', 'i')) o ON true
             WHERE o.deptype IS DISTINCT FROM 'i' AND {own} ORDER BY 1"
        );
        for row in self.rows(&sequences).await? {
            let name = text(&row, 1);
            let mut sequence =
                Object::new(Kind::Sequence, text(&row, 0), format!("CREATE SEQUENCE {name} {}", text(&row, 2)));
            if let Some(owner) = optional(&row, 3) {
                let sql = format!("ALTER SEQUENCE {name} OWNED BY {owner}");
                sequence.parts.push(Part::new(PartKind::Owner, "", sql, Place::Apart));
            }
            if let Some(last) = optional(&row, 4) {
                let sql = format!("SELECT setval({}, {last})", text(&row, 5));
                sequence.parts.push(Part::new(PartKind::Counter, "", sql, Place::Apart));
            }
            structure.objects.push(sequence);
        }
        Ok(())
    }

    /// Tables and views, with all that belongs to them.
    async fn postgres_tables(&mut self, own: &str, structure: &mut Structure) -> Result<()> {
        let mut parts: Vec<(String, Part)> = Vec::new();
        // A partition has the columns of its parent.
        for row in self.postgres_columns(&format!("a.attislocal AND c.relkind IN ('r', 'p', 'f') AND {own}")).await? {
            let part = Part::new(PartKind::Column, text(&row, 9), postgres_column(&row), Place::Inside);
            parts.push((text(&row, 8), part));
        }
        // Since version 18 `NOT NULL` is a constraint too. It is already next to its column.
        let constraints = format!(
            "SELECT c.relname, k.conname, k.contype, format('CONSTRAINT %I %s', k.conname, pg_get_constraintdef(k.oid, true))
             FROM pg_constraint k JOIN pg_class c ON c.oid = k.conrelid
             WHERE k.contype IN ('p', 'u', 'c', 'x', 'f') AND k.conislocal
                 AND COALESCE(to_jsonb(k) ->> 'conparentid', '0') = '0' AND {own}
             ORDER BY c.relname, position(k.contype::text IN 'pucxf'), k.conname"
        );
        for row in self.rows(&constraints).await? {
            let (kind, place) = match text(&row, 2).as_str() {
                // The other table may not be there yet.
                "f" => (PartKind::ForeignKey, Place::Added),
                "c" => (PartKind::Check, Place::Inside),
                _ => (PartKind::Key, Place::Inside),
            };
            parts.push((text(&row, 0), Part::new(kind, text(&row, 1), text(&row, 3), place)));
        }
        // Constraints bring their own index, and partitions get those of their parent.
        let index = postgres_index("pg_get_indexdef(i.indexrelid, 0, true)");
        let indexes = format!(
            "SELECT c.relname, n.relname, {index}
             FROM pg_index i JOIN pg_class c ON c.oid = i.indrelid JOIN pg_class n ON n.oid = i.indexrelid
             WHERE {own} AND NOT EXISTS (
                     SELECT 1 FROM pg_constraint k WHERE k.conindid = i.indexrelid AND k.contype IN ('p', 'u', 'x'))
                 AND NOT EXISTS (SELECT 1 FROM pg_inherits h WHERE h.inhrelid = i.indexrelid)
             ORDER BY 1, 2"
        );
        for row in self.rows(&indexes).await? {
            parts.push((text(&row, 0), Part::new(PartKind::Index, text(&row, 1), text(&row, 2), Place::Apart)));
        }
        let triggers = format!(
            "SELECT c.relname, t.tgname, pg_get_triggerdef(t.oid, true)
             FROM pg_trigger t JOIN pg_class c ON c.oid = t.tgrelid
             WHERE NOT t.tgisinternal AND COALESCE(to_jsonb(t) ->> 'tgparentid', '0') = '0' AND {own} ORDER BY 1, 2"
        );
        for row in self.rows(&triggers).await? {
            parts.push((text(&row, 0), Part::new(PartKind::Trigger, text(&row, 1), text(&row, 2), Place::Apart)));
        }
        let comments = format!(
            "SELECT c.relname, COALESCE(a.attname, ''),
                    format('COMMENT ON %s %I%s IS %L',
                           CASE WHEN a.attname IS NOT NULL THEN 'COLUMN' WHEN c.relkind = 'v' THEN 'VIEW'
                                WHEN c.relkind = 'm' THEN 'MATERIALIZED VIEW' WHEN c.relkind = 'f' THEN 'FOREIGN TABLE'
                                ELSE 'TABLE' END,
                           c.relname, '.' || quote_ident(a.attname), d.description)
             FROM pg_description d JOIN pg_class c ON c.oid = d.objoid
             LEFT JOIN pg_attribute a ON a.attrelid = c.oid AND a.attnum = d.objsubid AND d.objsubid > 0
             WHERE d.classoid = 'pg_class'::regclass AND c.relkind IN ('r', 'p', 'v', 'm', 'f') AND {own}
             ORDER BY c.relname, d.objsubid"
        );
        for row in self.rows(&comments).await? {
            parts.push((text(&row, 0), Part::new(PartKind::Comment, text(&row, 1), text(&row, 2), Place::Apart)));
        }
        // `last_value` opens the sequence. In a join, PostgreSQL would do so for those of all
        // schemas, and wait for, or fail on, one that somebody else is dropping.
        let counters = format!(
            "SELECT t.relname, format('SELECT setval(pg_get_serial_sequence(%L, %L), ', quote_ident(t.relname), a.attname),
                    (SELECT v.last_value FROM pg_sequences v
                     WHERE v.schemaname = n.nspname AND v.sequencename = c.relname)
             FROM pg_class c
             JOIN pg_depend d ON d.classid = 'pg_class'::regclass AND d.objid = c.oid AND d.deptype = 'i'
             JOIN pg_class t ON t.oid = d.refobjid
             JOIN pg_attribute a ON a.attrelid = t.oid AND a.attnum = d.refobjsubid
             JOIN pg_namespace n ON n.oid = c.relnamespace
             WHERE c.relkind = 'S' AND {own} ORDER BY 1"
        );
        for row in self.rows(&counters).await? {
            if let Some(last) = optional(&row, 2) {
                let sql = format!("{}{last})", text(&row, 1));
                parts.push((text(&row, 0), Part::new(PartKind::Counter, "", sql, Place::Apart)));
            }
        }

        let tables = format!(
            "SELECT c.relname, quote_ident(c.relname), c.relkind, c.relpersistence, pg_get_partkeydef(c.oid),
                    pg_get_expr(c.relpartbound, c.oid),
                    (SELECT string_agg(inhparent::regclass::text, ', ' ORDER BY inhseqno)
                     FROM pg_inherits WHERE inhrelid = c.oid),
                    CASE WHEN c.relkind IN ('v', 'm') THEN pg_get_viewdef(c.oid, true) END,
                    CASE WHEN c.relkind = 'v' THEN array_to_string(c.reloptions, ', ') END,
                    (SELECT format('SERVER %I', s.srvname) || COALESCE(' OPTIONS (' ||
                            (SELECT string_agg(format('%I %L', option_name, option_value), ', ')
                             FROM pg_options_to_table(f.ftoptions)) || ')', '')
                     FROM pg_foreign_table f JOIN pg_foreign_server s ON s.oid = f.ftserver WHERE f.ftrelid = c.oid)
             FROM pg_class c WHERE c.relkind IN ('r', 'p', 'v', 'm', 'f') AND {own} ORDER BY 1"
        );
        let mut of_tables: HashMap<String, Vec<Part>> = HashMap::new();
        for (table, part) in parts {
            of_tables.entry(table).or_default().push(part);
        }
        for row in self.rows(&tables).await? {
            let own = of_tables.remove(&text(&row, 0)).unwrap_or_default();
            structure.objects.push(table(&row, own));
        }
        Ok(())
    }

    /// Comments on everything that is not a table, a view or a column, with the table that the object belongs to. A
    /// comparison does not look at them, so they are no parts.
    pub(crate) async fn postgres_other_comments(&mut self, schema: &str) -> Result<Vec<(String, String)>> {
        let schema = literal(Engine::Postgres, &Value::Text(schema.to_owned()));
        let of = |class: &str, id: &str, namespace: &str| {
            format!(
                "d.classoid = '{class}'::regclass AND d.objoid = {id} AND d.objsubid = 0
                     AND {namespace} = (SELECT oid FROM pg_namespace WHERE nspname = {schema})
                     AND NOT EXISTS (SELECT 1 FROM pg_depend x
                                     WHERE x.classid = d.classoid AND x.objid = d.objoid AND x.deptype IN ('e', 'i'))"
            )
        };
        let comments = format!(
            "SELECT '', format('COMMENT ON %s %I(%s) IS %L', CASE p.prokind WHEN 'p' THEN 'PROCEDURE' ELSE 'FUNCTION' END,
                               p.proname, pg_get_function_identity_arguments(p.oid), d.description)
             FROM pg_description d, pg_proc p WHERE p.prokind <> 'a' AND {}
             UNION ALL
             SELECT '', format('COMMENT ON %s %I IS %L', CASE t.typtype WHEN 'd' THEN 'DOMAIN' ELSE 'TYPE' END, t.typname,
                               d.description)
             FROM pg_description d, pg_type t WHERE {}
             UNION ALL
             SELECT '', format('COMMENT ON SEQUENCE %I IS %L', c.relname, d.description)
             FROM pg_description d, pg_class c WHERE c.relkind = 'S' AND {class}
             UNION ALL
             SELECT t.relname, format('COMMENT ON INDEX %I IS %L', c.relname, d.description)
             FROM pg_description d, pg_class c JOIN pg_index i ON i.indexrelid = c.oid JOIN pg_class t ON t.oid = i.indrelid
             WHERE {class} AND NOT EXISTS (SELECT 1 FROM pg_inherits h WHERE h.inhrelid = c.oid)
             UNION ALL
             SELECT COALESCE(t.relname, ''), format('COMMENT ON CONSTRAINT %I ON %s IS %L', k.conname,
                    COALESCE(quote_ident(t.relname), 'DOMAIN ' || k.contypid::regtype), d.description)
             FROM pg_description d, pg_constraint k LEFT JOIN pg_class t ON t.oid = k.conrelid
             WHERE k.contype IN ('p', 'u', 'c', 'x', 'f') AND (k.contypid <> 0 OR k.conislocal) AND {}
             UNION ALL
             SELECT t.relname, format('COMMENT ON TRIGGER %I ON %I IS %L', g.tgname, t.relname, d.description)
             FROM pg_description d, pg_trigger g JOIN pg_class t ON t.oid = g.tgrelid WHERE NOT g.tgisinternal AND {}
             ORDER BY 1, 2",
            of("pg_proc", "p.oid", "p.pronamespace"),
            of("pg_type", "t.oid", "t.typnamespace"),
            of("pg_constraint", "k.oid", "k.connamespace"),
            of("pg_trigger", "g.oid", "t.relnamespace"),
            class = of("pg_class", "c.oid", "c.relnamespace"),
        );
        Ok(self.rows(&comments).await?.iter().map(|row| (text(row, 0), text(row, 1))).collect())
    }
}

fn table(row: &[Value], mut parts: Vec<Part>) -> Object {
    let row = row.to_vec();
    let (plain, name) = (text(&row, 0), text(&row, 1));
    let body = text(&row, 7);
    let body = body.trim().trim_end_matches(';');
    let (kind, sql) = match text(&row, 2).as_str() {
        "v" => {
            let options = optional(&row, 8).map(|options| format!(" WITH ({options})")).unwrap_or_default();
            (Kind::View, format!("CREATE VIEW {name}{options} AS\n{body}"))
        }
        "m" => (Kind::MaterializedView, format!("CREATE MATERIALIZED VIEW {name} AS\n{body}")),
        kind => {
            let what = match (kind, text(&row, 3).as_str()) {
                ("f", _) => "FOREIGN TABLE",
                (_, "u") => "UNLOGGED TABLE",
                _ => "TABLE",
            };
            let (key, bound, parents) = (text(&row, 4), text(&row, 5), text(&row, 6));
            let is_partition = !bound.is_empty();
            let mut lines: Vec<String> = parts
                .iter()
                .filter(|part| part.place == Place::Inside)
                .map(|part| format!("    {}", part.sql))
                .collect();
            let mut tail = String::new();
            if is_partition {
                // Its own columns are those of the parent, and only constraints can be added.
                lines.clear();
                tail += &format!(" PARTITION OF {parents} {bound}");
                parts.retain(|part| part.kind != PartKind::Column);
                parts.iter_mut().filter(|part| part.place == Place::Inside).for_each(|part| part.place = Place::Added);
            } else if !parents.is_empty() {
                tail += &format!("\nINHERITS ({parents})");
            }
            if !key.is_empty() {
                tail += &format!("\nPARTITION BY {key}");
            }
            if let Some(server) = optional(&row, 9) {
                tail += &format!("\n{server}");
            }
            let columns = match is_partition {
                true => String::new(),
                false if lines.is_empty() => " ()".into(),
                false => format!(" (\n{}\n)", lines.join(",\n")),
            };
            parts.push(Part::new(PartKind::Options, "", format!("{what}{tail}"), Place::Inside));
            (Kind::Table, format!("CREATE {what} {name}{columns}{tail}"))
        }
    };
    Object { parts, ..Object::new(kind, plain, sql) }
}
