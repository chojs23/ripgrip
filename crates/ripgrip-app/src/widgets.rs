//! Small controls shared by every panel.

use std::{cell::Cell, ops::Range, rc::Rc};

use crate::language::{self, tr};
use gpui_kit::{
    AnyElement, App, Axis, BoxShadow, ClickEvent, Context, Div, ElementId, Empty, Entity, HighlightStyle, Hsla,
    ListHorizontalSizingBehavior, MouseButton, MouseDownEvent, MouseUpEvent, Pixels, PlatformInput, Rems, Role,
    SharedString, Stateful, StyledText, TextRun, UniformList, UniformListScrollHandle, Window,
    assets::IconName,
    base::{ObservedElement, Switch, TestSupportExt as _, actions::Confirm, input::InputContextMenuCapabilities},
    canvas,
    component::{
        ActiveTheme as _, Disableable as _, Icon, Selectable as _, Sizable as _, Size, WindowExt as _,
        button::{Button, ButtonVariants as _},
        dialog::{Dialog, DialogEntrance, DialogId},
        h_flex,
        input::{Copy, Cut, Input, InputState, Paste, SelectAll, Textarea, TextareaState},
        menu::{DropdownMenu as _, PopupMenu, PopupMenuItem},
        native_menu::NativeMenu,
        spinner::Spinner,
        tooltip::Tooltip,
    },
    deferred, div, point,
    prelude::{FluentBuilder as _, *},
    px,
};
use unicode_width::UnicodeWidthStr as _;

use crate::theme::{ROW_HEIGHT, SMALL_TEXT, TEXT, TOOLBAR_HEIGHT, dp, palette, pixels};

/// What these functions return: an element that its user can still give a size, a
/// click handler and more content.
pub trait Control: StatefulInteractiveElement + Styled + ParentElement + IntoElement + 'static {}
impl<T: StatefulInteractiveElement + Styled + ParentElement + IntoElement + 'static> Control for T {}

/// What the user can do with the text of a field. The component library has such a menu of its own,
/// but only in some of the languages of the app.
pub fn text_menu(menu: NativeMenu, can: InputContextMenuCapabilities) -> NativeMenu {
    let can_change = !can.is_disabled() && !can.is_readonly();
    menu.menu_with_disabled(tr!("Cut"), !(can_change && can.is_copyable()), Box::new(Cut))
        .menu_with_disabled(tr!("Copy"), !can.is_copyable(), Box::new(Copy))
        .menu_with_disabled(tr!("Paste"), !can_change, Box::new(Paste))
        .separator()
        .menu(tr!("Select All"), Box::new(SelectAll))
}

pub fn text_field(state: &Entity<InputState>) -> Input {
    let field = state.clone();
    Input::new(state).context_menu(move |menu, _, cx| text_menu(menu, field.read(cx).context_menu_capabilities()))
}

/// Filters the rows below its toolbar. It is smaller where the buttons would need a second row.
pub fn rows_filter(state: &Entity<InputState>) -> Input {
    let filter = text_field(state).aria_label(tr!("Filter loaded rows")).small();
    // It takes free space before the totals beside it do.
    filter.flex_basis(dp(110.)).flex_grow(1000.).max_w(dp(180.))
}

/// Has several lines.
pub fn text_area(state: &Entity<TextareaState>) -> Textarea {
    let area = state.clone();
    Textarea::new(state).context_menu(move |menu, _, cx| text_menu(menu, area.read(cx).context_menu_capabilities()))
}

/// What the user works on. Fills its parent.
pub fn surface(content: impl IntoElement, cx: &App) -> Div {
    div().size_full().overflow_hidden().bg(palette(cx).surface).child(content)
}

/// The line between two parts of the window, which the user can drag. As it is thin, it can be
/// grabbed a little beside it too.
pub fn divider<T: 'static>(id: impl Into<ElementId>, axis: Axis, dragged: T, cx: &App) -> Div {
    let (line, handle) = (div().relative().flex_none().bg(palette(cx).border), div().id(id).absolute().occlude());
    let (line, handle) = match axis {
        Axis::Horizontal => (line.w(dp(1.)).h_full(), handle.left(dp(-3.)).w(dp(7.)).h_full().cursor_col_resize()),
        Axis::Vertical => (line.h(dp(1.)).w_full(), handle.top(dp(-3.)).h(dp(7.)).w_full().cursor_row_resize()),
    };
    // What comes after the line would otherwise lie on top of the handle.
    line.child(deferred(handle.on_drag(dragged, |_, _, _, cx| cx.new(|_| Empty))))
}

/// A toolbar button: only an icon, with no background until the pointer is on it.
pub fn icon_button(icon: IconName, label: &'static str, enabled: bool, cx: &App) -> Button {
    tinted_icon_button(icon, label, enabled, palette(cx).text, cx)
}

pub fn tinted_icon_button(icon: IconName, label: &'static str, enabled: bool, tint: Hsla, cx: &App) -> Button {
    let color = if enabled { tint } else { palette(cx).text_faint };
    Button::new(label)
        .ghost()
        .with_size(Size::Size(pixels(dp(26.), cx)))
        .icon(Icon::new(icon).size(dp(16.)).text_color(color))
        .tooltip(label)
        .accessibility_label(label)
        .disabled(!enabled)
}

pub fn toggle_button(icon: IconName, label: &'static str, on: bool, cx: &App) -> Button {
    icon_button(icon, label, true, cx).selected(on)
}

/// One line of a tree.
pub struct TreeRow {
    /// Its place among the visible lines.
    pub index: usize,
    pub depth: usize,
    /// `None` for a leaf.
    pub open: Option<bool>,
    pub icon: Icon,
    pub tint: Hsla,
    /// The colour that the user has given it.
    pub mark: Option<Hsla>,
    /// Shows a dot at the icon.
    pub is_connected: bool,
    pub label: SharedString,
    /// The letters of the label that the user is looking for.
    pub found: Vec<Range<usize>>,
    /// Stands next to the label.
    pub badge: Option<AnyElement>,
    pub detail: SharedString,
    /// Takes the place of a node, such as an error.
    pub is_message: bool,
    pub selected: bool,
    /// Whether the tree has the focus.
    pub focused: bool,
}

type OnClick = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

const INDENT: f32 = 16.;

/// Draws it. The tree adds what a click does.
pub fn tree_row(row: TreeRow, on_toggle: OnClick, cx: &App) -> impl Control + use<> {
    let colors = palette(cx);
    let TreeRow {
        index,
        depth,
        open,
        icon,
        tint,
        mark,
        is_connected,
        label,
        found,
        badge,
        detail,
        is_message,
        selected,
        focused,
    } = row;
    let arrow = open.map(|open| {
        let icon = if open { IconName::ChevronDown } else { IconName::ChevronRight };
        Icon::new(icon).size(dp(12.)).text_color(colors.text_muted)
    });
    let arrow = h_flex()
        .id("arrow")
        .size(dp(18.))
        .justify_center()
        .flex_none()
        .children(arrow)
        .when(open.is_some(), |arrow| arrow.on_click(on_toggle));
    let dot = is_connected
        .then(|| div().absolute().right(dp(-1.)).bottom(dp(-1.)).size(dp(6.)).rounded_full().bg(colors.success));
    let icon = div().relative().flex_none().mr(dp(2.)).child(icon.size(dp(15.)).text_color(tint)).children(dot);
    let name = div()
        .when(!is_message, |name| name.flex_none())
        .when(is_message, |name| name.min_w_0().truncate().text_color(colors.danger))
        .map(|name| match found.is_empty() {
            true => name.child(label.clone()),
            false => {
                let mark = HighlightStyle {
                    color: Some(gpui_kit::black()),
                    background_color: Some(colors.found_letters),
                    ..HighlightStyle::default()
                };
                let marks = found.into_iter().map(|place| (place, mark));
                name.child(StyledText::new(label.clone()).with_highlights(marks.collect::<Vec<_>>()))
            }
        });
    let detail = div().min_w_0().truncate().text_size(SMALL_TEXT).text_color(colors.text_faint).child(detail);
    h_flex()
        .id(("node", index))
        .role(Role::TreeItem)
        .aria_label(label)
        .aria_selected(selected)
        .test_support()
        .relative()
        .w_full()
        .pl(dp(6. + depth as f32 * INDENT))
        .pr(dp(6.))
        .h(ROW_HEIGHT)
        .gap(dp(4.))
        .rounded(dp(5.))
        .overflow_hidden()
        .whitespace_nowrap()
        .map(|row| match (selected, focused) {
            (true, true) => row.bg(colors.selected),
            (true, false) => row.bg(colors.selected_inactive),
            _ => row.when_some(mark, |row, mark| row.bg(mark.opacity(0.14))).hover(|style| style.bg(colors.hover)),
        })
        // The stripe also shows while the line is selected.
        .children(mark.map(|mark| div().absolute().left_0().top_0().h_full().w(dp(3.)).bg(mark)))
        .child(arrow)
        .child(icon)
        .child(name)
        .children(badge)
        .child(detail)
}

/// The list with the lines of a tree. What does not fit into the panel can be read by scrolling
/// sideways. `lines` has the depth, the label and the detail of each one.
pub fn tree_list<L: AsRef<str>, D: AsRef<str>>(
    mut list: UniformList,
    lines: impl Iterator<Item = (usize, L, D)>,
    scroll: &UniformListScrollHandle,
    window: &Window,
    cx: &App,
) -> UniformList {
    // Otherwise a trackpad also moves it a little sideways on the way down.
    list.style().restrict_scroll_to_axis = Some(true);
    list.with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::Unconstrained)
        .with_width_from_item(widest(lines, window, cx))
        .track_scroll(scroll)
        .size_full()
}

/// The line that needs the most room. The list measures only one, and can be scrolled as far as
/// that one reaches.
fn widest<L: AsRef<str>, D: AsRef<str>>(
    lines: impl Iterator<Item = (usize, L, D)>,
    window: &Window,
    cx: &App,
) -> Option<usize> {
    // There can be thousands of lines, and measuring is slow. So only those are measured that have
    // the most letters.
    const MEASURED: usize = 8;
    let (text, small, indent) = (pixels(TEXT, cx), pixels(SMALL_TEXT, cx), pixels(dp(INDENT), cx));
    let guess = |(index, (depth, label, detail)): (usize, (usize, L, D))| {
        let letters = label.as_ref().width() as f32 * text + detail.as_ref().width() as f32 * small;
        // A letter is about half as wide as it is high.
        (indent * depth as f32 + letters * 0.5, index, depth, label, detail)
    };
    let mut lines: Vec<_> = lines.enumerate().map(guess).collect();
    if lines.len() > MEASURED {
        lines.select_nth_unstable_by(MEASURED, |a, b| b.0.cmp(&a.0));
        lines.truncate(MEASURED);
    }
    let font = gpui_kit::font(cx.theme().font_family.clone());
    let measure = |line: &str, size: Pixels| {
        let (len, font, color) = (line.len(), font.clone(), gpui_kit::black());
        let run = TextRun { len, font, color, background_color: None, underline: None, strikethrough: None };
        window.text_system().layout_line(line, size, &[run], None).width
    };
    // The message of a server can have several lines.
    let width = |all: &str, size: Pixels| all.lines().map(|line| measure(line, size)).fold(px(0.), Pixels::max);
    let exact = lines.iter().map(|(_, index, depth, label, detail)| {
        (indent * *depth as f32 + width(label.as_ref(), text) + width(detail.as_ref(), small), *index)
    });
    exact.max().map(|(_, index)| index)
}

/// Scrolls sideways if the start of a line is out of sight. This is for the keyboard: a click must
/// not move what the user has just scrolled to.
pub fn show_start(scroll: &UniformListScrollHandle, depth: usize, cx: &App) {
    let handle = scroll.0.borrow().base_handle.clone();
    let (offset, width) = (handle.offset(), handle.bounds().size.width);
    let start = pixels(dp(depth as f32 * INDENT), cx);
    // The arrow, the icon and the first letters.
    let end = start + pixels(dp(100.), cx);
    if width > px(0.) && (start < -offset.x || end > width - offset.x) {
        let left = if end <= width { px(0.) } else { start };
        handle.set_offset(point(-left, offset.y));
    }
}

/// The name of something that the user drags. It follows the pointer.
pub fn dragged_label(label: SharedString, cx: &App) -> Div {
    let colors = palette(cx);
    div()
        .px(dp(10.))
        .py(dp(4.))
        .rounded(dp(6.))
        .bg(colors.popup)
        .border_1()
        .border_color(colors.tab_line)
        .text_size(TEXT)
        .text_color(colors.text)
        .child(label)
}

/// Lets a long menu have the whole height of the window. Otherwise it would end at half of it, and
/// hide its last entries.
pub fn tall_menu(menu: PopupMenu, window: &Window) -> PopupMenu {
    menu.max_h(window.viewport_size().height - px(24.))
}

/// Makes a button open a menu.
pub fn opens_menu(
    button: Button,
    menu: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
) -> impl IntoElement {
    // The menu opens when the mouse goes down and needs no click. But a screen reader can
    // only press what takes clicks.
    button.on_click(|_, _, _| {}).dropdown_menu(menu)
}

/// Opens the menu of the selected item from the keyboard.
///
/// The library only does this for an element that has the focus. Here a whole tree or grid
/// has it, so the selected item gets a right click instead.
#[derive(Clone, Default)]
pub struct MenuKey(Rc<Cell<bool>>);

impl MenuKey {
    /// The menu opens when the item is drawn next, as it may have to scroll into view first.
    pub fn press(&self) {
        self.0.set(true);
    }

    /// Goes into the selected item. The item must be `relative`.
    pub fn target(&self) -> impl IntoElement + use<> {
        let pressed = self.0.clone();
        let paint = move |bounds, (), window: &mut Window, cx: &mut App| {
            let visible = window.content_mask().bounds.intersect(&bounds);
            if visible.is_empty() || !pressed.take() {
                return;
            }
            let position = point(visible.left() + (visible.size.width / 2.).min(px(24.)), visible.bottom() - px(2.));
            let (button, click_count) = (MouseButton::Right, 1);
            let down = MouseDownEvent { button, position, click_count, ..Default::default() };
            let up = MouseUpEvent { button, position, click_count, ..Default::default() };
            window.defer(cx, move |window, cx| {
                window.dispatch_event(PlatformInput::MouseDown(down), cx);
                window.dispatch_event(PlatformInput::MouseUp(up), cx);
            });
        };
        canvas(|_, _, _| (), paint).absolute().inset_0()
    }
}

/// A button that looks like a word in a sentence, for links and pager labels.
pub fn text_button(id: &'static str, text: impl Into<SharedString>, color: Hsla) -> impl Control {
    let text = text.into();
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(text.clone())
        .test_support()
        .text_color(color)
        .cursor_pointer()
        .child(text)
}

/// Lets a screen reader say what an element shows. By themselves, texts are only drawn.
pub fn speaks<E: StatefulInteractiveElement>(element: E, text: impl Into<SharedString>) -> E {
    let text = text.into();
    if text.is_empty() {
        return element;
    }
    // Systems take a text from its value, and the tests from its label.
    element.role(Role::Label).aria_label(text.clone()).aria_value(text)
}

/// A text for everybody.
pub fn spoken(text: impl Into<SharedString>) -> impl Control {
    let text = text.into();
    speaks(div().id(text.clone()), text.clone()).test_support().child(text)
}

/// An icon and a message next to it.
pub fn icon_label(icon: IconName, text: impl Into<SharedString>, color: Hsla) -> Div {
    let text = language::message(&text.into()).into_owned();
    h_flex()
        .items_start()
        .gap(dp(6.))
        .text_color(color)
        .child(Icon::new(icon).size(dp(15.)).text_color(color).mt(dp(1.)))
        .child(speaks(div().id("message"), text.clone()).test_support().flex_1().min_w_0().child(text))
}

/// Says above the content what went wrong. A long message scrolls, as some have a whole statement with its values
/// in them, and the content below is where the user has to correct it.
pub fn error_bar(error: impl Into<SharedString>, cx: &App) -> Stateful<Div> {
    let colors = palette(cx);
    let message = icon_label(IconName::CircleAlert, error, colors.danger).px(dp(12.)).py(dp(6.));
    let bar = div().id("error").flex_none().max_h(dp(140.)).overflow_y_scroll();
    bar.border_b_1().border_color(colors.border).child(message)
}

/// A hairline between toolbar groups.
pub fn toolbar_separator(cx: &App) -> Div {
    div().w(dp(1.)).h(dp(18.)).mx(dp(2.)).flex_none().bg(palette(cx).control_edge)
}

/// Shown while the database works.
pub fn spinner(cx: &App) -> impl IntoElement + use<> {
    let spinner = Spinner::new().with_size(Size::Size(pixels(dp(14.), cx))).color(palette(cx).text_muted);
    div().id("loading").role(Role::ProgressIndicator).aria_label(tr!("Loading")).test_support().child(spinner)
}

/// A row with its content centred vertically, and a line below it. What does not fit into a
/// narrow split goes to a second row, so that every button can be reached.
pub fn toolbar(cx: &App) -> Div {
    h_flex()
        .w_full()
        .min_h(TOOLBAR_HEIGHT)
        .flex_none()
        .flex_wrap()
        .px(dp(8.))
        .py(dp(3.))
        .gap_x(dp(4.))
        .gap_y(dp(2.))
        .border_b_1()
        .border_color(palette(cx).border)
}

/// Like [`toolbar`], for the bottom of what it is about.
pub fn bottom_bar(cx: &App) -> Div {
    toolbar(cx).border_b_0().border_t_1()
}

pub type TabElement = ObservedElement<Stateful<Div>>;

/// One tab of an editor or result area, as high as its bar. The caller adds what a click does.
pub fn tab(id: ElementId, icon: IconName, tint: Hsla, title: SharedString, selected: bool, cx: &App) -> TabElement {
    let colors = palette(cx);
    h_flex()
        .id(id)
        .role(Role::Tab)
        .aria_label(title.clone())
        .aria_selected(selected)
        .test_support()
        .group("tab")
        .relative()
        .h_full()
        .flex_none()
        .px(dp(12.))
        .gap(dp(6.))
        .map(|tab| match selected {
            true => tab.text_color(colors.text),
            false => tab.text_color(colors.text_muted).hover(|style| style.bg(colors.hover)),
        })
        .child(Icon::new(icon).size(dp(15.)).flex_none().text_color(tint))
        .child(div().flex_auto().min_w_0().truncate().child(title))
}

/// Along the bottom of the result that is shown.
pub fn result_line(selected: bool, cx: &App) -> Option<Div> {
    selected.then(|| div().absolute().bottom_0().left_0().w_full().h(dp(2.)).bg(palette(cx).tab_line))
}

/// A tab with a close button, which a middle click presses too.
pub fn closable_tab<T: Control>(
    tab: T,
    title: &str,
    selected: bool,
    cx: &App,
    on_close: impl Fn(&mut Window, &mut App) + Clone + 'static,
) -> T {
    let (click, middle) = (on_close.clone(), on_close);
    let button = small_button(IconName::X, tr!("Close {title}", title), cx, move |_, window, cx| click(window, cx))
        .when(!selected, |button| button.invisible().group_hover("tab", |style| style.visible()));
    tab.pr(dp(6.)).child(button).on_mouse_down(MouseButton::Middle, move |_, window, cx| middle(window, cx))
}

/// A tab with a pin in place of the close button. A click takes the pin out.
pub fn pinned_tab<T: Control>(
    tab: T,
    title: &str,
    cx: &App,
    on_unpin: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> T {
    tab.pr(dp(6.)).child(small_button(IconName::Pin, tr!("Unpin {title}", title), cx, on_unpin))
}

/// A button in something that takes clicks itself, such as a tab.
pub fn small_button<F: Fn(&ClickEvent, &mut Window, &mut App) + 'static>(
    icon: IconName,
    label: String,
    cx: &App,
    on_click: F,
) -> impl Control + use<F> {
    let colors = palette(cx);
    div()
        .id("close")
        .role(Role::Button)
        .aria_label(label)
        .test_support()
        .flex()
        .items_center()
        .justify_center()
        .size(dp(16.))
        .rounded(dp(4.))
        .hover(|style| style.bg(colors.hover))
        .child(Icon::new(icon).size(dp(11.)).text_color(colors.text_muted))
        .on_click(move |event, window, cx| {
            // Otherwise the same click also goes to what is around it.
            cx.stop_propagation();
            on_click(event, window, cx);
        })
}

/// Text in the size that status lines and hints use.
pub fn small_text(text: impl Into<SharedString>, color: Hsla) -> impl Control {
    spoken(text).text_size(SMALL_TEXT).text_color(color).whitespace_nowrap()
}

/// Something that is on or off, and changes at once. The one of the library does not grow with the zoom.
pub fn switch(
    label: &'static str,
    on: bool,
    on_change: impl Fn(&bool, &mut Window, &mut App) + 'static,
    cx: &App,
) -> Switch {
    let colors = palette(cx);
    let track = if on { colors.accent } else { colors.text_faint.opacity(0.5) };
    let ring = BoxShadow::new(px(0.), px(0.), colors.accent.opacity(0.5)).spread_radius(px(3.));
    Switch::new(label)
        .checked(on)
        .accessibility_label(label)
        .on_change(move |on, _, window, cx| on_change(&on, window, cx))
        .flex()
        .flex_none()
        .items_center()
        .w(dp(32.))
        .h(dp(18.))
        .p(dp(2.))
        .when(on, |track| track.justify_end())
        .rounded_full()
        .bg(track)
        .focus_visible(|style| style.shadow(vec![ring]))
        .child(div().size(dp(14.)).rounded_full().bg(if on { colors.on_accent() } else { gpui_kit::white() }))
}

/// A round question mark. Those who want to know more get the text by pointing at it.
pub fn help<T: Into<SharedString>>(text: T, cx: &App) -> impl Control + use<T> {
    let text: SharedString = text.into();
    let icon = Icon::new(IconName::CircleQuestionMark).size(dp(14.)).text_color(palette(cx).text_faint);
    let help = speaks(div().id(text.clone()), text.clone()).test_support().flex_none().child(icon);
    help.tooltip(move |window, cx| Tooltip::new(text.clone()).max_w(dp(340.)).build(window, cx))
}

pub fn with_help(content: impl IntoElement, text: impl Into<SharedString>, cx: &App) -> Div {
    h_flex().gap(dp(6.)).child(content).child(help(text, cx))
}

/// A question to answer before something is lost.
pub struct Question {
    pub title: &'static str,
    pub message: String,
    pub button: &'static str,
}

pub fn ask(
    question: Question,
    window: &mut Window,
    cx: &mut App,
    on_yes: impl Fn(&mut Window, &mut App) + 'static,
) -> DialogId {
    let Question { title, message, button } = question;
    ask_showing(title, button, dp(400.), move |_| spoken(message.clone()).text_size(TEXT), window, cx, on_yes)
}

/// Asks when the user does not expect it. The focus is on Cancel, as the next key can be meant for something else.
pub fn ask_unexpectedly(
    question: Question,
    window: &mut Window,
    cx: &mut App,
    on_yes: impl Fn(&mut Window, &mut App) + 'static,
) {
    let Question { title, message, button } = question;
    let (refuse, on_yes) = (cx.focus_handle(), Rc::new(on_yes));
    let focus = refuse.clone();
    window.defer(cx, move |window, cx| focus.focus(window, cx));
    window.open_dialog(cx, move |dialog, _, cx| {
        let click = on_yes.clone();
        let cancel = Button::new("cancel").label(tr!("Cancel")).track_focus(&refuse);
        let cancel = dialog_button(cancel, |window, cx| window.close_dialog(cx));
        let ok = dialog_button(Button::new("ok").label(button).primary(), move |window, cx| {
            window.close_dialog(cx);
            click(window, cx);
        });
        plain(dialog, dp(480.), cx)
            .title(title)
            .child(spoken(message.clone()).text_size(TEXT))
            .on_ok(|_, _, _| false)
            .footer(h_flex().justify_end().gap(dp(8.)).child(cancel).child(ok))
    });
}

/// Asks before a dialog closes with work in it.
pub fn ask_to_discard(window: &mut Window, cx: &mut App) {
    let message = tr!("Your changes are not saved.").into();
    let question = Question { title: tr!("Discard Changes"), message, button: tr!("Discard") };
    ask(question, window, cx, |window, cx| window.close_dialog(cx));
}

/// The same, with more than a text.
pub fn ask_showing<E: IntoElement>(
    title: impl Into<SharedString>,
    button: &'static str,
    width: Rems,
    content: impl Fn(&App) -> E + 'static,
    window: &mut Window,
    cx: &mut App,
    on_yes: impl Fn(&mut Window, &mut App) + 'static,
) -> DialogId {
    let (title, on_yes) = (title.into(), Rc::new(on_yes));
    window.open_dialog(cx, move |dialog, _, cx| {
        let (enter, click) = (on_yes.clone(), on_yes.clone());
        let buttons = dialog_footer(button, true, move |window, cx| {
            window.close_dialog(cx);
            click(window, cx);
        });
        plain(dialog, width, cx)
            .title(title.clone())
            .child(content(cx))
            .on_ok(move |_, window, cx| {
                enter(window, cx);
                true
            })
            .footer(buttons)
    })
}

/// Says something that the user has to know before going on.
pub fn tell(title: &'static str, message: String, window: &mut Window, cx: &mut App) {
    window.open_dialog(cx, move |dialog, _, cx| {
        let close = Button::new("ok").label(tr!("OK")).primary();
        let close = dialog_button(close, |window, cx| window.close_dialog(cx));
        plain(dialog, dp(400.), cx)
            .title(title)
            .child(spoken(message.clone()).text_size(TEXT))
            .footer(h_flex().justify_end().child(close))
    });
}

/// Dialogs appear at once, and only their buttons and Escape close them.
pub fn plain(dialog: Dialog, width: Rems, cx: &App) -> Dialog {
    dialog.w(pixels(width, cx)).entrance(DialogEntrance::None).overlay_closable(false).bg(palette(cx).popup)
}

/// Cancel, and the button that does what the dialog is for.
pub fn dialog_footer(ok: &'static str, enabled: bool, on_ok: impl Fn(&mut Window, &mut App) + 'static) -> Div {
    let cancel = dialog_button(Button::new("cancel").label(tr!("Cancel")), |window, cx| window.close_dialog(cx));
    let ok = dialog_button(Button::new("ok").label(ok).primary().disabled(!enabled), on_ok);
    h_flex().justify_end().gap(dp(8.)).child(cancel).child(ok)
}

/// A button that Enter presses while it has the focus. A dialog would take Enter as
/// OK, even with the focus on Cancel.
pub fn dialog_button(button: Button, on_press: impl Fn(&mut Window, &mut App) + 'static) -> Div {
    let click = Rc::new(on_press);
    let enter = click.clone();
    let button = button.min_w(dp(72.)).h(dp(28.)).on_click(move |_, window, cx| click(window, cx));
    div().child(button).on_action(move |_: &Confirm, window, cx| enter(window, cx))
}

/// Gives a menu the size for a list of any length.
pub fn long_menu(menu: PopupMenu, length: usize, cx: &App) -> PopupMenu {
    menu.min_w(pixels(dp(200.), cx)).scrollable(length > 12).max_h(pixels(dp(320.), cx))
}

/// A button that opens a list of options. `name` is what a screen reader says.
pub fn choice<T: Clone + PartialEq + 'static>(
    name: impl Into<SharedString>,
    options: impl IntoIterator<Item = T>,
    current: T,
    label: impl Fn(T) -> SharedString + 'static,
    on_choose: impl Fn(T, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let name = name.into();
    choice_from(Button::new(name.clone()).accessibility_label(name), options, current, label, on_choose)
}

/// Makes a button open such a list, and show the current option.
pub fn choice_from<T: Clone + PartialEq + 'static>(
    button: Button,
    options: impl IntoIterator<Item = T>,
    current: T,
    label: impl Fn(T) -> SharedString + 'static,
    on_choose: impl Fn(T, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let (options, on_choose) = (options.into_iter().collect::<Vec<_>>(), Rc::new(on_choose));
    opens_menu(button.label(label(current.clone())).dropdown_caret(true), move |menu, _, cx| {
        let menu = long_menu(menu, options.len(), cx);
        options.iter().fold(menu, |menu, option| {
            let (on_choose, option) = (on_choose.clone(), option.clone());
            let item = PopupMenuItem::new(label(option.clone())).checked(option == current);
            menu.item(item.on_click(move |_, window, cx| on_choose(option.clone(), window, cx)))
        })
    })
}
