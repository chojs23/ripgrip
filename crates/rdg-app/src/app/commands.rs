//! What the keys and the menus of the main window can do.

use gpui_kit::{
    Menu, MenuItem, OsAction, actions,
    component::input::{Copy, Cut, GoToDefinition, Paste, Redo, SelectAll, Undo},
};

use crate::{
    app::NAME,
    editor::{
        ExtendSelection, FoldAll, Format, NextProblem, PreviousProblem, Rename, ReverseLines, SaveTemplate,
        ShowChanges, ShowDescription, ShowStatements, ShrinkSelection, SortLines, SurroundWith, ToggleBlockComment,
        ToggleColumns, ToggleComment, UnfoldAll,
    },
    keys::{Area, Command},
    language::tr,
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
        FindInData,
        FindInFiles,
        ReplaceInFiles,
        CompareClipboard,
        CompareWith,
        ShowVersions,
        ShowFiles,
        AttachFolder,
        CopyPath,
        ShowInFileManager,
        ShowBookmarks,
        ToggleBookmark,
        NextBookmark,
        PreviousBookmark,
        ShowStructure,
        ShowProblems,
        ShowNotifications,
        HidePanel,
        HideAllPanels,
        FullScreen,
        FocusMode,
        Present,
        WrapLines,
        ShowSpaces,
        PasteEarlier,
        SelectInExplorer,
        GoToName,
        FindCommand,
        ShowRecent,
        SwitchTab,
        Back,
        Forward,
        LastEdit,
        OpenSettings,
        ExportSettings,
        ImportSettings,
        ShowAbout,
        ShowLog,
        SaveReport,
        ShowShortcuts,
        OpenTemplates,
        OpenCsvFormats,
        Run,
        ChooseRun,
        ResultsInEditor,
        Explain,
        ShowHistory,
        ShowSqlLog,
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

/// Makes SQL and data larger or smaller.
#[derive(Debug, Clone, Copy, PartialEq, Eq, gpui_kit::Action)]
#[action(namespace = app, no_json)]
pub enum TextSize {
    Larger,
    Smaller,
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
    let (larger_text, smaller_text) =
        if cfg!(target_os = "macos") { ("ctrl->", "ctrl-<") } else { ("ctrl-shift-.", "ctrl-shift-,") };
    let full_screen = if cfg!(target_os = "macos") { "ctrl-cmd-f" } else { "f11" };
    // Elsewhere, DataGrip has F11 for it, which is the key for a full screen in most apps.
    let bookmark = if cfg!(target_os = "macos") { "f3" } else { "ctrl-f2" };
    vec![
        Command::new(area, "console.new", "New Query Console", "secondary-shift-l", NewConsole),
        Command::new(area, "file.open", "Open SQL File", "secondary-o", OpenFile),
        Command::new(area, "file.attach", "Attach Folder", None, AttachFolder),
        Command::new(area, "file.copy-path", "Copy Path", "secondary-shift-c", CopyPath),
        Command::new(area, "file.show", "Show in File Manager", None, ShowInFileManager),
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
        Command::new(area, "find-in-files", "Find in Files", "secondary-shift-f", FindInFiles),
        Command::new(area, "find-in-data", "Find in Data", "secondary-alt-shift-f", FindInData),
        Command::new(area, "compare.clipboard", "Compare with Clipboard", None, CompareClipboard),
        Command::new(area, "compare", "Compare With", None, CompareWith),
        Command::new(area, "versions", "Earlier Versions", None, ShowVersions),
        Command::new(area, "replace-in-files", "Replace in Files", "secondary-shift-r", ReplaceInFiles),
        Command::new(area, "commands", "Find Command", "secondary-shift-a", FindCommand),
        Command::new(area, "recent", "Recent Tabs and Files", "secondary-e", ShowRecent),
        Command::new(area, "switcher", "Switch Tab", "ctrl-tab", SwitchTab),
        Command::new(area, "back", "Back", back, Back),
        Command::new(area, "forward", "Forward", forward, Forward),
        Command::new(area, "last-edit", "Last Edit Location", "secondary-shift-backspace", LastEdit),
        Command::new(area, "explorer", "Database Explorer", "secondary-1", ToggleExplorer),
        Command::new(area, "files", "Files", None, ShowFiles),
        Command::new(area, "bookmarks", "Bookmarks", "secondary-2", ShowBookmarks),
        Command::new(area, "bookmark", "Toggle Bookmark", bookmark, ToggleBookmark),
        Command::new(area, "bookmark.next", "Next Bookmark", None, NextBookmark),
        Command::new(area, "bookmark.previous", "Previous Bookmark", None, PreviousBookmark),
        Command::new(area, "structure", "Structure", "secondary-7", ShowStructure),
        Command::new(area, "problems", "Problems", "secondary-6", ShowProblems),
        Command::new(area, "notifications", "Notifications", None, ShowNotifications),
        Command::new(area, "panel.hide", "Hide Panel", "shift-escape", HidePanel),
        Command::new(area, "panels.hide", "Hide All Panels", "secondary-shift-f12", HideAllPanels),
        Command::new(area, "full-screen", "Full Screen", full_screen, FullScreen),
        Command::new(area, "focus-mode", "Focus Mode", None, FocusMode),
        Command::new(area, "present", "Presentation Mode", None, Present),
        Command::new(area, "explorer.select", "Select in Explorer", "alt-f1", SelectInExplorer),
        Command::new(area, "run", "Execute or Submit", "secondary-enter", Run),
        Command::new(area, "run.choose", "Choose What to Execute", None, ChooseRun),
        Command::new(area, "run.results-in-editor", "Results Below Their Statements", None, ResultsInEditor),
        Command::new(area, "explain", "Explain Plan", "secondary-shift-e", Explain),
        Command::new(area, "history", "Query History", "secondary-alt-e", ShowHistory),
        Command::new(area, "sql-log", "SQL Log", None, ShowSqlLog),
        Command::new(area, "reload", "Reload Page", "secondary-r", Reload),
        Command::new(area, "zoom.in", "Zoom In", larger, Zoom::In),
        Command::new(area, "zoom.out", "Zoom Out", smaller, Zoom::Out),
        Command::new(area, "zoom.reset", "Actual Size", reset, Zoom::Reset),
        Command::new(area, "paste-earlier", "Paste from History", "secondary-shift-v", PasteEarlier),
        Command::new(area, "text.larger", "Larger SQL and Data", larger_text, TextSize::Larger),
        Command::new(area, "text.smaller", "Smaller SQL and Data", smaller_text, TextSize::Smaller),
        Command::new(area, "text.reset", "Usual Size of SQL and Data", None, TextSize::Reset),
        Command::new(area, "wrap-lines", "Wrap Long Lines", "alt-z", WrapLines),
        Command::new(area, "show-spaces", "Show Spaces", None, ShowSpaces),
        Command::new(area, "settings.export", "Export Settings", None, ExportSettings),
        Command::new(area, "settings.import", "Import Settings", None, ImportSettings),
        Command::new(area, "shortcuts", "Keyboard Shortcuts", None, ShowShortcuts),
        Command::new(area, "log", "Show Log File", None, ShowLog),
        Command::new(area, "report", "Save Diagnostic Report", None, SaveReport),
        Command::new(area, "about", "About ripgrip", None, ShowAbout),
        Command::new(area, "settings", "Settings", "secondary-,", OpenSettings),
    ]
}

/// Whether the menus are in the window. On macOS they are at the top of the screen, where tests
/// cannot reach them. So tests have them in the window on every system.
pub const MENUS_IN_WINDOW: bool = cfg!(any(test, not(target_os = "macos")));

pub fn menus() -> Vec<Menu> {
    let mut file = vec![
        MenuItem::action(tr!("New Query Console"), NewConsole),
        MenuItem::action(tr!("Open SQL File…"), OpenFile),
        MenuItem::action(tr!("Attach Folder…"), AttachFolder),
        MenuItem::action(tr!("Recent Tabs and Files…"), ShowRecent),
        MenuItem::separator(),
        MenuItem::action(tr!("Save"), Save),
        MenuItem::action(tr!("Save As…"), SaveAs),
        MenuItem::separator(),
        MenuItem::action(tr!("Copy Path"), CopyPath),
        MenuItem::action(tr!("Show in File Manager"), ShowInFileManager),
        MenuItem::separator(),
        MenuItem::action(tr!("CSV Formats…"), OpenCsvFormats),
        MenuItem::separator(),
        MenuItem::action(tr!("Export Settings…"), ExportSettings),
        MenuItem::action(tr!("Import Settings…"), ImportSettings),
        MenuItem::separator(),
        MenuItem::action(tr!("Close Tab"), CloseTab),
    ];
    let mut menus = Vec::new();
    if MENUS_IN_WINDOW {
        file.extend([
            MenuItem::separator(),
            MenuItem::action(tr!("Settings…"), OpenSettings),
            MenuItem::separator(),
            MenuItem::action(tr!("Exit"), Quit),
        ]);
    } else {
        menus.push(Menu::new(NAME).items([
            MenuItem::action(tr!("About ripgrip"), ShowAbout),
            MenuItem::separator(),
            MenuItem::action(tr!("Settings…"), OpenSettings),
            MenuItem::separator(),
            MenuItem::action(tr!("Hide ripgrip"), Hide),
            MenuItem::action(tr!("Hide Others"), HideOthers),
            MenuItem::separator(),
            MenuItem::action(tr!("Quit ripgrip"), Quit),
        ]));
    }
    menus.extend([
        Menu::new(tr!("File")).items(file),
        Menu::new(tr!("Edit")).items([
            MenuItem::os_action(tr!("Undo"), Undo, OsAction::Undo),
            MenuItem::os_action(tr!("Redo"), Redo, OsAction::Redo),
            MenuItem::separator(),
            MenuItem::os_action(tr!("Cut"), Cut, OsAction::Cut),
            MenuItem::os_action(tr!("Copy"), Copy, OsAction::Copy),
            MenuItem::os_action(tr!("Paste"), Paste, OsAction::Paste),
            MenuItem::action(tr!("Paste from History…"), PasteEarlier),
            MenuItem::os_action(tr!("Select All"), SelectAll, OsAction::SelectAll),
            MenuItem::action(tr!("Column Selection Mode"), ToggleColumns),
            MenuItem::separator(),
            MenuItem::action(tr!("Find in Files…"), FindInFiles),
            MenuItem::action(tr!("Replace in Files…"), ReplaceInFiles),
            MenuItem::action(tr!("Find in Data…"), FindInData),
            MenuItem::separator(),
            MenuItem::action(tr!("Compare with Clipboard"), CompareClipboard),
            MenuItem::action(tr!("Compare With…"), CompareWith),
            MenuItem::action(tr!("Earlier Versions…"), ShowVersions),
        ]),
        Menu::new(tr!("Code")).items([
            MenuItem::action(tr!("Comment with Line Comment"), ToggleComment),
            MenuItem::action(tr!("Comment with Block Comment"), ToggleBlockComment),
            MenuItem::action(tr!("Format SQL"), Format),
            MenuItem::separator(),
            MenuItem::action(tr!("Show Quick Changes"), ShowChanges),
            MenuItem::action(tr!("Surround With…"), SurroundWith),
            MenuItem::action(tr!("Show Description"), ShowDescription),
            MenuItem::action(tr!("Rename"), Rename),
            MenuItem::action(tr!("Extend Selection"), ExtendSelection),
            MenuItem::action(tr!("Shrink Selection"), ShrinkSelection),
            MenuItem::separator(),
            MenuItem::action(tr!("Sort Lines"), SortLines),
            MenuItem::action(tr!("Reverse Lines"), ReverseLines),
            MenuItem::separator(),
            MenuItem::action(tr!("Fold All"), FoldAll),
            MenuItem::action(tr!("Unfold All"), UnfoldAll),
            MenuItem::separator(),
            MenuItem::action(tr!("Save as Template…"), SaveTemplate),
            MenuItem::action(tr!("Statement Templates…"), OpenTemplates),
        ]),
        Menu::new(tr!("View")).items([
            MenuItem::action(tr!("Database Explorer"), ToggleExplorer),
            MenuItem::action(tr!("Files"), ShowFiles),
            MenuItem::action(tr!("Bookmarks"), ShowBookmarks),
            MenuItem::action(tr!("Structure"), ShowStructure),
            MenuItem::action(tr!("Problems"), ShowProblems),
            MenuItem::action(tr!("Notifications"), ShowNotifications),
            MenuItem::separator(),
            MenuItem::action(tr!("Hide Panel"), HidePanel),
            MenuItem::action(tr!("Hide All Panels"), HideAllPanels),
            MenuItem::separator(),
            MenuItem::action(tr!("Zoom In"), Zoom::In),
            MenuItem::action(tr!("Zoom Out"), Zoom::Out),
            MenuItem::action(tr!("Actual Size"), Zoom::Reset),
            MenuItem::separator(),
            MenuItem::action(tr!("Larger SQL and Data"), TextSize::Larger),
            MenuItem::action(tr!("Smaller SQL and Data"), TextSize::Smaller),
            MenuItem::action(tr!("Usual Size of SQL and Data"), TextSize::Reset),
            MenuItem::separator(),
            MenuItem::action(tr!("Wrap Long Lines"), WrapLines),
            MenuItem::action(tr!("Show Spaces"), ShowSpaces),
            MenuItem::separator(),
            MenuItem::action(tr!("Full Screen"), FullScreen),
            MenuItem::action(tr!("Focus Mode"), FocusMode),
            MenuItem::action(tr!("Presentation Mode"), Present),
        ]),
        Menu::new(tr!("Navigate")).items([
            MenuItem::action(tr!("Go to…"), GoToName),
            MenuItem::action(tr!("Find Command…"), FindCommand),
            MenuItem::action(tr!("Switch Tab…"), SwitchTab),
            MenuItem::separator(),
            MenuItem::action(tr!("Back"), Back),
            MenuItem::action(tr!("Forward"), Forward),
            MenuItem::action(tr!("Last Edit Location"), LastEdit),
            MenuItem::separator(),
            MenuItem::action(tr!("Go to Line…"), GoToLine),
            MenuItem::action(tr!("Go to Statement…"), ShowStatements),
            MenuItem::action(tr!("Go to Definition"), GoToDefinition),
            MenuItem::separator(),
            MenuItem::action(tr!("Next Problem"), NextProblem),
            MenuItem::action(tr!("Previous Problem"), PreviousProblem),
            MenuItem::separator(),
            MenuItem::action(tr!("Toggle Bookmark"), ToggleBookmark),
            MenuItem::action(tr!("Next Bookmark"), NextBookmark),
            MenuItem::action(tr!("Previous Bookmark"), PreviousBookmark),
            MenuItem::separator(),
            MenuItem::action(tr!("Select in Explorer"), SelectInExplorer),
        ]),
        Menu::new(tr!("Run")).items([
            MenuItem::action(tr!("Execute or Submit"), Run),
            MenuItem::action(tr!("Choose What to Execute"), ChooseRun),
            MenuItem::action(tr!("Results Below Their Statements"), ResultsInEditor),
            MenuItem::action(tr!("Explain Plan"), Explain),
            MenuItem::action(tr!("Query History"), ShowHistory),
            MenuItem::action(tr!("SQL Log"), ShowSqlLog),
            MenuItem::action(tr!("Reload Page"), Reload),
        ]),
        Menu::new(tr!("Window")).items([
            MenuItem::action(tr!("Minimize"), Minimize),
            MenuItem::separator(),
            MenuItem::action(tr!("Next Tab"), NextTab),
            MenuItem::action(tr!("Previous Tab"), PreviousTab),
            MenuItem::separator(),
            MenuItem::submenu(Menu::new(tr!("Split")).items([
                MenuItem::action(tr!("Split and Move Right"), SplitRight),
                MenuItem::action(tr!("Split and Move Down"), SplitDown),
                MenuItem::action(tr!("Move to Opposite Group"), MoveToNextSplit),
                MenuItem::separator(),
                MenuItem::action(tr!("Next Split"), NextSplit),
                MenuItem::action(tr!("Previous Split"), PreviousSplit),
                MenuItem::separator(),
                MenuItem::action(tr!("Change Split Direction"), TurnSplit),
                MenuItem::action(tr!("Unsplit"), Unsplit),
                MenuItem::action(tr!("Unsplit All"), UnsplitAll),
            ])),
            MenuItem::action(tr!("Open Tab in New Window"), ChangeWindow),
            MenuItem::separator(),
            MenuItem::action(tr!("Pin Tab"), PinTab),
            MenuItem::action(tr!("Reopen Closed Tab"), ReopenTab),
            MenuItem::separator(),
            MenuItem::action(tr!("Close Other Tabs"), CloseOtherTabs),
            MenuItem::action(tr!("Close All Tabs"), CloseAllTabs),
        ]),
    ]);
    let mut help = vec![
        MenuItem::action(tr!("Find Command…"), FindCommand),
        MenuItem::action(tr!("Keyboard Shortcuts"), ShowShortcuts),
        MenuItem::separator(),
        MenuItem::action(tr!("Show Log File"), ShowLog),
        MenuItem::action(tr!("Save Diagnostic Report…"), SaveReport),
    ];
    if MENUS_IN_WINDOW {
        help.extend([MenuItem::separator(), MenuItem::action(tr!("About ripgrip"), ShowAbout)]);
    }
    menus.push(Menu::new(tr!("Help")).items(help));
    menus
}
