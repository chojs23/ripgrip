//! The kinds of problems.

/// What a problem is about. The user can turn each of them off.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Check {
    UnknownName,
    AmbiguousName,
    Spelling,
    HiddenColumn,
    SameName,
    MadeUpName,
    UnusedCte,
    UnusedColumn,
    JoinCondition,
    UnnamedSubquery,
    RepeatedLimit,
    Grouping,
    NullComparison,
    FixedComparison,
    ValueCount,
    RepeatedColumn,
    GeneratedColumn,
    MissingValue,
    LongText,
    WrongValue,
    ArgumentCount,
    CallSpace,
    ProcedureCall,
    NewColumn,
    IndexedColumn,
    AutoIncrement,
    EveryRow,
    RiskyCommand,
    ReadOnly,
    Redundant,
    UsualOrder,
}

impl Check {
    pub const ALL: [Check; 31] = [
        Check::UnknownName,
        Check::AmbiguousName,
        Check::Spelling,
        Check::HiddenColumn,
        Check::SameName,
        Check::MadeUpName,
        Check::UnusedCte,
        Check::UnusedColumn,
        Check::JoinCondition,
        Check::UnnamedSubquery,
        Check::RepeatedLimit,
        Check::Grouping,
        Check::NullComparison,
        Check::FixedComparison,
        Check::ValueCount,
        Check::RepeatedColumn,
        Check::GeneratedColumn,
        Check::MissingValue,
        Check::LongText,
        Check::WrongValue,
        Check::ArgumentCount,
        Check::CallSpace,
        Check::ProcedureCall,
        Check::NewColumn,
        Check::IndexedColumn,
        Check::AutoIncrement,
        Check::EveryRow,
        Check::RiskyCommand,
        Check::ReadOnly,
        Check::Redundant,
        Check::UsualOrder,
    ];

    /// For the settings file, so it never changes.
    pub fn id(self) -> &'static str {
        self.about().0
    }

    pub fn title(self) -> &'static str {
        self.about().1
    }

    fn about(self) -> (&'static str, &'static str) {
        match self {
            Check::UnknownName => ("unknown-name", "Names that do not exist"),
            Check::AmbiguousName => ("ambiguous-name", "Columns that several tables have"),
            Check::Spelling => ("spelling", "Names that need quotes"),
            Check::HiddenColumn => ("hidden-column", "Result columns named like a table column"),
            Check::SameName => ("same-name", "Two columns with the same name"),
            Check::MadeUpName => ("made-up-name", "View columns without a name"),
            Check::UnusedCte => ("unused-cte", "Unused queries in WITH"),
            Check::UnusedColumn => ("unused-column", "Unused columns of a subquery"),
            Check::JoinCondition => ("join-condition", "Joins without a condition"),
            Check::UnnamedSubquery => ("unnamed-subquery", "Subqueries without a name"),
            Check::RepeatedLimit => ("repeated-limit", "LIMIT more than once"),
            Check::Grouping => ("grouping", "Columns outside of GROUP BY"),
            Check::NullComparison => ("null-comparison", "Comparisons with NULL"),
            Check::FixedComparison => ("fixed-comparison", "Comparisons that are always the same"),
            Check::ValueCount => ("value-count", "Too many or too few values"),
            Check::RepeatedColumn => ("repeated-column", "Columns that are written twice"),
            Check::GeneratedColumn => ("generated-column", "Values for computed columns"),
            Check::MissingValue => ("missing-value", "NULL where a value is needed"),
            Check::LongText => ("long-text", "Texts that are too long"),
            Check::WrongValue => ("wrong-value", "Wrong numbers and dates"),
            Check::ArgumentCount => ("argument-count", "Number of arguments of a function"),
            Check::CallSpace => ("call-space", "Spaces after a function in MySQL"),
            Check::ProcedureCall => ("procedure-call", "Procedures used as functions"),
            Check::NewColumn => ("new-column", "New NOT NULL columns without a default"),
            Check::IndexedColumn => ("indexed-column", "Dropping columns of an index"),
            Check::AutoIncrement => ("auto-increment", "Mistakes with AUTO_INCREMENT"),
            Check::EveryRow => ("every-row", "UPDATE and DELETE without WHERE"),
            Check::RiskyCommand => ("risky-command", "Risky Redis commands"),
            Check::ReadOnly => ("read-only", "Writes to read-only data sources"),
            Check::Redundant => ("redundant", "Parts that do nothing"),
            Check::UsualOrder => ("usual-order", "ASC, which is the usual order"),
        }
    }
}
