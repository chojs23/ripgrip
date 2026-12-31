//! Records the keys that go into an editor, and presses them again.

use gpui_kit::{App, BorrowAppContext as _, Context, Focusable as _, Global, Keystroke, Window};
use ripgrip_db::{KeyPress, Macro};

use crate::{
    app::{
        MainWindow, Status,
        commands::{DeleteMacro, PlayLastMacro, PlayMacro, RecordMacro},
    },
    keys,
    language::{counted, tr},
    line_dialog::ask_for_text,
    pick_dialog::{PickRow, pick},
    settings::{self, settings},
};

#[derive(Default)]
struct Recorder {
    /// The keys so far, while the user records.
    keys: Option<Vec<KeyPress>>,
    /// The last one, until it is known that it is no command of the app.
    pressed: Option<KeyPress>,
    last: Vec<KeyPress>,
    is_playing: bool,
}

impl Global for Recorder {}

/// Call this once.
pub fn init(cx: &mut App) {
    cx.set_global(Recorder::default());
    let pressed = cx.intercept_keystrokes(|event, _, cx| {
        let recorder = cx.global::<Recorder>();
        // Only an editor is recorded, so what the user types as a password is never kept.
        let is_in_editor = event.context_stack.iter().any(|context| context.contains("SqlEditor"));
        if recorder.keys.is_none() || recorder.is_playing || !is_in_editor {
            return;
        }
        let Keystroke { key_char, .. } = &event.keystroke;
        let press = KeyPress { key: event.keystroke.unparse(cx.platform_info().os), typed: key_char.clone() };
        cx.update_global(|recorder: &mut Recorder, _| recorder.pressed = Some(press));
        // Vim takes keys away, and then nobody hears more about them.
        cx.defer(|cx| {
            cx.update_global(|recorder: &mut Recorder, _| {
                if let (Some(keys), Some(press)) = (&mut recorder.keys, recorder.pressed.take()) {
                    keys.push(press);
                }
            });
        });
    });
    // A command such as Find Command goes on outside of the editor, where the rest of its keys is not recorded.
    let done = cx.observe_keystrokes(|event, _, cx| {
        if event.action.as_ref().is_some_and(|action| action.name().starts_with("app::"))
            && cx.global::<Recorder>().pressed.is_some()
        {
            cx.update_global(|recorder: &mut Recorder, _| recorder.pressed = None);
        }
    });
    pressed.detach();
    done.detach();
}

pub fn is_recording(cx: &App) -> bool {
    cx.try_global::<Recorder>().is_some_and(|recorder| recorder.keys.is_some())
}

/// The list of completions opens a moment after typing. When a macro plays there is no such moment, so the same keys
/// would do something else.
pub fn is_at_work(cx: &App) -> bool {
    cx.try_global::<Recorder>().is_some_and(|recorder| recorder.keys.is_some() || recorder.is_playing)
}

impl MainWindow {
    pub(super) fn on_record_macro(&mut self, _: &RecordMacro, window: &mut Window, cx: &mut Context<Self>) {
        let keys = cx.update_global(|recorder: &mut Recorder, _| {
            recorder.pressed = None;
            let keys = recorder.keys.take();
            if keys.is_none() {
                recorder.keys = Some(Vec::new());
            }
            keys
        });
        cx.notify();
        let Some(keys) = keys.filter(|keys| !keys.is_empty()) else { return };
        cx.update_global(|recorder: &mut Recorder, _| recorder.last = keys.clone());
        let workspace = self.workspace.clone();
        let app = cx.weak_entity();
        // Without a name it can still be played, until the next one is recorded.
        ask_for_text(tr!("Save Macro"), tr!("Name"), String::new(), window, cx, move |name, _, cx| {
            let recorded = Macro { name: name.to_owned(), keys: keys.clone() };
            let saved = settings::change(&workspace, cx, |settings| {
                settings.macros.retain(|other| other.name != recorded.name);
                settings.macros.push(recorded);
            });
            if let Err(error) = saved {
                let _ = app.update(cx, |app, cx| app.say(Status { text: error.message, is_error: true }, cx));
            }
        });
    }

    pub(super) fn on_play_last_macro(&mut self, _: &PlayLastMacro, window: &mut Window, cx: &mut Context<Self>) {
        let keys = cx.global::<Recorder>().last.clone();
        self.play(keys, window, cx);
    }

    pub(super) fn on_play_macro(&mut self, _: &PlayMacro, window: &mut Window, cx: &mut Context<Self>) {
        let app = cx.weak_entity();
        pick_macro(tr!("Play Macro"), window, cx, move |chosen, window, cx| {
            let _ = app.update(cx, |app, cx| app.play(chosen.keys, window, cx));
        });
    }

    pub(super) fn on_delete_macro(&mut self, _: &DeleteMacro, window: &mut Window, cx: &mut Context<Self>) {
        let workspace = self.workspace.clone();
        let app = cx.weak_entity();
        pick_macro(tr!("Delete Macro"), window, cx, move |chosen, _, cx| {
            let deleted = settings::change(&workspace, cx, |settings| {
                settings.macros.retain(|other| other.name != chosen.name);
            });
            if let Err(error) = deleted {
                let _ = app.update(cx, |app, cx| app.say(Status { text: error.message, is_error: true }, cx));
            }
        });
    }

    /// Presses the keys in the editor of the active tab.
    fn play(&mut self, keys: Vec<KeyPress>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.tabs.active().and_then(|tab| tab.editor(cx)) else { return };
        if is_at_work(cx) {
            return;
        }
        cx.update_global(|recorder: &mut Recorder, _| recorder.is_playing = true);
        let focus = editor.focus_handle(cx);
        focus.focus(window, cx);
        let stroke = |press: KeyPress| Some(Keystroke { key_char: press.typed, ..keys::parse(&press.key, cx)? });
        let strokes: Vec<_> = keys.into_iter().filter_map(stroke).collect();
        cx.spawn_in(window, async move |app, cx| {
            for stroke in strokes {
                // Each key is on its own, as when the user presses it.
                let goes_on = cx.update(|window, cx| {
                    // Something else may be open now, and the keys are not meant for that.
                    let is_here = focus.contains_focused(window, cx);
                    if is_here {
                        window.dispatch_keystroke(stroke, cx);
                    }
                    is_here
                });
                if !goes_on.unwrap_or(false) {
                    break;
                }
            }
            let _ = app.update(cx, |_, cx| {
                cx.update_global(|recorder: &mut Recorder, _| recorder.is_playing = false);
            });
        })
        .detach();
    }
}

fn pick_macro(
    title: &'static str,
    window: &mut Window,
    cx: &mut App,
    choose: impl Fn(Macro, &mut Window, &mut App) + 'static,
) {
    let all = settings(cx).macros.clone();
    let row =
        |saved: &Macro| PickRow { title: saved.name.clone().into(), note: counted(saved.keys.len(), "key").into() };
    let rows = all.iter().map(row).collect();
    pick(title, tr!("Name"), rows, 0, window, cx, move |index, window, cx| choose(all[index].clone(), window, cx));
}
