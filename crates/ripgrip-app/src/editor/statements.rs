//! Goes to a statement of the text, which is of help in a long script.

use std::ops::Range;

use gpui_kit::{App, Context, SharedString, Window};

use super::{ShowStatements, SqlEditor};
use crate::{
    language::tr,
    pick_dialog::{PickRow, one_line, pick},
};

/// One of the statements in the text.
pub struct Statement {
    /// Its start, on one line.
    pub title: SharedString,
    pub line: usize,
    pub start: usize,
}

impl SqlEditor {
    pub fn statements(&self, cx: &App) -> Vec<Statement> {
        let script = self.language.script.follow(self.state.read(cx).text(), self.language.engine.get(), cx);
        let text = script.source();
        let mut counted = (0, 1);
        let statement = |range: Range<usize>| {
            counted.1 += text[counted.0..range.start].matches('\n').count();
            counted.0 = range.start;
            Statement { title: one_line(&text[range.clone()]), line: counted.1, start: range.start }
        };
        script.statements().map(statement).collect()
    }

    pub(super) fn show_statements(&mut self, _: &ShowStatements, window: &mut Window, cx: &mut Context<Self>) {
        let (all, caret) = (self.statements(cx), self.caret(cx));
        let current = all.partition_point(|statement| statement.start <= caret).saturating_sub(1);
        let starts: Vec<usize> = all.iter().map(|statement| statement.start).collect();
        let rows = all.into_iter().map(|s| PickRow { title: s.title, note: s.line.to_string().into() }).collect();
        let editor = cx.weak_entity();
        let (title, hint) = (tr!("Go to Statement"), tr!("Words of the statement"));
        pick(title, hint, rows, current, window, cx, move |index, _, cx| {
            let _ = editor.update(cx, |editor, cx| editor.jump(starts[index], cx));
        });
    }
}
