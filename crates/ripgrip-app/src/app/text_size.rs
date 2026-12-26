//! Makes SQL and data larger or smaller.

use std::time::{Duration, Instant};

use gpui_kit::{Context, IntoElement, Pixels, ScrollDelta, ScrollEvent, Window, canvas, prelude::*, px};
use ripgrip_db::{CODE_SIZES, Settings};

use crate::{
    action::Status,
    app::{
        MainWindow,
        commands::{ShowSpaces, TextSize, WrapLines},
    },
    language::tr,
    settings::settings,
};

/// Events of the wheel that follow each other this closely belong to one turn.
const TURN: Duration = Duration::from_millis(150);
/// How far two fingers move for the next size.
const STEP: Pixels = px(30.);

#[derive(Default)]
pub struct Wheel {
    /// When the wheel turned last without the key.
    plain: Option<Instant>,
    /// How far it has turned since the last change.
    moved: Pixels,
}

impl MainWindow {
    pub(super) fn on_text_size(&mut self, step: &TextSize, _: &mut Window, cx: &mut Context<Self>) {
        let size = settings(cx).code_size;
        let size = match step {
            TextSize::Larger => size + 1,
            TextSize::Smaller => size - 1,
            TextSize::Reset => Settings::default().code_size,
        };
        if CODE_SIZES.contains(&size) {
            self.change_settings(|settings| settings.code_size = size, cx);
            self.say(Status { text: tr!("Font size {size}", size), is_error: false }, cx);
        }
    }

    pub(super) fn on_wrap_lines(&mut self, _: &WrapLines, _: &mut Window, cx: &mut Context<Self>) {
        self.change_settings(|settings| settings.editor.wrap_lines ^= true, cx);
    }

    pub(super) fn on_show_spaces(&mut self, _: &ShowSpaces, _: &mut Window, cx: &mut Context<Self>) {
        self.change_settings(|settings| settings.editor.spaces ^= true, cx);
    }

    /// Lies over a tab, and takes the wheel from it while the key is down.
    pub(super) fn wheel_zoom(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let app = cx.weak_entity();
        canvas(
            |_, _, _| {},
            move |bounds, (), window, _| {
                window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                    if phase.capture() && bounds.contains(&event.position) {
                        let _ = app.update(cx, |app, cx| app.on_wheel(event, window, cx));
                    }
                });
            },
        )
        .absolute()
        .inset_0()
    }

    fn on_wheel(&mut self, event: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !event.modifiers.secondary(cx) {
            self.wheel.plain = Some(Instant::now());
            return;
        }
        if !settings(cx).editor.wheel_zoom {
            return;
        }
        cx.stop_propagation();
        // A list goes on for a moment after the fingers have left the trackpad. Pressing the key
        // then, as for Copy, is not meant for the wheel.
        if self.wheel.plain.is_some_and(|plain| plain.elapsed() < TURN) {
            self.wheel.plain = Some(Instant::now());
            return;
        }
        self.wheel.moved += match event.delta {
            ScrollDelta::Pixels(delta) => delta.y,
            // Each notch counts, however many lines the system makes of it.
            ScrollDelta::Lines(delta) if delta.y == 0. => px(0.),
            ScrollDelta::Lines(delta) => STEP * delta.y.signum(),
        };
        let step = if self.wheel.moved >= STEP {
            TextSize::Larger
        } else if self.wheel.moved <= -STEP {
            TextSize::Smaller
        } else {
            return;
        };
        self.wheel.moved = px(0.);
        self.on_text_size(&step, window, cx);
    }
}
