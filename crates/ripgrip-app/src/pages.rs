//! Which rows of a table or a query are shown, and the buttons that lead to others.

use gpui_kit::{
    AnyElement, App, Window,
    assets::IconName,
    component::{
        Disableable as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        menu::PopupMenuItem,
    },
    prelude::*,
};
use ripgrip_db::{ResultSet, Window as RowWindow};

use crate::{
    action::grouped,
    language::tr,
    line_dialog::ask_for_number,
    settings::settings,
    theme::dp,
    widgets::{icon_button, opens_menu},
};

/// How many rows a page has. `None` is all of them.
type PageSize = Option<usize>;

const SIZES: [usize; 6] = [10, 100, 500, 1_000, 5_000, 10_000];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageMove {
    First,
    Previous,
    Next,
    Last,
    Reload,
    Size(PageSize),
    Count,
}

#[derive(Debug, Clone, Default)]
pub struct Pages {
    /// What the user has chosen here instead of the size in the settings.
    size: Option<PageSize>,
    /// The number of all rows, once they were counted.
    pub total: Option<String>,
    /// The user wants to see the last page as soon as the rows are counted.
    is_last_wanted: bool,
}

impl Pages {
    fn size(&self, cx: &App) -> PageSize {
        self.size.unwrap_or(Some(settings(cx).page_size))
    }

    pub fn window(&self, offset: usize, cx: &App) -> RowWindow {
        RowWindow { offset, limit: self.size(cx) }
    }

    /// The offset of the page that this leads to. Without one, the rows have to be counted first.
    pub fn follow(&mut self, movement: PageMove, shown: &ResultSet, cx: &App) -> Option<usize> {
        self.is_last_wanted = movement == PageMove::Last;
        match movement {
            PageMove::First => Some(0),
            PageMove::Previous => Some(shown.offset.saturating_sub(self.size(cx).unwrap_or(shown.offset))),
            // The user may have changed the size since this page was loaded.
            PageMove::Next => Some(shown.offset + shown.rows.len()),
            // More rows than were counted can be there by now.
            PageMove::Last => self.last(cx).filter(|last| *last != shown.offset),
            PageMove::Reload => Some(shown.offset),
            PageMove::Size(size) => {
                self.size = Some(size);
                Some(size.map_or(0, |size| shown.offset - shown.offset % size))
            }
            PageMove::Count => None,
        }
    }

    /// Returns the offset of the page that the user has waited for.
    pub fn counted(&mut self, total: String, cx: &App) -> Option<usize> {
        self.total = Some(total);
        let last = self.last(cx);
        last.filter(|_| std::mem::take(&mut self.is_last_wanted))
    }

    fn last(&self, cx: &App) -> Option<usize> {
        let (total, size) = (self.total.as_ref()?.parse::<usize>().ok()?, self.size(cx));
        Some(size.map_or(0, |size| total.saturating_sub(1) / size * size))
    }
}

/// Page buttons around a label, which has a menu. Not all data can be counted.
pub fn pager(
    pages: &Pages,
    result: &ResultSet,
    enabled: bool,
    can_count: bool,
    cx: &App,
    on_move: impl Fn(PageMove, &mut Window, &mut App) + Clone + 'static,
) -> AnyElement {
    let button = |icon, name, enabled, movement| {
        let on_move = on_move.clone();
        icon_button(icon, name, enabled, cx).on_click(move |_, window, cx| on_move(movement, window, cx))
    };
    let (back, forward) = (enabled && result.offset > 0, enabled && result.has_more);
    let (first, last) = ((back, PageMove::First), (forward, PageMove::Last));
    h_flex()
        .gap(dp(4.))
        .child(button(IconName::ChevronFirst, tr!("First Page"), first.0, first.1))
        .child(button(IconName::ChevronLeft, tr!("Previous Page"), back, PageMove::Previous))
        .child(size_menu(pages, result, enabled, can_count, cx, on_move.clone()))
        .child(button(IconName::ChevronRight, tr!("Next Page"), forward, PageMove::Next))
        .when(can_count, |bar| bar.child(button(IconName::ChevronLast, tr!("Last Page"), last.0, last.1)))
        .child(button(IconName::RefreshCw, tr!("Reload Page"), enabled, PageMove::Reload))
        .into_any_element()
}

/// Says which rows are here. Its menu has the sizes of a page.
fn size_menu<F: Fn(PageMove, &mut Window, &mut App) + Clone + 'static>(
    pages: &Pages,
    result: &ResultSet,
    enabled: bool,
    can_count: bool,
    cx: &App,
    on_move: F,
) -> impl IntoElement + use<F> {
    let (label, now) = (page_label(result, pages.total.as_deref()), pages.size(cx));
    let button = Button::new("page-size").ghost().compact().h(dp(22.)).px(dp(4.)).label(label).disabled(!enabled);
    opens_menu(button, move |menu, _, _| {
        let item = |label: String, movement: PageMove| {
            let on_move = on_move.clone();
            PopupMenuItem::new(label).on_click(move |_, window, cx| on_move(movement, window, cx))
        };
        let size = |label: String, size: PageSize| item(label, PageMove::Size(size)).checked(size == now);
        // One that the user has typed is in its place among the others.
        let mut sizes: Vec<_> = SIZES.into_iter().chain(now).collect();
        sizes.sort_unstable();
        sizes.dedup();
        let menu = match can_count {
            true => menu.item(item(tr!("Count All Rows").into(), PageMove::Count)).separator(),
            false => menu,
        };
        let menu = menu.label(tr!("Rows per page"));
        let menu = sizes.iter().fold(menu, |menu, &rows| menu.item(size(grouped(rows as u64), Some(rows))));
        let on_move = on_move.clone();
        let other = PopupMenuItem::new(tr!("Other…")).on_click(move |_, window, cx| {
            let (on_move, now) = (on_move.clone(), now.map(|now| now.to_string()).unwrap_or_default());
            ask_for_number(tr!("Rows per page"), now, window, cx, move |rows, window, cx| {
                on_move(PageMove::Size(Some(rows)), window, cx);
            });
        });
        menu.item(size(tr!("All").into(), None)).item(other)
    })
}

/// "1-500 of 501+", or the exact number of rows once it is known.
pub fn page_label(result: &ResultSet, total: Option<&str>) -> String {
    let (offset, rows) = (result.offset, result.rows.len());
    if rows == 0 {
        return tr!("0 rows").into();
    }
    let of = match total {
        Some(total) => total.to_owned(),
        None if result.has_more => format!("{}+", offset + rows),
        None => (offset + rows).to_string(),
    };
    tr!("{first}-{last} of {all}", first = offset + 1, last = offset + rows, all = of)
}
