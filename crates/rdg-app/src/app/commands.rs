//! What the keys and the menus of the main window can do.

use gpui_kit::{
    Menu, MenuItem, OsAction, actions,
    component::input::{Copy, Cut, GoToDefinition, Paste, Redo, SelectAll, Undo},
};

use crate::{
    app::NAME,
    editor::{
        ExtendSelection, FoldAll, Format, Rename, SaveTemplate, ShowChanges, ShowDescription, ShowStatements,
        ShrinkSelection, ToggleComment, UnfoldAll,
    },
    keys::{Area, Command},
    line_dialog::GoToLine,
};

actions!(
    app,
    [
        NewConsole,
        CloseTab,
        CloseOtherTabs,
        CloseAllTabs,
        ReopenTab,
        PinTab,
        NextTab,
        PreviousTab,
        SplitRight,
        SplitDown,
        MoveToNextSplit,
        NextSplit,
        PreviousSplit,
        TurnSplit,
        Unsplit,
        UnsplitAll,
        ChangeWindow,
        ToggleExplorer,
        SelectInExplorer,
        GoToName,
        FindCommand,
        ShowRecent,
        SwitchTab,
        Back,
        Forward,
        LastEdit,
        OpenSettings,
        OpenTemplates,
        Run,
        Explain,
        ShowHistory,
        Reload,
        OpenFile,
        Save,
        SaveAs,
        Quit,
        Hide,
        HideOthers,
        Minimize
    ]
);

/// Makes everything larger or smaller.
#[derive(Debug, Clone, Copy, PartialEq, Eq, gpui_kit::Action)]
#[action(namespace = app, no_json)]
pub enum Zoom {
    In,
    Out,
    Reset,
}

pub fn commands() -> Vec<Command> {
    let area = Area::Window;
    // Each system has its own habit. Cmd+Shift+] arrives as Cmd+}.
    let (next_tab, previous_tab) =
        if cfg!(target_os = "macos") { ("cmd-}", "cmd-{") } else { ("ctrl-pagedown", "ctrl-pageup") };
    // Elsewhere, Alt+Tab goes to another window.
    let (next_split, previous_split) =
        if cfg!(target_os = "macos") { (Some("alt-tab"), Some("alt-shift-tab")) } else { (None, None) };
    let (back, forward) =
        if cfg!(target_os = "macos") { ("cmd-[", "cmd-]") } else { ("ctrl-alt-left", "ctrl-alt-right") };
    let (larger, smaller, reset) = match cfg!(target_os = "macos") {
        true => ("ctrl-alt-=", "ctrl-alt--", "ctrl-alt-0"),
        false => ("alt-shift-=", "alt-shift--", "alt-shift-0"),
    };
    vec![
        Command::new(area, "console.new", "New Query Console", "secondary-shift-l", NewConsole),
        Command::new(area, "file.open", "Open SQL File", "secondary-o", OpenFile),
        Command::new(area, "file.save", "Save", "secondary-s", Save),
        Command::new(area, "file.save-as", "Save As", "secondary-shift-s", SaveAs),
        Command::new(area, "tab.close", "Close Tab", "secondary-w", CloseTab),
        Command::new(area, "tab.close-others", "Close Other Tabs", None, CloseOtherTabs),
        Command::new(area, "tab.close-all", "Close All Tabs", None, CloseAllTabs),
        Command::new(area, "tab.reopen", "Reopen Closed Tab", "secondary-shift-t", ReopenTab),
        Command::new(area, "tab.pin", "Pin Tab", None, PinTab),
        Command::new(area, "tab.next", "Next Tab", next_tab, NextTab),
        Command::new(area, "tab.previous", "Previous Tab", previous_tab, PreviousTab),
        Command::new(area, "split.right", "Split and Move Right", None, SplitRight),
        Command::new(area, "split.down", "Split and Move Down", None, SplitDown),
        Command::new(area, "split.move", "Move to Opposite Group", None, MoveToNextSplit),
        Command::new(area, "split.next", "Next Split", next_split, NextSplit),
        Command::new(area, "split.previous", "Previous Split", previous_split, PreviousSplit),
        Command::new(area, "split.turn", "Change Split Direction", None, TurnSplit),
        Command::new(area, "split.join", "Unsplit", None, Unsplit),
        Command::new(area, "split.join-all", "Unsplit All", None, UnsplitAll),
        Command::new(area, "tab.window", "Open Tab in New Window", "shift-f4", ChangeWindow),
        Command::new(area, "go-to", "Go to", "secondary-p", GoToName),
        Command::new(area, "commands", "Find Command", "secondary-shift-a", FindCommand),
        Command::new(area, "recent", "Recent Tabs and Files", "secondary-e", ShowRecent),
        Command::new(area, "switcher", "Switch Tab", "ctrl-tab", SwitchTab),
        Command::new(area, "back", "Back", back, Back),
        Command::new(area, "forward", "Forward", forward, Forward),
        Command::new(area, "last-edit", "Last Edit Location", "secondary-shift-backspace", LastEdit),
        Command::new(area, "explorer", "Database Explorer", "secondary-1", ToggleExplorer),
        Command::new(area, "explorer.select", "Select in Explorer", "alt-f1", SelectInExplorer),
        Command::new(area, "run", "Execute or Submit", "secondary-enter", Run),
        Command::new(area, "explain", "Explain Plan", "secondary-shift-e", Explain),
        Command::new(area, "history", "Query History", "secondary-alt-e", ShowHistory),
        Command::new(area, "reload", "Reload Page", "secondary-r", Reload),
        Command::new(area, "zoom.in", "Zoom In", larger, Zoom::In),
        Command::new(area, "zoom.out", "Zoom Out", smaller, Zoom::Out),
        Command::new(area, "zoom.reset", "Actual Size", reset, Zoom::Reset),
        Command::new(area, "settings", "Settings", "secondary-,", OpenSettings),
    ]
}

/// Whether the menus are in the window. On macOS they are at the top of the screen, where tests
/// cannot reach them. So tests have them in the window on every system.
pub const MENUS_IN_WINDOW: bool = cfg!(any(test, not(target_os = "macos")));

pub fn menus() -> Vec<Menu> {
    let mut file = vec![
        MenuItem::action("New Query Console", NewConsole),
        MenuItem::action("Open SQL File…", OpenFile),
        MenuItem::action("Recent Tabs and Files…", ShowRecent),
        MenuItem::separator(),
        MenuItem::action("Save", Save),
        MenuItem::action("Save As…", SaveAs),
        MenuItem::separator(),
        MenuItem::action("Close Tab", CloseTab),
    ];
    let mut menus = Vec::new();
    if MENUS_IN_WINDOW {
        file.extend([
            MenuItem::separator(),
            MenuItem::action("Settings…", OpenSettings),
            MenuItem::separator(),
            MenuItem::action("Exit", Quit),
        ]);
    } else {
        menus.push(Menu::new(NAME).items([
            MenuItem::action("Settings…", OpenSettings),
            MenuItem::separator(),
            MenuItem::action("Hide ripgrip", Hide),
            MenuItem::action("Hide Others", HideOthers),
            MenuItem::separator(),
            MenuItem::action("Quit ripgrip", Quit),
        ]));
    }
    menus.extend([
        Menu::new("File").items(file),
        Menu::new("Edit").items([
            MenuItem::os_action("Undo", Undo, OsAction::Undo),
            MenuItem::os_action("Redo", Redo, OsAction::Redo),
            MenuItem::separator(),
            MenuItem::os_action("Cut", Cut, OsAction::Cut),
            MenuItem::os_action("Copy", Copy, OsAction::Copy),
            MenuItem::os_action("Paste", Paste, OsAction::Paste),
            MenuItem::os_action("Select All", SelectAll, OsAction::SelectAll),
        ]),
        Menu::new("Code").items([
            MenuItem::action("Comment with Line Comment", ToggleComment),
            MenuItem::action("Format SQL", Format),
            MenuItem::separator(),
            MenuItem::action("Show Quick Changes", ShowChanges),
            MenuItem::action("Show Description", ShowDescription),
            MenuItem::action("Rename", Rename),
            MenuItem::action("Extend Selection", ExtendSelection),
            MenuItem::action("Shrink Selection", ShrinkSelection),
            MenuItem::separator(),
            MenuItem::action("Fold All", FoldAll),
            MenuItem::action("Unfold All", UnfoldAll),
            MenuItem::separator(),
            MenuItem::action("Save as Template…", SaveTemplate),
            MenuItem::action("Statement Templates…", OpenTemplates),
        ]),
        Menu::new("View").items([
            MenuItem::action("Database Explorer", ToggleExplorer),
            MenuItem::separator(),
            MenuItem::action("Zoom In", Zoom::In),
            MenuItem::action("Zoom Out", Zoom::Out),
            MenuItem::action("Actual Size", Zoom::Reset),
        ]),
        Menu::new("Navigate").items([
            MenuItem::action("Go to…", GoToName),
            MenuItem::action("Find Command…", FindCommand),
            MenuItem::action("Switch Tab…", SwitchTab),
            MenuItem::separator(),
            MenuItem::action("Back", Back),
            MenuItem::action("Forward", Forward),
            MenuItem::action("Last Edit Location", LastEdit),
            MenuItem::separator(),
            MenuItem::action("Go to Line…", GoToLine),
            MenuItem::action("Go to Statement…", ShowStatements),
            MenuItem::action("Go to Definition", GoToDefinition),
            MenuItem::action("Select in Explorer", SelectInExplorer),
        ]),
        Menu::new("Run").items([
            MenuItem::action("Execute or Submit", Run),
            MenuItem::action("Explain Plan", Explain),
            MenuItem::action("Query History", ShowHistory),
            MenuItem::action("Reload Page", Reload),
        ]),
        Menu::new("Window").items([
            MenuItem::action("Minimize", Minimize),
            MenuItem::separator(),
            MenuItem::action("Next Tab", NextTab),
            MenuItem::action("Previous Tab", PreviousTab),
            MenuItem::separator(),
            MenuItem::submenu(Menu::new("Split").items([
                MenuItem::action("Split and Move Right", SplitRight),
                MenuItem::action("Split and Move Down", SplitDown),
                MenuItem::action("Move to Opposite Group", MoveToNextSplit),
                MenuItem::separator(),
                MenuItem::action("Next Split", NextSplit),
                MenuItem::action("Previous Split", PreviousSplit),
                MenuItem::separator(),
                MenuItem::action("Change Split Direction", TurnSplit),
                MenuItem::action("Unsplit", Unsplit),
                MenuItem::action("Unsplit All", UnsplitAll),
            ])),
            MenuItem::action("Open Tab in New Window", ChangeWindow),
            MenuItem::separator(),
            MenuItem::action("Pin Tab", PinTab),
            MenuItem::action("Reopen Closed Tab", ReopenTab),
            MenuItem::separator(),
            MenuItem::action("Close Other Tabs", CloseOtherTabs),
            MenuItem::action("Close All Tabs", CloseAllTabs),
        ]),
    ]);
    menus
}
