//! What only the user knows about a database: virtual columns and views. Foreign keys of this kind are next to them.

use gpui_kit::{Context, Window, prelude::*};
use ripgrip_db::{DbObject, VirtualColumn, VirtualView};
use uuid::Uuid;

use super::{MainWindow, Tab};
use crate::{
    action::VirtualObject,
    language::tr,
    theme::dp,
    virtual_dialog::{ColumnForm, ViewForm, open_form},
    widgets::Question,
};

impl MainWindow {
    pub(super) fn edit_virtual_column(
        &mut self,
        id: Uuid,
        table: DbObject,
        old: Option<VirtualColumn>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let workspace = self.workspace.clone();
        let Some(source) = workspace.read(cx).source(id).cloned() else { return };
        let form = cx.new(|cx| ColumnForm::new(&source, &table, old.as_ref(), &workspace, window, cx));
        let title = tr!("Virtual Column of {table}", table = table.name);
        let (app, ok) = (cx.weak_entity(), if old.is_some() { tr!("Save") } else { tr!("Add") });
        let on_ok = move |column: VirtualColumn, _: &mut Window, cx: &mut gpui_kit::App| {
            let change = |columns: &mut Vec<VirtualColumn>| {
                // Another window can have removed it.
                let place = columns.iter().position(|known| Some(known) == old.as_ref());
                match place {
                    Some(place) => columns[place] = column,
                    None => columns.push(column),
                }
            };
            let _ = app.update(cx, |app, cx| {
                let changed =
                    app.workspace.update(cx, |workspace, cx| workspace.change_virtual_columns(id, &table, change, cx));
                app.show(changed, cx);
            });
        };
        open_form(title, dp(560.), form, ok, on_ok, window, cx);
    }

    pub(super) fn edit_virtual_view(
        &mut self,
        id: Uuid,
        schema: String,
        old: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let workspace = self.workspace.clone();
        let Some(source) = workspace.read(cx).source(id).cloned() else { return };
        let form = cx.new(|cx| ViewForm::new(&source, &schema, old.as_deref(), &workspace, window, cx));
        let (app, ok) = (cx.weak_entity(), if old.is_some() { tr!("Save") } else { tr!("Add") });
        let on_ok = move |(name, query): (String, String), window: &mut Window, cx: &mut gpui_kit::App| {
            let _ = app.update(cx, |app, cx| {
                if let Some(old) = old.clone().filter(|old| *old != name) {
                    let (schema, name) = (schema.clone(), name.clone());
                    app.in_all_windows(window, cx, move |app, _, cx| {
                        app.move_virtual_view(id, (&schema, &old), &name, cx);
                    });
                }
                let changed = app.workspace.update(cx, |workspace, cx| {
                    let change = |views: &mut ripgrip_db::VirtualViews| {
                        let views = views.entry(schema.clone()).or_default();
                        old.as_ref().map(|old| views.remove(old));
                        views.insert(name, VirtualView(query));
                    };
                    workspace.change_virtual_views(id, change, cx)
                });
                app.show(changed, cx);
            });
        };
        open_form(tr!("Virtual View").to_owned(), dp(680.), form, ok, on_ok, window, cx);
    }

    fn move_virtual_view(&mut self, source: Uuid, old: (&str, &str), name: &str, cx: &mut Context<Self>) {
        for tab in self.tabs_of(source, cx) {
            if let Tab::Result(tab) = tab {
                tab.update(cx, |tab, cx| {
                    if tab.view.as_ref().is_some_and(|(schema, view)| (&**schema, &**view) == old) {
                        tab.move_view(old.0.to_owned(), name.to_owned(), cx);
                    }
                });
            }
        }
    }

    /// Asks before it forgets a query, which can be a lot of work.
    pub(super) fn remove_virtual(
        &mut self,
        source: Uuid,
        objects: Vec<VirtualObject>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let views = objects.iter().filter_map(|object| match object {
            VirtualObject::View { name, .. } => Some(name.as_str()),
            _ => None,
        });
        let views = views.collect::<Vec<_>>().join(", ");
        if views.is_empty() {
            return self.forget_virtual(source, &objects, window, cx);
        }
        let question = Question { title: tr!("Remove Virtual View?"), message: views, button: tr!("Remove") };
        self.confirm(question, window, cx, move |app, window, cx| app.forget_virtual(source, &objects, window, cx));
    }

    fn forget_virtual(&mut self, source: Uuid, objects: &[VirtualObject], window: &mut Window, cx: &mut Context<Self>) {
        for object in objects {
            let changed = self.workspace.update(cx, |workspace, cx| match object {
                VirtualObject::Key(table, key) => {
                    workspace.change_virtual_keys(source, table, |keys| keys.retain(|known| known != key), cx)
                }
                VirtualObject::Column(table, column) => {
                    let forget = |columns: &mut Vec<VirtualColumn>| columns.retain(|known| known != column);
                    workspace.change_virtual_columns(source, table, forget, cx)
                }
                VirtualObject::View { schema, name } => {
                    let forget = |views: &mut ripgrip_db::VirtualViews| {
                        views.get_mut(schema).map(|views| views.remove(name));
                    };
                    workspace.change_virtual_views(source, forget, cx)
                }
            });
            self.show(changed, cx);
        }
        let gone = objects.to_vec();
        self.in_all_windows(window, cx, move |app, window, cx| {
            app.drop_tabs(window, cx, |tab, cx| {
                let Tab::Result(result) = tab else { return false };
                let view = result.read(cx).view.clone().map(|(schema, name)| VirtualObject::View { schema, name });
                view.is_some_and(|view| gone.contains(&view)) && tab.source(cx).id == source
            });
        });
    }
}
