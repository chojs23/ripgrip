//! The SQL editor: highlighting, line numbers, the current statement and completion.

use std::{ops::Range, sync::Arc};

use egui::{
    Align2, Color32, EventFilter, FontId, Galley, Id, Key, Modifiers, Popup, PopupAnchor, PopupCloseBehavior, Pos2,
    Rect, ScrollArea, Sense, Shape, Stroke, StrokeKind, TextBuffer, TextEdit, TextFormat, Ui, WidgetInfo,
    accesskit::Role,
    pos2,
    text::{ByteIndex, CCursor, CCursorRange, LayoutJob},
    vec2,
};
use rdg_db::{
    Catalog, Engine,
    complete::{Candidate, CandidateKind, Completion, complete},
};
use rdg_sql::{TokenKind, split, statement_at, tokenize};

use crate::{
    icons,
    theme::{self, Palette, palette},
};

const LINE_HEIGHT: f32 = 21.0;
const VISIBLE_CANDIDATES: usize = 10;

pub struct SqlEditor {
    id: Id,
    pub text: String,
    /// Byte range of the selection. Empty when there is only a caret.
    selection: Range<usize>,
    /// The end of the selection that moves.
    caret: usize,
    popup: Option<CompletionPopup>,
    /// Where the last run failed.
    pub error: Option<usize>,
    galley: Option<(String, bool, f32, Arc<Galley>)>,
    focus: bool,
}

struct CompletionPopup {
    completion: Completion,
    selected: usize,
}

/// Keys that belong to the popup while it is open.
#[derive(Default)]
struct PopupKeys {
    step: isize,
    accept: bool,
    dismiss: bool,
}

impl SqlEditor {
    pub fn new(id: Id, text: String) -> Self {
        let end = text.len();
        Self { id, text, selection: end..end, caret: end, popup: None, error: None, galley: None, focus: true }
    }

    /// The statements that Execute runs: those in the selection, or the one at the
    /// caret. Ranges refer to [`Self::text`].
    pub fn statements_to_run(&self, engine: Engine) -> Vec<Range<usize>> {
        if self.selection.is_empty() {
            return statement_at(&self.text, self.caret, engine.dialect()).map(|s| s.range).into_iter().collect();
        }
        let base = self.selection.start;
        let selected = &self.text[self.selection.clone()];
        split(selected, engine.dialect()).into_iter().map(|s| s.range.start + base..s.range.end + base).collect()
    }

    /// Shows the editor and returns whether the text changed.
    pub fn show(&mut self, ui: &mut Ui, engine: Engine, catalog: Option<&Catalog>) -> bool {
        let colors = palette(ui);
        let area = ui.available_rect_before_wrap();
        ui.painter().rect_filled(area, 0.0, colors.island);
        let keys = self.take_popup_keys(ui);
        let explicit =
            ui.memory(|m| m.has_focus(self.id)) && ui.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::Space));

        let lines = self.text.bytes().filter(|&b| b == b'\n').count() + 1;
        let digit = ui.ctx().fonts_mut(|f| f.glyph_width(&theme::code(), '0'));
        let gutter = digit * lines.to_string().len().max(2) as f32 + 28.0;

        let mut changed = false;
        ScrollArea::both().id_salt(self.id.with("scroll")).auto_shrink(false).show(ui, |ui| {
            let top_left = ui.cursor().min + vec2(gutter, 4.0);
            // The text decides where these go, but they have to be painted below it.
            let current_line = ui.painter().add(Shape::Noop);
            let statement_frame = ui.painter().add(Shape::Noop);

            let output = self.text_edit(ui, engine, top_left, area, gutter);
            changed = output.response.response.changed();
            let response = &output.response.response;
            response.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, "SQL"));
            if std::mem::take(&mut self.focus) {
                response.request_focus();
            }

            let caret_before = self.caret;
            if let Some(range) = output.cursor_range {
                let byte = |cursor: CCursor| self.text.byte_index_from_char_index(cursor.index).0;
                let (a, b) = (byte(range.primary), byte(range.secondary));
                (self.caret, self.selection) = (a, a.min(b)..a.max(b));
            }
            if changed {
                self.error = None;
            }

            let (galley, origin) = (&output.galley, output.galley_pos);
            let caret = caret_rect(&self.text, galley, origin, self.caret);
            if self.selection.is_empty() {
                let line = Rect::from_x_y_ranges(area.x_range(), caret.y_range());
                ui.painter().set(current_line, Shape::rect_filled(line, 0.0, colors.current_line));
            }
            self.paint_statement_frame(ui, statement_frame, engine, galley, origin, area);
            self.paint_error(ui, galley, origin, colors);
            paint_line_numbers(ui, galley, origin, area, caret, colors);

            self.update_popup(ui, engine, catalog, changed, explicit, caret_before);
            changed |= self.show_popup(ui, caret, keys);
            if changed || caret_before != self.caret {
                ui.scroll_to_rect(caret.expand2(vec2(40.0, LINE_HEIGHT)), None);
            }
        });
        changed
    }

    fn text_edit(
        &mut self,
        ui: &mut Ui,
        engine: Engine,
        top_left: Pos2,
        area: Rect,
        gutter: f32,
    ) -> egui::text_edit::TextEditOutput {
        let dark = ui.visuals().dark_mode;
        let cache = &mut self.galley;
        let mut layouter = |ui: &Ui, text: &dyn TextBuffer, _wrap: f32| {
            let scale = ui.ctx().pixels_per_point();
            if let Some((cached, for_dark, for_scale, galley)) = cache.as_ref()
                && cached == text.as_str()
                && (*for_dark, *for_scale) == (dark, scale)
            {
                return galley.clone();
            }
            let job = highlight(text.as_str(), engine, theme::palette_for(dark));
            let galley = ui.ctx().fonts_mut(|f| f.layout_job(job));
            *cache = Some((text.as_str().to_owned(), dark, scale, galley.clone()));
            galley
        };
        // Fills the panel, so that a click below the last line still sets the caret.
        let rows = (area.height() / LINE_HEIGHT).floor().max(1.0) as usize;
        let size = vec2((area.width() - gutter - 16.0).max(100.0), area.height() - 12.0);
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(top_left, size)));
        let output = TextEdit::multiline(&mut self.text)
            .id(self.id)
            .font(theme::code())
            .frame(egui::Frame::NONE)
            .margin(egui::Margin::ZERO)
            .desired_width(size.x)
            .desired_rows(rows)
            // Escape closes the popup. It must not take the focus from the editor.
            .event_filter(EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: true })
            .layouter(&mut layouter)
            .show(&mut child);
        let used = child.min_rect();
        ui.allocate_rect(Rect::from_min_max(top_left - vec2(gutter, 4.0), used.max), Sense::hover());
        output
    }

    /// A thin frame around the statement that Execute would run.
    fn paint_statement_frame(
        &self,
        ui: &Ui,
        index: egui::layers::ShapeIdx,
        engine: Engine,
        galley: &Galley,
        origin: Pos2,
        area: Rect,
    ) {
        if !self.selection.is_empty() || !ui.memory(|m| m.has_focus(self.id)) {
            return;
        }
        let Some(statement) = statement_at(&self.text, self.caret, engine.dialect()) else { return };
        let first = caret_rect(&self.text, galley, origin, statement.range.start);
        let last = caret_rect(&self.text, galley, origin, statement.range.end);
        let rect = Rect::from_min_max(pos2(origin.x - 5.0, first.top()), pos2(area.right() - 12.0, last.bottom()));
        let stroke = Stroke::new(1.0, palette(ui).control_edge);
        ui.painter().set(index, Shape::rect_stroke(rect, 3.0, stroke, StrokeKind::Outside));
    }

    fn paint_error(&self, ui: &Ui, galley: &Galley, origin: Pos2, colors: &Palette) {
        let Some(start) = self.error.filter(|&e| e <= self.text.len()) else { return };
        let length =
            self.text[start..].find(|c: char| !c.is_alphanumeric() && c != '_').unwrap_or(self.text.len() - start);
        let end = start + length.max(1).min(self.text.len() - start);
        let (from, to) = (caret_rect(&self.text, galley, origin, start), caret_rect(&self.text, galley, origin, end));
        let y = from.bottom() - 2.0;
        ui.painter().hline(from.left()..=to.left().max(from.left() + 8.0), y, Stroke::new(2.0, colors.danger));
    }

    fn take_popup_keys(&self, ui: &Ui) -> PopupKeys {
        if self.popup.is_none() {
            return PopupKeys::default();
        }
        ui.input_mut(|i| {
            let mut pressed = |key| i.consume_key(Modifiers::NONE, key);
            PopupKeys {
                step: isize::from(pressed(Key::ArrowDown)) - isize::from(pressed(Key::ArrowUp)),
                accept: pressed(Key::Enter) | pressed(Key::Tab),
                dismiss: pressed(Key::Escape),
            }
        })
    }

    /// Opens the popup while a name is being typed, and closes it when the caret
    /// moves without typing.
    fn update_popup(
        &mut self,
        ui: &Ui,
        engine: Engine,
        catalog: Option<&Catalog>,
        changed: bool,
        explicit: bool,
        caret_before: usize,
    ) {
        let typed_name = changed
            && self.caret > caret_before
            && self.text[..self.caret].ends_with(|c: char| c.is_alphanumeric() || matches!(c, '_' | '.' | '"' | '`'));
        let still_open = changed && self.popup.is_some();
        if explicit || typed_name || still_open {
            let completion = complete(catalog, engine, &self.text, self.caret);
            let typed = &self.text[completion.replace.clone()];
            // Nothing left to complete once the only match is already typed out.
            let done = completion.candidates.first().is_none_or(|c| c.insert.eq_ignore_ascii_case(typed));
            let wanted = explicit || !typed.is_empty() || self.text[..self.caret].ends_with('.');
            self.popup = (wanted && !done).then_some(CompletionPopup { completion, selected: 0 });
        } else if self.caret != caret_before || !ui.memory(|m| m.has_focus(self.id)) {
            self.popup = None;
        }
    }

    /// Returns whether a candidate was inserted.
    fn show_popup(&mut self, ui: &mut Ui, caret: Rect, keys: PopupKeys) -> bool {
        let Some(popup) = &mut self.popup else { return false };
        if keys.dismiss {
            self.popup = None;
            return false;
        }
        let count = popup.completion.candidates.len();
        popup.selected = (popup.selected as isize + keys.step).rem_euclid(count as isize) as usize;
        let mut accepted = keys.accept.then_some(popup.selected);

        let id = self.id.with("completion");
        Popup::new(id, ui.ctx().clone(), PopupAnchor::ParentRect(caret.expand2(vec2(0.0, 2.0))), ui.layer_id())
            .open(true)
            .close_behavior(PopupCloseBehavior::IgnoreClicks)
            .show(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let height = ROW * count.min(VISIBLE_CANDIDATES) as f32;
                ui.set_width(380.0);
                ScrollArea::vertical().max_height(height).min_scrolled_height(height).show(ui, |ui| {
                    for (index, candidate) in popup.completion.candidates.iter().enumerate() {
                        let selected = index == popup.selected;
                        let response = candidate_row(ui, candidate, selected);
                        if selected && keys.step != 0 {
                            response.scroll_to_me(None);
                        }
                        // The press already takes the focus from the editor, so a
                        // click would come too late.
                        if response.is_pointer_button_down_on() {
                            accepted = Some(index);
                        }
                    }
                });
            });

        let Some(index) = accepted else { return false };
        let popup = self.popup.take().expect("checked above");
        self.insert(ui, popup.completion.replace, &popup.completion.candidates[index].insert);
        true
    }

    fn insert(&mut self, ui: &Ui, replace: Range<usize>, text: &str) {
        self.text.replace_range(replace.clone(), text);
        self.caret = replace.start + text.len();
        self.selection = self.caret..self.caret;
        let mut state = TextEdit::load_state(ui.ctx(), self.id).unwrap_or_default();
        let caret = CCursor::new(self.text.char_index_from_byte_index(ByteIndex(self.caret)));
        state.cursor.set_char_range(Some(CCursorRange::one(caret)));
        state.store(ui.ctx(), self.id);
        ui.memory_mut(|m| m.request_focus(self.id));
    }
}

const ROW: f32 = 24.0;

fn candidate_row(ui: &mut Ui, candidate: &Candidate, selected: bool) -> egui::Response {
    let colors = palette(ui);
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
    if selected {
        ui.painter().rect_filled(rect, 4.0, colors.selected);
    } else if response.hovered() {
        ui.painter().rect_filled(rect, 4.0, colors.hover);
    }
    let (icon, tint) = match candidate.kind {
        CandidateKind::Column => (icons::COLUMNS, colors.link),
        CandidateKind::Table => (icons::TABLE, colors.link),
        CandidateKind::View => (icons::EYE, colors.property),
        CandidateKind::Schema => (icons::STACK, colors.warning),
        CandidateKind::Function => (icons::FUNCTION, colors.danger),
        CandidateKind::Keyword => ("", colors.text_muted),
    };
    let middle = rect.center().y;
    ui.painter().text(pos2(rect.left() + 6.0, middle), Align2::LEFT_CENTER, icon, theme::icon(14.0), tint);
    ui.painter().text(
        pos2(rect.left() + 28.0, middle),
        Align2::LEFT_CENTER,
        &candidate.label,
        theme::code(),
        colors.text,
    );
    let at = pos2(rect.right() - 8.0, middle);
    ui.painter().text(at, Align2::RIGHT_CENTER, &candidate.detail, theme::small(), colors.text_muted);
    response.widget_info(|| WidgetInfo::selected(Role::ListBoxOption, true, selected, &candidate.label));
    response
}

fn caret_rect(text: &str, galley: &Galley, origin: Pos2, byte: usize) -> Rect {
    let index = text.char_index_from_byte_index(ByteIndex(byte));
    galley.pos_from_cursor(CCursor::new(index)).translate(origin.to_vec2())
}

fn paint_line_numbers(ui: &Ui, galley: &Galley, origin: Pos2, area: Rect, caret: Rect, colors: &Palette) {
    // The numbers stay in place when the text scrolls sideways.
    let right = area.left() + (origin.x - ui.min_rect().left()) - 14.0;
    let strip = Rect::from_x_y_ranges(area.left()..=right + 8.0, area.y_range());
    let painter = ui.painter().with_clip_rect(strip.intersect(ui.clip_rect()));
    painter.rect_filled(strip, 0.0, colors.island);
    for (index, row) in galley.rows.iter().enumerate() {
        let middle = origin.y + row.rect().center().y;
        if middle < area.top() - LINE_HEIGHT || middle > area.bottom() + LINE_HEIGHT {
            continue;
        }
        let current = caret.y_range().contains(middle);
        let color = if current { colors.line_number_current } else { colors.line_number };
        painter.text(pos2(right, middle), Align2::RIGHT_CENTER, index + 1, theme::code(), color);
    }
}

fn highlight(text: &str, engine: Engine, colors: &Palette) -> LayoutJob {
    let font: FontId = theme::code();
    let mut job = LayoutJob::default();
    // Long lines scroll sideways, as in every code editor.
    job.wrap.max_width = f32::INFINITY;
    let tokens = tokenize(text, engine.dialect());
    for (index, token) in tokens.iter().enumerate() {
        let called = text[token.end..].starts_with('(');
        let after_dot = index > 0 && &text[tokens[index - 1].range()] == ".";
        let color: Color32 = match token.kind {
            TokenKind::Keyword => colors.keyword,
            TokenKind::String => colors.string,
            TokenKind::Number => colors.number,
            TokenKind::Comment => colors.comment,
            TokenKind::Param => colors.property,
            TokenKind::Ident if called => colors.function,
            TokenKind::Ident | TokenKind::QuotedIdent if after_dot => colors.property,
            _ => colors.code,
        };
        let format = TextFormat { font_id: font.clone(), color, line_height: Some(LINE_HEIGHT), ..Default::default() };
        job.append(&text[token.range()], 0.0, format);
    }
    if text.is_empty() {
        job.append("", 0.0, TextFormat { font_id: font, line_height: Some(LINE_HEIGHT), ..Default::default() });
    }
    job
}
