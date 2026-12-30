//! What changes the text: operators, the insert mode, and what brings back earlier text or keys.

use super::{
    registers::is_clipboard,
    text::{backward, start_of, width},
    *,
};
use crate::toggle_comment;

/// As much as Tab adds in the editor.
const INDENT: &str = "  ";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operator {
    Delete,
    Change,
    Yank,
    Indent,
    Outdent,
    Format,
    Lower,
    Upper,
    Swap,
    Comment,
}

impl Operator {
    fn of(key: char) -> Option<Self> {
        Some(match key {
            'd' => Operator::Delete,
            'c' => Operator::Change,
            'y' => Operator::Yank,
            '>' => Operator::Indent,
            '<' => Operator::Outdent,
            '=' => Operator::Format,
            _ => return None,
        })
    }

    /// Those that come behind a `g`.
    fn of_far(key: char) -> Option<Self> {
        Some(match key {
            'u' => Operator::Lower,
            'U' => Operator::Upper,
            '~' => Operator::Swap,
            'c' => Operator::Comment,
            _ => return None,
        })
    }

    /// To change nothing is to type there, and some are about the whole line anyway.
    pub fn takes_nothing(self) -> bool {
        use Operator::{Change, Comment, Format, Indent, Outdent};
        matches!(self, Change | Comment | Format | Indent | Outdent)
    }

    /// The key a second time stands for the whole line.
    pub fn is_same_key(self, key: Key) -> bool {
        matches!(key, Key::Letter(key) if [Operator::of(key), Operator::of_far(key)].contains(&Some(self)))
    }
}

fn swapped(text: &str) -> String {
    let swap = |letter: char| -> String {
        if letter.is_lowercase() { letter.to_uppercase().collect() } else { letter.to_lowercase().collect() }
    };
    text.chars().map(swap).collect()
}

fn indentation(text: &str, at: usize) -> String {
    text[line_start(text, at)..first_used(text, at)].to_owned()
}

impl Vim {
    pub(super) fn replace(&mut self, range: Range<usize>, with: &str, work: &mut Work) {
        let edit = Edit { range: range.clone(), text: with.to_owned() };
        self.move_marks(&edit);
        self.marks.insert('.', range.start);
        work.text.to_mut().replace_range(range, with);
        self.has_changed = true;
    }

    /// Ends a command with the caret on a letter in the normal mode.
    pub(super) fn rest(&mut self, at: usize, work: &Work) {
        if let Mode::Visual(shape) = self.mode {
            self.left = Some((shape, [self.anchor, self.head]));
        }
        self.mode = Mode::Normal;
        self.others.clear();
        self.head = on_letter(&work.text, at.min(work.text.len()));
        self.anchor = self.head;
        self.column = None;
    }

    /// `caret` is where a command that leaves the text in its place ends. `times` is only for the indentation.
    pub(super) fn operate(
        &mut self,
        operator: Operator,
        places: Vec<Range<usize>>,
        shape: Shape,
        caret: usize,
        times: usize,
        work: &mut Work,
    ) -> Next {
        if work.view.read_only && operator != Operator::Yank {
            return Next::Failed;
        }
        let (start, end) = (places[0].start, places[places.len() - 1].end);
        match operator {
            Operator::Yank => {
                self.keep(&places, shape, false, work);
                self.rest(caret, work);
            }
            Operator::Delete | Operator::Change => {
                self.keep(&places, shape, true, work);
                if shape == Shape::Lines && operator == Operator::Delete {
                    let range = match end < work.text.len() {
                        true => start..end + 1,
                        false => start.saturating_sub(1)..end,
                    };
                    let start = range.start;
                    self.replace(range, "", work);
                    self.rest(first_used(&work.text, start), work);
                    return Next::Done;
                }
                let mut places = places;
                let opened = (shape == Shape::Lines).then(String::new);
                if opened.is_some() {
                    places[0].start = first_used(&work.text, start).min(end);
                }
                let carets = self.replace_all(&places, |_| String::new(), work);
                match operator {
                    Operator::Change => self.insert(carets, 1, opened, work),
                    _ => self.rest(start, work),
                }
            }
            Operator::Lower | Operator::Upper | Operator::Swap => {
                let change = |text: &str| match operator {
                    Operator::Lower => text.to_lowercase(),
                    Operator::Upper => text.to_uppercase(),
                    _ => swapped(text),
                };
                self.replace_all(&places, change, work);
                self.rest(caret, work);
            }
            Operator::Indent | Operator::Outdent => {
                let range = line_start(&work.text, start)..line_end(&work.text, end);
                let shift = |line: &str| match operator {
                    _ if line.trim().is_empty() => line.to_owned(),
                    Operator::Indent => INDENT.repeat(times) + line,
                    _ => (0..times).fold(line, |line, _| outdented(line)).to_owned(),
                };
                let shifted: Vec<String> = work.text[range.clone()].split('\n').map(shift).collect();
                let line = range.start;
                self.replace(range, &shifted.join("\n"), work);
                self.rest(first_used(&work.text, line), work);
            }
            Operator::Comment | Operator::Format => {
                let range = line_start(&work.text, start)..line_end(&work.text, end);
                let edit = match operator {
                    Operator::Comment => toggle_comment(&work.text, std::slice::from_ref(&range), work.view.dialect)
                        .map(|(edit, _)| edit),
                    _ => (work.view.format)(&work.text, range),
                };
                let Some(edit) = edit else { return Next::Failed };
                self.replace(edit.range, &edit.text, work);
                self.rest(first_used(&work.text, work.text.floor_char_boundary(start.min(work.text.len()))), work);
            }
        }
        Next::Done
    }

    /// Changes several places, and returns where they are afterwards.
    fn replace_all(&mut self, places: &[Range<usize>], change: impl Fn(&str) -> String, work: &mut Work) -> Vec<usize> {
        let mut starts: Vec<usize> = Vec::new();
        for place in places.iter().rev() {
            let changed = change(&work.text[place.clone()]);
            let moved = changed.len() as isize - place.len() as isize;
            starts.iter_mut().for_each(|start| *start = start.saturating_add_signed(moved));
            starts.push(place.start);
            self.replace(place.clone(), &changed, work);
        }
        starts.reverse();
        starts
    }

    /// Puts text into a register.
    fn keep(&mut self, places: &[Range<usize>], shape: Shape, deleted: bool, work: &mut Work) {
        let parts: Vec<&str> = places.iter().map(|place| &work.text[place.clone()]).collect();
        let mut text = parts.join("\n");
        if shape == Shape::Lines {
            text.push('\n');
        }
        let name = self.pending.register;
        if is_clipboard(name) {
            work.wishes.push(Wish::Copy(text.clone()));
        }
        // Parts that the user has selected with the mouse go back like a block.
        let shape = if places.len() > 1 { Shape::Block } else { shape };
        work.memory.registers.put(name, Register { text, shape }, deleted);
    }

    fn kept(&self, work: &Work) -> Option<Register> {
        let name = self.pending.register;
        if !is_clipboard(name) {
            return work.memory.registers.get(name).cloned();
        }
        // An earlier step of a macro has copied it, and the editor does not know yet.
        let copied = work.wishes.iter().rev().find_map(|wish| match wish {
            Wish::Copy(text) => Some(text.clone()),
            _ => None,
        });
        copied.or_else(work.view.clipboard).map(Register::from_clipboard)
    }

    /// Goes to the insert mode, with a caret at each of these places. The first one is that of the editor.
    fn insert(&mut self, carets: Vec<usize>, count: usize, opened: Option<String>, work: &mut Work) {
        self.rest(carets[0], work);
        self.mode = Mode::Insert;
        self.head = carets[0];
        self.others = carets[1..].iter().map(|caret| (*caret..*caret, false)).collect();
        self.has_changed = true;
        self.session = Some(Session {
            before: work.text.to_string(),
            at: carets[0],
            carets: carets.len(),
            count,
            opened,
            back: None,
            change: Change::default(),
        });
    }

    /// Ends the insert mode.
    pub(super) fn leave(&mut self, work: &mut Work) {
        let Some(session) = self.session.take() else { return self.rest(self.head, work) };
        let typed = session.typed(&work.text, self.head, self.mode == Mode::Replace);
        let is_by_hand = work.depth == 0 && !work.repeats;
        if is_by_hand {
            self.move_marks_over(&session);
        }
        if is_by_hand && let Some((_, steps)) = &mut self.recording {
            // The last key is the one that ends it.
            let escape = steps.pop();
            steps.push(Step::Typed(typed.clone()));
            steps.extend(escape);
        }
        let mut caret = self.head;
        let again = session.opened.clone().unwrap_or_default() + &typed.text;
        let fits = again.len().saturating_mul(session.count) < LARGEST_TEXT;
        let is_empty = session.opened.is_some() && typed.text.is_empty();
        let line = line_start(&work.text, caret)..line_end(&work.text, caret);
        // Nobody wants the blanks of a line that has nothing else.
        if is_empty && work.text[line.clone()].trim().is_empty() {
            caret = line.start;
            self.replace(line, "", work);
        }
        if session.count > 1 && session.carets == 1 && self.mode == Mode::Insert && fits {
            let again = if is_empty { "\n".to_owned() } else { again }.repeat(session.count - 1);
            self.replace(caret..caret, &again, work);
            caret += again.len();
        }
        if !work.repeats {
            work.memory.changed = Some(Change { typed: Some(typed), ..session.change });
        }
        self.has_changed = false;
        self.rest(session.back.unwrap_or_else(|| backward(&work.text, caret, 1)), work);
    }

    /// Types what the user has typed before.
    pub(super) fn write(&mut self, typed: &Typed, work: &mut Work) {
        let mut carets: Vec<usize> =
            std::iter::once(self.head).chain(self.others.iter().map(|(at, _)| at.end)).collect();
        carets.sort_unstable();
        let mut places = Vec::new();
        for caret in carets {
            let place = if self.mode == Mode::Replace {
                caret..forward(&work.text, caret, letters(&typed.text))
            } else {
                backward(&work.text, caret, typed.erased[0])..forward(&work.text, caret, typed.erased[1])
            };
            places.push(place);
        }
        let first = self.replace_all(&places, |_| typed.text.clone(), work);
        self.head = first[0] + typed.text.len();
        self.others.clear();
    }

    /// While the user types over the text, the editor only inserts. This takes away as many of the old letters, and
    /// brings them back when the user deletes the new ones.
    pub fn overwrite(&mut self, text: &str, caret: usize) -> Option<Edit> {
        let session = self.session.as_mut().filter(|_| self.mode == Mode::Replace)?;
        session.at = session.at.min(caret);
        let typed = text.get(session.at..caret)?;
        let rest = &session.before[session.at..];
        // A line break does not stand for a letter, and neither does the indentation behind it.
        let count = typed
            .split('\n')
            .enumerate()
            .map(|(line, typed)| letters(if line == 0 { typed } else { typed.trim_start_matches(is_blank) }));
        let left = &rest[forward(rest, 0, count.sum())..];
        let wanted = [&session.before[..session.at], typed, left].concat();
        let edit = Edit::between(text, &wanted);
        self.text = wanted;
        edit
    }

    pub(super) fn normal(&mut self, key: Key, work: &mut Work) -> Next {
        let (at, count, n) = (self.head, self.pending.count, self.pending.count.unwrap_or(1));
        let Key::Letter(letter) = key else {
            return match key {
                Key::Delete => self.short('d', 'l', work),
                Key::Ctrl('r') if work.depth == 0 => {
                    work.wishes.push(Wish::Redo(n));
                    Next::Done
                }
                Key::Ctrl('v') => self.select(Shape::Block, work),
                Key::Escape => {
                    self.others.clear();
                    Next::Done
                }
                _ => Next::Failed,
            };
        };
        if let Some(operator) = Operator::of(letter) {
            self.pending.operator = Some((operator, self.pending.count.take()));
            return Next::More;
        }
        match letter {
            'v' => return self.select(Shape::Characters, work),
            'V' => return self.select(Shape::Lines, work),
            'u' if work.depth == 0 => {
                work.wishes.push(Wish::Undo(n));
                return Next::Done;
            }
            ':' => {
                let lines = count.map_or_else(String::new, |count| format!(".,.+{}", count.max(1) - 1));
                work.wishes.push(Wish::Ask(Prompt::Command, lines));
                return Next::Done;
            }
            'Y' => return self.short('y', 'y', work),
            _ => {}
        }
        if work.view.read_only {
            return Next::Failed;
        }
        let text = &*work.text;
        let carets = || std::iter::once(at).chain(self.others.iter().map(|(range, _)| range.end));
        let places = |place: &dyn Fn(usize) -> usize| {
            let mut places: Vec<usize> = Vec::new();
            for caret in carets().map(place) {
                if !places.contains(&caret) {
                    places.push(caret);
                }
            }
            places.sort_unstable();
            places
        };
        match letter {
            'i' => self.insert(places(&|at| at), n, None, work),
            'a' => self.insert(places(&|at| forward(text, at, 1)), n, None, work),
            'I' => self.insert(places(&|at| first_used(text, at)), n, None, work),
            'A' => self.insert(places(&|at| line_end(text, at)), n, None, work),
            'o' | 'O' => {
                let indent = indentation(text, at);
                let line = work.whole_lines(at, at);
                let opened = Some(format!("\n{indent}"));
                let (place, new, caret) = match letter {
                    'o' => (line.end, format!("\n{indent}"), line.end + 1 + indent.len()),
                    _ => (line.start, format!("{indent}\n"), line.start + indent.len()),
                };
                self.replace(place..place, &new, work);
                self.insert(vec![caret], n, opened, work);
            }
            'R' => {
                self.insert(vec![at], 1, None, work);
                self.mode = Mode::Replace;
            }
            'x' => return self.short('d', 'l', work),
            'X' => return self.short('d', 'h', work),
            's' => return self.short('c', 'l', work),
            'D' => return self.short('d', '$', work),
            'C' => return self.short('c', '$', work),
            'S' => return self.short('c', 'c', work),
            'p' | 'P' => return self.put(letter == 'p', n, work),
            'J' => return self.join(at, n.max(2) - 1, true, work),
            '~' => {
                let end = forward(text, at, n);
                if end == at {
                    return Next::Failed;
                }
                let new = swapped(&text[at..end]);
                self.replace(at..end, &new, work);
                self.rest(at + new.len(), work);
            }
            '.' => return done(self.again(count, work)),
            _ => return Next::Failed,
        }
        Next::Done
    }

    /// A key that stands for an operator and a motion.
    fn short(&mut self, operator: char, motion: char, work: &mut Work) -> Next {
        // There is no letter to delete, but the user can go on typing.
        if operator == 'c' && motion != 'c' && line_start(&work.text, self.head) == line_end(&work.text, self.head) {
            self.insert(vec![self.head], 1, None, work);
            return Next::Done;
        }
        self.pending.operator = Operator::of(operator).map(|operator| (operator, self.pending.count.take()));
        self.plain(Key::Letter(motion), work)
    }

    fn select(&mut self, shape: Shape, work: &Work) -> Next {
        self.mode = Mode::Visual(shape);
        self.anchor = self.head;
        // With a count, as many letters or lines.
        if let Some(count) = self.pending.count {
            match shape {
                Shape::Lines => {
                    let line = work.line_from(line_of(&work.text, self.head), count as isize - 1);
                    self.head = start_of(&work.text, line).max(self.head);
                }
                _ => self.head = on_letter(&work.text, forward(&work.text, self.head, count - 1)),
            }
        }
        self.others.clear();
        Next::Done
    }

    /// The parts of the text that an operator is about in a visual mode.
    fn places(&self, shape: Shape, work: &Work) -> Vec<Range<usize>> {
        let (start, end) = (self.head.min(self.anchor), self.head.max(self.anchor));
        let mut places = match shape {
            Shape::Characters => std::iter::once(start..after(&work.text, end))
                .chain(self.others.iter().map(|(range, _)| range.clone()))
                .collect(),
            Shape::Lines => vec![work.whole_lines(start, end)],
            Shape::Block => self.block(&work.text),
        };
        places.sort_by_key(|place| place.start);
        places
    }

    fn region(&self, shape: Shape, text: &str) -> Region {
        let (start, end) = (self.head.min(self.anchor), self.head.max(self.anchor));
        let lines = text[start..end].matches('\n').count();
        let columns = [column(text, start), column(text, end)];
        let wide = match lines {
            0 => columns[1] - columns[0],
            _ if shape == Shape::Block => columns[0].abs_diff(columns[1]),
            _ => columns[1],
        };
        Region { shape, lines, columns: wide, to_end: self.column == Some(usize::MAX) }
    }

    /// Selects as much as before at the caret.
    fn select_region(&mut self, region: Region, work: &Work) {
        let text = &*work.text;
        self.mode = Mode::Visual(region.shape);
        self.anchor = self.head;
        let line = start_of(text, line_of(text, self.head) + region.lines).max(line_start(text, self.head));
        let from = match region.shape {
            Shape::Characters if region.lines > 0 => 0,
            _ => column(text, self.head),
        };
        let to = at_column(text, line, from + region.columns);
        self.head = if region.to_end { line_end(text, line) } else { on_letter(text, to) };
        self.column = region.to_end.then_some(usize::MAX);
    }

    pub(super) fn visual(&mut self, key: Key, shape: Shape, work: &mut Work) -> Next {
        let n = self.pending.count.unwrap_or(1);
        let letter = match key {
            Key::Letter(letter) => letter,
            Key::Delete => 'd',
            Key::Escape => {
                self.rest(self.head, work);
                return Next::Done;
            }
            Key::Ctrl('v') => return self.reshape(Shape::Block, shape, work),
            _ => return Next::Failed,
        };
        match letter {
            'v' => return self.reshape(Shape::Characters, shape, work),
            'V' => return self.reshape(Shape::Lines, shape, work),
            'o' => std::mem::swap(&mut self.head, &mut self.anchor),
            'O' => {
                let text = &*work.text;
                let [head, anchor] = [self.head, self.anchor].map(|at| (line_start(text, at), column(text, at)));
                self.head = on_letter(text, at_column(text, head.0, anchor.1));
                self.anchor = on_letter(text, at_column(text, anchor.0, head.1));
            }
            ':' => work.wishes.push(Wish::Ask(Prompt::Command, "'<,'>".to_owned())),
            _ => {}
        }
        if ":oO".contains(letter) {
            self.left = Some((shape, [self.anchor, self.head]));
            return Next::Done;
        }
        let region = self.region(shape, &work.text);
        let operator = match letter {
            'x' | 'X' => Some(Operator::Delete),
            's' => Some(Operator::Change),
            'u' => Some(Operator::Lower),
            'U' => Some(Operator::Upper),
            '~' => Some(Operator::Swap),
            letter => Operator::of(letter),
        };
        if work.view.read_only && !matches!(letter, 'y' | 'Y') {
            return Next::Failed;
        }
        self.pending.region = Some(region);
        // These are about the whole lines, whatever is selected in them.
        let whole = match letter {
            'D' | 'X' => Some(Operator::Delete),
            'C' | 'S' | 'R' => Some(Operator::Change),
            'Y' => Some(Operator::Yank),
            _ => None,
        };
        let places = self.places(shape, work);
        let start = self.head.min(self.anchor);
        let line = line_start(&work.text, start);
        if let Some(operator) = whole {
            let lines = self.places(Shape::Lines, work);
            return self.operate(operator, lines, Shape::Lines, line, 1, work);
        }
        if let Some(operator) = operator {
            let caret = match shape {
                Shape::Characters => start,
                Shape::Lines => line,
                Shape::Block => {
                    let columns = [self.head, self.anchor].map(|at| column(&work.text, at));
                    at_column(&work.text, line, columns[0].min(columns[1]))
                }
            };
            return self.operate(operator, places, shape, caret, n, work);
        }
        match letter {
            'I' | 'A' if shape != Shape::Lines => {
                let at = |place: Range<usize>| if letter == 'I' { place.start } else { place.end };
                let back = places[0].start;
                self.insert(places.into_iter().map(at).collect(), 1, None, work);
                if let Some(session) = self.session.as_mut().filter(|_| shape == Shape::Block) {
                    session.back = Some(back);
                }
            }
            'I' => self.insert(vec![first_used(&work.text, start)], 1, None, work),
            'A' => self.insert(vec![places[0].end], 1, None, work),
            'J' => {
                let lines = work.text[places[0].start..places[places.len() - 1].end].matches('\n').count();
                let next = self.join(start, lines.max(1), true, work);
                if next == Next::Failed {
                    self.rest(self.head, work);
                }
                return next;
            }
            'p' | 'P' => return self.put_over(places, shape, letter == 'p', n, work),
            _ => return Next::Failed,
        }
        Next::Done
    }

    fn reshape(&mut self, wanted: Shape, shape: Shape, work: &Work) -> Next {
        if wanted == shape {
            self.rest(self.head, work);
        } else {
            self.mode = Mode::Visual(wanted);
            self.others.clear();
        }
        Next::Done
    }

    /// The keys behind a `g` that are no motions.
    pub(super) fn far(&mut self, letter: char, work: &mut Work) -> Next {
        if let Some(operator) = Operator::of_far(letter) {
            if let Some((pending, count)) = self.pending.operator {
                // `gUgU` is the same as `gUU`.
                self.pending.count = both(count, self.pending.count);
                self.pending.operator = Some((pending, None));
                return if pending == operator { self.plain(Key::Letter(letter), work) } else { Next::Failed };
            }
            if let Mode::Visual(shape) = self.mode {
                self.pending.region = Some(self.region(shape, &work.text));
                let places = self.places(shape, work);
                let start = if shape == Shape::Lines { places[0].start } else { self.head.min(self.anchor) };
                return self.operate(operator, places, shape, start, 1, work);
            }
            self.pending.operator = Some((operator, self.pending.count.take()));
            return Next::More;
        }
        match letter {
            _ if self.pending.operator.is_some() => return Next::Failed,
            'v' => {
                let Some((shape, [anchor, head])) = self.left else { return Next::Failed };
                let limit = |at: usize| work.text.floor_char_boundary(at.min(work.text.len()));
                self.mode = Mode::Visual(shape);
                (self.anchor, self.head) = (limit(anchor), limit(head));
            }
            'J' if !work.view.read_only => {
                let lines = match self.mode {
                    Mode::Visual(_) => {
                        let (start, end) = (self.head.min(self.anchor), self.head.max(self.anchor));
                        self.head = start;
                        work.text[start..end].matches('\n').count().max(1)
                    }
                    _ => self.pending.count.unwrap_or(2).max(2) - 1,
                };
                return self.join(self.head, lines, false, work);
            }
            'd' => work.wishes.push(Wish::GoToDefinition),
            _ => return Next::Failed,
        }
        Next::Done
    }

    /// The keys behind a `z` are about the view, and not about the text.
    pub(super) fn view_key(&mut self, letter: char, work: &mut Work) -> Next {
        let line = line_of(&work.text, self.head);
        let is_closed = work.view.folds.iter().any(|[first, last]| (*first..=*last).contains(&line));
        let [first, last] = work.view.shown.map(|line| line as isize);
        let line = line as isize;
        work.wishes.push(match letter {
            't' => Wish::Scroll(line - first),
            'z' => Wish::Scroll(line - (first + last) / 2),
            'b' => Wish::Scroll(line - last),
            'a' if is_closed => Wish::Unfold,
            'a' | 'c' => Wish::Fold,
            'o' => Wish::Unfold,
            'M' => Wish::FoldAll,
            'R' => Wish::UnfoldAll,
            _ => return Next::Failed,
        });
        Next::Done
    }

    pub(super) fn replace_letters(&mut self, letter: char, count: usize, work: &mut Work) -> Next {
        if work.view.read_only || letter == '\0' {
            return Next::Failed;
        }
        if let Mode::Visual(shape) = self.mode {
            self.pending.region = Some(self.region(shape, &work.text));
            let places = self.places(shape, work);
            let start = places[0].start;
            let change = |text: &str| {
                let lines = text.split('\n').map(|line| letter.to_string().repeat(letters(line)));
                lines.collect::<Vec<_>>().join("\n")
            };
            self.replace_all(&places, change, work);
            self.rest(start, work);
            return Next::Done;
        }
        let end = forward(&work.text, self.head, count);
        if letters(&work.text[self.head..end]) < count {
            return Next::Failed;
        }
        let start = self.head;
        if letter == '\n' {
            let new = format!("\n{}", indentation(&work.text, start));
            self.replace(start..end, &new, work);
            self.rest(start + new.len(), work);
        } else {
            let new = letter.to_string().repeat(count);
            self.replace(start..end, &new, work);
            self.rest(start + new.len() - letter.len_utf8(), work);
        }
        Next::Done
    }

    fn join(&mut self, at: usize, lines: usize, spaced: bool, work: &mut Work) -> Next {
        let mut caret = None;
        for _ in 0..lines {
            let text = &*work.text;
            let end = work.whole_lines(caret.unwrap_or(at), caret.unwrap_or(at)).end;
            if end == text.len() {
                break;
            }
            let start = line_start(text, end);
            let next = if spaced { first_used(text, end + 1) } else { end + 1 };
            let is_apart = text[start..end].ends_with(is_blank) || start == end;
            let is_space = spaced && !is_apart && next < line_end(text, next) && !text[next..].starts_with(')');
            self.replace(end..next, if is_space { " " } else { "" }, work);
            caret = Some(end);
        }
        let Some(caret) = caret else { return Next::Failed };
        self.rest(caret, work);
        Next::Done
    }

    /// Puts a register behind or before the caret.
    fn put(&mut self, behind: bool, count: usize, work: &mut Work) -> Next {
        let Some(Register { text: new, shape }) = self.kept(work) else { return Next::Failed };
        if new.is_empty() || new.len().saturating_mul(count) > LARGEST_TEXT {
            return Next::Failed;
        }
        let (text, at) = (&*work.text, self.head);
        match shape {
            Shape::Lines => {
                let (line, new) = (work.whole_lines(at, at), new.repeat(count));
                let start = if behind {
                    self.replace(line.end..line.end, &format!("\n{}", new.trim_end_matches('\n')), work);
                    line.end + 1
                } else {
                    self.replace(line.start..line.start, &new, work);
                    line.start
                };
                self.rest(first_used(&work.text, start), work);
            }
            Shape::Characters => {
                let (start, new) = (if behind { forward(text, at, 1) } else { at }, new.repeat(count));
                self.replace(start..start, &new, work);
                let is_long = new.contains('\n');
                self.rest(if is_long { start } else { before(&work.text, start + new.len()) }, work);
            }
            Shape::Block => {
                let start = if behind { forward(text, at, 1) } else { at };
                self.put_block(start, &new, count, work);
                self.rest(start, work);
            }
        }
        Next::Done
    }

    /// Each line of a block goes into the same column of a line of its own.
    fn put_block(&mut self, start: usize, block: &str, count: usize, work: &mut Work) {
        let (wanted, mut line) = (column(&work.text, start), line_start(&work.text, start));
        let widest = block.split('\n').map(width).max().unwrap_or(0);
        for (index, part) in block.split('\n').enumerate() {
            if index > 0 {
                let end = line_end(&work.text, line);
                if end == work.text.len() {
                    self.replace(end..end, "\n", work);
                }
                line = end + 1;
            }
            let at = at_column(&work.text, line, wanted);
            let missing = wanted - column(&work.text, at);
            let filled = format!("{part}{}", " ".repeat(widest - width(part))).repeat(count);
            let new = " ".repeat(missing) + &filled;
            let is_last = at == line_end(&work.text, at);
            self.replace(at..at, if is_last { new.trim_end_matches(' ') } else { &new }, work);
        }
    }

    /// Puts a register in the place of what is selected. That goes into the register, if it should.
    fn put_over(
        &mut self,
        places: Vec<Range<usize>>,
        shape: Shape,
        keeps: bool,
        count: usize,
        work: &mut Work,
    ) -> Next {
        let Some(Register { text: new, shape: kind }) = self.kept(work) else { return Next::Failed };
        if new.len().saturating_mul(count * places.len()) > LARGEST_TEXT {
            return Next::Failed;
        }
        if keeps {
            self.pending.register = None;
            self.keep(&places, shape, true, work);
        }
        let new = new.repeat(count);
        let new = match (shape, kind) {
            (Shape::Lines, Shape::Lines) => new.trim_end_matches('\n').to_owned(),
            (_, Shape::Lines) => format!("\n{new}"),
            _ => new,
        };
        let start = self.replace_all(&places, |_| new.clone(), work)[0];
        let end = match kind {
            Shape::Lines => first_used(&work.text, if shape == Shape::Lines { start } else { start + 1 }),
            _ if new.contains('\n') || new.is_empty() => start,
            _ => before(&work.text, start + new.len()),
        };
        self.rest(end, work);
        Next::Done
    }

    /// Does the last change again, here.
    fn again(&mut self, count: Option<usize>, work: &mut Work) -> bool {
        let Some(mut change) = work.memory.changed.clone() else { return false };
        change.count = count.or(change.count);
        work.memory.changed = Some(change.clone());
        if let Some(region) = change.region {
            self.select_region(region, work);
        }
        self.pending = Pending { register: change.register, count: change.count, ..Pending::default() };
        let was_repeating = std::mem::replace(&mut work.repeats, true);
        let is_done = change.steps.into_iter().all(|step| self.step(step, work));
        if let Some(typed) = change.typed.filter(|_| is_done && self.mode.is_typing()) {
            self.step(Step::Typed(typed), work);
            self.step(Step::Key(Key::Escape), work);
        }
        work.repeats = was_repeating;
        self.has_changed = false;
        is_done
    }

    /// Runs a macro. It ends where one of its keys can do nothing, as otherwise it could change what it was not made for.
    pub(super) fn play(&mut self, name: char, count: usize, work: &mut Work) -> bool {
        let name = if name == '@' { work.memory.played } else { Some(name.to_ascii_lowercase()) };
        let Some((name, steps)) = name.and_then(|name| Some((name, work.memory.macros.get(&name)?.clone()))) else {
            return false;
        };
        if work.depth >= DEEPEST_MACRO {
            return false;
        }
        work.memory.played = Some(name);
        self.pending = Pending::default();
        work.depth += 1;
        let is_done = (0..count).all(|_| {
            steps.iter().all(|step| {
                work.steps += 1;
                work.steps < LONGEST_MACRO && self.step(step.clone(), work)
            })
        });
        work.depth -= 1;
        is_done
    }
}

fn outdented(line: &str) -> &str {
    line.strip_prefix('\t').unwrap_or_else(|| {
        let blanks = line.len() - line.trim_start_matches(' ').len();
        &line[blanks.min(INDENT.len())..]
    })
}

impl Session {
    /// What the user has typed, read from the text afterwards.
    fn typed(&self, text: &str, caret: usize, replaces: bool) -> Typed {
        if replaces {
            let text = text.get(self.at..caret).unwrap_or_default().to_owned();
            return Typed { text, ..Typed::default() };
        }
        // Every caret has got the same.
        if self.carets > 1 {
            let added = text.len().saturating_sub(self.before.len()) / self.carets;
            let text = text.get(self.at..self.at + added).unwrap_or_default().to_owned();
            return Typed { text, ..Typed::default() };
        }
        // The letters around the caret can be the same as the typed ones, so a change is only looked for at the caret.
        let (old, rest) = self.before.split_at(self.at);
        let mut start = old.bytes().zip(text.bytes()).take_while(|(old, new)| old == new).count();
        start = old.floor_char_boundary(start);
        let same = rest.bytes().rev().zip(text[start..].bytes().rev()).take_while(|(old, new)| old == new).count();
        let end = rest.ceil_char_boundary(rest.len() - same);
        let new_end = text.len() - (rest.len() - end);
        Typed { erased: [letters(&old[start..]), letters(&rest[..end])], text: text[start..new_end].to_owned() }
    }
}
