//! What an AI tool can ask for.

use ripgrip_db::{DataSource, Engine, Finish, Sink as _};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value as Json, json};

use crate::{
    Host, Lent,
    describe::{self, MOST_TEXT, Rows, cut},
    readers::Readers,
};

const MOST_ROWS: usize = 1_000;
const MOST_DESCRIBED: usize = 20;
const NOTHING_LENT: &str =
    "The user has not chosen any data source yet. That is done in ripgrip, under File > MCP Server.";

pub(crate) fn definitions() -> Json {
    let tool = |name: &str, title: &str, description: &str, properties: Json, required: &[&str]| {
        json!({
            "name": name,
            "title": title,
            "description": description,
            "inputSchema": {"type": "object", "properties": properties, "required": required},
            // Several of them can run at the same time, and no question to the user is needed because of a change.
            "annotations": {"readOnlyHint": true, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false},
        })
    };
    let with_place = |mut more: Json| {
        more["data_source"] = json!({"type": "string", "description": "A name from `list_data_sources`."});
        more["database"] = json!({
            "type": "string",
            "description": "Another database on the same server. Without it, the one of the data source.",
        });
        more
    };
    let statement = json!({
        "type": "string",
        "description": "A single statement in the dialect of the database: SQL, a Redis command such as `HGETALL user:1`, \
                        or a MongoDB call such as `db.orders.find({status: \"new\"})`.",
    });
    let mut execute = tool(
        "execute_statement",
        "Execute Statement",
        "Runs one statement that changes data or structure. This only works for data sources with the access \
         `read-write`, and ripgrip first asks the user, who has 40 seconds to answer. There are no transactions: each \
         statement counts at once.",
        with_place(json!({"statement": statement})),
        &["data_source", "statement"],
    );
    execute["annotations"] =
        json!({"readOnlyHint": false, "destructiveHint": true, "idempotentHint": false, "openWorldHint": false});
    json!([
        tool(
            "list_data_sources",
            "List Data Sources",
            "Lists the databases that the user lets AI tools use, with the kind of each and the access to it.",
            json!({}),
            &[],
        ),
        tool(
            "list_tables",
            "List Tables",
            "Lists the tables, views and collections of a data source, with their comments.",
            with_place(json!({
                "schema": {"type": "string", "description": "Only those of this schema."},
                "search": {"type": "string", "description": "Only those with this text in the name or the comment."},
            })),
            &["data_source"],
        ),
        tool(
            "describe_tables",
            "Describe Tables",
            "Shows the columns, indexes, foreign keys and comments of some tables. Use this before writing a query.",
            with_place(json!({
                "tables": {
                    "type": "array",
                    "items": {"type": "string"},
                    "maxItems": MOST_DESCRIBED,
                    "description": "Such as `orders` or `sales.orders`.",
                },
            })),
            &["data_source", "tables"],
        ),
        tool(
            "run_query",
            "Run Query",
            "Runs one statement that reads, and returns its rows as JSON. It is stopped after 30 seconds. Long texts \
             are cut.",
            with_place(json!({
                "statement": statement,
                "max_rows": {"type": "integer", "minimum": 1, "maximum": MOST_ROWS, "default": 100},
            })),
            &["data_source", "statement"],
        ),
        tool(
            "explain_query",
            "Explain Query",
            "Shows how the server would run a SQL statement that reads, without running it.",
            with_place(json!({"statement": statement})),
            &["data_source", "statement"],
        ),
        execute,
    ])
}

#[derive(Deserialize)]
struct Place {
    data_source: String,
    database: Option<String>,
}

#[derive(Deserialize)]
struct ListTables {
    #[serde(flatten)]
    place: Place,
    schema: Option<String>,
    search: Option<String>,
}

#[derive(Deserialize)]
struct DescribeTables {
    #[serde(flatten)]
    place: Place,
    tables: Vec<String>,
}

#[derive(Deserialize)]
struct Query {
    #[serde(flatten)]
    place: Place,
    statement: String,
    max_rows: Option<usize>,
}

/// `None` if there is no such tool. An error is for the model to read.
pub(crate) async fn call<H: Host>(
    readers: &Readers<H>,
    name: &str,
    arguments: Json,
    asker: &str,
) -> Option<Result<String, String>> {
    Some(match name {
        "list_data_sources" => Ok(list_data_sources(readers)),
        "list_tables" => list_tables(readers, arguments, asker).await,
        "describe_tables" => describe_tables(readers, arguments, asker).await,
        "run_query" => run_query(readers, arguments, asker).await,
        "explain_query" => explain_query(readers, arguments, asker).await,
        "execute_statement" => execute_statement(readers, arguments, asker).await,
        _ => return None,
    })
}

fn list_data_sources<H: Host>(readers: &Readers<H>) -> String {
    let sources = named(readers.host.sources());
    if sources.is_empty() {
        return NOTHING_LENT.into();
    }
    let describe = |(name, Lent { source, may_write }): &(String, Lent)| {
        let access = if *may_write { "read-write" } else { "read-only" };
        let mut text = json!({"name": name, "engine": source.engine.label(), "access": access});
        // The path of a file has the name of the user in it.
        if !source.engine.is_file() && !source.database.is_empty() {
            text["database"] = source.database.as_str().into();
        }
        text.to_string()
    };
    sources.iter().map(describe).collect::<Vec<_>>().join("\n")
}

/// Two data sources can have the same name.
fn named(sources: Vec<Lent>) -> Vec<(String, Lent)> {
    let is_double = |name: &str| sources.iter().filter(|lent| lent.source.name == name).count() > 1;
    let names: Vec<_> = sources
        .iter()
        .map(|Lent { source, .. }| match is_double(&source.name) {
            true => format!("{} ({})", source.name, &source.id.simple().to_string()[..8]),
            false => source.name.clone(),
        })
        .collect();
    names.into_iter().zip(sources).collect()
}

fn find<H: Host>(readers: &Readers<H>, place: &Place) -> Result<DataSource, String> {
    find_lent(readers, place).map(|lent| lent.source)
}

fn find_lent<H: Host>(readers: &Readers<H>, place: &Place) -> Result<Lent, String> {
    let sources = named(readers.host.sources());
    let Some((_, lent)) = sources.iter().find(|(name, _)| name.eq_ignore_ascii_case(&place.data_source)) else {
        if sources.is_empty() {
            return Err(NOTHING_LENT.into());
        }
        let names: Vec<_> = sources.iter().map(|(name, _)| name.as_str()).collect();
        return Err(format!("There is no data source {:?}. These are there: {}", place.data_source, names.join(", ")));
    };
    let Lent { source, may_write } = lent;
    match place.database.as_deref().filter(|name| !name.is_empty() && *name != source.database) {
        None => Ok(lent.clone()),
        Some(_) if source.engine.is_file() || source.engine == Engine::DynamoDb => {
            Err(format!("{} has no other databases", source.name))
        }
        Some(name) => Ok(Lent { source: source.for_database(name), may_write: *may_write }),
    }
}

fn parse<T: DeserializeOwned>(arguments: Json) -> Result<T, String> {
    serde_json::from_value(arguments).map_err(|error| format!("These arguments do not fit: {error}"))
}

async fn list_tables<H: Host>(readers: &Readers<H>, arguments: Json, asker: &str) -> Result<String, String> {
    let ListTables { place, schema, search } = parse(arguments)?;
    let source = find(readers, &place)?;
    let catalog = readers.catalog(&source, asker, |_| true).await?;
    Ok(describe::tables(&catalog, source.engine, schema.as_deref(), search.as_deref()))
}

async fn describe_tables<H: Host>(readers: &Readers<H>, arguments: Json, asker: &str) -> Result<String, String> {
    let DescribeTables { place, tables } = parse(arguments)?;
    let source = find(readers, &place)?;
    fn find_table<'a>(
        catalog: &'a ripgrip_db::Catalog,
        name: &str,
    ) -> Option<(&'a ripgrip_db::Schema, &'a ripgrip_db::Table)> {
        // A name can have a dot in it too.
        let parts = || name.split_once('.').and_then(|(schema, name)| catalog.table(Some(schema), name));
        catalog.table(None, name).or_else(parts)
    }
    let has_all = |catalog: &ripgrip_db::Catalog| tables.iter().all(|name| find_table(catalog, name).is_some());
    let catalog = readers.catalog(&source, asker, has_all).await?;
    let describe = |name: &String| match find_table(&catalog, name) {
        Some((schema, table)) => describe::table(schema, table),
        None => format!("There is no table {name}. Use `list_tables` to look for it."),
    };
    let text = tables.iter().take(MOST_DESCRIBED).map(describe).collect::<Vec<_>>().join("\n\n");
    Ok(shortened(text))
}

async fn run_query<H: Host>(readers: &Readers<H>, arguments: Json, asker: &str) -> Result<String, String> {
    let Query { place, statement, max_rows } = parse(arguments)?;
    let source = find(readers, &place)?;
    let most = max_rows.unwrap_or(100).clamp(1, MOST_ROWS);
    let mut rows = Rows::new(most);
    readers.read(&source, asker, &statement, most, &mut rows).await?;
    Ok(rows.into_text())
}

async fn explain_query<H: Host>(readers: &Readers<H>, arguments: Json, asker: &str) -> Result<String, String> {
    let Query { place, statement, .. } = parse(arguments)?;
    let source = find(readers, &place)?;
    if !source.engine.is_relational() {
        return Err(format!("There are no plans for {}", source.engine.label()));
    }
    let plan = readers.plan(&source, asker, &statement).await?;
    Ok(shortened(describe::plan(&plan)))
}

async fn execute_statement<H: Host>(readers: &Readers<H>, arguments: Json, asker: &str) -> Result<String, String> {
    let Query { place, statement, .. } = parse(arguments)?;
    let Lent { source, may_write } = find_lent(readers, &place)?;
    if !may_write {
        return Err(format!(
            "{} is read-only here. The user can change that in ripgrip, under File > MCP Server.",
            source.name
        ));
    }
    let (results, finish) = readers.write(&source, asker, &statement, MOST_ROWS).await?;
    match (results.into_iter().next_back(), finish) {
        // Such as those of `RETURNING`.
        (Some(result), _) => {
            let mut rows = Rows::new(MOST_ROWS);
            let _ = rows.begin(result.columns);
            for row in result.rows {
                let _ = rows.row(row);
            }
            Ok(rows.into_text())
        }
        (None, Finish::Affected(count)) => Ok(json!({"changed_rows": count}).to_string()),
        (None, _) => Ok("Done".into()),
    }
}

fn shortened(text: String) -> String {
    if text.len() <= MOST_TEXT { text } else { format!("{}\n… (cut)", cut(&text, MOST_TEXT)) }
}
