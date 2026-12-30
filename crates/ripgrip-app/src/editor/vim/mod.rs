//! Brings the keys to Vim, and what comes of them to the text. What each key does is in [`ripgrip_sql::vim`].

mod caret;
mod line;
mod replay;

use std::{cell::RefCell, ops::Range, rc::Rc};

use gpui_kit::{
    App, ClipboardItem, Context, EntityInputHandler as _, Focusable as _, Global, Keystroke, Pixels, Point,
    Subscription, Window,
    component::{
        WindowExt as _,
        input::{EditorState, GoToDefinition, InputEvent, RopeExt as _},
    },
    point, px,
};
use ripgrip_sql::vim::{Key, Memory, Mode, Outcome, Problem, Selection, Shape, View, Vim, Wish};

use self::{line::Line, replay::History};
use super::{FoldAll, SqlEditor, UnfoldAll, folds::NEAR, format_part};
use crate::{
    action::Action,
    app::{CloseTab, Save},
    clips,
    language::tr,
    settings::{self, settings},
};

/// What was copied and searched in one editor is there in all of them.
#[derive(Default)]
struct Shared(Rc<RefCell<Memory>>);

impl Global for Shared {}

/// Only the editors of a tab have it, and not the small ones in dialogs.
pub(super) struct VimKeys {
    is_on: bool,
    vim: Vim,
    memory: Rc<RefCell<Memory>>,
    history: History,
    line: Option<Line>,
    _subscriptions: [Subscription; 4],
}

/// What a pressed key is.
enum Pressed {
    Vim(Key),
    /// It would write something that Vim has no use for.
    Letter,
    /// A shortcut of the app.
    Other,
}

/// `wants_letter` says that the user is about to name any letter, such as one to look for.
fn read_key(pressed: &Keystroke, wants_letter: bool) -> Pressed {
    let held = pressed.modifiers;
    let mut typed = pressed.key_char.as_deref().unwrap_or_default().chars();
    let typed = typed.next().filter(|letter| typed.next().is_none() && !letter.is_control());
    // Many keyboards have the brackets behind Option on a Mac, and behind AltGr elsewhere, which Windows calls Ctrl
    // and Alt.
    let writes_sign = held.alt && (cfg!(target_os = "macos") || held.control && cfg!(target_os = "windows"));
    if held.platform || held.alt {
        let sign = typed.filter(|letter| writes_sign && !held.platform && letter.is_ascii_punctuation());
        return sign.map_or(Pressed::Other, |sign| Pressed::Vim(Key::Letter(sign)));
    }
    let mut name = pressed.key.chars();
    let single = name.next().filter(|_| name.next().is_none());
    if held.control {
        return match single {
            Some('[') => Pressed::Vim(Key::Escape),
            // Text fields of macOS delete with these.
            Some('h') if cfg!(target_os = "macos") => Pressed::Vim(Key::Backspace),
            Some('k') if cfg!(target_os = "macos") => Pressed::Letter,
            Some(letter) if !held.shift => Pressed::Vim(Key::Ctrl(letter)),
            _ => Pressed::Other,
        };
    }
    let moves = match &*pressed.key {
        "escape" => return Pressed::Vim(Key::Escape),
        "enter" => return Pressed::Vim(Key::Enter),
        "tab" => return Pressed::Vim(Key::Tab),
        "backspace" => return Pressed::Vim(Key::Backspace),
        "delete" => return Pressed::Vim(Key::Delete),
        "space" => return Pressed::Vim(Key::Letter(' ')),
        "up" => Key::Up,
        "down" => Key::Down,
        "left" => Key::Left,
        "right" => Key::Right,
        "home" => Key::Home,
        "end" => Key::End,
        "pageup" => Key::PageUp,
        "pagedown" => Key::PageDown,
        _ => {
            // With a Korean or a Russian keyboard, the key itself still has the letter that Vim knows.
            let known = typed.filter(|letter| letter.is_ascii() || wants_letter).or_else(|| {
                single.filter(char::is_ascii).map(|key| if held.shift { key.to_ascii_uppercase() } else { key })
            });
            return match known {
                Some(letter) => Pressed::Vim(Key::Letter(letter)),
                None if typed.is_some() => Pressed::Letter,
                None => Pressed::Other,
            };
        }
    };
    // With Shift, they select as they do everywhere.
    if held.shift { Pressed::Other } else { Pressed::Vim(moves) }
}

/// Makes the place at the caret the current one of the search. It can only be reached step by step.
fn mark_found(state: &mut EditorState, caret: Option<usize>, cx: &mut Context<EditorState>) {
    let matcher = &state.search_session().matcher;
    let (places, now) = (matcher.matched_ranges(), matcher.current_match_index());
    let Some(wanted) = places.iter().position(|place| Some(place.start) == caret) else { return };
    let on = (wanted + places.len() - now) % places.len();
    let back = places.len() - on;
    for _ in 0..on.min(back) {
        if on <= back {
            state.next_search_match(cx);
        } else {
            state.previous_search_match(cx);
        }
    }
}

/// Scrolls to a line, but not sideways.
fn show_line(state: &mut EditorState, line: usize, scrolled: Point<Pixels>, cx: &mut Context<EditorState>) {
    let Some(height) = state.line_height() else { return };
    let top = height * state.display_map().buffer_line_to_display_row(line) as f32;
    let lowest = (top + height - state.input_bounds().size.height).max(px(0.));
    let y = (-scrolled.y).max(lowest).min(top);
    state.set_scroll_offset(point(scrolled.x, -y), cx);
}

/// The first and the last line that can be seen as a whole.
fn shown_lines(state: &EditorState) -> [usize; 2] {
    let last_line = state.text().lines_len().saturating_sub(1);
    let Some(height) = state.line_height() else { return [0, last_line] };
    let (map, top) = (state.display_map(), -state.scroll_offset().y);
    let last_row = map.display_row_count().saturating_sub(1);
    let first = ((top / height).ceil().max(0.) as usize).min(last_row);
    let below = ((top + state.input_bounds().size.height) / height).floor() as usize;
    let last = below.saturating_sub(1).clamp(first, last_row);
    [first, last].map(|row| map.display_row_to_buffer_line(row))
}

impl SqlEditor {
    /// Takes the keys of Vim, as long as the user wants that.
    pub fn with_vim(mut self, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let editor = cx.weak_entity();
        let keys = cx.intercept_keystrokes(move |event, window, cx| {
            let Some(editor) = editor.upgrade() else { return };
            let is_here = editor.focus_handle(cx).is_focused(window) && !window.has_pending_keystrokes();
            if is_here && editor.update(cx, |editor, cx| editor.on_vim_key(&event.keystroke, window, cx)) {
                cx.stop_propagation();
            }
        });
        let changed = cx.subscribe_in(&self.state, window, |editor, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::Change) {
                editor.follow_vim(cx);
                editor.overwrite(window, cx);
                editor.count_change(window, cx);
            }
        });
        let moved = cx.observe(&self.state, |editor, _, cx| editor.follow_vim(cx));
        let set = settings::observe(cx, |editor, cx| {
            let is_on = settings(cx).vim_mode;
            if let Some(keys) = editor.vim.as_mut().filter(|keys| keys.is_on != is_on) {
                keys.is_on = is_on;
                keys.vim.stop();
                keys.history = History::default();
                keys.line = None;
                editor.follow_vim(cx);
                cx.notify();
            }
        });
        let memory = cx.default_global::<Shared>().0.clone();
        let (is_on, vim, history) = (settings(cx).vim_mode, Vim::default(), History::default());
        self.vim =
            Some(VimKeys { is_on, vim, memory, history, line: None, _subscriptions: [keys, changed, moved, set] });
        self
    }

    fn vim(&self) -> Option<&Vim> {
        self.vim.as_ref().filter(|keys| keys.is_on).map(|keys| &keys.vim)
    }

    /// The caret of Vim is on a letter, and not in front of it.
    pub(super) fn vim_caret(&self) -> Option<usize> {
        self.vim().filter(|vim| !vim.mode().is_typing()).map(Vim::caret)
    }

    /// What the keys do now, if that is up to Vim.
    pub fn vim_mode(&self) -> Option<String> {
        let vim = self.vim()?;
        // These are its own words, which every user of it knows.
        let mode = match vim.mode() {
            Mode::Normal => "NORMAL",
            Mode::Insert => "INSERT",
            Mode::Replace => "REPLACE",
            Mode::Visual(Shape::Characters) => "VISUAL",
            Mode::Visual(Shape::Lines) => "V-LINE",
            Mode::Visual(Shape::Block) => "V-BLOCK",
        };
        Some(vim.recording().map_or(mode.to_owned(), |name| format!("{mode} @{name}")))
    }

    fn ask_vim<T>(
        &mut self,
        cx: &App,
        ask: impl FnOnce(&mut Vim, &str, &[Selection], &View, &mut Memory) -> T,
    ) -> Option<T> {
        let keys = self.vim.as_mut().filter(|keys| keys.is_on)?;
        let (state, engine) = (self.state.read(cx), self.language.engine.get());
        let script = self.language.script.follow(state.text(), engine, cx);
        // The line where a fold ends still shows.
        let folds: Vec<_> =
            state.display_map().folded_ranges().iter().map(|fold| [fold.start_line, fold.end_line - 1]).collect();
        let view = View {
            dialect: engine.dialect(),
            read_only: self.read_only,
            shown: shown_lines(state),
            folds: &folds,
            clipboard: &|| cx.read_from_clipboard()?.text(),
            format: &|text, part| format_part(text, part, engine.dialect(), settings(cx)),
        };
        Some(ask(&mut keys.vim, script.source(), &state.selections(), &view, &mut keys.memory.borrow_mut()))
    }

    /// Returns whether the key was for Vim.
    fn on_vim_key(&mut self, pressed: &Keystroke, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(keys) = self.vim.as_mut().filter(|keys| keys.is_on) else { return false };
        keys.history.stop_replay();
        let is_typing = keys.vim.mode().is_typing();
        let key = match read_key(pressed, keys.vim.wants_letter()) {
            Pressed::Vim(key) => key,
            Pressed::Letter => return !is_typing,
            Pressed::Other => return false,
        };
        if is_typing && key != Key::Escape {
            return false;
        }
        let has_menu = self.state.read(cx).code_action_menu_state().open;
        if has_menu && matches!(key, Key::Escape | Key::Enter | Key::Tab | Key::Up | Key::Down) {
            return false;
        }
        // These lists come up by themselves, and whoever is done with typing presses Escape only once.
        if is_typing {
            self.close_list(cx);
            self.close_arguments(cx);
        }
        if self.state.read(cx).is_composing() {
            self.state.update(cx, |state, cx| state.unmark_text(window, cx));
        }
        let outcome =
            self.ask_vim(cx, |vim, text, selections, view, memory| vim.press(key, text, selections, view, memory));
        let Some(outcome) = outcome.flatten() else { return false };
        self.follow_outcome(outcome, window, cx);
        true
    }

    fn follow_outcome(&mut self, outcome: Outcome, window: &mut Window, cx: &mut Context<Self>) {
        let Outcome { edit, selections, wishes } = outcome;
        let state = self.state.read(cx);
        let (before, from, scrolled) = (state.text().clone(), state.cursor(), state.scroll_offset());
        let changes = usize::from(edit.is_some());
        if let Some(edit) = edit {
            let ranges = selections.iter().map(|(range, _)| range.clone()).collect();
            self.apply(edit, ranges, window, cx);
        }
        let Some(keys) = &mut self.vim else { return };
        let (caret, mode) = (keys.vim.caret(), keys.vim.mode());
        self.state.update(cx, |state, cx| {
            state.set_selections(selections, cx);
            let line = state.text().offset_to_point(caret).row;
            if state.display_map().is_buffer_line_hidden(line) {
                state.unfold_at(state.text().offset_to_position(caret), cx);
            }
            // The caret of the editor is at the end of the selected lines, but nobody has gone there.
            if mode == Mode::Visual(Shape::Lines) {
                show_line(state, line, scrolled, cx);
            }
        });
        let state = self.state.read(cx);
        keys.vim.settle(&state.selections());
        keys.history.follow(mode.is_typing(), (&before, from), (state.text(), changes));
        let line = |offset| before.offset_to_point(offset).row;
        let scrolls = wishes.iter().any(|wish| matches!(wish, Wish::Scroll(_)));
        if changes == 0 && mode == Mode::Normal && !scrolls && line(from).abs_diff(line(caret)) > NEAR {
            cx.emit(Action::Jumped(from));
        }
        for wish in wishes {
            self.grant(wish, scrolled, window, cx);
        }
        cx.notify();
    }

    /// `scrolled` is where the view was before the key.
    fn grant(&mut self, wish: Wish, scrolled: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        match wish {
            Wish::Undo(times) => self.replay(true, times, window, cx),
            Wish::Redo(times) => self.replay(false, times, window, cx),
            Wish::Copy(text) => {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                clips::remember_clipboard(cx);
            }
            Wish::Ask(prompt, text) => self.ask_for_vim_line(prompt, text, window, cx),
            Wish::ShowFound(search) => {
                let caret = self.vim().map(Vim::caret);
                self.state.update(cx, |state, cx| {
                    state.set_search_query(search.text, search.any_case, cx);
                    state.set_search_whole_word(search.whole_word, cx);
                    mark_found(state, caret, cx);
                });
            }
            Wish::HideFound => self.state.update(cx, |state, cx| state.close_search(cx)),
            Wish::Save => window.dispatch_action(Box::new(Save), cx),
            Wish::Close => window.dispatch_action(Box::new(CloseTab), cx),
            Wish::SaveAndClose => {
                window.dispatch_action(Box::new(Save), cx);
                window.defer(cx, |window, cx| {
                    // Saving can end with a question.
                    if !window.has_active_dialog(cx) {
                        window.dispatch_action(Box::new(CloseTab), cx);
                    }
                });
            }
            Wish::Scroll(lines) => self.state.update(cx, |state, cx| {
                let height = state.line_height().unwrap_or_default();
                state.set_scroll_offset(point(scrolled.x, scrolled.y - height * lines as f32), cx);
            }),
            Wish::Fold => self.fold(cx),
            Wish::Unfold => self.unfold(cx),
            Wish::FoldAll => window.dispatch_action(Box::new(FoldAll), cx),
            Wish::UnfoldAll => window.dispatch_action(Box::new(UnfoldAll), cx),
            Wish::GoToDefinition => window.dispatch_action(Box::new(GoToDefinition), cx),
            Wish::Tell(problem) => cx.emit(Action::error(match problem {
                Problem::NotFound(text) => tr!("“{text}” was not found", text),
                Problem::UnknownCommand(line) => tr!("Unknown command: {line}", line),
                Problem::BadPattern(text) => tr!("Invalid pattern: {text}", text),
            })),
        }
    }

    /// Runs whenever something has changed the text or moved the caret, which can be Vim itself.
    fn follow_vim(&mut self, cx: &mut Context<Self>) {
        let Some(keys) = self.vim.as_mut().filter(|keys| keys.is_on) else { return };
        let (state, mode) = (self.state.read(cx), keys.vim.mode());
        let script = self.language.script.follow(state.text(), self.language.engine.get(), cx);
        keys.vim.follow(script.source(), &state.selections());
        let (is_other_mode, is_typing) = (keys.vim.mode() != mode, keys.vim.mode().is_typing());
        // The names for a word can arrive when the user is already done with it.
        let has_late_list = !is_typing && state.completion_menu_state().open;
        drop(script);
        if has_late_list {
            self.close_list(cx);
        }
        if is_other_mode {
            cx.notify();
        }
    }

    /// While the user types over the text, the library only inserts.
    fn overwrite(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.state.read(cx);
        let Some(keys) = self.vim.as_mut().filter(|keys| keys.is_on && !state.is_composing()) else { return };
        if keys.vim.mode() != Mode::Replace {
            return;
        }
        let caret = state.cursor();
        let edit = keys.vim.overwrite(&state.text().to_string(), caret);
        if let Some(edit) = edit {
            let selected = caret..caret;
            self.apply(edit, vec![selected], window, cx);
        }
    }

    /// The selected text is there to be typed over, such as a name that gets another one.
    pub(super) fn type_with_vim(&mut self, cx: &mut Context<Self>) {
        let Some(keys) = self.vim.as_mut().filter(|keys| keys.is_on && !keys.vim.mode().is_typing()) else { return };
        let state = self.state.read(cx);
        keys.vim.start_typing(&state.text().to_string(), &state.selections());
        keys.history.follow(true, (state.text(), state.cursor()), (state.text(), 0));
        cx.notify();
    }

    /// Where Undo leads. Vim would take what the library selects there for a selection of the user.
    pub(super) fn after_undo(&self, selected: Range<usize>) -> Range<usize> {
        if self.vim_caret().is_some() { selected.start..selected.start } else { selected }
    }
}
