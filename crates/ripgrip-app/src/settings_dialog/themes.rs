//! Lets the user choose a theme by its looks, and make, import and export themes.

use gpui_kit::{
    AnyElement, Context, Div, Hsla, Role, SharedString, TestSupportExt as _, Window,
    assets::IconName,
    component::{button::Button, h_flex, menu::PopupMenuItem, v_flex},
    div,
    prelude::{FluentBuilder as _, *},
};
use ripgrip_db::ThemeMode;

use crate::{
    files::{choose_files, choose_new_file},
    language::tr,
    line_dialog::ask_for_text,
    settings::settings,
    settings_dialog::{Page, SettingsDialog},
    theme::{self, Palette, SMALL_TEXT, dp, palette},
    themes::{self, Theme},
    widgets::{Question, ask, opens_menu, tinted_icon_button},
};

impl SettingsDialog {
    /// A picture of each theme.
    pub(super) fn gallery(&self, mode: ThemeMode, cx: &mut Context<Self>) -> AnyElement {
        let (mut themes, chosen) = (themes::of_mode(mode, settings(cx)), themes::chosen(mode, settings(cx)).id);
        // Those of the user first, so that a new one is in sight.
        themes.sort_by_key(Theme::is_built_in);
        let cards = themes.into_iter().map(|theme| {
            let is_chosen = theme.id == chosen;
            self.theme_card(theme, is_chosen, cx)
        });
        h_flex().flex_wrap().gap(dp(12.)).children(cards.collect::<Vec<_>>()).into_any_element()
    }

    fn theme_card(&self, theme: Theme, is_chosen: bool, cx: &mut Context<Self>) -> AnyElement {
        let colors = palette(cx);
        // Two can have the same name.
        let id = SharedString::from(format!("{:?}", theme.id));
        let menu = self.theme_menu(&theme, cx);
        let name = div().flex_1().min_w_0().truncate().text_size(SMALL_TEXT).child(theme.name.clone());
        let picture = div()
            .id("picture")
            .role(Role::RadioButton)
            .aria_label(theme.name.clone())
            .aria_selected(is_chosen)
            .test_support()
            .p(dp(2.))
            .rounded(dp(9.))
            .border_2()
            .border_color(if is_chosen { colors.accent } else { gpui_kit::transparent_black() })
            .when(!is_chosen, |picture| picture.hover(|style| style.border_color(colors.control_edge)))
            .child(picture(&theme.colors))
            .on_click(cx.listener(move |form, _, _, cx| form.change(|settings| themes::choose(&theme, settings), cx)));
        v_flex()
            .id(id)
            .w(dp(146.))
            .gap(dp(2.))
            .child(picture)
            .child(h_flex().pl(dp(4.)).child(name).child(menu))
            .into_any_element()
    }

    fn theme_menu(&self, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        type Act = fn(&mut SettingsDialog, &Theme, &mut Window, &mut Context<SettingsDialog>);
        let more = tinted_icon_button(IconName::EllipsisVertical, tr!("More"), true, palette(cx).text_muted, cx)
            .accessibility_label(tr!("More for {client}", client = theme.name));
        let (form, theme) = (cx.weak_entity(), theme.clone());
        opens_menu(more, move |menu, _, _| {
            let item = |label: &'static str, act: Act| {
                let (form, theme) = (form.clone(), theme.clone());
                PopupMenuItem::new(label).on_click(move |_, window, cx| {
                    let _ = form.update(cx, |form, cx| act(form, &theme, window, cx));
                })
            };
            let menu = menu
                .item(item(tr!("Edit Colors"), Self::edit_colors))
                .item(item(tr!("Duplicate"), |form, theme, _, cx| form.change(|all| themes::copy(theme, all), cx)))
                .item(item(tr!("Export…"), Self::export_theme));
            // Those that come with the app stay as they are.
            menu.when(!theme.is_built_in(), |menu| {
                menu.separator()
                    .item(item(tr!("Rename…"), Self::rename_theme))
                    .item(item(tr!("Delete"), Self::delete_theme))
            })
        })
    }

    fn edit_colors(&mut self, theme: &Theme, window: &mut Window, cx: &mut Context<Self>) {
        let is_shown = theme.mode == theme::mode(cx);
        let change = |settings: &mut _| {
            themes::choose(theme, settings);
            // Nobody can judge colours that are not there.
            if !is_shown {
                settings.look = themes::look(theme.mode);
            }
        };
        self.change(change, cx);
        self.show_page(Page::Colors, window, cx);
    }

    fn rename_theme(&mut self, theme: &Theme, window: &mut Window, cx: &mut Context<Self>) {
        let (form, id) = (cx.weak_entity(), theme.id.clone());
        ask_for_text(tr!("Rename Theme"), tr!("Name"), theme.name.to_string(), window, cx, move |name, _, cx| {
            let name = name.trim();
            if !name.is_empty() {
                let _ = form.update(cx, |form, cx| form.change(|settings| themes::rename(&id, name, settings), cx));
            }
        });
    }

    fn delete_theme(&mut self, theme: &Theme, window: &mut Window, cx: &mut Context<Self>) {
        let (form, id) = (cx.weak_entity(), theme.id.clone());
        let message = tr!("The theme {name} will be deleted.", name = theme.name);
        let question = Question { title: tr!("Delete Theme"), message, button: tr!("Delete") };
        ask(question, window, cx, move |_, cx| {
            let _ = form.update(cx, |form, cx| form.change(|settings| themes::remove(&id, settings), cx));
        });
    }

    fn export_theme(&mut self, theme: &Theme, window: &mut Window, cx: &mut Context<Self>) {
        let (name, theme) = (format!("{}.json", theme.name), theme.clone());
        choose_new_file(&name, window, cx, move |form, path, _, cx| {
            form.error = theme.export(&path).err();
            cx.notify();
        });
    }

    pub(super) fn import_button(&self, label: &'static str, cx: &mut Context<Self>) -> AnyElement {
        let import = cx.listener(|_, _, window, cx| {
            choose_files(window, cx, |form, paths, _, cx| {
                let mut all = settings(cx).clone();
                let imported = paths.iter().try_for_each(|path| themes::import(path, &mut all));
                form.change(|settings| *settings = all, cx);
                form.error = imported.err().or(form.error.take());
            });
        });
        Button::new("import-theme").label(tr!("Import…")).accessibility_label(label).on_click(import).into_any_element()
    }
}

/// The window in the colours of a theme, without any words.
fn picture(colors: &Palette) -> Div {
    let bar = |width: f32, color: Hsla| div().w(dp(width)).h(dp(4.)).rounded_full().bg(color);
    let line =
        |bars: &[(f32, Hsla)]| h_flex().gap(dp(4.)).children(bars.iter().map(|(width, color)| bar(*width, *color)));
    let names = [20., 26., 16., 22., 24.].into_iter().enumerate().map(|(index, width)| {
        let name = h_flex().h(dp(10.)).px(dp(4.)).rounded(dp(3.)).child(bar(width, colors.text_muted));
        name.when(index == 1, |name| name.bg(colors.selected))
    });
    let sql = v_flex()
        .flex_1()
        .p(dp(7.))
        .gap(dp(5.))
        .child(line(&[(16., colors.keyword), (22., colors.property)]))
        .child(line(&[(12., colors.keyword), (28., colors.code)]))
        .child(line(&[(14., colors.keyword), (18., colors.function), (10., colors.number)]))
        .child(line(&[(10., colors.keyword), (26., colors.string)]))
        .child(line(&[(36., colors.comment)]));
    let tabs = h_flex().gap(dp(5.)).child(
        // The open tab, with its line.
        v_flex().gap(dp(2.)).child(bar(22., colors.text)).child(div().h(dp(2.)).bg(colors.tab_line)),
    );
    let button = div().w(dp(18.)).h(dp(6.)).rounded(dp(2.)).bg(colors.accent);
    let bar_above = h_flex().h(dp(12.)).justify_between().child(tabs.child(bar(16., colors.text_faint))).child(button);
    let editor = div().flex_1().min_h_0().rounded(dp(4.)).border_1().border_color(colors.border).bg(colors.surface);
    h_flex()
        .items_stretch()
        .h(dp(88.))
        .rounded(dp(6.))
        .overflow_hidden()
        .border_1()
        .border_color(colors.control_edge)
        .bg(colors.frame)
        .child(v_flex().flex_none().pt(dp(16.)).px(dp(3.)).gap(dp(3.)).children(names))
        .child(v_flex().flex_1().min_w_0().pr(dp(5.)).pb(dp(5.)).pt(dp(3.)).child(bar_above).child(editor.child(sql)))
}
