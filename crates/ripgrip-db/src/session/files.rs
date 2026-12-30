//! Answers for [SQL files](crate::ddl_files) as a database would, as far as that goes without one.

use std::{path::PathBuf, pin::Pin, time::Instant};

use super::{Driver, Session};
use crate::{
    Answer, Catalog, DataSource, DbError, ErrorKind, OtherKind, Result, RoutineKind,
    catalog::Wanted,
    ddl::{DbObject, ObjectKind, as_script},
    ddl_files::{Model, Spot, kind_of, read, routine_types},
    structure::{Kind, Structure},
};

impl Session {
    pub(super) fn of_files(source: &DataSource) -> Result<Self> {
        let is_missing = |path: &&PathBuf| !path.exists();
        if let Some(path) = source.files.iter().find(is_missing) {
            return Err(DbError::new(ErrorKind::Io, format!("There is no file or folder {}", path.display())));
        }
        Ok(Self::over(Driver::Files(Box::new(source.clone())), source))
    }

    /// `None` for a session with a real database.
    async fn read_files(&mut self) -> Option<Result<Model>> {
        let Driver::Files(source) = &self.driver else { return None };
        let started = Instant::now();
        let model = reading(source).await;
        if let (Some(log), Ok(model)) = (&self.log, &model) {
            // Each of them stands for itself, and nothing else tells why an object is missing.
            for problem in &model.problems {
                log.add("-- SQL files", started, Err(&DbError::query(problem.clone())));
            }
            log.add("-- SQL files", started, Ok(Answer::Done));
        }
        Some(model)
    }

    pub(super) async fn catalog_of_files(&mut self, wanted: &Wanted) -> Option<Result<Catalog>> {
        let model = match self.read_files().await? {
            Ok(model) => model,
            Err(error) => return Some(Err(error)),
        };
        let mut catalog = model.catalog;
        let is_shown = |name: &str| wanted.has(name, true);
        catalog.hidden =
            catalog.schemas.iter().filter(|schema| !is_shown(&schema.name)).map(|schema| schema.name.clone()).collect();
        catalog.schemas.retain(|schema| is_shown(&schema.name));
        Some(Ok(catalog))
    }

    pub(crate) async fn structure_of_files(&mut self, schema: &str) -> Option<Result<Structure>> {
        let found = |model: Model| {
            let structure = model.structure(schema).cloned();
            structure.ok_or_else(|| DbError::query(format!("The schema {schema} does not exist")))
        };
        Some(self.read_files().await?.and_then(found))
    }

    /// What the files say about an object.
    pub(crate) async fn definition_in_files(&mut self, object: &DbObject) -> Option<Result<String>> {
        let engine = self.engine;
        let text = |model: Model| {
            let statements = match &object.kind {
                ObjectKind::Other { kind, table } if !table.is_empty() => {
                    let structure = model.structure(&object.schema);
                    let owner = structure.and_then(|structure| {
                        structure.objects.iter().find(|known| known.name == *table && known.kind == Kind::Table)
                    });
                    let parts = owner.into_iter().flat_map(|owner| owner.parts.iter().map(move |part| (owner, part)));
                    let is_it = |part: &&crate::structure::Part| {
                        use crate::structure::PartKind;
                        let is_kind = matches!(
                            (part.kind, kind),
                            (PartKind::Trigger, OtherKind::Trigger) | (PartKind::Check, OtherKind::Check)
                        );
                        is_kind && part.known_as() == object.name
                    };
                    let part = parts.map(|(_, part)| part).find(is_it);
                    part.map(|part| part.sql.clone()).into_iter().collect()
                }
                _ => texts(&spots_of(&model, engine, object))?,
            };
            match statements.is_empty() {
                true => Err(DbError::query(format!("{} does not exist any more", object.name))),
                false => Ok(as_script(engine, &statements)),
            }
        };
        Some(self.read_files().await?.and_then(text))
    }

    /// The statements in the files that make an object, the first one first. Empty for a database.
    pub async fn spots(&mut self, object: &DbObject) -> Result<Vec<Spot>> {
        let engine = self.engine;
        match self.read_files().await {
            Some(model) => Ok(spots_of(&model?, engine, object)),
            None => Ok(Vec::new()),
        }
    }
}

fn spots_of(model: &Model, engine: crate::Engine, object: &DbObject) -> Vec<Spot> {
    let (schema, name) = (&object.schema, &object.name);
    let spots = match &object.kind {
        ObjectKind::Table(kind) => model.spots(schema, kind_of(*kind), name, ""),
        ObjectKind::Routine { kind, arguments } => {
            let kind = match kind {
                RoutineKind::Function => Kind::Function,
                RoutineKind::Procedure => Kind::Procedure,
            };
            model.spots(schema, kind, name, &routine_types(engine, arguments))
        }
        ObjectKind::Other { kind: OtherKind::Sequence, .. } => model.spots(schema, Kind::Sequence, name, ""),
        ObjectKind::Other { kind: OtherKind::Type, .. } => model.spots(schema, Kind::Type, name, ""),
        // A trigger, a check and so on. Its own statement comes first.
        ObjectKind::Other { table, .. } => {
            let mut spots = model.spots_of_table(schema, table).to_vec();
            let names_it = |spot: &Spot| texts(std::slice::from_ref(spot)).is_ok_and(|text| text[0].contains(name));
            spots.sort_by_cached_key(|spot| !names_it(spot));
            return spots;
        }
    };
    spots.to_vec()
}

fn texts(spots: &[Spot]) -> Result<Vec<String>> {
    let text = |spot: &Spot| {
        let (text, _) = crate::ddl_files::read_text(&spot.file)?;
        Ok(text.get(spot.range.clone()).unwrap_or_default().to_owned())
    };
    spots.iter().map(text).collect()
}

/// The files of SQLite run in a session of their own, so this can lead back to where it was called.
fn reading(source: &DataSource) -> Pin<Box<dyn Future<Output = Result<Model>> + Send + '_>> {
    Box::pin(read(source))
}

/// For everything that needs rows.
pub(super) fn no_database() -> DbError {
    DbError::query("There is no database behind SQL files. Choose another data source to run SQL.")
}
