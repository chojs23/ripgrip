//! Understands the SQL in an editor, with the help of the catalog.
//!
//! [`names`] finds out what every name stands for, and everything else here is built on it.
//! All of it also works without a catalog, only with fewer answers.

mod changes;
mod checks;
mod joins;
mod names;
mod selection;
mod usages;

pub use changes::{changes, merge};
pub use checks::{Change, Problem, check};
pub(crate) use names::{Names, Thing};
pub use selection::{extend, neighbour};
pub use usages::{Usages, usages};
