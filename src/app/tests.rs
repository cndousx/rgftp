use super::theme::ThemeChoice;
use super::widgets::partition_download_conflicts;
use super::{DragItem, FileDrag, QueuedDownload, Selection, Side, TransferRequest};
use crate::model::{FileEntry, ThemePreference};
use gpui_kit::assets::IconName;
use std::collections::HashSet;

fn entry(name: &str, is_dir: bool) -> FileEntry {
    FileEntry {
        name: name.to_string(),
        path: format!("/tmp/{name}"),
        is_dir,
        size: 0,
        modified: None,
        permissions: None,
        hidden: false,
    }
}

#[test]
fn theme_button_cycles_through_light_dark_and_system() {
    let light = ThemeChoice::from_preference(Some(ThemePreference::Light));
    assert_eq!(light, ThemeChoice::Light);
    assert_eq!(light.next(false), ThemeChoice::Dark);
    assert_eq!(ThemeChoice::Dark.next(false), ThemeChoice::System);

    // 离开“跟随系统”时切到与当前外观相反的一侧，因此点击后总能立刻看到变化。
    assert_eq!(ThemeChoice::System.next(false), ThemeChoice::Dark);
    assert_eq!(ThemeChoice::System.next(true), ThemeChoice::Light);

    // 图标表示当前状态：浅色是太阳、深色是月亮、跟随系统是 SunMoon。
    assert_eq!(ThemeChoice::Light.icon(), IconName::Sun);
    assert_eq!(ThemeChoice::Dark.icon(), IconName::Moon);
    assert_eq!(ThemeChoice::System.icon(), IconName::SunMoon);

    // 跟随系统不保存手动选择，重新启动时继续跟随系统。
    assert_eq!(ThemeChoice::System.preference(), None);
    assert_eq!(
        ThemeChoice::Light.preference(),
        Some(ThemePreference::Light)
    );
    assert_eq!(ThemeChoice::Dark.preference(), Some(ThemePreference::Dark));
    assert_eq!(ThemeChoice::from_preference(None), ThemeChoice::System);
}

#[test]
fn theme_hint_names_the_next_state() {
    assert_eq!(ThemeChoice::Light.hint(false), "切换到深色主题");
    assert_eq!(ThemeChoice::Dark.hint(false), "切换到跟随系统主题");
    assert_eq!(ThemeChoice::System.hint(false), "切换到深色主题");
    assert_eq!(ThemeChoice::System.hint(true), "切换到浅色主题");
}

#[test]
fn plain_click_replaces_the_selection() {
    let mut selection = Selection::default();
    selection.apply_click(2, false, false, 5);
    assert_eq!(selection.indices, HashSet::from([2]));
    selection.apply_click(4, false, false, 5);
    assert_eq!(selection.indices, HashSet::from([4]));
    assert!(!selection.is_multi());
}

#[test]
fn secondary_click_toggles_items() {
    let mut selection = Selection::default();
    selection.apply_click(1, false, false, 5);
    selection.apply_click(3, false, true, 5);
    assert!(selection.is_multi());
    assert_eq!(selection.indices, HashSet::from([1, 3]));
    selection.apply_click(3, false, true, 5);
    assert_eq!(selection.indices, HashSet::from([1]));
    assert!(!selection.is_multi());
}

#[test]
fn shift_click_selects_an_inclusive_range_from_the_anchor() {
    let mut selection = Selection::default();
    selection.apply_click(1, false, false, 6);
    selection.apply_click(4, true, false, 6);
    assert_eq!(selection.indices, HashSet::from([1, 2, 3, 4]));
    assert!(selection.is_multi());

    // 反向拖动范围时保留原来的锚点。
    selection.apply_click(2, true, false, 6);
    assert_eq!(selection.indices, HashSet::from([1, 2]));
}

#[test]
fn selection_drops_indices_beyond_the_listing() {
    let mut selection = Selection::default();
    selection.apply_click(4, false, false, 6);
    selection.apply_click(2, false, true, 6);
    selection.retain_valid(3);
    assert_eq!(selection.indices, HashSet::from([2]));
    selection.retain_valid(1);
    assert!(selection.indices.is_empty());
    assert_eq!(selection.anchor, None);
}

#[test]
fn batch_drag_lists_selected_entries_in_listing_order() {
    let entries = vec![entry("a", false), entry("b", true), entry("c", false)];
    let mut selection = Selection::default();
    selection.apply_click(2, false, false, entries.len());
    selection.apply_click(0, false, true, entries.len());

    let items = selection.drag_items(Side::Local, &entries);
    let names: Vec<&str> = items.iter().map(|item| item.name.as_str()).collect();
    assert_eq!(names, ["a", "c"]);
    assert!(items.iter().all(|item| item.source == Side::Local));

    let drag = FileDrag {
        source: Side::Local,
        items: std::sync::Arc::new(items),
    };
    assert_eq!(drag.label().to_string(), "2 个项目");
    assert!(!drag.all_dirs());
}

#[test]
fn downloads_wait_for_confirmation_only_when_the_local_name_is_taken() {
    let dir = std::env::temp_dir().join(format!("rgftp-download-conflict-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("existing.txt"), b"old").unwrap();
    std::fs::create_dir(dir.join("existing-dir")).unwrap();

    let items = vec![
        DragItem {
            source: Side::Remote,
            path: "/remote/existing.txt".into(),
            name: "existing.txt".into(),
            is_dir: false,
        },
        DragItem {
            source: Side::Remote,
            path: "/remote/existing-dir".into(),
            name: "existing-dir".into(),
            is_dir: true,
        },
        DragItem {
            source: Side::Remote,
            path: "/remote/fresh.txt".into(),
            name: "fresh.txt".into(),
            is_dir: false,
        },
    ];

    let (ready, conflicts) = partition_download_conflicts(&dir, "session", &items);
    assert_eq!(ready.len(), 1);
    assert_eq!(ready[0].name, "fresh.txt");

    let conflict_names: Vec<&str> = conflicts.iter().map(|item| item.name.as_str()).collect();
    assert_eq!(conflict_names, ["existing.txt", "existing-dir"]);
    assert_eq!(conflicts[0].local, dir.join("existing.txt"));
    assert_eq!(conflicts[0].remote, "/remote/existing.txt");
    assert_eq!(conflicts[0].session_id, "session");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn confirmed_download_keeps_its_transfer_targets() {
    let local = std::env::temp_dir().join("rgftp-confirmed-download.txt");
    let request = QueuedDownload {
        session_id: "session".into(),
        remote: "/remote/file.txt".into(),
        local: local.clone(),
        name: "file.txt".into(),
    }
    .into_request();

    match request {
        TransferRequest::Download {
            session_id,
            remote,
            local: target,
            name,
        } => {
            assert_eq!(session_id, "session");
            assert_eq!(remote, "/remote/file.txt");
            assert_eq!(target, local);
            assert_eq!(name, "file.txt");
        }
        _ => panic!("expected a download request"),
    }
}
