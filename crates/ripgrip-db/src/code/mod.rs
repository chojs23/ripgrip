//! Understands the SQL in an editor, with the help of the catalog.
//!
//! [`names`] finds out what every name stands for, and everything else here is built on it.
//! All of it also works without a catalog, only with fewer answers.

pub(crate) mod about;
mod arguments;
mod brief;
pub(crate) mod changes;
mod checks;
mod describe;
mod hints;
pub(crate) mod joins;
pub(crate) mod names;
mod scripts;
mod selection;
mod surround;
mod units;
mod usages;

pub use arguments::{Call, Form, call_at};
pub use brief::brief_tables;
pub use changes::{changes, merge};
pub use checks::{Change, Check, Problem, check, fix_all};
pub use describe::{describe, describe_call};
pub use hints::{Hint, hints};
pub use joins::named_after;
pub(crate) use names::{Names, Thing};
pub use scripts::UsageSearch;
pub use selection::{extend, neighbour};
pub use surround::surround;
pub(crate) use units::{Unit, routine_at, unit_at, units};
pub use usages::{Usages, usages};
