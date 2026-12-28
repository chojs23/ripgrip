//! Follows connections: from a row to the rows that belong to it, and from a name in
//! SQL to the object it stands for.

use std::ops::Range;

use ripgrip_sql::{Meaning, meaning_at};

use crate::{
    Catalog, DbObject, Engine, ObjectKind, ResultSet, Table, Value,
    choices::ChoicesFrom,
    code::{Thing, routine_at, unit_at},
    complete::identifier,
    edit::sides,
};

/// Leads from the rows of a result to the rows of another table that belong to them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub schema: String,
    pub table: String,
    /// The rows that the foreign key of the result can lead to. None if it is the other table that refers to the result.
    pub choices: Option<ChoicesFrom>,
    engine: Engine,
    /// Columns of the result, and the columns of the other table with the same values: their names and types.
    columns: Vec<(usize, String, String)>,
}

impl Link {
    pub fn uses(&self, column: usize) -> bool {
        self.places().any(|own| own == column)
    }

    /// The columns of the result, in the order of the key.
    pub fn places(&self) -> impl Iterator<Item = usize> {
        self.columns.iter().map(|(own, ..)| *own)
    }

    /// Picks out the rows that belong to a row of the result, as SQL for `WHERE`.
    /// There are none if a part of the key is NULL.
    pub fn condition<'a>(&self, value: impl Fn(usize) -> &'a Value) -> Option<String> {
        let condition = |(column, other, type_name): &(usize, String, String)| match value(*column) {
            Value::Null => None,
            value => {
                let is_text = ["char", "text", "string"].iter().any(|part| type_name.contains(part));
                let text = match value {
                    // Only a virtual key leads from a number to a text. Some servers do not compare these, and for
                    // others a `07` is a 7, too. As a text, 7.00 would not be the 7 that it is for them.
                    Value::Number(number) if is_text && !number.contains('.') => Some(Value::Text(number.clone())),
                    _ => None,
                };
                let value = text.as_ref().unwrap_or(value);
                let (left, right) = sides(self.engine, &identifier(self.engine, other), type_name, "=", value);
                Some(format!("{left} = {right}"))
            }
        };
        Some(self.columns.iter().map(condition).collect::<Option<Vec<_>>>()?.join(" AND "))
    }
}

/// Finds the links of a result through the foreign keys in both directions.
///
/// They go by the table column behind each result column, so they also work for joins.
pub fn links(result: &ResultSet, engine: Engine, catalog: &Catalog) -> Vec<Link> {
    let same = |a: &str, b: &str| if engine.is_postgres_like() { a == b } else { a.eq_ignore_ascii_case(b) };
    // Where a result shows the columns of a table.
    let places = |schema: &str, table: &str, columns: &[String]| -> Option<Vec<usize>> {
        let place = |column: &String| {
            let shows = |shown: &crate::Column| {
                let origin = shown.origin.as_ref();
                origin.is_some_and(|o| same(&o.schema, schema) && same(&o.table, table) && same(&o.column, column))
            };
            result.columns.iter().position(shows)
        };
        columns.iter().map(place).collect::<Option<Vec<_>>>().filter(|places| !places.is_empty())
    };

    let (mut references, mut referring) = (Vec::new(), Vec::new());
    for schema in &catalog.schemas {
        for table in &schema.tables {
            for key in table.relations() {
                // SQLite does not say which columns `REFERENCES customers` means.
                let target = catalog.table(Some(&key.target_schema), &key.target_table);
                let targets = match target {
                    Some((_, target)) if key.target_columns.is_empty() => primary_key(target),
                    _ => key.target_columns.clone(),
                };
                let link = |schema: &str, table: &Table, places: Vec<usize>, columns: &[String], choices| {
                    let column = |(place, name): (usize, &String)| {
                        let info = table.columns.iter().find(|column| same(&column.name, name));
                        (place, name.clone(), info.map(|column| column.type_name.clone()).unwrap_or_default())
                    };
                    Link {
                        schema: schema.to_owned(),
                        table: table.name.clone(),
                        choices,
                        engine,
                        columns: places.into_iter().zip(columns).map(column).collect(),
                    }
                };
                if let (Some(places), Some((schema, table))) = (places(&schema.name, &table.name, &key.columns), target)
                {
                    let choices = ChoicesFrom::rows(engine, &schema.name, table, &targets);
                    references.push(link(&schema.name, table, places, &targets, choices));
                }
                if let Some(places) = places(&key.target_schema, &key.target_table, &targets) {
                    referring.push(link(&schema.name, table, places, &key.columns, None));
                }
            }
        }
    }
    references.extend(referring);
    references
}

fn primary_key(table: &Table) -> Vec<String> {
    table.columns.iter().filter(|column| column.primary_key).map(|column| column.name.clone()).collect()
}

/// Where the meaning of a name is written down.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Declaration {
    /// In the same text, such as an alias.
    Here(Range<usize>),
    /// In the SQL that creates an object.
    Object {
        object: DbObject,
        /// The column of it that was meant.
        column: Option<String>,
    },
}

/// The name at a place in the text, and where it is declared.
pub fn declaration(
    catalog: Option<&Catalog>,
    engine: Engine,
    text: &str,
    offset: usize,
) -> Option<(Range<usize>, Declaration)> {
    let table = |schema: Option<&str>, name: &str, column: Option<&str>| {
        let (schema, table) = catalog?.table(schema, name)?;
        let column = match column {
            Some(column) => Some(table.columns.iter().find(|c| c.name.eq_ignore_ascii_case(column))?.name.clone()),
            None => None,
        };
        let kind = ObjectKind::Table(table.kind);
        let object = DbObject { schema: schema.name.clone(), name: table.name.clone(), kind };
        Some(Declaration::Object { object, column })
    };
    if let Some(routine) = routine_at(text, offset, engine)
        && let Some((variable, place)) = routine.variable_at(text, offset)
    {
        let declared = routine.variables[variable].place.clone().filter(|declared| *declared != place);
        return declared.map(|declared| (place, Declaration::Here(declared)));
    }
    if let Some(unit) = unit_at(text, offset, engine)
        && let Some(index) = unit.outline.token_at(offset)
        && let Some(thing) = unit.names(engine, catalog).thing(index)
    {
        let outline = &unit.outline;
        let here = |token: usize| (token != index).then(|| Declaration::Here(outline.tokens[token].range()));
        let declaration = match thing {
            Thing::Cte(cte) => here(outline.ctes[cte].name),
            // The alias itself leads to the table.
            Thing::Alias(query, source) => match &outline.queries[query].sources[source] {
                source if source.alias == Some(index) => match unit.names(engine, catalog).table(source) {
                    Some((schema, found)) => table(Some(&schema.name), &found.name, None),
                    None => None,
                },
                source => here(source.alias?),
            },
            Thing::Named(token) => here(token),
            Thing::Variable(variable) => {
                let declared = unit.routine.as_ref().and_then(|own| own.variables[variable].place.clone());
                declared.map(Declaration::Here)
            }
            Thing::Table { schema, name } => table(schema.as_deref(), &name, None),
            Thing::Column { schema, table: owner, name } => table(schema.as_deref(), &owner, Some(&name)),
        };
        if let Some(declaration) = declaration {
            return Some((outline.tokens[index].range(), declaration));
        }
    }
    // Statements without a query, and names of routines.
    let body = routine_at(text, offset, engine).map(|routine| routine.body.clone());
    let (place, meaning) = match body.filter(|body| body.start <= offset && offset <= body.end) {
        Some(body) => {
            let (place, meaning) = meaning_at(&text[body.clone()], offset - body.start, engine.dialect())?;
            // What is defined in the body was found before.
            if matches!(meaning, Meaning::Local(_)) {
                return None;
            }
            (body.start + place.start..body.start + place.end, meaning)
        }
        None => meaning_at(text, offset, engine.dialect())?,
    };
    let declaration = match meaning {
        Meaning::Local(range) => Some(Declaration::Here(range)),
        Meaning::Relation { schema, name } => {
            table(schema.as_deref(), &name, None).or_else(|| routine(catalog?, schema.as_deref(), &name))
        }
        Meaning::Column { name, relations } => {
            relations.iter().find_map(|relation| table(relation.schema.as_deref(), &relation.name, Some(&name)))
        }
        Meaning::Routine { schema, name } => routine(catalog?, schema.as_deref(), &name),
    };
    Some((place, declaration?))
}

/// The first one with this name, as the types of the arguments are not known here.
fn routine(catalog: &Catalog, schema: Option<&str>, name: &str) -> Option<Declaration> {
    let schemas = catalog.schemas.iter().filter(|s| schema.is_none_or(|schema| s.name.eq_ignore_ascii_case(schema)));
    let mut routines = schemas.flat_map(|schema| schema.routines.iter().map(move |routine| (schema, routine)));
    let (schema, routine) = routines.find(|(_, routine)| routine.name.eq_ignore_ascii_case(name))?;
    let kind = ObjectKind::Routine { kind: routine.kind, arguments: routine.arguments.clone() };
    let object = DbObject { schema: schema.name.clone(), name: routine.name.clone(), kind };
    Some(Declaration::Object { object, column: None })
}
