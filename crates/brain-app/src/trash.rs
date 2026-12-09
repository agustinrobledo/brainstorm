//! The trash as the app shows it: the bottom bar's list of deleted nodes,
//! each brought back by a press, and the way to the daily backups.

use crate::activity;
use crate::boards;
use crate::canvas::Canvas;
use crate::inbox::{icon_of, title};
use crate::style::{Colors, Typography as _, len, space, text};
use crate::toolbar::{icon, menu_heading};
use brain_core::{BACKUP_DAYS, TRASH_DAYS, Trashed};
use gpui::{Context, Div, IntoElement, ParentElement as _, SharedString, Styled as _, div};
use std::time::{SystemTime, UNIX_EPOCH};

/// The list inside its popover: one row per deleted node, newest first,
/// which comes back where it was when pressed. Under it, the backups.
pub fn list(items: &[Trashed], c: &Colors, cx: &mut Context<Canvas>) -> Div {
    let list = div().flex().flex_col().p(len(space::XXS)).child(menu_heading("Trash", true, c));
    let list = if items.is_empty() {
        list.child(div().p(len(space::XS)).text_color(c.neutral_7).child(format!("Nothing deleted. Deleted things wait here {TRASH_DAYS} days.")))
    } else {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
        list.children(items.iter().enumerate().map(|(ix, item)| {
            let id = item.node.id.clone();
            boards::item(("trash", ix), c, cx, move |canvas, window, cx| canvas.untrash(&id, window, cx))
                .child(icon(icon_of(&item.node.kind), c.neutral_10))
                .child(div().flex_1().min_w_0().truncate().child(SharedString::from(title(&item.node))))
                // Deletion times are in seconds, the clock of `ago` in milliseconds.
                .child(div().flex_none().ml(len(space::S)).text_style(text::XS).text_color(c.neutral_7).child(activity::ago(item.deleted_at * 1000, now)))
                .into_any_element()
        }))
    };
    list.child(menu_heading("Backups", false, c)).child(
        boards::item("backups", c, cx, |canvas, _, cx| canvas.show_backups(cx))
            .child(div().flex_1().min_w_0().child(format!("A copy a day, the last {BACKUP_DAYS}")))
            .child(div().flex_none().text_style(text::XS).text_color(c.neutral_7).child("Show in Finder")),
    )
}
