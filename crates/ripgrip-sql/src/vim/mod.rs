//! The keys of Vim: which text, caret and mode follow from a key.
//!
//! This knows nothing about the editor that shows the text. What it cannot do itself, such as saving, it asks for with
//! a [`Wish`]. While the user types in the insert mode, the editor changes the text alone, and what was typed is read
//! from the text afterwards.

mod changes;
mod line;
mod motions;
mod objects;
mod registers;
mod text;

use std::{borrow::Cow, collections::HashMap, ops::Range};

pub use self::line::Search;
use self::{
    changes::Operator,
    line::Substitution,
    motions::Find,
    registers::{Register, Registers},
    text::{
        after, at_column, before, column, first_used, forward, is_blank, letters, line_end, line_of, line_start,
        on_letter,
    },
};
use crate::{Dialect, Edit};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Letter(char),
    Ctrl(char),
    Escape,
    Enter,
    Tab,
    Backspace,
    Delete,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    Characters,
    Lines,
    Block,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    #[default]
    Normal,
    Insert,
    Replace,
    Visual(Shape),
}

impl Mode {
    /// The editor takes the letters, and not Vim.
    pub fn is_typing(self) -> bool {
        matches!(self, Mode::Insert | Mode::Replace)
    }
}

/// What is selected, and whether the caret is at its start.
pub type Selection = (Range<usize>, bool);

/// What some keys need to know about the editor.
pub struct View<'a> {
    pub dialect: Dialect,
    pub read_only: bool,
    /// The first and the last line in sight. Lines count from zero.
    pub shown: [usize; 2],
    /// The first and the last line of each fold that is closed. Only the first one shows.
    pub folds: &'a [[usize; 2]],
    pub clipboard: &'a dyn Fn() -> Option<String>,
    pub format: &'a dyn Fn(&str, Range<usize>) -> Option<Edit>,
}

/// What the editor has to do besides the change of the text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Wish {
    Undo(usize),
    Redo(usize),
    Copy(String),
    /// Asks for a line, which goes to [`Vim::line`]. The text is in it already.
    Ask(Prompt, String),
    ShowFound(Search),
    HideFound,
    Save,
    Close,
    SaveAndClose,
    /// By so many lines that show, down if it is positive.
    Scroll(isize),
    Fold,
    Unfold,
    FoldAll,
    UnfoldAll,
    GoToDefinition,
    Tell(Problem),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Prompt {
    Command,
    Search { forward: bool },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    NotFound(String),
    UnknownCommand(String),
    BadPattern(String),
}

/// What a key has done.
#[derive(Debug, Clone, Default)]
pub struct Outcome {
    pub edit: Option<Edit>,
    /// What is selected after the edit. The first one has the caret of the editor.
    pub selections: Vec<Selection>,
    pub wishes: Vec<Wish>,
}

/// What all editors share, so that a text goes from one to the other.
#[derive(Debug, Default)]
pub struct Memory {
    registers: Registers,
    found: Option<Find>,
    search: Option<Search>,
    substitution: Option<Substitution>,
    changed: Option<Change>,
    macros: HashMap<char, Vec<Step>>,
    played: Option<char>,
}

/// One thing that the user did. A macro is a list of these.
#[derive(Debug, Clone)]
enum Step {
    Key(Key),
    Line(Prompt, String),
    Typed(Typed),
}

/// What the insert mode has made out of the text at the caret.
#[derive(Debug, Clone, Default)]
struct Typed {
    /// How many letters went away before and behind the caret.
    erased: [usize; 2],
    text: String,
}

/// A change that `.` can do again.
#[derive(Debug, Clone, Default)]
struct Change {
    /// What was selected for it.
    region: Option<Region>,
    register: Option<char>,
    count: Option<usize>,
    steps: Vec<Step>,
    typed: Option<Typed>,
}

/// The size of a selection, for another place.
#[derive(Debug, Clone, Copy)]
struct Region {
    shape: Shape,
    /// How far the last line is from the first one.
    lines: usize,
    /// Where it ends in the last line, or how wide it is if there is only this line.
    columns: usize,
    to_end: bool,
}

/// A time in the insert mode.
#[derive(Debug)]
struct Session {
    /// The text and the first caret when it began.
    before: String,
    at: usize,
    carets: usize,
    count: usize,
    /// The start of each line, if the count is about new lines.
    opened: Option<String>,
    /// Where the caret goes at the end, if not to the last letter.
    back: Option<usize>,
    change: Change,
}

/// The keys of a command that is not complete.
#[derive(Debug, Default)]
struct Pending {
    register: Option<char>,
    count: Option<usize>,
    /// With the count before it.
    operator: Option<(Operator, Option<usize>)>,
    prefix: Option<Prefix>,
    /// All of them but the counts and the register.
    steps: Vec<Step>,
    region: Option<Region>,
}

/// Keys that say nothing without the next one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Prefix {
    G,
    Z,
    BigZ,
    Register,
    Find {
        forward: bool,
        till: bool,
    },
    Replace,
    Mark,
    Jump {
        lines: bool,
    },
    Object {
        around: bool,
    },
    Record,
    Play,
    /// The user is writing a line.
    Line,
}

/// What a key was for the command that it belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Next {
    More,
    /// The same for a count or a register, which are not among the keys that `.` repeats.
    Apart,
    Done,
    Failed,
}

fn done(is_done: bool) -> Next {
    if is_done { Next::Done } else { Next::Failed }
}

/// Counts before and behind an operator belong together.
fn both(one: Option<usize>, other: Option<usize>) -> Option<usize> {
    match (one, other) {
        (Some(one), Some(other)) => Some((one * other).min(LARGEST_COUNT)),
        (one, other) => one.or(other),
    }
}

/// More than anybody needs, and it keeps a key that was held down from filling the memory.
const LARGEST_COUNT: usize = 99_999;
const LARGEST_TEXT: usize = 32 << 20;
const DEEPEST_MACRO: usize = 50;
const LONGEST_MACRO: usize = 200_000;

/// What a key works on.
struct Work<'a> {
    text: Cow<'a, str>,
    view: &'a View<'a>,
    memory: &'a mut Memory,
    wishes: Vec<Wish>,
    /// How many macros run inside of each other.
    depth: usize,
    /// How many steps the macros have made.
    steps: usize,
    /// `.` is not a change of its own.
    repeats: bool,
}

/// The state of one editor.
#[derive(Debug, Default)]
pub struct Vim {
    mode: Mode,
    /// The letter with the caret, and the one where the selection began. Both are a part of it.
    head: usize,
    anchor: usize,
    /// Other carets and selections. The user has made them with the mouse, or typing goes to all of them.
    others: Vec<Selection>,
    /// Where `j` and `k` want to be in a line that is long enough. The largest number is the end.
    column: Option<usize>,
    pending: Pending,
    marks: HashMap<char, usize>,
    left: Option<(Shape, [usize; 2])>,
    session: Option<Session>,
    recording: Option<(char, Vec<Step>)>,
    has_changed: bool,
    /// The text and the selections at the end of the last key.
    text: String,
    selections: Vec<Selection>,
}

impl Vim {
    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// The letter that the caret is on.
    pub fn caret(&self) -> usize {
        self.head
    }

    /// The name of the macro that takes all keys.
    pub fn recording(&self) -> Option<char> {
        self.recording.as_ref().map(|(name, _)| *name)
    }

    /// Takes over what others have done to the text and the selections.
    pub fn follow(&mut self, text: &str, selections: &[Selection]) {
        let is_same_text = self.text == text;
        if is_same_text && self.selections == selections {
            return;
        }
        if self.mode.is_typing() {
            let moves = is_same_text && !self.steps_over_end(selections);
            self.text.clear();
            self.text.push_str(text);
            self.take(selections);
            if moves {
                self.begin_again();
            }
            return;
        }
        if !is_same_text {
            if let Some(edit) = Edit::between(&self.text, text) {
                self.move_marks(&edit);
            }
            self.text.clear();
            self.text.push_str(text);
        }
        self.pending = Pending::default();
        self.column = None;
        self.take(selections);
        let Some((range, is_reversed)) = selections.first() else { return };
        if range.is_empty() {
            self.mode = Mode::Normal;
            self.head = on_letter(text, range.start);
            self.anchor = self.head;
        } else {
            self.mode = Mode::Visual(Shape::Characters);
            let last = before(text, range.end);
            [self.anchor, self.head] = if *is_reversed { [last, range.start] } else { [range.start, last] };
        }
    }

    /// The editor shows this now, which can differ a bit from what it was asked for.
    pub fn settle(&mut self, selections: &[Selection]) {
        self.selections = selections.to_vec();
    }

    fn take(&mut self, selections: &[Selection]) {
        self.selections = selections.to_vec();
        if let Some(((range, is_reversed), others)) = selections.split_first() {
            self.head = if *is_reversed { range.start } else { range.end };
            self.others = others.to_vec();
        }
    }

    /// The editor has written the second bracket or quote itself, and the user has typed it as well.
    fn steps_over_end(&self, selections: &[Selection]) -> bool {
        let ends = [')', ']', '}', '\'', '"', '`'];
        let [(range, _)] = selections else { return false };
        range.is_empty() && range.start == self.head + 1 && self.text[self.head..].starts_with(ends)
    }

    /// The editor wants the user to type here.
    pub fn start_typing(&mut self, text: &str, selections: &[Selection]) {
        self.follow(text, selections);
        self.take(selections);
        self.mode = Mode::Insert;
        self.pending = Pending::default();
        self.begin_again();
    }

    /// `.` only repeats what was typed since the caret was moved.
    fn begin_again(&mut self) {
        if let Some(session) = self.session.take() {
            self.move_marks_over(&session);
        }
        let steps = vec![Step::Key(Key::Letter('i'))];
        let (before, at, carets) = (self.text.clone(), self.head, 1 + self.others.len());
        let change = Change { steps, ..Change::default() };
        self.session = Some(Session { before, at, carets, count: 1, opened: None, back: None, change });
    }

    /// Goes back to the normal mode without a change.
    pub fn stop(&mut self) {
        self.mode = Mode::Normal;
        self.pending = Pending::default();
        self.session = None;
        self.recording = None;
        self.others.clear();
    }

    /// `None` if the key is not for Vim. In the insert mode that is all but Escape.
    pub fn press(
        &mut self,
        key: Key,
        text: &str,
        selections: &[Selection],
        view: &View,
        memory: &mut Memory,
    ) -> Option<Outcome> {
        self.follow(text, selections);
        let takes = match key {
            Key::Escape => self.mode != Mode::Normal || self.is_waiting() || !self.others.is_empty(),
            _ if self.mode.is_typing() => false,
            Key::Ctrl(letter) => "bdfruv".contains(letter),
            _ => true,
        };
        takes.then(|| self.run(Step::Key(key), text, view, memory))
    }

    /// The user has written the line that [`Wish::Ask`] was about.
    pub fn line(
        &mut self,
        (prompt, line): (Prompt, &str),
        text: &str,
        selections: &[Selection],
        view: &View,
        memory: &mut Memory,
    ) -> Outcome {
        self.follow(text, selections);
        self.run(Step::Line(prompt, line.to_owned()), text, view, memory)
    }

    /// The user does not want to write a line any more.
    pub fn cancel(&mut self) {
        self.pending = Pending::default();
    }

    /// The next key names a letter, whatever it means otherwise.
    pub fn wants_letter(&self) -> bool {
        matches!(self.pending.prefix, Some(Prefix::Find { .. } | Prefix::Replace))
    }

    /// The first keys of a command are there.
    pub fn is_waiting(&self) -> bool {
        let Pending { register, count, operator, prefix, .. } = &self.pending;
        register.is_some() || count.is_some() || operator.is_some() || prefix.is_some()
    }

    fn run(&mut self, step: Step, text: &str, view: &View, memory: &mut Memory) -> Outcome {
        let wishes = Vec::new();
        let mut work = Work { text: text.into(), view, memory, wishes, depth: 0, steps: 0, repeats: false };
        self.step(step, &mut work);
        let Work { text: changed, wishes, .. } = work;
        let edit = match changed {
            Cow::Borrowed(_) => None,
            Cow::Owned(changed) => {
                let edit = Edit::between(text, &changed);
                self.text = changed;
                edit
            }
        };
        self.selections = self.selected();
        Outcome { edit, selections: self.selections.clone(), wishes }
    }

    /// What the editor has to select.
    fn selected(&self) -> Vec<Selection> {
        let text = &self.text;
        let is_reversed = self.head < self.anchor;
        let (start, end) = (self.head.min(self.anchor), self.head.max(self.anchor));
        let first = match self.mode {
            Mode::Visual(Shape::Characters) => (start..after(text, end), is_reversed),
            Mode::Visual(Shape::Lines) => (line_start(text, start)..line_end(text, end), is_reversed),
            Mode::Visual(Shape::Block) => {
                let mut parts = self.block(text);
                // The caret is in the first or in the last line.
                if !is_reversed {
                    parts.reverse();
                }
                let is_left = column(text, self.head) < column(text, self.anchor);
                return parts.into_iter().map(|part| (part, is_left)).collect();
            }
            _ => (self.head..self.head, false),
        };
        std::iter::once(first).chain(self.others.iter().cloned()).collect()
    }

    /// The parts of the lines in a block. Those that are too short have none.
    fn block(&self, text: &str) -> Vec<Range<usize>> {
        let (first, last) = (self.head.min(self.anchor), self.head.max(self.anchor));
        let columns = [column(text, self.head), column(text, self.anchor)];
        let (left, right) = (columns[0].min(columns[1]), columns[0].max(columns[1]));
        let to_end = self.column == Some(usize::MAX);
        let mut parts = Vec::new();
        let mut start = line_start(text, first);
        loop {
            let (from, end) = (at_column(text, start, left), line_end(text, start));
            if from < end || to_end {
                // A wide letter at the edge is a part of it.
                let last = at_column(text, start, right);
                parts.push(from..if to_end { end } else { forward(text, last, 1) });
            }
            if end >= last || end == text.len() {
                break;
            }
            start = end + 1;
        }
        if parts.is_empty() {
            parts.push(first..first);
        }
        parts
    }

    fn step(&mut self, step: Step, work: &mut Work) -> bool {
        if work.depth == 0
            && !work.repeats
            && let Some((_, steps)) = &mut self.recording
        {
            steps.push(step.clone());
        }
        if self.mode.is_typing() {
            match step {
                Step::Key(Key::Escape) => self.leave(work),
                Step::Typed(typed) => self.write(&typed, work),
                _ => {}
            }
            return true;
        }
        let next = match &step {
            Step::Key(key) => match self.pending.prefix.take() {
                // The user has left the line without an end.
                None | Some(Prefix::Line) => self.plain(*key, work),
                Some(prefix) => self.prefixed(prefix, *key, work),
            },
            Step::Line(prompt, line) => {
                work.wishes.retain(|wish| !matches!(wish, Wish::Ask(..)));
                self.answer(*prompt, line, work)
            }
            Step::Typed(_) => Next::Failed,
        };
        if next != Next::Apart {
            self.pending.steps.push(step);
        }
        if matches!(next, Next::Done | Next::Failed) {
            let Pending { register, count, operator, steps, region, .. } = std::mem::take(&mut self.pending);
            if std::mem::take(&mut self.has_changed) && !work.repeats {
                let count = both(count, operator.and_then(|(_, count)| count));
                let change = Change { region, register, count, steps, typed: None };
                match &mut self.session {
                    Some(session) => session.change = change,
                    None => work.memory.changed = Some(change),
                }
            }
        }
        next != Next::Failed
    }
}
