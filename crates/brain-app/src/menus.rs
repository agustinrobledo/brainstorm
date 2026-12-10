//! The menu bar. Every command it lists is an action the canvas or the app
//! already handles; the shortcut beside each comes from that action's key
//! binding. Board and view items depend on the open board, so the canvas
//! rebuilds the bar whenever `Live` changes. GPUI draws no menu bar off
//! macOS; there `app_menu` shows this same bar from a button in the top bar.

use crate::align::{Align, Axis};
use crate::canvas::{
    ActualSize, AlignSelection, ConnectSelected, DeleteBoard, DeleteSelected, DistributeSelection, Export, ExportAs, FitAll,
    GoToView, GroupSelected, NewBoard, NewNote, NextView, OrganizeByTopic, PreviousView, RenameBoard, SaveView, SwitchBoard,
    ThinkAboutSelection, ToggleActivity, ToggleInbox, ToggleMinimap, TogglePalette, ToggleSettings, ToggleShortcuts, ToggleTrash,
    ToggleViews, ZoomIn, ZoomOut,
};
use crate::keys::binding;
use brain_core::VIEW_SLOTS;
use gpui::{App, Menu, MenuItem, OsAction, SystemMenuType, actions};
use gpui_component::input::{Copy, Cut, Paste, Redo, SelectAll, Undo};

actions!(app, [Quit, Hide, HideOthers, ShowAll, QuickCapture, MinimizeWindow, ZoomWindow]);

/// What the menu bar lists that changes while the app runs.
#[derive(PartialEq)]
pub struct Live {
    /// Board names, in the order ⌘1 to ⌘9 opens them.
    pub boards: Vec<String>,
    /// Which of `boards` is open.
    pub board: Option<usize>,
    /// The open board's saved views: slot and shown name.
    pub views: Vec<(u8, String)>,
    pub minimap: bool,
}

/// Binds the app-wide keys and handles the app-wide actions.
pub fn install(cx: &mut App) {
    cx.bind_keys([
        binding("secondary-q", Quit, None, cx),
        binding("secondary-m", MinimizeWindow, None, cx),
        // Taken system-wide by the global hotkey, so this one only labels the menu item.
        binding("ctrl-alt-space", QuickCapture, None, cx),
    ]);
    // Hiding is macOS's: Windows has no app to hide, and GPUI there panics on
    // hiding the others.
    #[cfg(target_os = "macos")]
    cx.bind_keys([binding("secondary-h", Hide, None, cx), binding("alt-secondary-h", HideOthers, None, cx)]);
    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.on_action(|_: &Hide, cx| cx.hide());
    cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
    cx.on_action(|_: &ShowAll, cx| cx.unhide_other_apps());
    cx.on_action(|_: &QuickCapture, cx| crate::capture::toggle(cx));
    cx.on_action(|_: &MinimizeWindow, cx| {
        if let Some(window) = cx.active_window() {
            window.update(cx, |_, window, _| window.minimize_window()).ok();
        }
    });
    cx.on_action(|_: &ZoomWindow, cx| {
        if let Some(window) = cx.active_window() {
            window.update(cx, |_, window, _| window.zoom_window()).ok();
        }
    });
}

pub fn bar(live: &Live) -> Vec<Menu> {
    let boards = live
        .boards
        .iter()
        .enumerate()
        .map(|(ix, name)| MenuItem::action(name.clone(), SwitchBoard(ix)).checked(live.board == Some(ix)));
    let go_to = live.views.iter().map(|(slot, name)| MenuItem::action(name.clone(), GoToView(*slot)));
    let save_into = (1..=VIEW_SLOTS).map(|slot| {
        let name = live.views.iter().find(|(s, _)| *s == slot).map_or_else(|| format!("Slot {slot}"), |(_, name)| name.clone());
        MenuItem::action(name, SaveView(slot))
    });
    let align = Align::ALL.into_iter().map(|how| MenuItem::action(format!("Align {}", how.label()), AlignSelection(how)));

    let mut app = vec![MenuItem::action("Settings…", ToggleSettings), MenuItem::separator()];
    // Hiding apps and the Services menu are macOS's own.
    if cfg!(target_os = "macos") {
        app.extend([
            MenuItem::action("Hide Brainstorm", Hide),
            MenuItem::action("Hide Others", HideOthers),
            MenuItem::action("Show All", ShowAll),
            MenuItem::separator(),
            MenuItem::os_submenu("Services", SystemMenuType::Services),
            MenuItem::separator(),
        ]);
    }
    app.push(MenuItem::action("Quit Brainstorm", Quit));

    vec![
        Menu::new("Brainstorm").items(app),
        Menu::new("File").items([
            MenuItem::action("New Note", NewNote),
            MenuItem::action("Quick Capture", QuickCapture),
            MenuItem::separator(),
            MenuItem::submenu(Menu::new("Export").items([
                MenuItem::action("Markdown Folder…", ExportAs(Export::Markdown)),
                MenuItem::action("PNG Image…", ExportAs(Export::Png)),
                MenuItem::action("PDF…", ExportAs(Export::Pdf)),
            ])),
        ]),
        Menu::new("Edit").items([
            MenuItem::os_action("Undo", Undo, OsAction::Undo),
            MenuItem::os_action("Redo", Redo, OsAction::Redo),
            MenuItem::separator(),
            MenuItem::os_action("Cut", Cut, OsAction::Cut),
            MenuItem::os_action("Copy", Copy, OsAction::Copy),
            MenuItem::os_action("Paste", Paste, OsAction::Paste),
            MenuItem::action("Delete", DeleteSelected),
            MenuItem::os_action("Select All", SelectAll, OsAction::SelectAll),
            MenuItem::separator(),
            MenuItem::action("Search Every Board…", TogglePalette),
        ]),
        Menu::new("View").items([
            MenuItem::action("Zoom In", ZoomIn),
            MenuItem::action("Zoom Out", ZoomOut),
            MenuItem::action("Actual Size", ActualSize),
            MenuItem::action("Fit All", FitAll),
            MenuItem::separator(),
            MenuItem::action("Minimap", ToggleMinimap).checked(live.minimap),
            MenuItem::separator(),
            MenuItem::action("Inbox", ToggleInbox),
            MenuItem::action("Activity", ToggleActivity),
            MenuItem::action("Trash", ToggleTrash),
            MenuItem::separator(),
            MenuItem::action("Saved Views", ToggleViews),
            MenuItem::action("Previous View", PreviousView),
            MenuItem::action("Next View", NextView),
            MenuItem::submenu(Menu::new("Go to View").items(go_to).disabled(live.views.is_empty())),
            MenuItem::submenu(Menu::new("Save View").items(save_into)),
        ]),
        Menu::new("Board").items(
            boards.chain([
                MenuItem::separator(),
                MenuItem::action("New Board", NewBoard),
                MenuItem::action("Rename Board…", RenameBoard),
                MenuItem::action("Delete Board…", DeleteBoard).disabled(live.boards.len() <= 1),
            ]),
        ),
        Menu::new("Arrange").items(
            [MenuItem::action("Connect", ConnectSelected), MenuItem::action("Group", GroupSelected), MenuItem::separator()]
                .into_iter()
                .chain(align)
                .chain([
                    MenuItem::separator(),
                    MenuItem::action("Distribute Horizontally", DistributeSelection(Axis::X)),
                    MenuItem::action("Distribute Vertically", DistributeSelection(Axis::Y)),
                ]),
        ),
        Menu::new("Claude").items([
            MenuItem::action("Ask Claude…", ThinkAboutSelection),
            MenuItem::action("Organize by Topic", OrganizeByTopic),
        ]),
        Menu::new("Window").items([
            MenuItem::action("Minimize", MinimizeWindow),
            MenuItem::action(if cfg!(target_os = "macos") { "Zoom" } else { "Maximize" }, ZoomWindow),
        ]),
        Menu::new("Help").items([MenuItem::action("Keyboard Shortcuts", ToggleShortcuts)]),
    ]
}
