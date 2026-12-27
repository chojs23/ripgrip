//! Colours for SQL.

use std::{
    cell::{Cell, Ref, RefCell},
    ops::Range,
    rc::Rc,
};

use gpui_kit::{
    App, Context, HighlightStyle, SharedString, StyledText, Window,
    component::{
        ActiveTheme as _,
        input::{EditorState, FoldRange, HighlightStyleResolver, InputEdit, InputHighlighter, Rope},
    },
};
use ripgrip_db::Engine;
use ripgrip_sql::{Dialect, LiveScript, Token, TokenKind, folds, tokenize};

use crate::settings::settings;

/// Finding the folds of a longer text after every letter could be noticed, so the editor does
/// that when the user pauses.
pub const SMALL: usize = 200_000;

/// The parts of the text that can be folded away.
pub type Folds = Rc<RefCell<Vec<FoldRange>>>;

/// Mostly this is an `INSERT` with many rows. Reading all of it after every letter could be noticed,
/// so in a longer statement names are not marked, and completions only come when asked for.
pub const LONG_STATEMENT: usize = 100_000;

/// The text, cut into its statements. All that runs with each letter asks this, so that a long
/// text is as fast as a short one.
#[derive(Clone)]
pub struct Script(Rc<RefCell<LiveScript>>);

impl Default for Script {
    fn default() -> Self {
        Self(Rc::new(RefCell::new(LiveScript::new(Dialect::Postgres, Default::default()))))
    }
}

impl Script {
    /// Reads what has changed since the last time.
    pub fn follow(&self, text: &Rope, engine: Engine, cx: &App) -> Ref<'_, LiveScript> {
        let mut script = self.0.borrow_mut();
        script.read_as(engine.dialect(), settings(cx).parameters.styles());
        if *text != script.source() {
            script.update(text.to_string());
        }
        drop(script);
        self.0.borrow()
    }
}

pub fn highlight(
    state: &mut EditorState,
    engine: &Rc<Cell<Engine>>,
    script: &Script,
    folds: &Folds,
    cx: &mut Context<EditorState>,
) {
    let (engine, script, folds) = (engine.clone(), script.clone(), folds.clone());
    let highlighter = move || SqlHighlighter {
        engine: engine.clone(),
        script: script.clone(),
        shown: RefCell::default(),
        folds: folds.clone(),
        is_small: true,
    };
    state.set_highlighter_factory(Rc::new(move |_| Some(Box::new(highlighter()))), cx);
}

type Runs = Vec<(Range<usize>, Option<&'static str>)>;

/// Colours SQL with our own lexer. It knows the dialects, and it stays exact while a
/// statement is half typed.
pub struct SqlHighlighter {
    engine: Rc<Cell<Engine>>,
    script: Script,
    /// The statements that were drawn last, and the version of the script that they are from. One
    /// of them can be very long.
    shown: RefCell<(usize, Runs)>,
    folds: Folds,
    is_small: bool,
}

/// Neighbouring parts that cover the whole text, with the names of their styles.
pub fn runs(text: &str, dialect: Dialect) -> Runs {
    named(text, tokenize(text, dialect).into_iter())
}

/// SQL with its colours, for a place that is no editor.
pub fn colored(sql: impl Into<SharedString>, dialect: Dialect, cx: &App) -> StyledText {
    let (sql, theme) = (sql.into(), &cx.theme().highlight_theme);
    let styles = runs(&sql, dialect).into_iter().filter_map(|(range, name)| Some((range, theme.style(name?)?)));
    let styles: Vec<_> = styles.collect();
    StyledText::new(sql).with_highlights(styles)
}

fn named(text: &str, tokens: impl Iterator<Item = Token>) -> Runs {
    let mut after_dot = false;
    let style = |token: Token| {
        let called = text[token.end..].starts_with('(');
        let name = match token.kind {
            TokenKind::Keyword => Some("keyword"),
            TokenKind::String => Some("string"),
            TokenKind::Number => Some("number"),
            TokenKind::Comment => Some("comment"),
            TokenKind::Param => Some("property"),
            TokenKind::Ident if called => Some("function"),
            TokenKind::Ident | TokenKind::QuotedIdent if after_dot => Some("property"),
            _ => None,
        };
        after_dot = &text[token.range()] == ".";
        (token.range(), name)
    };
    tokens.map(style).collect()
}

/// The folds in the form that the editor wants them.
pub fn fold_ranges(text: &str, engine: Engine) -> Vec<FoldRange> {
    folds(text, engine.dialect()).into_iter().map(|fold| FoldRange::new(fold.start, fold.end)).collect()
}

impl InputHighlighter for SqlHighlighter {
    fn language(&self) -> SharedString {
        "sql".into()
    }

    fn update(&mut self, _: Option<InputEdit>, text: &Rope, _: bool, _: &mut Window, cx: &mut Context<EditorState>) {
        let script = self.script.follow(text, self.engine.get(), cx);
        self.is_small = text.len() <= SMALL;
        if self.is_small {
            self.folds.replace(fold_ranges(script.source(), self.engine.get()));
        }
    }

    fn styles(&self, range: &Range<usize>, theme: &dyn HighlightStyleResolver) -> Vec<(Range<usize>, HighlightStyle)> {
        let (script, mut shown) = (self.script.0.borrow(), self.shown.borrow_mut());
        let (version, runs) = &mut *shown;
        let has_all = runs
            .first()
            .zip(runs.last())
            .is_some_and(|((first, _), (last, _))| first.start <= range.start && range.end <= last.end);
        if *version != script.version() || !has_all {
            (*version, *runs) = (script.version(), named(script.text(), script.tokens(range)));
        }
        let first = runs.partition_point(|(run, _)| run.end <= range.start);
        let visible = runs[first..].iter().take_while(|(run, _)| run.start < range.end);
        let mut styles: Vec<_> = visible
            .map(|(run, name)| {
                let style = name.and_then(|name| theme.style(name)).unwrap_or_default();
                (run.start.max(range.start)..run.end.min(range.end), style)
            })
            .collect();
        // The result has to cover the range, also when the text is newer than the runs.
        let end = styles.last().map_or(range.start, |(run, _)| run.end);
        if end < range.end {
            styles.push((end..range.end, HighlightStyle::default()));
        }
        styles
    }

    fn fold_ranges(&self, _: &Rope) -> Vec<FoldRange> {
        self.folds.borrow().clone()
    }

    fn fold_ranges_for_edit(&self, _: Range<usize>, text: &Rope) -> Vec<FoldRange> {
        // Those of a long text are still the old ones, which the library moves along itself.
        if self.is_small { self.fold_ranges(text) } else { Vec::new() }
    }
}
