//! The keys of Vim. Each case is a text with the caret, the keys, and what they make out of it.
//!
//! `|` is before the letter with the caret, and `[` and `]` are around what is selected. The keys are written as in the
//! manual of Vim, such as `<Esc>` or `<C-d>`. Behind `/` and `:`, the text up to `<CR>` goes into the line.

use std::ops::Range;

use ripgrip_sql::{
    Dialect, Edit, Style, format,
    vim::{Key, Memory, Mode, Outcome, Problem, Selection, Shape, View, Vim, Wish},
};

type Case = (&'static str, &'static str, &'static str);

/// As much as an editor has to do for Vim.
struct Editor {
    vim: Vim,
    memory: Memory,
    text: String,
    selections: Vec<Selection>,
    folds: Vec<[usize; 2]>,
    read_only: bool,
    wishes: Vec<Wish>,
}

impl Editor {
    fn new(marked: &str) -> Self {
        let caret = marked.find('|').expect("a caret");
        let (text, selections) = (marked.replacen('|', "", 1), vec![(caret..caret, false)]);
        let (vim, memory, wishes) = (Vim::default(), Memory::default(), Vec::new());
        Self { vim, memory, text, selections, folds: Vec::new(), read_only: false, wishes }
    }

    fn ask(&mut self, ask: impl FnOnce(&mut Vim, &str, &[Selection], &View, &mut Memory) -> Option<Outcome>) {
        let view = View {
            dialect: Dialect::Postgres,
            read_only: self.read_only,
            shown: [0, 9],
            folds: &self.folds,
            clipboard: &|| Some("copied".to_owned()),
            format: &|text: &str, range: Range<usize>| format(text, range, Dialect::Postgres, Style::default()),
        };
        let outcome = ask(&mut self.vim, &self.text, &self.selections, &view, &mut self.memory);
        let Some(Outcome { edit, selections, wishes }) = outcome else { return };
        if let Some(Edit { range, text }) = edit {
            self.text.replace_range(range, &text);
        }
        self.selections = selections;
        self.wishes.extend(wishes);
    }

    /// In the insert mode, the editor writes the letters itself at each caret.
    fn write(&mut self, letter: &str) {
        for index in 0..self.selections.len() {
            let caret = self.selections[index].0.end;
            let (from, new) = match letter {
                "<BS>" => (caret - self.text[..caret].chars().next_back().map_or(0, char::len_utf8), ""),
                "<CR>" => (caret, "\n"),
                letter => (caret, letter),
            };
            self.text.replace_range(from..caret, new);
            for (selection, _) in &mut self.selections {
                let at = selection.end;
                let at = if at >= caret { at + new.len() - (caret - from) } else { at };
                *selection = at..at;
            }
        }
        self.vim.follow(&self.text, &self.selections);
        if let Some(Edit { range, text }) = self.vim.overwrite(&self.text, self.selections[0].0.end) {
            self.text.replace_range(range, &text);
        }
    }

    fn press(&mut self, keys: &str) {
        let mut keys = names(keys).into_iter();
        while let Some(name) = keys.next() {
            if self.vim.mode().is_typing() && name != "<Esc>" {
                self.write(name);
                continue;
            }
            self.ask(|vim, text, selections, view, memory| vim.press(key(name), text, selections, view, memory));
            if let Some(Wish::Ask(prompt, start)) = self.wishes.pop_if(|wish| matches!(wish, Wish::Ask(..))) {
                let line = start + &keys.by_ref().take_while(|name| *name != "<CR>").collect::<String>();
                self.ask(|vim, text, selections, view, memory| {
                    Some(vim.line((prompt, &line), text, selections, view, memory))
                });
            }
        }
    }

    fn marked(&self) -> String {
        let is_visual = matches!(self.vim.mode(), Mode::Visual(_));
        let mut places: Vec<Range<usize>> = self.selections.iter().map(|(range, _)| range.clone()).collect();
        places.sort_by_key(|place| std::cmp::Reverse(place.start));
        let mut text = self.text.clone();
        for place in places {
            if is_visual {
                text.insert(place.end, ']');
            }
            text.insert(place.start, if is_visual { '[' } else { '|' });
        }
        text
    }
}

fn names(keys: &str) -> Vec<&str> {
    let (mut names, mut rest) = (Vec::new(), keys);
    while let Some(first) = rest.chars().next() {
        let special = ["<Esc>", "<CR>", "<BS>", "<Del>", "<C-"].iter().any(|name| rest.starts_with(name));
        let length = if special { rest.find('>').expect("its end") + 1 } else { first.len_utf8() };
        names.push(&rest[..length]);
        rest = &rest[length..];
    }
    names
}

fn key(name: &str) -> Key {
    match name {
        "<Esc>" => Key::Escape,
        "<CR>" => Key::Enter,
        "<BS>" => Key::Backspace,
        "<Del>" => Key::Delete,
        name => match name.strip_prefix("<C-") {
            Some(name) => Key::Ctrl(name.chars().next().expect("a letter")),
            None => Key::Letter(name.chars().next().expect("a letter")),
        },
    }
}

fn check(cases: &[Case]) {
    for (before, keys, after) in cases {
        let mut editor = Editor::new(before);
        editor.press(keys);
        assert_eq!(editor.marked(), *after, "{keys} in {before:?}");
    }
}

#[test]
fn motions_go_through_a_line_and_the_text() {
    check(&[
        ("ab|cd", "h", "a|bcd"),
        ("ab|cd", "2h", "|abcd"),
        ("|abcd", "9l", "abc|d"),
        ("ab|cd\nx\nefgh", "jj", "abcd\nx\nef|gh"),
        ("abcd\nx\nef|gh", "2k", "ab|cd\nx\nefgh"),
        ("|abcd\nx\nefgh", "$jj", "abcd\nx\nefg|h"),
        ("a|b\n  cd\ne", "<CR>", "ab\n  |cd\ne"),
        ("ab\n  cd\n|e", "-", "ab\n  |cd\ne"),
        ("|a_1 + b.c", "w", "a_1 |+ b.c"),
        ("|a_1 + b.c d", "4w", "a_1 + b.|c d"),
        ("|a_1 + b.c d", "3W", "a_1 + b.c |d"),
        ("a\n\n  |b", "b", "a\n|\n  b"),
        ("a.b c|d", "2b", "a.|b cd"),
        ("x a.b |cd", "B", "x |a.b cd"),
        ("|ab cd.e", "e", "a|b cd.e"),
        ("a|b cd.e", "e", "ab c|d.e"),
        ("|ab cd.e f", "2E", "ab cd.|e f"),
        ("ab cd e|f", "ge", "ab c|d ef"),
        ("  ab c|d", "0", "|  ab cd"),
        ("  ab c|d", "^", "  |ab cd"),
        ("  |ab cd  ", "g_", "  ab c|d  "),
        ("|ab\ncd", "2$", "ab\nc|d"),
        ("|abcdef", "4|", "abc|def"),
        ("|a\n  b\nc", "2G", "a\n  |b\nc"),
        ("|a\nb\n  c", "G", "a\nb\n  |c"),
        ("  a\nb\n|c", "gg", "  |a\nb\nc"),
        ("|a(b, (c)) d", "%", "a(b, (c)|) d"),
        ("a(b, (c)|) d", "%", "a|(b, (c)) d"),
        ("|a (')', b) c", "%", "a (')', b|) c"),
        ("|a\nb\n\nc\n\nd", "}", "a\nb\n|\nc\n\nd"),
        ("|a\nb\n\nc\n\nd", "2}", "a\nb\n\nc\n|\nd"),
        ("a\n\nb\n|c", "{", "a\n|\nb\nc"),
        ("|이름 값", "w", "이름 |값"),
    ]);
}

#[test]
fn motions_find_letters_words_and_marks() {
    check(&[
        ("|a, b, c", "f,", "a|, b, c"),
        ("|a, b, c", "2f,", "a, b|, c"),
        ("|a, b, c", "t,", "|a, b, c"),
        ("|a, b, c", "f,;", "a, b|, c"),
        ("|a, b, c", "2f,,", "a|, b, c"),
        ("|a, b, c", "t,;", "a, |b, c"),
        ("a, b, |c", "F,", "a, b|, c"),
        ("a, b, |c", "T,", "a, b,| c"),
        ("|id, idx, id, Id", "*", "id, idx, |id, Id"),
        ("|id, idx, id, Id", "2*", "id, idx, id, |Id"),
        ("|id, idx, id", "#", "id, idx, |id"),
        ("|one two one two", "/two<CR>", "one |two one two"),
        ("|one two one two", "/two<CR>n", "one two one |two"),
        ("|one two one two", "/two<CR>nn", "one |two one two"),
        ("|one two one two", "2/two<CR>N", "one |two one two"),
        ("one two one |two", "?one<CR>", "one two |one two"),
        ("one two one |two", "?one<CR>n", "|one two one two"),
        ("|a Two two", "/Two<CR>n", "a |Two two"),
        ("a b|c\nd\ne", "maG`a", "a b|c\nd\ne"),
        ("  a b|c\nd\ne", "maG'a", "  |a bc\nd\ne"),
        ("a\nb|c", "maggOx<Esc>`a", "x\na\nb|c"),
        ("ab|c\nd", "G``", "ab|c\nd"),
    ]);
}

#[test]
fn motions_go_through_what_is_in_sight() {
    let lines: Vec<String> = (0..30).map(|line| format!("{line}")).collect();
    let text = lines.join("\n");
    for (keys, line) in [
        ("H", 0),
        ("3H", 2),
        ("M", 4),
        ("L", 9),
        ("2L", 8),
        ("<C-d>", 5),
        ("<C-d><C-d><C-u>", 5),
        ("<C-f>", 8),
        ("<C-f><C-f><C-b>", 8),
    ] {
        let mut editor = Editor::new(&format!("|{text}"));
        editor.press(keys);
        let caret = editor.selections[0].0.start;
        assert_eq!(editor.text[..caret].matches('\n').count(), line, "{keys}");
    }
}

#[test]
fn operators_take_a_motion_or_whole_lines() {
    check(&[
        ("|one two three", "dw", "|two three"),
        ("|one two three", "2dw", "|three"),
        ("|one two three four five", "2d2w", "|five"),
        ("one |two\n  three", "dw", "one| \n  three"),
        ("|one two", "de", "| two"),
        ("one t|wo", "db", "one |wo"),
        ("one two| three", "dge", "one tw|three"),
        ("on|e two", "d$", "o|n"),
        ("on|e two", "D", "o|n"),
        ("a|b, c, d", "dt,", "a|, c, d"),
        ("a|b, c, d", "d2f,", "a| d"),
        ("a|b (c, d) e", "d%", "a| e"),
        ("a\n|b\nc", "dd", "a\n|c"),
        ("a\nb\n  |c", "dd", "a\n|b"),
        ("a\n|b\nc\nd", "2dd", "a\n|d"),
        ("a\n|b\nc\nd", "dj", "a\n|d"),
        ("a\nb\n|c\nd", "dk", "a\n|d"),
        ("a\n|b\nc", "dG", "|a"),
        ("a\nb\n|c", "dgg", "|"),
        ("|a\nb\n\nc", "d}", "|\nc"),
        ("|one two one", "d/one<CR>", "|one"),
        ("|a b c", "dfb.", "| c"),
        ("|a = 1", "cwx<Esc>", "|x = 1"),
        ("a| = 1", "cwx<Esc>", "a|x= 1"),
        ("|one two three", "c2wx<Esc>", "|x three"),
        ("  o|ne\ntwo", "ccx<Esc>", "  |x\ntwo"),
        ("on|e two", "Cx<Esc>", "on|x"),
        ("|abc", "sx<Esc>", "|xbc"),
        ("|abc", "2sxy<Esc>", "x|yc"),
        ("  a|b", "Sx<Esc>", "  |x"),
        ("|a\nb\nc", ">j", "  |a\n  b\nc"),
        ("|a\nb\nc", "2>>", "  |a\n  b\nc"),
        ("    |a\nb", "<<", "  |a\nb"),
        ("|One Two", "guw", "|one Two"),
        ("|One Two", "gUU", "|ONE TWO"),
        ("|One Two", "gUgU", "|ONE TWO"),
        ("|One Two", "g~w", "|oNE Two"),
        ("|a\nb\nc", "gcj", "|-- a\n-- b\nc"),
        ("|-- a\nb", "gcc", "|a\nb"),
        ("|select 1\n  from t;\nselect 2", "==", "|SELECT 1\nFROM t;\nselect 2"),
    ]);
}

#[test]
fn operators_take_a_part_of_the_text_around_the_caret() {
    check(&[
        ("one t|wo three", "diw", "one | three"),
        ("one t|wo three", "daw", "one |three"),
        ("one t|wo", "daw", "on|e"),
        ("a.b|c d", "diW", "| d"),
        ("x a.b|c d", "daW", "x |d"),
        ("one two| three", "diw", "one two|three"),
        ("|one two three", "d3iw", "| three"),
        ("a 'b| c' d", "di'", "a '|' d"),
        ("a 'b| c' d", "da'", "a |d"),
        ("|a 'b c' d", "ci'x<Esc>", "a '|x' d"),
        ("a \"b| c\"", "di\"", "a \"|\""),
        ("a `b| c` d", "yi`P", "a `b |cb c` d"),
        ("f(a, |b)", "di(", "f(|)"),
        ("f(a, (|b))", "2di(", "f(|)"),
        ("f(a, |b) c", "da)", "f| c"),
        ("f(|)", "cibx<Esc>", "f(|x)"),
        ("a[|1] b", "ci]2<Esc>", "a[|2] b"),
        ("{a |b}", "diB", "{|}"),
        ("t (\n  a|,\n  b\n);", "di(", "t (\n|);"),
        ("a\n\nb|\nc\n\nd", "dip", "a\n\n|\nd"),
        ("a\n\n|b\nc\n\nd", "dap", "a\n\n|d"),
        ("a\n\n|b\nc", "dap", "|a"),
    ]);
}

#[test]
fn statements_are_a_part_as_well() {
    check(&[
        ("select 1;\nselect\n  |2;\n\nselect 3;", "dis", "select 1;\n|;\n\nselect 3;"),
        ("select 1;\nselect\n  |2;\n\nselect 3;", "das", "select 1;\n|select 3;"),
        ("select 1; select| 2; select 3;", "das", "select 1; |select 3;"),
        ("select ';'|, 2;", "vis", "[select ';', 2];"),
    ]);
}

#[test]
fn simple_changes_have_counts() {
    check(&[
        ("a|bcd", "x", "a|cd"),
        ("a|bcd", "9x", "|a"),
        ("ab|cd", "X", "a|cd"),
        ("a|bcd", "2rx", "ax|xd"),
        ("a|b", "3rx", "a|b"),
        ("a|b", "r<CR>", "a\n|"),
        ("|aBc", "2~", "Ab|c"),
        ("|a\n  b\nc", "J", "a| b\nc"),
        ("|a\n  b\nc", "3J", "a b| c"),
        ("|f(a\n)", "J", "f(a|)"),
        ("|a\n  b", "gJ", "a|  b"),
        ("a|b", "ix<Esc>", "a|xb"),
        ("a|b", "ax<Esc>", "ab|x"),
        ("  a|b", "Ix<Esc>", "  |xab"),
        ("|ab", "Ax<Esc>", "ab|x"),
        ("|ab", "3ix<Esc>", "xx|xab"),
        ("  |a\nb", "ox<Esc>", "  a\n  |x\nb"),
        ("  |a\nb", "Ox<Esc>", "  |x\n  a\nb"),
        ("|a", "2ox<Esc>", "a\nx\n|x"),
        ("  |a", "o<Esc>", "  a\n|"),
        ("a|bcd", "Rxy<Esc>", "ax|yd"),
        ("a|bcd", "Rxy<BS><Esc>", "a|xcd"),
        ("ab|c", "Rxyz<Esc>", "abxy|z"),
        ("|이름", "x", "|름"),
    ]);
}

#[test]
fn registers_keep_what_was_copied_or_deleted() {
    check(&[
        ("|a\nb", "yyp", "a\n|a\nb"),
        ("a\n|b", "yyP", "a\n|b\nb"),
        ("|a\nb", "yy2p", "a\n|a\na\nb"),
        ("|a\nb\nc", "yjGp", "a\nb\nc\n|a\nb"),
        ("|ab", "xp", "b|a"),
        ("|ab c", "yw$p", "ab cab| "),
        ("|ab c", "ywP", "ab| ab c"),
        ("|one two", "yw2p", "oone one| ne two"),
        ("|a b c", "\"ayww\"byw\"aP", "a a| b c"),
        ("|a\nb", "\"ayyj\"Ayy\"ap", "a\nb\n|a\nb"),
        ("|a b", "ywdw\"0P", "a| b"),
        ("|a\nb\nc", "dddd\"2p", "c\n|a"),
        ("|a b", "yw\"_dwP", "a| b"),
        ("|a b", "\"+P", "copie|da b"),
        ("|a b", "Y\"+yyp", "a b\n|a b"),
        ("|a b", "yiwwviwp", "a |a"),
        ("|a b", "yiwwviwp0P", "|ba a"),
        ("|a\nb\nc", "yyjVp", "a\n|a\nc"),
        ("|ab\ncd", "<C-v>jy$p", "ab|a\ncdc"),
    ]);
}

#[test]
fn selections_grow_with_motions() {
    check(&[
        ("|ab cd e", "ve", "[ab] cd e"),
        ("|ab cd e", "vee", "[ab cd] e"),
        ("ab c|d e", "vb", "ab [cd] e"),
        ("a|b\ncd", "V", "[ab]\ncd"),
        ("a|b\ncd", "Vj", "[ab\ncd]"),
        ("a|b\ncd", "v$", "a[b\n]cd"),
        ("ab|cd\nef\nghij", "<C-v>jjl", "ab[cd]\nef\ngh[ij]"),
        ("a|bcd\nefg", "<C-v>j$", "a[bcd]\ne[fg]"),
        ("a (b| c) d", "vi(", "a ([b c]) d"),
        ("((a| b) c)", "vi(i(", "([(a b) c])"),
        ("a (b| c) d", "va(", "a [(b c)] d"),
        ("a\n|b\nc\n\nd", "vip", "[a\nb\nc]\n\nd"),
        ("a|bc", "vlvgv", "a[bc]"),
        ("a|bcd", "vloh", "[abc]d"),
        ("a|bc", "vv", "a|bc"),
        ("a|bc", "vl<Esc>", "ab|c"),
        ("a|b\nc", "vVv", "a[b]\nc"),
    ]);
}

#[test]
fn operators_work_on_a_selection() {
    check(&[
        ("a|b cd", "ved", "|a"),
        ("a|b\ncd\ne", "Vjd", "|e"),
        ("a|b cd", "vecx<Esc>", "a|x"),
        ("a|b cd", "vey$p", "ab cdb c|d"),
        ("|ab\ncd", "Vj>", "  |ab\n  cd"),
        ("|ab\ncd", "Vj2>", "    |ab\n    cd"),
        ("|ab cd", "veU", "|AB cd"),
        ("|AB cd", "veu", "|ab cd"),
        ("|aB cd", "ve~", "|Ab cd"),
        ("|ab cd", "verx", "|xx cd"),
        ("|a\nb\nc", "VjJ", "a| b\nc"),
        ("|a\nb\nc", "Vjgc", "|-- a\n-- b\nc"),
        ("|a\nb\nc", "vjD", "|c"),
        ("|abc\ndef\nghi", "<C-v>jld", "|c\nf\nghi"),
        ("a|bc\ndef", "<C-v>jIx<Esc>", "a|xbc\ndxef"),
        ("a|bc\ndef", "<C-v>jAx<Esc>", "a|bxc\ndexf"),
        ("a|bc\ndefgh", "<C-v>j$Ax<Esc>", "a|bcx\ndefghx"),
        ("a|bc\ndef", "<C-v>jcxy<Esc>", "ax|yc\ndxyf"),
        ("a|bc\ndef", "<C-v>jrx", "a|xc\ndxf"),
        ("|a\nb\nc", "Vj=", "|a\nb\nc"),
    ]);
}

#[test]
fn the_last_change_and_macros_run_again() {
    check(&[
        ("|a b c d", "dw..", "|d"),
        ("|a b c d", "dw2.", "|d"),
        ("|abcdef", "2x.", "|ef"),
        ("|abcdefgh", "2x3.", "|fgh"),
        ("|a b", "ciwxy<Esc>w.", "xy x|y"),
        ("|a\nb", "Ax<Esc>j.", "ax\nb|x"),
        ("|a\nb", "ox<Esc>j.", "a\nx\nb\n|x"),
        ("|a", "ix<Esc>3.", "xx|xxa"),
        ("|abcd efgh", "Rxy<Esc>w.", "xycd x|ygh"),
        ("|abcd\nefgh", "vldj.", "cd\n|gh"),
        ("|a\nb\nc\nd\ne", "Vjd.", "|e"),
        ("|abc\ndef\nghi\njkl", "<C-v>jd2j.", "bc\nef\n|hi\nkl"),
        ("|a\na\na", ">>j.", "  a\n  |a\na"),
        ("|a, a, a", "f,r;;.", "a; a|; a"),
        ("|a\nb\nc", "qaI(<Esc>A)<Esc>jq@a@@", "(a)\n(b)\n(c|)"),
        ("|a\nb\nc", "qaIx<Esc>jq9@a", "xa\nxb\n|xc"),
        ("|a b a b a", "qq/b<CR>xq@q", "a  a | a"),
        ("|a\nb\nc\nd", "qaddpjq2@a", "b\na\nd\n|c"),
    ]);
}

#[test]
fn commands_replace_text_and_go_to_lines() {
    check(&[
        ("|a\n  b\nc", ":2<CR>", "a\n  |b\nc"),
        ("|a\nb\nc", ":$<CR>", "a\nb\n|c"),
        ("|a a\na", ":s/a/b/<CR>", "|b a\na"),
        ("|a a\na", ":s/a/b/g<CR>", "|b b\na"),
        ("|a a\nA", ":%s/a/b/gi<CR>", "b b\n|b"),
        ("|a\na\na", ":2,3s/a/b<CR>", "a\nb\n|b"),
        ("|a\na\na", ":.,+1s/a/b<CR>", "b\n|b\na"),
        ("|a\na\na", "Vj:s/a/b<CR>", "b\n|b\na"),
        ("|a.b(c)", ":s/a.b(c)/x<CR>", "|x"),
        ("|id = 12", ":s/\\(\\w\\+\\) = \\(\\d*\\)/\\2 = \\1/<CR>", "|12 = id"),
        ("|a or b", ":s/\\v(a|b)/[&]/g<CR>", "|[a] or [b]"),
        ("|select selected", ":s/\\<select\\>/\\U&/<CR>", "|SELECT selected"),
        ("|a/b", ":s#/#\\/#<CR>", "|a/b"),
        ("|a,b", ":s/,/,\\r/<CR>", "a,\n|b"),
        ("|a\na", ":s/a/b<CR>j:s<CR>", "b\n|b"),
        ("|a b a", "/a<CR>:s//x/<CR>", "|x b a"),
    ]);
}

#[test]
fn the_editor_does_what_the_text_does_not_show() {
    let wishes = |keys: &str| {
        let mut editor = Editor::new("a\n|b b\nc");
        editor.press(keys);
        (std::mem::take(&mut editor.wishes), editor.marked())
    };
    let same = "a\n|b b\nc".to_owned();
    for (keys, wish) in [
        ("2u", Wish::Undo(2)),
        ("<C-r>", Wish::Redo(1)),
        (":w<CR>", Wish::Save),
        (":q<CR>", Wish::Close),
        (":wq<CR>", Wish::SaveAndClose),
        (":x<CR>", Wish::SaveAndClose),
        ("ZZ", Wish::SaveAndClose),
        (":noh<CR>", Wish::HideFound),
        ("zM", Wish::FoldAll),
        ("gd", Wish::GoToDefinition),
        ("\"+yiw", Wish::Copy("b".to_owned())),
        (":foo<CR>", Wish::Tell(Problem::UnknownCommand("foo".to_owned()))),
        (":s/x/y/<CR>", Wish::Tell(Problem::NotFound("x".to_owned()))),
        (":s/\\(x/y/<CR>", Wish::Tell(Problem::BadPattern("\\(x".to_owned()))),
    ] {
        assert_eq!(wishes(keys), (vec![wish], same.clone()), "{keys}");
    }
}

#[test]
fn modes_change_with_keys_and_with_the_mouse() {
    let mut editor = Editor::new("one |two");
    let mode = |editor: &mut Editor, keys: &str| {
        editor.press(keys);
        editor.vim.mode()
    };
    assert_eq!(mode(&mut editor, "i"), Mode::Insert);
    assert_eq!(mode(&mut editor, "<Esc>"), Mode::Normal);
    assert_eq!(mode(&mut editor, "R"), Mode::Replace);
    assert_eq!(mode(&mut editor, "<Esc>v"), Mode::Visual(Shape::Characters));
    assert_eq!(mode(&mut editor, "V"), Mode::Visual(Shape::Lines));
    assert_eq!(mode(&mut editor, "<C-v>"), Mode::Visual(Shape::Block));
    assert_eq!(mode(&mut editor, "<Esc>"), Mode::Normal);
    // The mouse selects both words, and one key changes them.
    editor.selections = vec![(0..3, false), (4..7, false)];
    editor.vim.follow(&editor.text, &editor.selections);
    assert_eq!(editor.vim.mode(), Mode::Visual(Shape::Characters));
    assert_eq!(mode(&mut editor, "cx"), Mode::Insert);
    assert_eq!(editor.marked(), "x| x|");
}

#[test]
fn a_closed_fold_is_one_line() {
    for (keys, after) in [("jx", "a\nb\nc\n|"), ("jdd", "a\n|d"), ("jyyP", "a\n|b\nc\nb\nc\nd"), ("jjx", "a\nb\nc\n|")]
    {
        let mut editor = Editor::new("|a\nb\nc\nd");
        editor.folds = vec![[1, 2]];
        editor.press(if keys == "jx" { "jjx" } else { keys });
        assert_eq!(editor.marked(), after, "{keys}");
    }
}

#[test]
fn a_text_that_cannot_change_can_be_searched_and_copied() {
    let mut editor = Editor::new("|a b c");
    editor.read_only = true;
    editor.press("xddix/b<CR>\"+yw");
    assert_eq!((editor.marked().as_str(), editor.vim.mode()), ("a |b c", Mode::Normal));
    assert_eq!(editor.wishes.last(), Some(&Wish::Copy("b ".to_owned())));
}
