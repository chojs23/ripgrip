//! Colours for SQL.

use std::{
    cell::{Cell, RefCell},
    ops::Range,
    rc::Rc,
};

use gpui_kit::{
    Context, HighlightStyle, SharedString, Window,
    component::input::{EditorState, FoldRange, HighlightStyleResolver, InputEdit, InputHighlighter, Rope},
};
use rdg_db::Engine;
use rdg_sql::{Dialect, Token, TokenKind, folds, tokenize};

/// Finding the folds of a longer text after every letter could be noticed, so the editor does
/// that when the user pauses.
pub const SMALL: usize = 200_000;

/// The parts of the text that can be folded away.
pub type Folds = Rc<RefCell<Vec<FoldRange>>>;

pub fn highlight(state: &mut EditorState, engine: &Rc<Cell<Engine>>, folds: &Folds, cx: &mut Context<EditorState>) {
    let (engine, folds) = (engine.clone(), folds.clone());
    let highlighter =
        move || SqlHighlighter { engine: engine.clone(), runs: Vec::new(), folds: folds.clone(), is_small: true };
    state.set_highlighter_factory(Rc::new(move |_| Some(Box::new(highlighter()))), cx);
}

/// Colours SQL with our own lexer. It knows the dialects, and it stays exact while a
/// statement is half typed.
pub struct SqlHighlighter {
    engine: Rc<Cell<Engine>>,
    /// Those of the whole text.
    runs: Vec<(Range<usize>, Option<&'static str>)>,
    folds: Folds,
    is_small: bool,
}

/// Neighbouring parts that cover the whole text, with the names of their styles.
pub fn runs(text: &str, dialect: Dialect) -> Vec<(Range<usize>, Option<&'static str>)> {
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
    tokenize(text, dialect).into_iter().map(style).collect()
}

/// The folds in the form that the editor wants them.
pub fn fold_ranges(text: &str, engine: Engine) -> Vec<FoldRange> {
    folds(text, engine.dialect()).into_iter().map(|fold| FoldRange::new(fold.start, fold.end)).collect()
}

impl InputHighlighter for SqlHighlighter {
    fn language(&self) -> SharedString {
        "sql".into()
    }

    fn update(&mut self, _: Option<InputEdit>, text: &Rope, _: bool, _: &mut Window, _: &mut Context<EditorState>) {
        let text = text.to_string();
        self.runs = runs(&text, self.engine.get().dialect());
        self.is_small = text.len() <= SMALL;
        if self.is_small {
            self.folds.replace(fold_ranges(&text, self.engine.get()));
        }
    }

    fn styles(&self, range: &Range<usize>, theme: &dyn HighlightStyleResolver) -> Vec<(Range<usize>, HighlightStyle)> {
        let first = self.runs.partition_point(|(run, _)| run.end <= range.start);
        let visible = self.runs[first..].iter().take_while(|(run, _)| run.start < range.end);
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
