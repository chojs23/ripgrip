//! Asks for a new attribute of DynamoDB, or a new field of MongoDB. Only the items know what they
//! have, so there is no structure to change: it is a column of the grid until some item has a value
//! for it.

use gpui_kit::{
    App, Context, Entity, Focusable as _, Window,
    component::{
        WindowExt as _,
        input::{Input, InputState},
        v_flex,
    },
    prelude::*,
};
use ripgrip_db::{Engine, document::ATTRIBUTE_TYPES, shell::FIELD_TYPES};

use crate::{
    language::tr,
    source_dialog::row,
    theme::{TEXT, dp, palette},
    widgets::{choice, dialog_footer, plain, small_text},
};

struct AttributeForm {
    engine: Engine,
    name: Entity<InputState>,
    type_name: &'static str,
}

fn types(engine: Engine) -> &'static [&'static str] {
    if engine == Engine::MongoDb { &FIELD_TYPES } else { &ATTRIBUTE_TYPES }
}

impl Render for AttributeForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let form = cx.entity();
        let choose = move |type_name, _: &mut Window, cx: &mut App| {
            form.update(cx, |form, cx| {
                form.type_name = type_name;
                cx.notify();
            });
        };
        let hint = match self.engine {
            Engine::MongoDb => tr!("Only documents with a value in this column get the field."),
            _ => tr!("Only items with a value in this column get the attribute."),
        };
        let types = types(self.engine).iter().copied();
        v_flex()
            .text_size(TEXT)
            .gap(dp(10.))
            .child(row(tr!("Name"), Input::new(&self.name).aria_label(tr!("Name"))))
            .child(row(tr!("Type"), choice(tr!("Type"), types, self.type_name, |name| name.into(), choose)))
            .child(small_text(hint, palette(cx).text_muted).whitespace_normal())
    }
}

/// `on_ok` gets the name and the type. The dialog stays open as long as there is no name.
pub fn ask_for_attribute(
    engine: Engine,
    window: &mut Window,
    cx: &mut App,
    on_ok: impl Fn(&str, &'static str, &mut Window, &mut App) + 'static,
) {
    let name = cx.new(|cx| InputState::new(window, cx));
    let focus = name.focus_handle(cx);
    window.defer(cx, move |window, cx| focus.focus(window, cx));
    let form = cx.new(|_| AttributeForm { engine, name, type_name: types(engine)[0] });
    let on_ok = std::rc::Rc::new(on_ok);
    window.open_dialog(cx, move |dialog, _, cx| {
        let (filled, on_ok) = (form.clone(), on_ok.clone());
        let add = std::rc::Rc::new(move |window: &mut Window, cx: &mut App| {
            let AttributeForm { name, type_name, .. } = filled.read(cx);
            let (name, type_name) = (name.read(cx).value(), *type_name);
            if !name.is_empty() {
                on_ok(&name, type_name, window, cx);
            }
            !name.is_empty()
        });
        let enter = add.clone();
        let footer = dialog_footer(tr!("Add"), true, move |window, cx| {
            if add(window, cx) {
                window.close_dialog(cx);
            }
        });
        plain(dialog, dp(420.), cx)
            .title(if engine == Engine::MongoDb { tr!("New Field") } else { tr!("New Attribute") })
            .child(form.clone())
            .on_ok(move |_, window, cx| enter(window, cx))
            .footer(footer)
    });
}
