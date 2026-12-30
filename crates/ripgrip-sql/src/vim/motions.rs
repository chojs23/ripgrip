//! Where the caret goes, and what an operator takes on the way there.

use super::{
    objects::{object, other_bracket},
    text::{
        Class, backward, class, next_paragraph, next_word, previous_end, previous_paragraph, previous_word, run_end,
        run_start, start_of, word_end,
    },
    *,
};

/// What an operator takes between two places.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reach {
    /// Not the last letter.
    Before,
    Through,
    Lines,
}

#[derive(Debug, Clone, Copy)]
pub struct Motion {
    pub to: usize,
    pub reach: Reach,
    /// Where the next lines should be entered.
    pub column: Option<usize>,
}

impl Motion {
    pub fn new(to: usize, reach: Reach) -> Self {
        Self { to, reach, column: None }
    }
}

/// The letter that `;` looks for again.
#[derive(Debug, Clone, Copy)]
pub struct Find {
    pub letter: char,
    pub forward: bool,
    pub till: bool,
}

impl Find {
    /// `again` does not stay before the letter that was found the last time.
    fn place(self, text: &str, from: usize, count: usize, again: bool) -> Option<usize> {
        let skips = again && self.till && count == 1;
        if self.forward {
            let start = after(text, if skips { after(text, from) } else { from });
            let line = text.get(start..line_end(text, from))?;
            let found = start + line.match_indices(self.letter).nth(count - 1)?.0;
            return Some(if self.till { before(text, found) } else { found });
        }
        let line = line_start(text, from);
        let end = if skips && from > line { before(text, from) } else { from };
        let found = line + text[line..end].rmatch_indices(self.letter).nth(count - 1)?.0;
        Some(if self.till { after(text, found) } else { found })
    }
}

impl Work<'_> {
    /// The folds belong to the text before the first change.
    fn folds(&self) -> &[[usize; 2]] {
        if matches!(self.text, Cow::Borrowed(_)) { self.view.folds } else { &[] }
    }

    fn fold(&self, line: usize) -> [usize; 2] {
        let folds = self.folds().iter().filter(|[first, last]| (*first..=*last).contains(&line));
        folds.fold([line, line], |[first, last], fold| [first.min(fold[0]), last.max(fold[1])])
    }

    /// The line that is so many lines further, among those that show. Fewer, if the text ends before.
    pub fn line_from(&self, line: usize, by: isize) -> usize {
        let end = line_of(&self.text, self.text.len());
        let mut line = self.fold(line)[0];
        for _ in 0..by.unsigned_abs() {
            let [first, last] = self.fold(line);
            line = match first.checked_sub(1) {
                _ if by > 0 && last < end => last + 1,
                Some(before) if by < 0 => self.fold(before)[0],
                _ => break,
            };
        }
        line
    }

    /// Whole lines, and all of a closed fold if one of its lines is among them.
    pub fn whole_lines(&self, from: usize, to: usize) -> Range<usize> {
        let (mut start, mut end) = (line_start(&self.text, from), line_end(&self.text, to));
        if !self.folds().is_empty() {
            start = start_of(&self.text, self.fold(line_of(&self.text, from))[0]).min(start);
            end = line_end(&self.text, start_of(&self.text, self.fold(line_of(&self.text, to))[1])).max(end);
        }
        start..end
    }

    /// How many lines of the text fit into the view.
    fn page(&self) -> usize {
        let [first, last] = self.view.shown;
        let hidden: usize = (self.folds().iter())
            .filter(|[start, end]| first <= *start && *end <= last)
            .map(|[start, end]| end - start)
            .sum();
        (last + 1).saturating_sub(first + hidden).max(1)
    }
}

impl Vim {
    /// The caret goes to another line, and stays in its column.
    fn vertical(&self, by: isize, work: &Work) -> Option<Motion> {
        let (text, line) = (&*work.text, line_of(&work.text, self.head));
        let to = work.line_from(line, by);
        let column = self.column.unwrap_or_else(|| column(text, self.head));
        let to = on_letter(text, at_column(text, start_of(text, to), column));
        (line_of(text, to) != line).then_some(Motion { to, reach: Reach::Lines, column: Some(column) })
    }

    /// `None` if the key is no motion, and `Some(None)` if there is no way.
    fn motion(&mut self, key: Key, count: Option<usize>, work: &mut Work) -> Option<Option<Motion>> {
        use Reach::{Before, Lines, Through};
        let (n, at) = (count.unwrap_or(1), self.head);
        let text = &*work.text;
        let is_operated = self.pending.operator.is_some();
        let repeat = |step: &dyn Fn(usize) -> usize| {
            let to = (0..n).try_fold(at, |at, _| match step(at) {
                to if to == at => Err(at),
                to => Ok(to),
            });
            to.unwrap_or_else(|at| at)
        };
        // Behind the last paragraph, the end of the text counts as one more.
        let paragraph = |step: fn(&str, usize) -> Option<usize>, end: usize| {
            let last = (1..n).try_fold(at, |at, _| step(text, at));
            last.map_or(at, |at| step(text, at).unwrap_or(end))
        };
        let moved = |to: usize, reach| (to != at).then(|| Motion::new(to, reach));
        let used = |line: usize| Some(Motion::new(first_used(text, start_of(text, line)), Lines));
        let to_line = |by: isize| {
            let line = line_of(text, at);
            let to = work.line_from(line, by);
            if to == line && by != 0 { None } else { used(to) }
        };
        let by = n as isize;
        let motion = match key {
            Key::Letter('h') | Key::Left => moved(backward(text, at, n), Before),
            Key::Letter('l') | Key::Right => {
                let to = forward(text, at, n);
                moved(if is_operated { to } else { on_letter(text, to) }, Before)
            }
            Key::Letter(' ') if is_operated => {
                let last = (1..n).fold(at, |at, _| next_letter(text, at));
                moved(after(text, last), Before)
            }
            Key::Letter(' ') => moved(repeat(&|at| next_letter(text, at)), Before),
            Key::Backspace => moved(repeat(&|at| if at > 0 { on_letter(text, before(text, at)) } else { 0 }), Before),
            Key::Letter('j') | Key::Down => self.vertical(by, work),
            Key::Letter('k') | Key::Up => self.vertical(-by, work),
            Key::Letter('+') | Key::Enter => to_line(by),
            Key::Letter('-') => to_line(-by),
            Key::Letter('_') => to_line(by - 1),
            Key::Letter('0') | Key::Home => Some(Motion::new(line_start(text, at), Before)),
            Key::Letter('^') => Some(Motion::new(first_used(text, at), Before)),
            Key::Letter('|') => Some(Motion::new(at_column(text, line_start(text, at), n - 1), Before)),
            Key::Letter('$') | Key::End if n > 1 && line_end(text, at) == text.len() => None,
            Key::Letter('$') | Key::End => {
                let line = work.line_from(line_of(text, at), by - 1);
                let end = line_end(text, start_of(text, line).max(line_start(text, at)));
                let to = if self.mode == Mode::Normal { on_letter(text, end) } else { end };
                Some(Motion { to, reach: Through, column: Some(usize::MAX) })
            }
            Key::Letter(key @ ('w' | 'W')) => {
                let big = key == 'W';
                match self.pending.operator {
                    Some((operator, _)) => Some(operated_words(text, at, n, big, operator == Operator::Change)),
                    None => moved(on_letter(text, repeat(&|at| next_word(text, at, big))), Before),
                }
            }
            Key::Letter(key @ ('b' | 'B')) => moved(repeat(&|at| previous_word(text, at, key == 'B')), Before),
            Key::Letter(key @ ('e' | 'E')) => {
                let to = repeat(&|at| word_end(text, at, key == 'E'));
                (is_operated || to != at).then(|| Motion::new(to, Through))
            }
            Key::Letter('G') => used(count.map_or(usize::MAX, |line| line.max(1) - 1)),
            Key::Letter(key @ (';' | ',')) => work.memory.found.and_then(|find| {
                let find = Find { forward: find.forward == (key == ';'), ..find };
                let to = find.place(text, at, n, true)?;
                Some(Motion::new(to, if find.forward { Through } else { Before }))
            }),
            Key::Letter('%') => match count {
                Some(percent) => used((percent.min(100) * (line_of(text, text.len()) + 1)).div_ceil(100).max(1) - 1),
                None => other_bracket(text, at, work.view.dialect).map(|to| Motion::new(to, Through)),
            },
            Key::Letter('}') => {
                let to = paragraph(next_paragraph, text.len());
                moved(if is_operated { to } else { on_letter(text, to) }, Before)
            }
            Key::Letter('{') => moved(paragraph(previous_paragraph, 0), Before),
            Key::Letter(key @ ('H' | 'M' | 'L')) => {
                let [first, last] = work.view.shown;
                used(match key {
                    'H' => work.line_from(first, by - 1).min(last),
                    'M' => work.line_from(first, (work.page() as isize - 1) / 2),
                    _ => work.line_from(last, 1 - by).max(first),
                })
            }
            Key::Letter(key @ ('*' | '#')) => {
                let Some(word) = word_under(text, at) else { return Some(None) };
                let search = Search::word(&text[word.clone()], key == '*');
                work.memory.search = Some(search.clone());
                self.found(&search, word.start, search.forward, n, work)
            }
            Key::Letter(key @ ('n' | 'N')) => {
                let Some(search) = work.memory.search.clone() else { return Some(None) };
                let forward = search.forward == (key == 'n');
                self.found(&search, at, forward, n, work)
            }
            Key::Ctrl(_) | Key::PageUp | Key::PageDown if is_operated => None,
            Key::Ctrl(key @ ('d' | 'u')) => {
                let rows = count.unwrap_or((work.page() / 2).max(1)) as isize;
                self.scroll(if key == 'd' { rows } else { -rows }, work)
            }
            Key::Ctrl('f') | Key::PageDown => self.scroll(by * (work.page() as isize - 2).max(1), work),
            Key::Ctrl('b') | Key::PageUp => self.scroll(-by * (work.page() as isize - 2).max(1), work),
            _ => return None,
        };
        Some(motion)
    }

    fn scroll(&self, rows: isize, work: &mut Work) -> Option<Motion> {
        work.wishes.push(Wish::Scroll(rows));
        self.vertical(rows, work)
    }

    /// Keys behind a `g` that are motions.
    fn far_motion(&mut self, key: Key, count: Option<usize>, work: &Work) -> Option<Option<Motion>> {
        let (n, at, text) = (count.unwrap_or(1), self.head, &*work.text);
        Some(match key {
            Key::Letter('g') => Some(Motion::new(first_used(text, start_of(text, n - 1)), Reach::Lines)),
            Key::Letter('e' | 'E') => {
                let to = (0..n).fold(at, |at, _| previous_end(text, at, key == Key::Letter('E')));
                (to != at).then(|| Motion::new(to, Reach::Through))
            }
            Key::Letter('_') if n > 1 && line_end(text, at) == text.len() => None,
            Key::Letter('_') => {
                let start = start_of(text, work.line_from(line_of(text, at), n as isize - 1));
                let used = start + text[start..line_end(text, start)].trim_end_matches(is_blank).len();
                Some(Motion::new(if used > start { before(text, used) } else { start }, Reach::Through))
            }
            Key::Letter('j') | Key::Down => self.vertical(n as isize, work),
            Key::Letter('k') | Key::Up => self.vertical(-(n as isize), work),
            _ => return None,
        })
    }

    fn find(&mut self, find: Find, count: usize, work: &mut Work) -> Option<Motion> {
        work.memory.found = Some(find);
        let to = find.place(&work.text, self.head, count, false)?;
        Some(Motion::new(to, if find.forward { Reach::Through } else { Reach::Before }))
    }

    pub(super) fn found(
        &self,
        search: &Search,
        from: usize,
        forward: bool,
        count: usize,
        work: &mut Work,
    ) -> Option<Motion> {
        work.wishes.retain(|wish| !matches!(wish, Wish::ShowFound(_)));
        work.wishes.push(Wish::ShowFound(search.clone()));
        let place = search.place(&work.text, from, forward, count);
        if place.is_none() {
            work.wishes.push(Wish::Tell(Problem::NotFound(search.text.clone())));
        }
        place.map(|to| Motion::new(to, Reach::Before))
    }

    /// The place of a mark. Some of them set themselves.
    pub(super) fn mark(&self, name: char, text: &str) -> Option<usize> {
        let ends = self.left.map(|(_, ends)| ends);
        let place = match name {
            '<' => ends.map(|[one, other]| one.min(other)),
            '>' => ends.map(|[one, other]| one.max(other)),
            name => self.marks.get(&if name == '`' { '\'' } else { name }).copied(),
        }?;
        Some(text.floor_char_boundary(place))
    }

    /// While the user types, nobody tells the marks.
    pub(super) fn move_marks_over(&mut self, session: &Session) {
        if let Some(edit) = Edit::between(&session.before, &self.text) {
            self.move_marks(&edit);
        }
    }

    pub(super) fn move_marks(&mut self, edit: &Edit) {
        let ends = self.left.iter_mut().flat_map(|(_, ends)| ends);
        for place in self.marks.values_mut().chain(ends) {
            *place = edit.moved(*place);
        }
    }

    /// Ends a motion: the caret goes there, or the operator before it does its work.
    pub(super) fn go(&mut self, key: Key, motion: Option<Motion>, work: &mut Work) -> Next {
        let Some(motion) = motion else { return Next::Failed };
        let from = self.head;
        if let Some((operator, _)) = self.pending.operator {
            let (start, end) = (from.min(motion.to), from.max(motion.to));
            let (range, lines) = match motion.reach {
                Reach::Lines => (work.whole_lines(start, end), true),
                Reach::Through if work.text[end..].starts_with('\n') => (start..end, false),
                Reach::Through => (start..after(&work.text, end), false),
                Reach::Before => settled(&work.text, start..end),
            };
            let (range, lines) = match operator {
                Operator::Delete if !lines && leaves_nothing(&work.text, &range) => {
                    (work.whole_lines(range.start, range.end), true)
                }
                _ => (range, lines),
            };
            if range.is_empty() && !lines && !operator.takes_nothing() {
                return Next::Failed;
            }
            return self.operate(
                operator,
                vec![range],
                if lines { Shape::Lines } else { Shape::Characters },
                start,
                1,
                work,
            );
        }
        let is_jump = matches!(
            key,
            Key::Letter('G' | 'g' | '%' | '{' | '}' | '*' | '#' | 'n' | 'N' | '/' | 'H' | 'M' | 'L' | '\'')
        );
        if is_jump {
            self.marks.insert('\'', from);
        }
        self.others.clear();
        self.head = motion.to;
        self.column = motion.column;
        if self.mode == Mode::Normal {
            self.head = on_letter(&work.text, self.head);
            self.anchor = self.head;
        } else if self.column != Some(usize::MAX) {
            self.head = on_letter(&work.text, self.head);
        }
        Next::Done
    }

    /// A key at the start of a command, or behind an operator.
    pub(super) fn plain(&mut self, key: Key, work: &mut Work) -> Next {
        if let Key::Letter(digit @ '0'..='9') = key
            && (digit != '0' || self.pending.count.is_some())
        {
            let count = self.pending.count.unwrap_or(0) * 10 + digit as usize - '0' as usize;
            self.pending.count = Some(count.min(LARGEST_COUNT));
            return Next::Apart;
        }
        let is_operated = self.pending.operator.is_some();
        let is_visual = matches!(self.mode, Mode::Visual(_));
        let prefix = match key {
            Key::Letter('g') => Some(Prefix::G),
            Key::Letter(key @ ('f' | 'F' | 't' | 'T')) => {
                Some(Prefix::Find { forward: key.is_ascii_lowercase(), till: matches!(key, 't' | 'T') })
            }
            Key::Letter(key @ ('\'' | '`')) => Some(Prefix::Jump { lines: key == '\'' }),
            Key::Letter(key @ ('i' | 'a')) if is_operated || is_visual => Some(Prefix::Object { around: key == 'a' }),
            Key::Letter(key @ ('/' | '?')) => {
                work.wishes.push(Wish::Ask(Prompt::Search { forward: key == '/' }, String::new()));
                Some(Prefix::Line)
            }
            _ if is_operated => None,
            Key::Letter('"') => {
                self.pending.prefix = Some(Prefix::Register);
                return Next::Apart;
            }
            Key::Letter('z') => Some(Prefix::Z),
            Key::Letter('Z') => Some(Prefix::BigZ),
            Key::Letter('r') => Some(Prefix::Replace),
            Key::Letter('m') => Some(Prefix::Mark),
            Key::Letter('@') => Some(Prefix::Play),
            Key::Letter('q') if work.depth == 0 => match self.recording.take() {
                Some((name, mut steps)) => {
                    // The key that has ended it is not a part of it.
                    steps.pop();
                    work.memory.macros.insert(name, steps);
                    return Next::Done;
                }
                None => Some(Prefix::Record),
            },
            _ => None,
        };
        if prefix.is_some() {
            self.pending.prefix = prefix;
            return Next::More;
        }
        if let Some((operator, count)) = self.pending.operator
            && operator.is_same_key(key)
        {
            let n = both(count, self.pending.count).unwrap_or(1);
            if n > 1 && line_end(&work.text, self.head) == work.text.len() {
                return Next::Failed;
            }
            let last = start_of(&work.text, work.line_from(line_of(&work.text, self.head), n as isize - 1));
            let range = work.whole_lines(self.head, last.max(self.head));
            let caret = match operator {
                Operator::Yank => self.head,
                _ if n > 1 => self.head,
                _ => self.head.min(first_used(&work.text, self.head)),
            };
            return self.operate(operator, vec![range], Shape::Lines, caret, 1, work);
        }
        let count = both(self.pending.operator.and_then(|(_, count)| count), self.pending.count);
        if let Some(motion) = self.motion(key, count, work) {
            return self.go(key, motion, work);
        }
        match self.mode {
            _ if is_operated => Next::Failed,
            Mode::Visual(shape) => self.visual(key, shape, work),
            _ => self.normal(key, work),
        }
    }

    /// The key behind a prefix.
    pub(super) fn prefixed(&mut self, prefix: Prefix, key: Key, work: &mut Work) -> Next {
        let count = both(self.pending.operator.and_then(|(_, count)| count), self.pending.count);
        let letter = match key {
            Key::Letter(letter) => letter,
            Key::Tab => '\t',
            Key::Enter => '\n',
            Key::Escape => return Next::Failed,
            _ => '\0',
        };
        match prefix {
            Prefix::G => match self.far_motion(key, count, work) {
                Some(motion) => self.go(key, motion, work),
                None => self.far(letter, work),
            },
            Prefix::Find { forward, till } => {
                let motion = self.find(Find { letter, forward, till }, count.unwrap_or(1), work);
                self.go(key, motion, work)
            }
            Prefix::Jump { lines } => {
                let Some(place) = self.mark(letter, &work.text) else { return Next::Failed };
                let motion = match lines {
                    true => Motion::new(first_used(&work.text, place), Reach::Lines),
                    false => Motion::new(place, Reach::Before),
                };
                self.go(Key::Letter('\''), Some(motion), work)
            }
            Prefix::Object { around } => self.object(letter, around, count.unwrap_or(1), work),
            Prefix::Register => {
                self.pending.register = Some(letter);
                Next::Apart
            }
            Prefix::Mark => {
                self.marks.insert(if letter == '`' { '\'' } else { letter }, self.head);
                done(letter.is_ascii_alphabetic() || matches!(letter, '\'' | '`'))
            }
            Prefix::Record => {
                if letter.is_ascii_alphanumeric() {
                    self.recording = Some((letter.to_ascii_lowercase(), Vec::new()));
                }
                done(letter.is_ascii_alphanumeric())
            }
            Prefix::Play => done(self.play(letter, count.unwrap_or(1), work)),
            Prefix::Replace => self.replace_letters(letter, count.unwrap_or(1), work),
            Prefix::Z => self.view_key(letter, work),
            Prefix::BigZ => {
                work.wishes.push(match letter {
                    'Z' => Wish::SaveAndClose,
                    'Q' => Wish::Close,
                    _ => return Next::Failed,
                });
                Next::Done
            }
            Prefix::Line => Next::Failed,
        }
    }

    fn object(&mut self, name: char, around: bool, count: usize, work: &mut Work) -> Next {
        let (text, dialect) = (&*work.text, work.view.dialect);
        let find = |count| object(text, self.head, name, around, count, dialect);
        let Some(mut found) = find(count) else { return Next::Failed };
        if let Some((operator, _)) = self.pending.operator {
            if !found.lines {
                (found.range, found.lines) = settled(text, found.range);
            }
            let start = found.range.start;
            if found.lines {
                found.range = work.whole_lines(start, found.range.end);
            }
            if found.range.is_empty() && !found.lines && !operator.takes_nothing() {
                return Next::Failed;
            }
            let shape = if found.lines { Shape::Lines } else { Shape::Characters };
            return self.operate(operator, vec![found.range], shape, start, 1, work);
        }
        // A word or a paragraph more.
        if self.head > self.anchor && matches!(name, 'w' | 'W' | 'p') {
            let next = after(text, if name == 'p' { line_end(text, self.head) } else { self.head });
            let Some(more) = object(text, next, name, around, count, dialect) else { return Next::Failed };
            self.head = before(text, more.range.end).max(self.head);
            self.mode = if more.lines { Mode::Visual(Shape::Lines) } else { self.mode };
            return Next::Done;
        }
        // The same brackets again mean those around them.
        let selected = self.head.min(self.anchor)..after(text, self.head.max(self.anchor));
        if self.head != self.anchor
            && found.range.start >= selected.start
            && found.range.end <= selected.end
            && let Some(outer) = find(count + 1)
        {
            found = outer;
        }
        if found.range.is_empty() {
            return Next::Failed;
        }
        self.mode = Mode::Visual(if found.lines { Shape::Lines } else { Shape::Characters });
        (self.anchor, self.head) = (found.range.start, before(text, found.range.end));
        (self.column, self.others) = (None, Vec::new());
        Next::Done
    }
}

/// The next letter, also in the next line.
fn next_letter(text: &str, at: usize) -> usize {
    let next = after(text, at);
    match on_letter(text, next) {
        to if to == at && next < text.len() => next + 1,
        to => to,
    }
}

/// An operator does not go into the next line for the last word of a line. And to change a word leaves the blanks
/// behind it.
fn operated_words(text: &str, at: usize, count: usize, big: bool, changes: bool) -> Motion {
    let is_blank_here = text[at..].starts_with(char::is_whitespace);
    if changes && !is_blank_here && at < text.len() {
        let end = before(text, run_end(text, at, big));
        let to = (1..count).fold(end, |at, _| word_end(text, at, big));
        return Motion::new(to, Reach::Through);
    }
    let last = (1..count).fold(at, |at, _| next_word(text, at, big));
    let to = next_word(text, last, big);
    let end = line_end(text, last);
    Motion::new(if to > end { end.max(at) } else { to }, Reach::Before)
}

/// The word at the caret, or the next one in the line. Without one, the signs there.
fn word_under(text: &str, at: usize) -> Option<Range<usize>> {
    let line = &text[at..line_end(text, at)];
    let is_word = |letter: char| class(letter, false) == Class::Word;
    let start = at + line.find(is_word).or_else(|| line.find(|letter: char| !letter.is_whitespace()))?;
    Some(run_start(text, start, false)..run_end(text, start, false))
}

/// What a deletion leaves of its lines are only blanks, so it takes the lines.
fn leaves_nothing(text: &str, range: &Range<usize>) -> bool {
    let rest = &text[range.end..line_end(text, range.end)];
    text[range.clone()].contains('\n') && range.start <= first_used(text, range.start) && rest.trim().is_empty()
}

/// An operator that would end at the start of a line leaves this line alone. If it also starts before all letters of
/// its first line, it is about whole lines.
fn settled(text: &str, range: Range<usize>) -> (Range<usize>, bool) {
    let Range { start, end } = range;
    if end <= start || end != line_start(text, end) {
        return (start..end, false);
    }
    let end = end - 1;
    (start..end.max(start), start <= first_used(text, start) && end >= start)
}
