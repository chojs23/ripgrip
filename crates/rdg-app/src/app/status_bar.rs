//! The line at the bottom of the window: where the tab in front is, what has happened last, and
//! where the caret is.

use gpui_kit::{
    App, Context, Div, Focusable as _, Role, SharedString,
    assets::IconName,
    base::TestSupportExt as _,
    component::{Icon, h_flex},
    div,
    prelude::*,
};
use rdg_db::{Engine, Panel, SavedTab, TabContent, diagram::Scope};

use crate::{
    app::{MainWindow, STATUS_BAR_HEIGHT},
    explorer::Spot,
    line_dialog::GoToLine,
    theme::{SMALL_TEXT, dp, palette},
    widgets::{small_text, text_button},
};

impl MainWindow {
    pub(super) fn status_bar(&self, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let color = if self.status.is_error { colors.danger } else { colors.text_muted };
        let text = small_text(self.status.text.clone(), color)
            .flex_1()
            .min_w_0()
            .truncate()
            // The rest of a long message is there, and so are the older ones.
            .on_click(cx.listener(|app, _, _, cx| app.go_to_panel(Panel::Notifications, None, cx)));
        let connection = self.tabs.active().map(|tab| tab.source(cx)).map(|source| {
            let place = match source.engine.is_file() {
                true => source.database.clone(),
                false if source.engine == Engine::DynamoDb => source.aws_place(),
                false if source.user.is_empty() => format!("{}:{}", source.host, source.port),
                false => format!("{}@{}:{}", source.user, source.host, source.port),
            };
            let text = format!("{}  {place}", source.engine.label());
            small_text(text, colors.text_muted).max_w(dp(320.)).min_w_0().truncate()
        });
        h_flex()
            .h(STATUS_BAR_HEIGHT)
            .flex_none()
            .px(dp(14.))
            .gap(dp(16.))
            .children(self.path(cx))
            .child(text)
            .children(self.caret_place(cx))
            .children(connection)
    }

    /// The way through the explorer to what the tab shows. Each part leads there.
    fn path(&self, cx: &mut Context<Self>) -> Option<Div> {
        let colors = palette(cx);
        let tab = self.tabs.active()?;
        let source = tab.source(cx).clone();
        let [name, ..] = tab.names(cx);
        let schema = tab.saved(cx).as_ref().and_then(schema_of);
        // One of several databases of a server has a source of its own.
        let server = self.workspace.read(cx).source(source.root()).filter(|_| source.parent.is_some());
        let mut parts =
            Vec::from_iter(server.map(|server| (server.name.clone(), Some((server.clone(), Spot::Source)))));
        let database = if parts.is_empty() { &source.name } else { &source.database };
        parts.push((database.clone(), Some((source.clone(), Spot::Source))));
        parts.extend(schema.map(|schema| (schema.clone(), Some((source, Spot::Schema(schema))))));
        parts.push((name, None));
        let parts = parts.into_iter().enumerate().map(|(index, (text, spot))| {
            let text = SharedString::from(text);
            let part = div()
                .id(("path", index))
                .role(Role::Link)
                .aria_label(text.clone())
                .test_support()
                .max_w(dp(220.))
                .truncate()
                .hover(|style| style.text_color(colors.text))
                .on_click(cx.listener(move |app, _, _, cx| match &spot {
                    Some(spot) => app.go_to_panel(Panel::Explorer, Some(spot.clone()), cx),
                    None => {
                        if let Some(tab) = app.tabs.active() {
                            app.select_in_explorer(tab, false, cx);
                        }
                    }
                }))
                .child(text);
            let arrow = Icon::new(IconName::ChevronRight).size(dp(12.)).text_color(colors.text_faint);
            h_flex().gap(dp(2.)).when(index > 0, |parts| parts.child(arrow)).child(part)
        });
        let parts: Vec<_> = parts.collect();
        Some(h_flex().gap(dp(2.)).flex_none().text_size(SMALL_TEXT).text_color(colors.text_muted).children(parts))
    }

    /// The line and the column of the caret, and how much is selected.
    fn caret_place(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let editor = self.tabs.active()?.editor(cx)?;
        let place = text_button("caret", editor.read(cx).place(cx), palette(cx).text_muted);
        Some(place.text_size(SMALL_TEXT).flex_none().on_click(move |_, window, cx: &mut App| {
            editor.focus_handle(cx).focus(window, cx);
            window.dispatch_action(Box::new(GoToLine), cx);
        }))
    }
}

fn schema_of(tab: &SavedTab) -> Option<String> {
    let schema = match &tab.content {
        TabContent::Table { schema, .. } => schema,
        TabContent::Ddl(object) => &object.schema,
        TabContent::Diagram(Scope::Table { schema, .. }) => schema,
        _ => return None,
    };
    Some(schema.clone())
}
