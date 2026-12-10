//! Shortcuts on every platform. Bindings write ⌘ as `secondary`, which GPUI
//! resolves to ⌘ on macOS and Ctrl elsewhere. Labels are written as macOS
//! writes them and spelled out elsewhere: ⇧⌘J reads Ctrl+Shift+J.

use gpui::{Action, App, KeyBinding, KeyBindingContextPredicate, OperatingSystem, SharedString};
use std::borrow::Cow;

/// A binding for `keys`, whose `secondary-` is ⌘ on macOS and Ctrl elsewhere.
pub fn binding<A: Action>(keys: &str, action: A, context: Option<&str>, cx: &App) -> KeyBinding {
    let context = context.map(|context| KeyBindingContextPredicate::parse(context).unwrap().into());
    KeyBinding::load(keys, Box::new(action), context, false, None, cx).unwrap()
}

#[cfg(target_os = "macos")]
const HOST: OperatingSystem = OperatingSystem::Mac;
#[cfg(target_os = "windows")]
const HOST: OperatingSystem = OperatingSystem::Windows;
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
const HOST: OperatingSystem = OperatingSystem::Linux;

/// `keys`, written as macOS writes a shortcut, as this platform writes it.
pub fn label(keys: impl Into<SharedString>) -> SharedString {
    let keys = keys.into();
    if let Cow::Owned(spelled) = spelled(&keys, HOST) {
        return spelled.into();
    }
    keys
}

/// `keys`, written as macOS writes a shortcut, as `os` writes it: the held
/// keys spelled out in Ctrl, Alt, Shift order and joined to the key with +.
/// ⌘ and ⌃ both read Ctrl, as `secondary-` resolves there.
fn spelled(keys: &str, os: OperatingSystem) -> Cow<'_, str> {
    if os == OperatingSystem::Mac {
        return Cow::Borrowed(keys);
    }
    let rest = keys.trim_start_matches(['⌃', '⌥', '⇧', '⌘']);
    let held = &keys[..keys.len() - rest.len()];
    let key = match rest {
        "↩" => "Enter",
        "⎋" => "Esc",
        "⇥" => "Tab",
        "⌫" => "Delete",
        // ⌘-click reads Ctrl+click; ⌘- alone is the minus key.
        _ if !held.is_empty() => rest.strip_prefix('-').filter(|key| !key.is_empty()).unwrap_or(rest),
        _ => rest,
    };
    let mut parts = Vec::new();
    if held.contains(['⌃', '⌘']) {
        parts.push("Ctrl");
    }
    if held.contains('⌥') {
        parts.push("Alt");
    }
    if held.contains('⇧') {
        parts.push("Shift");
    }
    if parts.is_empty() && key == keys {
        return Cow::Borrowed(keys);
    }
    if !key.is_empty() {
        parts.push(key);
    }
    Cow::Owned(parts.join("+"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [&str; 22] = [
        "⌘N", "⇧⌘J", "⌥⌘←↑↓→", "⌃⌥Space", "⌘1–9", "⌘-scroll", "⌘-", "⌘=", "⌘,", "⇧-click", "⌃-drag", "⇧↩", "↩", "⎋",
        "⌫", "⇥", "⌥", "⌥2", "⌃⌥1–9", "Double-click", "Space-drag", "[[Title]]",
    ];

    #[test]
    fn macos_shows_shortcuts_as_written() {
        for keys in ALL {
            assert_eq!(spelled(keys, OperatingSystem::Mac), keys);
        }
    }

    #[test]
    fn windows_spells_out_the_held_keys() {
        let windows: Vec<_> = ALL.into_iter().map(|keys| spelled(keys, OperatingSystem::Windows)).collect();
        assert_eq!(
            windows,
            [
                "Ctrl+N",
                "Ctrl+Shift+J",
                "Ctrl+Alt+←↑↓→",
                "Ctrl+Alt+Space",
                "Ctrl+1–9",
                "Ctrl+scroll",
                "Ctrl+-",
                "Ctrl+=",
                "Ctrl+,",
                "Shift+click",
                "Ctrl+drag",
                "Shift+Enter",
                "Enter",
                "Esc",
                "Delete",
                "Tab",
                "Alt",
                "Alt+2",
                "Ctrl+Alt+1–9",
                "Double-click",
                "Space-drag",
                "[[Title]]",
            ]
        );
    }
}
