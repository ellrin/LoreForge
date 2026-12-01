//! Native application menu for L-Reader desktop app.

use tauri::menu::{Menu, MenuItem, Submenu};
use tauri::AppHandle;

pub const MENU_QUIT: &str = "lr-quit";
pub const MENU_NEW_WINDOW: &str = "lr-new-window";

/// Locate the index of the File submenu among top-level menu entries `(is_submenu, label)`.
/// Prefers a submenu whose label equals `"File"`, falling back to index 1 on macOS
/// (the standard App, File, Edit, ... layout) if that entry is a submenu.
fn find_file_submenu_index(entries: &[(bool, Option<String>)], is_macos: bool) -> Option<usize> {
    if let Some(idx) = entries
        .iter()
        .position(|(is_sub, text)| *is_sub && text.as_deref() == Some("File"))
    {
        return Some(idx);
    }
    if is_macos && entries.get(1).is_some_and(|(is_sub, _)| *is_sub) {
        return Some(1);
    }
    None
}

/// Build the native application menu:
/// - On macOS, replaces the predefined Quit item (which invokes `terminate:` directly
///   and bypasses close guards) with our custom `Quit L-Reader` (`CmdOrCtrl+Q`).
/// - Adds `新增視窗` (`CmdOrCtrl+N`) at the top of the File menu (creating one if absent).
pub fn build(app: &AppHandle) -> tauri::Result<Menu<tauri::Wry>> {
    let menu = Menu::default(app)?;

    #[cfg(target_os = "macos")]
    if let Some(first) = menu.items()?.into_iter().next()
        && let Some(sub) = first.as_submenu()
    {
        let n = sub.items()?.len();
        if n > 0 {
            sub.remove_at(n - 1)?;
        }
        sub.append(&MenuItem::with_id(
            app,
            MENU_QUIT,
            "Quit L-Reader",
            true,
            Some("CmdOrCtrl+Q"),
        )?)?;
    }

    let new_window = MenuItem::with_id(
        app,
        MENU_NEW_WINDOW,
        "新增視窗",
        true,
        Some("CmdOrCtrl+N"),
    )?;

    let items = menu.items()?;
    let summary: Vec<(bool, Option<String>)> = items
        .iter()
        .map(|item| match item.as_submenu() {
            Some(sub) => (true, sub.text().ok()),
            None => (false, None),
        })
        .collect();

    if let Some(idx) = find_file_submenu_index(&summary, cfg!(target_os = "macos"))
        && let Some(sub) = items[idx].as_submenu()
    {
        sub.insert(&new_window, 0)?;
    } else {
        let file_sub = Submenu::with_items(app, "File", true, &[&new_window])?;
        menu.append(&file_sub)?;
    }

    Ok(menu)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_id_constants_match_contract() {
        assert_eq!(MENU_QUIT, "lr-quit");
        assert_eq!(MENU_NEW_WINDOW, "lr-new-window");
        assert_ne!(MENU_QUIT, MENU_NEW_WINDOW);
    }

    #[test]
    fn finds_file_submenu_by_exact_label() {
        let entries = vec![
            (true, Some("L-Reader".to_string())),
            (true, Some("Edit".to_string())),
            (true, Some("File".to_string())),
        ];
        assert_eq!(find_file_submenu_index(&entries, true), Some(2));
        assert_eq!(find_file_submenu_index(&entries, false), Some(2));
    }

    #[test]
    fn falls_back_to_index_one_on_macos_when_no_file_label() {
        let entries = vec![
            (true, Some("L-Reader".to_string())),
            (true, Some("檔案".to_string())),
            (true, Some("編輯".to_string())),
        ];
        assert_eq!(find_file_submenu_index(&entries, true), Some(1));
        assert_eq!(find_file_submenu_index(&entries, false), None);
    }

    #[test]
    fn ignores_non_submenu_entries_and_returns_none_when_absent() {
        let entries = vec![
            (true, Some("L-Reader".to_string())),
            (false, Some("File".to_string())),
        ];
        assert_eq!(find_file_submenu_index(&entries, true), None);
        assert_eq!(find_file_submenu_index(&entries, false), None);
        assert_eq!(find_file_submenu_index(&[], true), None);
    }
}
