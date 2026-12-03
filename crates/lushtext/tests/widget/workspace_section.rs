// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests for the LushtextWorkspaceSection widget.

use crate::common::{
    emit_key_pressed_on_focus, ensure_gtk_init, fixture, flush_after_delay, flush_events,
    present_window, realized_list_rows, selected_tree_path, wait_until,
};
use glib::prelude::ToValue;
use glib::subclass::prelude::ObjectSubclassIsExt;
use gtk4::prelude::*;
use lushtext_model::workspace::{
    FolderTreeEntry, WorkspaceFolder, WorkspaceFolderId, WorkspaceFolderMoveDirection, WorkspaceId,
};
use lushtext_services::filesystem::metadata as fs_metadata;
use lushtext_services::watch::workspace_watch::{WORKSPACE_WATCH_PATH_CAP, WorkspaceWatchTarget};
use lushtext_ui::ui::accessibility::test_audit::AccessibleAudit;
use lushtext_ui::ui::sidebar::file_tree_item::{DirectoryEmptiness, FileTreeItem};
use lushtext_ui::ui::sidebar::workspace_section::LushtextWorkspaceSection;
use std::cell::Cell;
use std::cell::RefCell;
use std::path::Path;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;
use std::time::Instant;

fn present_section_window(section: &LushtextWorkspaceSection) -> gtk4::ApplicationWindow {
    present_section_window_with_size(section, 320, 420)
}

fn present_section_window_with_size(
    section: &LushtextWorkspaceSection,
    width: i32,
    height: i32,
) -> gtk4::ApplicationWindow {
    let app = crate::common::test_application();
    let window = gtk4::ApplicationWindow::builder()
        .application(&app)
        .default_width(width)
        .default_height(height)
        .build();
    window.set_child(Some(section));
    present_window(&window);
    window
}

fn realized_folder_row_content(
    section: &LushtextWorkspaceSection,
) -> (
    gtk4::ApplicationWindow,
    Option<gtk4::Button>,
    gtk4::Image,
    gtk4::Label,
) {
    let window = present_section_window(section);
    wait_until(Duration::from_secs(2), || {
        section.imp().file_tree_view.first_child().is_some()
    });

    let row_widget = section
        .imp()
        .file_tree_view
        .first_child()
        .expect("list view should realize the first row");
    let overlay = row_widget
        .first_child()
        .and_downcast::<gtk4::Overlay>()
        .expect("row child should be the factory overlay");
    let expander = overlay
        .child()
        .and_downcast::<gtk4::TreeExpander>()
        .expect("overlay child should be the tree expander");
    let content_box = expander
        .child()
        .and_downcast::<gtk4::Box>()
        .expect("tree expander child should be the content box");
    // Only a top-level workspace-folder row is given the reorder handle, as
    // the content box's first child (D17).
    let drag_handle = content_box
        .first_child()
        .and_downcast::<gtk4::Button>()
        .filter(|button| button.has_css_class("workspace-folder-drag-handle"));
    let open_indicator = drag_handle
        .as_ref()
        .map_or_else(|| content_box.first_child(), WidgetExt::next_sibling);
    let icon = open_indicator
        .expect("the row content should hold the open-file indicator")
        .next_sibling()
        .and_downcast::<gtk4::Image>()
        .expect("open-file indicator should be followed by the row icon");
    let label = icon
        .next_sibling()
        .and_downcast::<gtk4::Label>()
        .expect("row icon should be followed by the row label");

    (window, drag_handle, icon, label)
}

fn realized_folder_row_widgets(
    section: &LushtextWorkspaceSection,
) -> (gtk4::ApplicationWindow, gtk4::Image, gtk4::Label) {
    let (window, _drag_handle, icon, label) = realized_folder_row_content(section);
    (window, icon, label)
}

fn realized_folder_row_overlay(
    section: &LushtextWorkspaceSection,
) -> (gtk4::ApplicationWindow, gtk4::Overlay) {
    let window = present_section_window(section);
    wait_until(Duration::from_secs(2), || {
        section.imp().file_tree_view.first_child().is_some()
    });

    let row_widget = section
        .imp()
        .file_tree_view
        .first_child()
        .expect("list view should realize the first row");
    let overlay = row_widget
        .first_child()
        .and_downcast::<gtk4::Overlay>()
        .expect("row child should be the factory overlay");
    (window, overlay)
}

fn themed_icon_names(icon: &gio::Icon) -> Vec<String> {
    icon.downcast_ref::<gio::ThemedIcon>()
        .map_or_default(|themed_icon| {
            themed_icon
                .names()
                .into_iter()
                .map(|name| name.to_string())
                .collect()
        })
}

#[test]
fn test_workspace_section_header_and_empty_state_expose_accessibility_metadata() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::new("a11y-ws"));
    section.set_workspace_name("Accessibility Workspace");

    AccessibleAudit::new()
        .role(gtk4::AccessibleRole::Group)
        .properties(&[
            gtk4::AccessibleProperty::Label,
            gtk4::AccessibleProperty::Description,
            gtk4::AccessibleProperty::HasPopup,
            gtk4::AccessibleProperty::KeyShortcuts,
        ])
        .assert_on(&*section.imp().header_box);
    AccessibleAudit::new()
        .role(gtk4::AccessibleRole::Button)
        .properties(&[
            gtk4::AccessibleProperty::Label,
            gtk4::AccessibleProperty::Description,
        ])
        .states(&[gtk4::AccessibleState::Expanded])
        .assert_on(&*section.imp().collapse_button);
    AccessibleAudit::new()
        .role(gtk4::AccessibleRole::Button)
        .properties(&[
            gtk4::AccessibleProperty::Label,
            gtk4::AccessibleProperty::Description,
        ])
        .assert_on(&*section.imp().add_folder_button);
    AccessibleAudit::new()
        .role(gtk4::AccessibleRole::Button)
        .properties(&[
            gtk4::AccessibleProperty::Label,
            gtk4::AccessibleProperty::Description,
        ])
        .assert_on(&*section.imp().refresh_button);
    AccessibleAudit::new()
        .role(gtk4::AccessibleRole::Status)
        .properties(&[
            gtk4::AccessibleProperty::Label,
            gtk4::AccessibleProperty::Description,
        ])
        .assert_on(&*section.imp().empty_folder_set_label);
    AccessibleAudit::new()
        .properties(&[
            gtk4::AccessibleProperty::Label,
            gtk4::AccessibleProperty::Description,
        ])
        .assert_on(
            &section
                .imp()
                .tree_state
                .borrow()
                .context_menus
                .file_menu
                .as_ref()
                .expect("file context menu should exist")
                .popover,
        );
    AccessibleAudit::new()
        .properties(&[
            gtk4::AccessibleProperty::Label,
            gtk4::AccessibleProperty::Description,
        ])
        .assert_on(
            &section
                .imp()
                .tree_state
                .borrow()
                .context_menus
                .header_menu
                .as_ref()
                .expect("header context menu should exist")
                .popover,
        );
    section.load_folders(&[]);
    AccessibleAudit::new()
        .properties(&[
            gtk4::AccessibleProperty::HasPopup,
            gtk4::AccessibleProperty::KeyShortcuts,
            gtk4::AccessibleProperty::ValueText,
        ])
        .states(&[gtk4::AccessibleState::Hidden])
        .assert_on(&*section.imp().file_tree_view);

    section.set_section_body_collapsed(true);
    assert_eq!(
        section.imp().collapse_button.tooltip_text().as_deref(),
        Some("Expand Workspace")
    );
    section.set_section_body_collapsed(false);
    assert_eq!(
        section.imp().collapse_button.tooltip_text().as_deref(),
        Some("Collapse Workspace")
    );
}

#[test]
fn test_workspace_section_file_tree_rows_expose_accessibility_metadata() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::new("a11y-tree-ws"));
    let dir = tempfile::tempdir().expect("expected operation to succeed");
    fixture::write_text(&dir.path().join("child.txt"), "content");

    section.load_folders(&[FolderTreeEntry::Directory {
        path: dir.path().to_path_buf(),
    }]);

    let (_window, overlay) = realized_folder_row_overlay(&section);

    AccessibleAudit::new()
        .role(gtk4::AccessibleRole::ListItem)
        .properties(&[
            gtk4::AccessibleProperty::Label,
            gtk4::AccessibleProperty::Description,
        ])
        .states(&[
            gtk4::AccessibleState::Expanded,
            gtk4::AccessibleState::Selected,
        ])
        .relations(&[
            gtk4::AccessibleRelation::PosInSet,
            gtk4::AccessibleRelation::SetSize,
        ])
        .assert_on(&overlay);
}

#[test]
fn test_workspace_section_file_tree_unbind_clears_stale_accessibility_metadata() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::new("a11y-row-unbind"));
    let file = tempfile::NamedTempFile::new().expect("file row fixture");
    fixture::write_text(file.path(), "content");

    section.load_folders(&[FolderTreeEntry::File {
        path: file.path().to_path_buf(),
    }]);
    let _window = present_section_window(&section);
    select_path(&section, file.path());
    let overlay = realized_overlay_for_path(&section, file.path())
        .expect("file row should be realized before unbind");
    AccessibleAudit::new()
        .properties(&[
            gtk4::AccessibleProperty::Label,
            gtk4::AccessibleProperty::Description,
        ])
        .states(&[gtk4::AccessibleState::Selected])
        .relations(&[
            gtk4::AccessibleRelation::PosInSet,
            gtk4::AccessibleRelation::SetSize,
        ])
        .assert_on(&overlay);

    section.load_folders(&[]);
    wait_until(Duration::from_secs(2), || {
        !gtk4::test_accessible_has_property(&overlay, gtk4::AccessibleProperty::Label)
            && !gtk4::test_accessible_has_property(&overlay, gtk4::AccessibleProperty::Description)
            && !gtk4::test_accessible_has_state(&overlay, gtk4::AccessibleState::Selected)
            && !gtk4::test_accessible_has_relation(&overlay, gtk4::AccessibleRelation::PosInSet)
            && !gtk4::test_accessible_has_relation(&overlay, gtk4::AccessibleRelation::SetSize)
    });
}

#[test]
fn test_workspace_section_file_tree_state_extremes_expose_accessibility_metadata() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::new("a11y-tree-extremes"));
    let dir = tempfile::tempdir().expect("file tree state tempdir");
    let long_file = dir
        .path()
        .join("this-is-a-very-long-file-name-used-by-accessibility-row-metadata.txt");
    let empty_dir = dir.path().join("empty-folder-for-accessibility");
    let focused_dir = dir.path().join("focused-folder-for-accessibility");
    fixture::write_text(&long_file, "content");
    fixture::create_dir_all(&empty_dir);
    fixture::create_dir_all(&focused_dir);
    fixture::write_text(&focused_dir.join("child.txt"), "content");

    section.load_folders(&[
        FolderTreeEntry::File {
            path: long_file.clone(),
        },
        FolderTreeEntry::Directory {
            path: empty_dir.clone(),
        },
        FolderTreeEntry::Directory {
            path: focused_dir.clone(),
        },
    ]);
    let _window = present_section_window(&section);

    wait_until(Duration::from_secs(2), || {
        realized_overlay_for_path(&section, &long_file).is_some()
            && realized_overlay_for_path(&section, &empty_dir).is_some()
            && realized_overlay_for_path(&section, &focused_dir).is_some()
    });
    select_path(&section, &long_file);
    let file_overlay =
        realized_overlay_for_path(&section, &long_file).expect("long file row should be realized");
    AccessibleAudit::new()
        .role(gtk4::AccessibleRole::ListItem)
        .properties(&[
            gtk4::AccessibleProperty::Label,
            gtk4::AccessibleProperty::Description,
        ])
        .states(&[gtk4::AccessibleState::Selected])
        .relations(&[
            gtk4::AccessibleRelation::PosInSet,
            gtk4::AccessibleRelation::SetSize,
        ])
        .assert_on(&file_overlay);

    wait_until(Duration::from_secs(5), || {
        rows_for_path(&section, &empty_dir).iter().any(|row| {
            row.item()
                .and_downcast::<FileTreeItem>()
                .is_some_and(|item| item.emptiness().is_empty())
        })
    });
    let empty_overlay = realized_overlay_for_path(&section, &empty_dir)
        .expect("empty folder row should be realized");
    AccessibleAudit::new()
        .role(gtk4::AccessibleRole::ListItem)
        .properties(&[
            gtk4::AccessibleProperty::Label,
            gtk4::AccessibleProperty::Description,
        ])
        .states(&[
            gtk4::AccessibleState::Expanded,
            gtk4::AccessibleState::Selected,
        ])
        .relations(&[
            gtk4::AccessibleRelation::PosInSet,
            gtk4::AccessibleRelation::SetSize,
        ])
        .assert_on(&empty_overlay);

    section.focus_folder(&focused_dir);
    wait_until(Duration::from_secs(2), || {
        realized_overlay_for_path(&section, &focused_dir).is_some()
            && !section.imp().tree_state.borrow().drilldown_stack.is_empty()
    });
    let focused_overlay = realized_overlay_for_path(&section, &focused_dir)
        .expect("focused folder row should be realized");
    AccessibleAudit::new()
        .role(gtk4::AccessibleRole::ListItem)
        .properties(&[
            gtk4::AccessibleProperty::Label,
            gtk4::AccessibleProperty::Description,
        ])
        .states(&[gtk4::AccessibleState::Expanded])
        .relations(&[
            gtk4::AccessibleRelation::PosInSet,
            gtk4::AccessibleRelation::SetSize,
        ])
        .assert_on(&focused_overlay);
    AccessibleAudit::new()
        .properties(&[gtk4::AccessibleProperty::ValueText])
        .assert_on(&*section.imp().file_tree_view);
}

#[test]
fn test_workspace_section_file_tree_dynamic_accessibility_states_update() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::new("a11y-tree-dynamic"));
    let dir = tempfile::tempdir().expect("dynamic tree tempdir");
    let child = dir.path().join("child.txt");
    fixture::write_text(&child, "content");

    section.load_folders(&[FolderTreeEntry::Directory {
        path: dir.path().to_path_buf(),
    }]);
    let _window = present_section_window(&section);
    wait_until(Duration::from_secs(2), || {
        realized_overlay_for_path(&section, dir.path()).is_some()
    });

    AccessibleAudit::new()
        .properties(&[gtk4::AccessibleProperty::ValueText])
        .assert_on(&*section.imp().file_tree_view);
    assert!(section.imp().file_tree_view.is_visible());

    section.set_section_body_collapsed(true);
    AccessibleAudit::new()
        .properties(&[gtk4::AccessibleProperty::ValueText])
        .states(&[gtk4::AccessibleState::Hidden])
        .assert_on(&*section.imp().file_tree_view);
    section.set_section_body_collapsed(false);
    flush_events();
    assert!(section.imp().file_tree_view.is_visible());

    let root_row = row_for_path(&section, dir.path()).expect("root folder row should exist");
    let root_overlay = realized_overlay_for_path(&section, dir.path())
        .expect("root folder row should be realized");
    AccessibleAudit::new()
        .properties(&[
            gtk4::AccessibleProperty::Label,
            gtk4::AccessibleProperty::Description,
        ])
        .states(&[gtk4::AccessibleState::Expanded])
        .assert_on(&root_overlay);

    root_row.set_expanded(true);
    wait_until(Duration::from_secs(5), || {
        tree_contains_path(&section, &child)
    });
    AccessibleAudit::new()
        .properties(&[
            gtk4::AccessibleProperty::Label,
            gtk4::AccessibleProperty::Description,
        ])
        .states(&[gtk4::AccessibleState::Expanded])
        .assert_on(&root_overlay);
    assert!(!gtk4::test_accessible_has_state(
        &*section.imp().file_tree_view,
        gtk4::AccessibleState::Busy
    ));

    section.focus_folder(dir.path());
    wait_until(Duration::from_secs(2), || {
        !section.imp().tree_state.borrow().drilldown_stack.is_empty()
            && realized_overlay_for_path(&section, dir.path()).is_some()
    });
    AccessibleAudit::new()
        .properties(&[gtk4::AccessibleProperty::ValueText])
        .assert_on(&*section.imp().file_tree_view);
}

struct PeekFixture {
    _dir: tempfile::TempDir,
    section: LushtextWorkspaceSection,
    text_a: PathBuf,
    text_b: PathBuf,
    binary: PathBuf,
    directory: PathBuf,
}

fn make_peek_fixture() -> PeekFixture {
    ensure_gtk_init();
    let dir = tempfile::tempdir().expect("expected operation to succeed");
    let text_a = dir.path().join("alpha.rs");
    let text_b = dir.path().join("beta.rs");
    let binary = dir.path().join("binary.bin");
    let directory = dir.path().join("nested");

    fixture::write_text(&text_a, "fn alpha() {\n    println!(\"alpha\");\n}\n");
    fixture::write_text(&text_b, "fn beta() {\n    println!(\"beta\");\n}\n");
    fixture::write_bytes(&binary, [0xff, 0xfe, 0xfd]);
    fixture::create_dir_all(&directory);

    let section = LushtextWorkspaceSection::new(WorkspaceId::new("peek-ws"));
    section.load_folders(&[
        FolderTreeEntry::File {
            path: text_a.clone(),
        },
        FolderTreeEntry::File {
            path: text_b.clone(),
        },
        FolderTreeEntry::File {
            path: binary.clone(),
        },
        FolderTreeEntry::Directory {
            path: directory.clone(),
        },
    ]);

    PeekFixture {
        _dir: dir,
        section,
        text_a,
        text_b,
        binary,
        directory,
    }
}

fn select_path(section: &LushtextWorkspaceSection, target_path: &Path) {
    let selection = section
        .imp()
        .file_tree_view
        .model()
        .and_downcast::<gtk4::SingleSelection>()
        .expect("file tree should use a SingleSelection");
    let tree_model = section
        .imp()
        .tree_state
        .borrow()
        .tree_model
        .as_ref()
        .cloned()
        .expect("tree model should be loaded");

    for index in 0..tree_model.n_items() {
        if let Some(row) = tree_model.item(index).and_downcast::<gtk4::TreeListRow>()
            && let Some(item) = row.item().and_downcast::<FileTreeItem>()
            && item.path().as_deref() == Some(target_path)
        {
            selection.set_selected(index);
            section
                .imp()
                .file_tree_view
                .scroll_to(index, gtk4::ListScrollFlags::FOCUS, None);
            flush_events();
            return;
        }
    }

    panic!(
        "path {} was not found in the tree model",
        target_path.display()
    );
}

fn tree_contains_path(section: &LushtextWorkspaceSection, target_path: &Path) -> bool {
    let Some(tree_model) = section
        .imp()
        .tree_state
        .borrow()
        .tree_model
        .as_ref()
        .cloned()
    else {
        return false;
    };

    for index in 0..tree_model.n_items() {
        if let Some(row) = tree_model.item(index).and_downcast::<gtk4::TreeListRow>()
            && let Some(item) = row.item().and_downcast::<FileTreeItem>()
            && item.path().as_deref() == Some(target_path)
        {
            return true;
        }
    }

    false
}

fn row_for_path(
    section: &LushtextWorkspaceSection,
    target_path: &Path,
) -> Option<gtk4::TreeListRow> {
    let tree_model = section
        .imp()
        .tree_state
        .borrow()
        .tree_model
        .as_ref()?
        .clone();
    for index in 0..tree_model.n_items() {
        if let Some(row) = tree_model.item(index).and_downcast::<gtk4::TreeListRow>()
            && let Some(item) = row.item().and_downcast::<FileTreeItem>()
            && item.path().as_deref() == Some(target_path)
        {
            return Some(row);
        }
    }
    None
}

fn tree_model_index_for_path(
    section: &LushtextWorkspaceSection,
    target_path: &Path,
) -> Option<u32> {
    let tree_model = section
        .imp()
        .tree_state
        .borrow()
        .tree_model
        .as_ref()?
        .clone();
    for index in 0..tree_model.n_items() {
        if let Some(row) = tree_model.item(index).and_downcast::<gtk4::TreeListRow>()
            && let Some(item) = row.item().and_downcast::<FileTreeItem>()
            && item.path().as_deref() == Some(target_path)
        {
            return Some(index);
        }
    }
    None
}

fn rows_for_path(section: &LushtextWorkspaceSection, target_path: &Path) -> Vec<gtk4::TreeListRow> {
    let Some(tree_model) = section
        .imp()
        .tree_state
        .borrow()
        .tree_model
        .as_ref()
        .cloned()
    else {
        return Vec::new();
    };
    let mut rows = Vec::new();
    for index in 0..tree_model.n_items() {
        if let Some(row) = tree_model.item(index).and_downcast::<gtk4::TreeListRow>()
            && let Some(item) = row.item().and_downcast::<FileTreeItem>()
            && item.path().as_deref() == Some(target_path)
        {
            rows.push(row);
        }
    }
    rows
}

fn row_count_for_path(section: &LushtextWorkspaceSection, target_path: &Path) -> usize {
    rows_for_path(section, target_path).len()
}

fn realized_row_widget_for_path(
    section: &LushtextWorkspaceSection,
    target_path: &Path,
) -> Option<gtk4::Widget> {
    let mut child = section.imp().file_tree_view.first_child();
    while let Some(row_widget) = child {
        if let Some(overlay) = row_widget.first_child().and_downcast::<gtk4::Overlay>()
            && let Some(expander) = overlay.child().and_downcast::<gtk4::TreeExpander>()
            && let Some(tree_row) = expander.list_row()
            && let Some(item) = tree_row.item().and_downcast::<FileTreeItem>()
            && item.path().as_deref() == Some(target_path)
        {
            return Some(row_widget);
        }
        child = row_widget.next_sibling();
    }
    None
}

fn realized_expander_for_path(
    section: &LushtextWorkspaceSection,
    target_path: &Path,
) -> Option<gtk4::TreeExpander> {
    let row_widget = realized_row_widget_for_path(section, target_path)?;
    row_widget
        .first_child()
        .and_downcast::<gtk4::Overlay>()
        .and_then(|overlay| overlay.child().and_downcast::<gtk4::TreeExpander>())
}

fn inline_rename_entry_for_path(
    section: &LushtextWorkspaceSection,
    target_path: &Path,
) -> Option<gtk4::Entry> {
    let expander = realized_expander_for_path(section, target_path)?;
    let content_box = expander.child().and_downcast::<gtk4::Box>()?;
    let mut child = content_box.first_child();
    while let Some(widget) = child {
        child = widget.next_sibling();
        if let Ok(entry) = widget.downcast::<gtk4::Entry>() {
            return Some(entry);
        }
    }
    None
}

fn realized_overlay_for_path(
    section: &LushtextWorkspaceSection,
    target_path: &Path,
) -> Option<gtk4::Overlay> {
    let row_widget = realized_row_widget_for_path(section, target_path)?;
    row_widget.first_child().and_downcast::<gtk4::Overlay>()
}

#[derive(Clone, Copy)]
enum WorkspaceRowMarker {
    Closed,
    OpenInactive,
    OpenActive,
}

impl WorkspaceRowMarker {
    const fn flags(self) -> (bool, bool) {
        match self {
            Self::Closed => (false, false),
            Self::OpenInactive => (true, false),
            Self::OpenActive => (true, true),
        }
    }
}

fn assert_workspace_row_state(
    section: &LushtextWorkspaceSection,
    target_path: &Path,
    expected: WorkspaceRowMarker,
) {
    let (expected_open, expected_active) = expected.flags();
    wait_until(Duration::from_secs(2), || {
        section
            .file_row_state_for_test(target_path)
            .is_some_and(|state| state.open == expected_open && state.active == expected_active)
    });
    let state = section
        .file_row_state_for_test(target_path)
        .unwrap_or_else(|| panic!("realized row state missing for {}", target_path.display()));
    assert_eq!(
        state.open,
        expected_open,
        "unexpected open marker for {}",
        target_path.display()
    );
    assert_eq!(
        state.active,
        expected_active,
        "unexpected active marker for {}",
        target_path.display()
    );
    assert!(
        state.indicator,
        "realized row should keep the fixed open-file indicator gutter"
    );
}

fn realized_workspace_row_state_count(
    section: &LushtextWorkspaceSection,
    target_path: &Path,
    expected: WorkspaceRowMarker,
) -> usize {
    let (expected_open, expected_active) = expected.flags();
    let mut count = 0;
    let mut child = section.imp().file_tree_view.first_child();
    while let Some(row_widget) = child {
        if let Some(overlay) = row_widget.first_child().and_downcast::<gtk4::Overlay>()
            && let Some(expander) = overlay.child().and_downcast::<gtk4::TreeExpander>()
            && let Some(tree_row) = expander.list_row()
            && let Some(item) = tree_row.item().and_downcast::<FileTreeItem>()
            && item.path().as_deref() == Some(target_path)
            && overlay.has_css_class("workspace-file-open") == expected_open
            && overlay.has_css_class("workspace-file-active") == expected_active
        {
            count += 1;
        }
        child = row_widget.next_sibling();
    }
    count
}

fn realized_drag_handle_for_path(
    section: &LushtextWorkspaceSection,
    target_path: &Path,
) -> Option<gtk4::Button> {
    let expander = realized_expander_for_path(section, target_path)?;
    let content_box = expander.child().and_downcast::<gtk4::Box>()?;
    content_box
        .first_child()
        .and_downcast::<gtk4::Button>()
        .filter(|button| button.has_css_class("workspace-folder-drag-handle"))
}

fn realized_top_level_drag_handle_for_path(
    section: &LushtextWorkspaceSection,
    target_path: &Path,
) -> Option<gtk4::Button> {
    let mut child = section.imp().file_tree_view.first_child();
    while let Some(row_widget) = child {
        if let Some(overlay) = row_widget.first_child().and_downcast::<gtk4::Overlay>()
            && let Some(expander) = overlay.child().and_downcast::<gtk4::TreeExpander>()
            && let Some(tree_row) = expander.list_row()
            && tree_row.depth() == 0
            && let Some(item) = tree_row.item().and_downcast::<FileTreeItem>()
            && item.path().as_deref() == Some(target_path)
            && let Some(content_box) = expander.child().and_downcast::<gtk4::Box>()
            && let Some(drag_handle) = content_box.first_child().and_downcast::<gtk4::Button>()
            && drag_handle.has_css_class("workspace-folder-drag-handle")
        {
            return Some(drag_handle);
        }
        child = row_widget.next_sibling();
    }
    None
}

fn assert_reorder_handle_visible(
    section: &LushtextWorkspaceSection,
    target_path: &Path,
    expected_visible: bool,
) {
    let handle = realized_top_level_drag_handle_for_path(section, target_path)
        .expect("realized top-level row should have the recycled reorder-handle widget");
    assert_eq!(
        handle.is_visible(),
        expected_visible,
        "unexpected reorder-handle visibility for {}",
        target_path.display()
    );
    assert_eq!(
        handle.is_sensitive(),
        expected_visible,
        "reorder-handle sensitivity should track visibility for {}",
        target_path.display()
    );
    AccessibleAudit::new()
        .properties(&[
            gtk4::AccessibleProperty::Label,
            gtk4::AccessibleProperty::Description,
        ])
        .assert_on(&handle);
    if !expected_visible {
        AccessibleAudit::new()
            .states(&[
                gtk4::AccessibleState::Hidden,
                gtk4::AccessibleState::Disabled,
            ])
            .assert_on(&handle);
    }
}

fn realized_drop_target_for_path(
    section: &LushtextWorkspaceSection,
    target_path: &Path,
) -> Option<gtk4::Box> {
    let overlay = realized_overlay_for_path(section, target_path)?;
    let mut child = overlay.first_child();
    while let Some(widget) = child {
        if widget.has_css_class("workspace-folder-drop-target") {
            return widget.downcast::<gtk4::Box>().ok();
        }
        child = widget.next_sibling();
    }
    None
}

fn realized_reorder_shield_for_path(
    section: &LushtextWorkspaceSection,
    target_path: &Path,
) -> Option<gtk4::Widget> {
    let overlay = realized_overlay_for_path(section, target_path)?;
    let mut child = overlay.first_child();
    while let Some(widget) = child {
        if widget.has_css_class("workspace-folder-dnd-shield") {
            return Some(widget);
        }
        child = widget.next_sibling();
    }
    None
}

/// Realized file-tree rows (rows whose list item holds the factory overlay).
fn realized_file_row_count(section: &LushtextWorkspaceSection) -> usize {
    let mut rows = 0;
    let mut row_widget = section.imp().file_tree_view.first_child();
    while let Some(row) = row_widget {
        if row.first_child().and_downcast::<gtk4::Overlay>().is_some() {
            rows += 1;
        }
        row_widget = row.next_sibling();
    }
    rows
}

/// Realized file-tree rows whose overlay holds a targetable reorder shield.
fn realized_rows_with_targetable_shield(section: &LushtextWorkspaceSection) -> usize {
    let mut rows = 0;
    let mut row_widget = section.imp().file_tree_view.first_child();
    while let Some(row) = row_widget {
        if let Some(overlay) = row.first_child().and_downcast::<gtk4::Overlay>() {
            let mut child = overlay.first_child();
            while let Some(widget) = child {
                if widget.has_css_class("workspace-folder-dnd-shield") && widget.can_target() {
                    rows += 1;
                    break;
                }
                child = widget.next_sibling();
            }
        }
        row_widget = row.next_sibling();
    }
    rows
}

fn visible_reorder_drop_target_count(section: &LushtextWorkspaceSection) -> usize {
    let mut visible = 0;
    let mut row_widget = section.imp().file_tree_view.first_child();
    while let Some(row) = row_widget {
        if let Some(overlay) = row.first_child().and_downcast::<gtk4::Overlay>() {
            let mut child = overlay.first_child();
            while let Some(widget) = child {
                if widget.has_css_class("workspace-folder-drop-target")
                    && widget.property::<bool>("visible")
                {
                    visible += 1;
                }
                child = widget.next_sibling();
            }
        }
        row_widget = row.next_sibling();
    }
    visible
}

fn prepare_context_menu_for_path(section: &LushtextWorkspaceSection, target_path: &Path) {
    dismiss_context_popovers(section);

    let list_view = &section.imp().file_tree_view;
    if let Some(index) = tree_model_index_for_path(section, target_path) {
        list_view.scroll_to(index, gtk4::ListScrollFlags::NONE, None);
    }
    wait_until(Duration::from_secs(5), || {
        realized_expander_for_path(section, target_path)
            .is_some_and(|expander| expander.height() > 0)
    });
    let expander =
        realized_expander_for_path(section, target_path).expect("target row should be realized");
    let tree_row = expander
        .list_row()
        .expect("realized expander should be bound to a tree row");
    let file_item = tree_row
        .item()
        .and_downcast::<FileTreeItem>()
        .expect("tree row item should be a FileTreeItem");
    assert_eq!(
        file_item.path().as_deref(),
        Some(target_path),
        "context setup should target the requested row"
    );

    select_path(section, target_path);
    section.imp().file_tree_view.grab_focus();
    flush_events();
    assert_eq!(
        emit_key_pressed_on_file_tree(section, gtk4::gdk::Key::Menu),
        glib::Propagation::Stop,
        "context setup should open the selected row's keyboard menu"
    );
    wait_until(Duration::from_secs(2), || {
        section
            .imp()
            .tree_state
            .borrow()
            .context_menus
            .file_menu
            .as_ref()
            .is_some_and(|menu| menu.popover.is_visible())
    });
}

fn dismiss_context_popovers(section: &LushtextWorkspaceSection) {
    if let Some(menu) = section
        .imp()
        .tree_state
        .borrow()
        .context_menus
        .file_menu
        .as_ref()
    {
        menu.popover.popdown();
    }
    if let Some(menu) = section
        .imp()
        .tree_state
        .borrow()
        .context_menus
        .header_menu
        .as_ref()
    {
        menu.popover.popdown();
    }
    flush_events();
}

fn current_context_menu_labels(section: &LushtextWorkspaceSection) -> Vec<String> {
    let menu_box = section
        .imp()
        .tree_state
        .borrow()
        .context_menus
        .file_menu
        .as_ref()
        .expect("context menu action box should exist")
        .menu_box
        .clone();
    action_button_labels(&menu_box)
}

fn current_header_context_menu_labels(section: &LushtextWorkspaceSection) -> Vec<String> {
    let menu_box = section
        .imp()
        .tree_state
        .borrow()
        .context_menus
        .header_menu
        .as_ref()
        .expect("workspace header context menu action box should exist")
        .menu_box
        .clone();
    action_button_labels(&menu_box)
}

fn action_button_labels(menu_box: &gtk4::Box) -> Vec<String> {
    let mut labels = Vec::new();
    let mut child = menu_box.first_child();
    while let Some(widget) = child {
        if let Ok(button) = widget.clone().downcast::<gtk4::Button>()
            && let Some(label) = button.label()
        {
            labels.push(label.to_string());
        }
        child = widget.next_sibling();
    }
    labels
}

fn emit_key_pressed_on_file_tree(
    section: &LushtextWorkspaceSection,
    key: gtk4::gdk::Key,
) -> glib::Propagation {
    emit_key_pressed_on_file_tree_with_state(section, key, gtk4::gdk::ModifierType::empty())
}

fn emit_key_pressed_on_file_tree_with_state(
    section: &LushtextWorkspaceSection,
    key: gtk4::gdk::Key,
    state: gtk4::gdk::ModifierType,
) -> glib::Propagation {
    let controllers = section.imp().file_tree_view.observe_controllers();
    for index in 0..controllers.n_items() {
        if let Some(controller) = controllers
            .item(index)
            .and_then(|object| object.downcast::<gtk4::EventControllerKey>().ok())
        {
            let args: [&dyn ToValue; 3] = [&key, &0u32, &state];
            let stopped: bool =
                glib::object::ObjectExt::emit_by_name(&controller, "key-pressed", &args);
            if stopped {
                return glib::Propagation::Stop;
            }
        }
    }
    glib::Propagation::Proceed
}

fn emit_key_pressed_on_workspace_header_with_state(
    section: &LushtextWorkspaceSection,
    key: gtk4::gdk::Key,
    state: gtk4::gdk::ModifierType,
) -> glib::Propagation {
    let controllers = section.imp().header_box.observe_controllers();
    for index in 0..controllers.n_items() {
        if let Some(controller) = controllers
            .item(index)
            .and_then(|object| object.downcast::<gtk4::EventControllerKey>().ok())
        {
            let args: [&dyn ToValue; 3] = [&key, &0u32, &state];
            let stopped: bool =
                glib::object::ObjectExt::emit_by_name(&controller, "key-pressed", &args);
            if stopped {
                return glib::Propagation::Stop;
            }
        }
    }
    glib::Propagation::Proceed
}

fn peek_body_text(section: &LushtextWorkspaceSection) -> String {
    let binding = section.imp().peek_widgets.text_buffer();
    let buffer = binding.as_ref().expect("peek buffer should exist");
    let (start, end) = buffer.bounds();
    buffer.text(&start, &end, false).to_string()
}

fn peek_fallback_text(section: &LushtextWorkspaceSection) -> (String, String) {
    let title = section
        .imp()
        .peek_widgets
        .fallback_title_label()
        .expect("fallback title should exist")
        .label()
        .to_string();
    let body = section
        .imp()
        .peek_widgets
        .fallback_body_label()
        .expect("fallback body should exist")
        .label()
        .to_string();
    (title, body)
}

fn tree_view(section: &LushtextWorkspaceSection) -> &gtk4::ListView {
    &section.imp().file_tree_view
}

fn assert_tree_focus(window: &gtk4::ApplicationWindow, section: &LushtextWorkspaceSection) {
    let focus = gtk4::prelude::GtkWindowExt::focus(window).expect("focused widget");
    let target = tree_view(section).upcast_ref::<gtk4::Widget>();
    let mut current = Some(focus);
    while let Some(widget) = current {
        if widget.as_ptr() == target.as_ptr() {
            return;
        }
        current = widget.parent();
    }
    panic!("focus should remain inside the sidebar tree view");
}

// --- Construction ---

#[test]
fn test_workspace_section_new() {
    ensure_gtk_init();
    let _section = LushtextWorkspaceSection::new(WorkspaceId::new("test-id"));
}

#[test]
fn test_workspace_section_stores_id() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::new("my-ws-id"));
    assert_eq!(section.workspace_id(), WorkspaceId::new("my-ws-id"));
}

#[test]
fn test_workspace_section_default_name() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::default());
    assert_eq!(section.workspace_name(), "New Workspace");
}

#[test]
fn test_workspace_section_set_name() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::default());
    section.set_workspace_name("my project");
    assert_eq!(section.workspace_name(), "my project");
}

#[test]
fn test_workspace_section_header_label_does_not_ellipsize() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::default());
    assert_eq!(
        section.imp().header_label.ellipsize(),
        gtk4::pango::EllipsizeMode::None
    );
}

#[test]
fn test_workspace_section_tree_slice_width_follows_the_host_not_the_widest_row() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::default());
    // The slice bin replaces `propagate-natural-width = false`: horizontally it
    // reports its child's minimum as natural so deep indentation cannot widen
    // the sidebar.
    let (minimum, natural, _, _) = section
        .imp()
        .file_tree_slice
        .measure(gtk4::Orientation::Horizontal, -1);
    assert_eq!(natural, minimum);
}

#[test]
fn test_long_workspace_folder_label_ellipsizes_and_keeps_controls_visible() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::new("long-folders"));

    let dir = tempfile::tempdir().expect("workspace folders tempdir");
    let long_name =
        "this-is-a-very-long-workspace-folder-name-that-must-not-widen-the-sidebar-panel";
    let long_path = dir.path().join(long_name);
    let second_path = dir.path().join("second-folder");
    fixture::create_dir_all(&long_path);
    fixture::create_dir_all(&second_path);
    let mut folders = vec![
        WorkspaceFolder::with_id(WorkspaceFolderId::new("long-folder"), long_path),
        WorkspaceFolder::with_id(WorkspaceFolderId::new("second-folder"), second_path.clone()),
    ];
    for index in 0..18 {
        let folder_path = dir.path().join(format!(
            "extra-folder-{index:02}-with-a-name-that-should-still-clip-inside-the-panel"
        ));
        fixture::create_dir_all(&folder_path);
        folders.push(WorkspaceFolder::with_id(
            WorkspaceFolderId::new(format!("extra-{index:02}")),
            folder_path,
        ));
    }
    section.load_workspace_folders(&folders);

    let window = present_section_window_with_size(&section, 220, 260);
    wait_until(Duration::from_secs(2), || {
        section.imp().file_tree_view.first_child().is_some()
            && section.imp().refresh_button.width() > 0
            && section.imp().add_folder_button.width() > 0
    });

    let row_widget = section
        .imp()
        .file_tree_view
        .first_child()
        .expect("list view should realize the first folder row");
    let overlay = row_widget
        .first_child()
        .and_downcast::<gtk4::Overlay>()
        .expect("row child should be the factory overlay");
    let expander = overlay
        .child()
        .and_downcast::<gtk4::TreeExpander>()
        .expect("overlay child should be the tree expander");
    let content_box = expander
        .child()
        .and_downcast::<gtk4::Box>()
        .expect("tree expander child should be the content box");
    let drag_handle = content_box
        .first_child()
        .and_downcast::<gtk4::Button>()
        .expect("content box should start with the reorder handle");
    let icon = drag_handle
        .next_sibling()
        .and_downcast::<gtk4::Widget>()
        .expect("reorder handle should be followed by the open-file indicator")
        .next_sibling()
        .and_downcast::<gtk4::Image>()
        .expect("open-file indicator should be followed by the row icon");
    let label = icon
        .next_sibling()
        .and_downcast::<gtk4::Label>()
        .expect("row icon should be followed by the row label");

    assert!(label.text().starts_with(long_name));
    assert_eq!(label.ellipsize(), gtk4::pango::EllipsizeMode::End);
    assert!(!label.wraps());
    assert_eq!(
        section.imp().file_tree_slice.width(),
        section.imp().file_tree_view.width(),
        "the tree slice must never let the list view grow wider than the host"
    );

    let row_bounds = row_widget
        .compute_bounds(&*section.imp().file_tree_slice)
        .expect("folder row should have scroller-relative bounds");
    let label_bounds = label
        .compute_bounds(&row_widget)
        .expect("folder label should have row-relative bounds");
    let scroller_width = section.imp().file_tree_slice.width() as f32;
    let row_height_before_drag = row_widget.height();
    let label_width_before_drag = label_bounds.width();
    assert!(
        row_bounds.width() <= scroller_width + 1.0,
        "folder rows should be clipped to the section scroller width (row={}, scroller={scroller_width})",
        row_bounds.width()
    );
    assert!(
        label_bounds.width() > 0.0 && label_bounds.width() <= row_bounds.width(),
        "long folder labels should get a bounded positive allocation (label={}, row={})",
        label_bounds.width(),
        row_bounds.width()
    );
    assert!(
        section.imp().refresh_button.width() > 0 && section.imp().add_folder_button.width() > 0,
        "workspace folder controls should remain allocated in narrow sections"
    );
    assert!(section.imp().header_box.property::<bool>("visible"));
    assert_eq!(
        section.imp().file_tree_slice.width(),
        section.imp().file_tree_view.width(),
        "the tree slice must never let the list view grow wider than the host"
    );

    section.with_active_workspace_folder_reorder_drag_for_test(
        &WorkspaceFolderId::new("long-folder"),
        || {
            let hover =
                section.simulate_workspace_folder_reorder_hover_after_for_test(&second_path);
            assert!(
                hover.owns_hover,
                "shield should own constrained-geometry hover"
            );
            assert!(
                hover.shows_indicator,
                "valid constrained hover should show insertion feedback"
            );
            assert!(
                hover.accepts_drop,
                "valid constrained hover should accept drop"
            );
            flush_events();

            let row_bounds_during_drag = row_widget
                .compute_bounds(&*section.imp().file_tree_slice)
                .expect("folder row should keep scroller-relative bounds during drag");
            let label_bounds_during_drag = label
                .compute_bounds(&row_widget)
                .expect("folder label should keep row-relative bounds during drag");
            assert_eq!(
                row_widget.height(),
                row_height_before_drag,
                "the full-row shield must not change row height"
            );
            assert!(
                (label_bounds_during_drag.width() - label_width_before_drag).abs() <= 1.0,
                "the full-row shield must not change label measurement"
            );
            assert!(
                row_bounds_during_drag.width() <= scroller_width + 1.0,
                "drag hover should not widen rows or introduce horizontal scrolling"
            );
            assert!(
                section.imp().header_box.property::<bool>("visible"),
                "the fixed workspace header should remain visible while dragging"
            );
            assert!(
                drag_handle.width() > 0
                    && section.imp().refresh_button.width() > 0
                    && section.imp().add_folder_button.width() > 0,
                "drag handles and header controls should remain reachable during drag"
            );
        },
    );

    drop(window);
}

#[test]
fn test_workspace_folder_reorder_handle_only_shows_when_folder_can_move() {
    ensure_gtk_init();
    let one_folder_section = LushtextWorkspaceSection::new(WorkspaceId::new("one-folder"));
    let one_folder_dir = tempfile::tempdir().expect("one folder tempdir");
    one_folder_section.load_workspace_folders(&[WorkspaceFolder::with_id(
        WorkspaceFolderId::new("only"),
        one_folder_dir.path().to_path_buf(),
    )]);

    let (one_folder_window, one_folder_handle, _, _) =
        realized_folder_row_content(&one_folder_section);
    let one_folder_handle =
        one_folder_handle.expect("a top-level workspace-folder row carries the reorder handle");
    assert!(
        !one_folder_handle.is_visible(),
        "a single workspace folder has no reorder destination"
    );
    drop(one_folder_window);

    let two_folder_section = LushtextWorkspaceSection::new(WorkspaceId::new("two-folders"));
    let first = tempfile::tempdir().expect("first folder tempdir");
    let second = tempfile::tempdir().expect("second folder tempdir");
    two_folder_section.load_workspace_folders(&[
        WorkspaceFolder::with_id(WorkspaceFolderId::new("first"), first.path().to_path_buf()),
        WorkspaceFolder::with_id(
            WorkspaceFolderId::new("second"),
            second.path().to_path_buf(),
        ),
    ]);

    let (_two_folder_window, two_folder_handle, _, _) =
        realized_folder_row_content(&two_folder_section);
    let two_folder_handle =
        two_folder_handle.expect("a top-level workspace-folder row carries the reorder handle");
    assert!(
        two_folder_handle.is_visible(),
        "top-level workspace folders should expose a drag handle when reordering is possible"
    );
    assert!(
        two_folder_handle.has_css_class("workspace-folder-drag-handle"),
        "the handle should carry a stable style hook for DnD presentation"
    );
}

#[test]
fn test_workspace_folder_reorder_handles_update_on_live_membership_changes() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::new("live-membership"));
    section.load_workspace_folders(&[]);
    let window = present_section_window(&section);
    assert!(
        section
            .imp()
            .empty_folder_set_label
            .property::<bool>("visible"),
        "empty workspaces should show their empty folder-set state"
    );
    assert!(section.imp().header_box.property::<bool>("visible"));
    assert!(
        section.imp().add_folder_button.width() > 0 && section.imp().refresh_button.width() > 0,
        "empty workspaces should keep header actions reachable"
    );
    assert_eq!(visible_reorder_drop_target_count(&section), 0);

    let first = tempfile::tempdir().expect("first folder");
    let second = tempfile::tempdir().expect("second folder");
    let first_id = WorkspaceFolderId::new("first");
    let second_id = WorkspaceFolderId::new("second");

    section.add_workspace_folder(&first_id, first.path());
    wait_until(Duration::from_secs(5), || {
        top_level_workspace_folder_ids(&section) == ["first".to_string()]
            && realized_drag_handle_for_path(&section, first.path()).is_some()
    });
    assert_reorder_handle_visible(&section, first.path(), false);
    assert!(
        !section
            .imp()
            .empty_folder_set_label
            .property::<bool>("visible"),
        "the first folder should replace the empty state with the tree body"
    );
    assert!(
        realized_reorder_shield_for_path(&section, first.path())
            .is_some_and(|shield| !shield.can_target()),
        "reorder shields should stay inert when there is no active drag"
    );

    section.add_workspace_folder(&second_id, second.path());
    wait_until(Duration::from_secs(5), || {
        top_level_workspace_folder_ids(&section) == ["first".to_string(), "second".to_string()]
            && realized_drag_handle_for_path(&section, second.path())
                .as_ref()
                .is_some_and(gtk4::prelude::WidgetExt::is_visible)
            && realized_drag_handle_for_path(&section, first.path())
                .as_ref()
                .is_some_and(gtk4::prelude::WidgetExt::is_visible)
    });
    assert_reorder_handle_visible(&section, first.path(), true);
    assert_reorder_handle_visible(&section, second.path(), true);

    section.with_active_workspace_folder_reorder_drag_for_test(&first_id, || {
        let hover = section.simulate_workspace_folder_reorder_hover_after_for_test(second.path());
        assert!(
            hover.shows_indicator,
            "valid hover should establish insertion feedback before removal"
        );
        assert_eq!(visible_reorder_drop_target_count(&section), 1);

        section.remove_workspace_folder(&second_id, second.path());
        flush_events();
        assert_eq!(
            top_level_workspace_folder_ids(&section),
            ["first".to_string()]
        );
        assert_eq!(
            visible_reorder_drop_target_count(&section),
            0,
            "membership sync should clear stale insertion feedback"
        );
    });

    assert_reorder_handle_visible(&section, first.path(), false);
    assert!(
        realized_reorder_shield_for_path(&section, first.path())
            .is_some_and(|shield| !shield.can_target()),
        "the remaining one-folder row should leave its shield inert after the drag ends"
    );

    section.remove_workspace_folder(&first_id, first.path());
    wait_until(Duration::from_secs(5), || {
        top_level_workspace_folder_ids(&section).is_empty()
            && section
                .imp()
                .empty_folder_set_label
                .property::<bool>("visible")
    });
    assert_eq!(visible_reorder_drop_target_count(&section), 0);
    assert!(
        section.imp().header_box.property::<bool>("visible"),
        "removing every folder should leave the workspace header reachable"
    );
    assert!(
        !section.imp().file_tree_slice.property::<bool>("visible"),
        "empty workspace state should not leave a fake tree body visible"
    );

    drop(window);
}

#[test]
fn test_workspace_folder_reorder_handles_update_after_hidden_membership_change() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::new("hidden-membership"));
    let first = tempfile::tempdir().expect("first folder");
    let second = tempfile::tempdir().expect("second folder");
    section.load_workspace_folders(&[WorkspaceFolder::with_id(
        WorkspaceFolderId::new("first"),
        first.path().to_path_buf(),
    )]);
    let window = present_section_window(&section);
    assert_reorder_handle_visible(&section, first.path(), false);

    section.set_visible(false);
    section.add_workspace_folder(&WorkspaceFolderId::new("second"), second.path());
    flush_events();
    section.set_visible(true);

    wait_until(Duration::from_secs(5), || {
        top_level_workspace_folder_ids(&section) == ["first".to_string(), "second".to_string()]
            && realized_drag_handle_for_path(&section, first.path()).is_some()
            && realized_drag_handle_for_path(&section, second.path()).is_some()
    });
    assert_reorder_handle_visible(&section, first.path(), true);
    assert_reorder_handle_visible(&section, second.path(), true);

    drop(window);
}

#[test]
fn test_workspace_folder_reorder_handle_is_hidden_on_descendant_rows() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::new("descendant-handle"));
    let folder = tempfile::tempdir().expect("workspace folder");
    let nested = folder.path().join("nested");
    fixture::create_dir_all(&nested);
    section.load_workspace_folders(&[WorkspaceFolder::with_id(
        WorkspaceFolderId::new("folder"),
        folder.path().to_path_buf(),
    )]);
    let _window = present_section_window(&section);

    section.expand_folders();
    wait_until(Duration::from_secs(5), || {
        tree_contains_path(&section, &nested)
    });

    // A descendant row is created without the handle (D17); a row
    // recycled from a top-level row keeps it, hidden.
    let nested_handle = realized_drag_handle_for_path(&section, &nested);
    assert!(
        nested_handle.is_none_or(|handle| !handle.is_visible()),
        "descendant directory rows must not expose workspace-folder reorder handles"
    );
}

#[test]
fn test_workspace_folder_drop_indicator_decisions_follow_real_reorders() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::new("indicator-decisions"));
    let first = tempfile::tempdir().expect("first folder tempdir");
    let second = tempfile::tempdir().expect("second folder tempdir");
    let third = tempfile::tempdir().expect("third folder tempdir");
    section.load_workspace_folders(&[
        WorkspaceFolder::with_id(WorkspaceFolderId::new("first"), first.path().to_path_buf()),
        WorkspaceFolder::with_id(
            WorkspaceFolderId::new("second"),
            second.path().to_path_buf(),
        ),
        WorkspaceFolder::with_id(WorkspaceFolderId::new("third"), third.path().to_path_buf()),
    ]);

    assert!(
        section.drop_workspace_folder_before_would_show_indicator_for_test(
            &WorkspaceFolderId::new("third"),
            &WorkspaceFolderId::new("first"),
        ),
        "dropping third before first should show an above-row insertion line"
    );
    assert!(
        section.drop_workspace_folder_after_would_show_indicator_for_test(
            &WorkspaceFolderId::new("first"),
            &WorkspaceFolderId::new("third"),
        ),
        "dropping first after third should show a below-row insertion line"
    );
    assert!(
        !section.drop_workspace_folder_after_would_show_indicator_for_test(
            &WorkspaceFolderId::new("second"),
            &WorkspaceFolderId::new("first"),
        ),
        "drop positions that keep the current order should not show insertion feedback"
    );
    assert!(
        !section.drop_workspace_folder_before_would_show_indicator_for_test(
            &WorkspaceFolderId::new("missing"),
            &WorkspaceFolderId::new("first"),
        ),
        "invalid folder payloads should not show valid insertion feedback"
    );
}

#[test]
fn test_workspace_folder_drop_indicator_is_a_single_line_surface() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::new("indicator-line"));
    let first = tempfile::tempdir().expect("first folder tempdir");
    let second = tempfile::tempdir().expect("second folder tempdir");
    section.load_workspace_folders(&[
        WorkspaceFolder::with_id(WorkspaceFolderId::new("first"), first.path().to_path_buf()),
        WorkspaceFolder::with_id(
            WorkspaceFolderId::new("second"),
            second.path().to_path_buf(),
        ),
    ]);
    let _window = present_section_window(&section);

    let row_surface = realized_overlay_for_path(&section, first.path())
        .expect("top-level workspace folder row should have a row overlay");
    let drop_shield = realized_reorder_shield_for_path(&section, first.path())
        .expect("top-level workspace folder row should have a full-row DnD shield");
    let drop_target = realized_drop_target_for_path(&section, first.path())
        .expect("top-level workspace folder row should have a drop target surface");
    let line = drop_target
        .first_child()
        .and_downcast::<gtk4::Box>()
        .expect("drop target should contain the single painted insertion line");

    assert!(
        row_surface.has_css_class("workspace-folder-dnd-surface"),
        "the row overlay should carry the CSS hook that neutralizes GTK drop-active paint"
    );
    assert!(
        !row_surface.has_css_class("workspace-folder-drop-indicator"),
        "the row overlay must not carry the painted accent class"
    );
    assert!(
        drop_shield.has_css_class("workspace-folder-dnd-shield"),
        "the shield should carry the stable hook for DnD hit ownership"
    );
    assert!(
        !drop_shield.has_css_class("workspace-folder-drop-indicator"),
        "the full-row shield must never be the painted insertion indicator"
    );
    assert!(!drop_shield.can_target());
    assert_eq!(drop_shield.halign(), gtk4::Align::Fill);
    assert_eq!(drop_shield.valign(), gtk4::Align::Fill);
    assert!(drop_shield.hexpands());
    assert!(drop_shield.vexpands());
    assert!(
        drop_target.has_css_class("workspace-folder-drop-target"),
        "the outer overlay should be only the transparent positioning target"
    );
    assert!(
        !drop_target.has_css_class("workspace-folder-drop-indicator"),
        "the outer overlay must not carry the painted accent class"
    );
    assert!(
        line.has_css_class("workspace-folder-drop-indicator"),
        "only the inner fixed-height child should paint the insertion line"
    );
    assert_eq!(drop_target.height_request(), 2);
    assert_eq!(line.height_request(), 2);
    assert_eq!(line.valign(), gtk4::Align::Center);
    assert!(line.hexpands());
    assert!(!drop_target.can_target());
    assert!(!line.can_target());
    assert!(
        !drop_target.is_visible(),
        "drop feedback should stay hidden until a valid reorder target is hovered"
    );

    drop_target.set_valign(gtk4::Align::Start);
    drop_target.set_visible(true);
    row_surface.set_state_flags(gtk4::StateFlags::DROP_ACTIVE, false);
    drop_target.set_state_flags(gtk4::StateFlags::DROP_ACTIVE, false);
    flush_events();
    assert!(
        row_surface.height() > drop_target.height() * 4,
        "the row surface should remain much taller than the insertion feedback"
    );
    assert!(
        drop_shield.height() >= row_surface.height().saturating_sub(1),
        "the shield should cover the row allocation without becoming the visual feedback"
    );
    assert!(
        drop_target.height() <= 3,
        "visible reorder feedback should allocate as one narrow line, not a row rectangle"
    );
    AccessibleAudit::new()
        .states(&[
            gtk4::AccessibleState::Hidden,
            gtk4::AccessibleState::Disabled,
        ])
        .assert_on(&drop_target);
    AccessibleAudit::new()
        .states(&[
            gtk4::AccessibleState::Hidden,
            gtk4::AccessibleState::Disabled,
        ])
        .assert_on(&drop_shield);
    assert!(
        line.height() <= 3,
        "the painted child should stay a narrow rounded insertion line"
    );
}

#[test]
fn test_workspace_folder_reorder_drag_hover_does_not_expand_or_restart_watch() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::new("drag-hover-inert"));
    let first = tempfile::tempdir().expect("first folder tempdir");
    let second = tempfile::tempdir().expect("second folder tempdir");
    let nested = first.path().join("nested");
    let nested_file = nested.join("child.txt");
    let second_child = second.path().join("second-child");
    fixture::create_dir_all(&nested);
    fixture::write_text(&nested_file, "nested file");
    fixture::create_dir_all(&second_child);

    section.load_workspace_folders(&[
        WorkspaceFolder::with_id(WorkspaceFolderId::new("first"), first.path().to_path_buf()),
        WorkspaceFolder::with_id(
            WorkspaceFolderId::new("second"),
            second.path().to_path_buf(),
        ),
    ]);
    let _window = present_section_window(&section);

    row_for_path(&section, first.path())
        .expect("first top-level folder should be in the tree")
        .set_expanded(true);
    wait_until(Duration::from_secs(5), || {
        tree_contains_path(&section, &nested)
    });
    assert!(
        !tree_contains_path(&section, &nested_file),
        "nested descendants should start unmaterialized"
    );
    assert!(
        !tree_contains_path(&section, &second_child),
        "collapsed top-level target descendants should start unmaterialized"
    );

    section.stop_workspace_watch_for_test();
    let initial_generation = section.workspace_section_evidence().watch_target_generation;
    let initial_targets = section.workspace_section_evidence().watch_targets;
    let nested_row = row_for_path(&section, &nested).expect("nested folder should be visible");
    let second_row =
        row_for_path(&section, second.path()).expect("second top-level folder should be visible");
    let second_expander = realized_expander_for_path(&section, second.path())
        .expect("second top-level folder expander should be realized");
    let nested_expander = realized_expander_for_path(&section, &nested)
        .expect("nested folder expander should be realized");
    let second_shield = realized_reorder_shield_for_path(&section, second.path())
        .expect("second top-level folder should have a reorder shield");
    // Descendant rows are created without reorder surfaces; the shield is
    // given to every realized row when a drag starts (D17).
    assert!(
        realized_reorder_shield_for_path(&section, &nested).is_none(),
        "a descendant row should carry no reorder shield outside a drag"
    );
    assert!(
        realized_drop_target_for_path(&section, &nested).is_none(),
        "a descendant row should carry no insertion-line surface"
    );
    let second_drop_target = realized_drop_target_for_path(&section, second.path())
        .expect("second top-level folder should have insertion-line surface");
    assert!(
        second_expander.can_target(),
        "folder expanders should normally receive pointer targeting"
    );
    assert!(
        nested_expander.can_target(),
        "descendant folder expanders should normally receive pointer targeting"
    );
    assert!(
        !second_shield.can_target(),
        "reorder shields should be inert outside active drags"
    );
    AccessibleAudit::new()
        .states(&[
            gtk4::AccessibleState::Hidden,
            gtk4::AccessibleState::Disabled,
        ])
        .assert_on(&second_shield);
    let nested_shield = std::cell::RefCell::new(None::<gtk4::Widget>);

    let expanded_transitions = Rc::new(Cell::new(0));
    let second_transitions = Rc::clone(&expanded_transitions);
    second_row.connect_notify_local(Some("expanded"), move |_, _| {
        second_transitions.set(second_transitions.get() + 1);
    });
    let nested_transitions = Rc::clone(&expanded_transitions);
    nested_row.connect_notify_local(Some("expanded"), move |_, _| {
        nested_transitions.set(nested_transitions.get() + 1);
    });

    let before_drag_scan_pressure = section.workspace_section_evidence().scan_pressure;
    section.reset_workspace_folder_reorder_drag_hover_fallback_count_for_test();
    section.with_active_workspace_folder_reorder_drag_for_test(
        &WorkspaceFolderId::new("first"),
        || {
            assert!(
                LushtextWorkspaceSection::workspace_folder_reorder_drag_owns_row_hover_for_test(),
                "active reorder drags should be owned by inert row surfaces before expanders see hover"
            );
            assert!(
                second_expander.can_target(),
                "reorder drags must not retarget the top-level disclosure widget"
            );
            assert!(
                nested_expander.can_target(),
                "reorder drags must not retarget descendant disclosure widgets"
            );
            // Every realized row, file rows included, owns drag hover through
            // a targetable shield as soon as the drag starts.
            assert_eq!(
                realized_rows_with_targetable_shield(&section),
                realized_file_row_count(&section),
                "every realized row should get a targetable shield when the drag starts"
            );
            let shield = realized_reorder_shield_for_path(&section, &nested)
                .expect("the drag start should give the descendant row a shield");
            AccessibleAudit::new()
                .states(&[
                    gtk4::AccessibleState::Hidden,
                    gtk4::AccessibleState::Disabled,
                ])
                .assert_on(&shield);
            assert!(
                second_shield.can_target() && shield.can_target(),
                "active reorder drags should target the row shields instead of expanders"
            );
            nested_shield.replace(Some(shield));
            let valid_hover =
                section.simulate_workspace_folder_reorder_hover_after_for_test(second.path());
            assert!(valid_hover.owns_hover, "valid hover should be shield-owned");
            assert!(
                valid_hover.shows_indicator,
                "valid top-level hover should show insertion feedback"
            );
            assert!(valid_hover.accepts_drop, "valid top-level hover should accept drop");
            assert_eq!(
                visible_reorder_drop_target_count(&section),
                1,
                "valid hover should show exactly one insertion-line surface"
            );
            assert!(
                second_drop_target.property::<bool>("visible"),
                "valid top-level hover should show the target row insertion line"
            );
            flush_events();
            assert!(
                !second_row.is_expanded(),
                "drag hover over a collapsed top-level folder must never request expansion"
            );
            assert!(
                !tree_contains_path(&section, &second_child),
                "drag hover must not materialize children for top-level folders"
            );

            let invalid_hover =
                section.simulate_workspace_folder_reorder_hover_before_for_test(&nested);
            assert!(
                invalid_hover.owns_hover,
                "invalid descendant hover should still be shield-owned"
            );
            assert!(
                !invalid_hover.shows_indicator,
                "invalid descendant hover should show no insertion feedback"
            );
            assert!(
                !invalid_hover.accepts_drop,
                "invalid descendant hover should reject drops"
            );
            assert_eq!(
                visible_reorder_drop_target_count(&section),
                0,
                "invalid descendant hover should be owned but show no insertion line"
            );
            assert!(
                realized_drop_target_for_path(&section, &nested)
                    .is_none_or(|surface| !surface.property::<bool>("visible")),
                "descendant hover should show no insertion-line surface"
            );
            assert!(
                !nested_row.is_expanded(),
                "drag hover over descendant folders must never request expansion"
            );
            assert!(
                !tree_contains_path(&section, &nested_file),
                "drag hover must not materialize children for descendant folders"
            );
            assert_eq!(
                expanded_transitions.get(),
                0,
                "reorder hover should not emit any expanded-state transition"
            );
            assert_eq!(
                section.workspace_section_evidence().reorder_drag_hover_fallback_count,
                0,
                "shield-owned hover should never request the defensive child-model fallback"
            );
            let during_drag_scan_pressure = section.workspace_section_evidence().scan_pressure;
            assert_eq!(
                during_drag_scan_pressure.scan_submissions,
                before_drag_scan_pressure.scan_submissions,
                "folder-reorder drag hover must submit zero child scans"
            );
            assert_eq!(
                during_drag_scan_pressure.child_materializations,
                before_drag_scan_pressure.child_materializations,
                "folder-reorder drag hover must materialize nothing"
            );
            assert_eq!(
                during_drag_scan_pressure.pending_materializations, 0,
                "folder-reorder drag hover must queue zero pending materializations"
            );
        },
    );

    assert!(
        second_expander.can_target(),
        "folder expanders should be targetable again when reorder drag ends"
    );
    assert!(
        !LushtextWorkspaceSection::workspace_folder_reorder_drag_owns_row_hover_for_test(),
        "row-surface drag ownership should end with the reorder drag"
    );
    let nested_shield = nested_shield
        .take()
        .expect("the descendant row's shield was created during the drag");
    assert!(
        !second_shield.can_target() && !nested_shield.can_target(),
        "row shields should become inert again when reorder drag ends"
    );
    assert_eq!(
        visible_reorder_drop_target_count(&section),
        0,
        "ending the drag should clear all insertion-line feedback"
    );
    assert_eq!(
        section.workspace_section_evidence().watch_target_generation,
        initial_generation,
        "drag-hover expansion suppression must not restart workspace watching"
    );
    assert_eq!(
        section.workspace_section_evidence().watch_targets,
        initial_targets,
        "drag hover should leave materialized watch coverage unchanged"
    );
}

#[test]
fn test_workspace_folder_reorder_row_recycling_resets_indicator_and_rebinds_shield() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::new("drag-row-recycle"));
    let first = tempfile::tempdir().expect("first folder");
    let second = tempfile::tempdir().expect("second folder");
    section.load_workspace_folders(&[
        WorkspaceFolder::with_id(WorkspaceFolderId::new("first"), first.path().to_path_buf()),
        WorkspaceFolder::with_id(
            WorkspaceFolderId::new("second"),
            second.path().to_path_buf(),
        ),
    ]);
    let _window = present_section_window(&section);
    let replacement_root = tempfile::tempdir().expect("replacement workspace folder parent");

    section.with_active_workspace_folder_reorder_drag_for_test(
        &WorkspaceFolderId::new("first"),
        || {
            let hover =
                section.simulate_workspace_folder_reorder_hover_after_for_test(second.path());
            assert!(
                hover.shows_indicator,
                "pre-recycle valid hover should show insertion feedback"
            );
            assert_eq!(visible_reorder_drop_target_count(&section), 1);

            let replacement_a = replacement_root.path().join("replacement-a");
            let replacement_b = replacement_root.path().join("replacement-b");
            let replacement_child = replacement_a.join("child.txt");
            fixture::create_dir_all(&replacement_a);
            fixture::create_dir_all(&replacement_b);
            fixture::write_text(&replacement_child, "child");
            section.load_workspace_folders(&[
                WorkspaceFolder::with_id(
                    WorkspaceFolderId::new("replacement-a"),
                    replacement_a.clone(),
                ),
                WorkspaceFolder::with_id(WorkspaceFolderId::new("replacement-b"), replacement_b),
            ]);
            wait_until(Duration::from_secs(5), || {
                top_level_workspace_folder_ids(&section)
                    == ["replacement-a".to_string(), "replacement-b".to_string()]
                    && realized_reorder_shield_for_path(&section, &replacement_a).is_some()
            });

            let rebound_shield = realized_reorder_shield_for_path(&section, &replacement_a)
                .expect("rebound row should still have a shield");
            let rebound_drop_target = realized_drop_target_for_path(&section, &replacement_a)
                .expect("rebound row should still have an insertion-line surface");
            let rebound_handle = realized_drag_handle_for_path(&section, &replacement_a)
                .expect("rebound top-level row should still have a drag handle");
            let rebound_expander = realized_expander_for_path(&section, &replacement_a)
                .expect("rebound top-level row should still have an expander");

            assert!(
                rebound_shield.can_target(),
                "rows rebound during an active drag should target the shield, not the expander"
            );
            assert!(
                !rebound_drop_target.property::<bool>("visible"),
                "recycled rows must not keep a stale insertion line"
            );
            assert!(
                rebound_handle.is_visible() && rebound_handle.is_sensitive(),
                "recycled top-level workspace folders should restore drag-handle state"
            );
            assert!(
                rebound_expander.can_target(),
                "recycled rows should keep ordinary expander targeting intact"
            );
            assert_eq!(visible_reorder_drop_target_count(&section), 0);
        },
    );

    let top_level_path = section
        .imp()
        .tree_state
        .borrow()
        .original_folders
        .first()
        .expect("replacement folder should remain loaded")
        .path()
        .to_path_buf();
    let shield = realized_reorder_shield_for_path(&section, &top_level_path)
        .expect("replacement row should remain realized");
    assert!(
        !shield.can_target(),
        "row shields should be inert again after the active drag guard drops"
    );
    assert!(
        realized_expander_for_path(&section, &top_level_path)
            .expect("replacement row should keep an expander")
            .can_target(),
        "ordinary row targeting should remain available after recycling"
    );
}

#[test]
fn test_workspace_folder_reorder_shield_is_inert_outside_drag_for_normal_interactions() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::new("shield-inert-normal"));
    let folder = tempfile::tempdir().expect("workspace folder");
    let other = tempfile::tempdir().expect("second workspace folder");
    let nested = folder.path().join("src");
    let file = nested.join("main.rs");
    fixture::create_dir_all(&nested);
    fixture::write_text(&file, "fn main() {}\n");
    section.load_workspace_folders(&[
        WorkspaceFolder::with_id(
            WorkspaceFolderId::new("folder"),
            folder.path().to_path_buf(),
        ),
        WorkspaceFolder::with_id(WorkspaceFolderId::new("other"), other.path().to_path_buf()),
    ]);
    let _window = present_section_window(&section);

    let folder_shield = realized_reorder_shield_for_path(&section, folder.path())
        .expect("top-level folder row should have a reorder shield");
    let folder_expander = realized_expander_for_path(&section, folder.path())
        .expect("top-level folder row should have an expander");
    assert!(!folder_shield.can_target());
    assert!(folder_expander.can_target());

    row_for_path(&section, folder.path())
        .expect("folder should be indexed")
        .set_expanded(true);
    wait_until(Duration::from_secs(5), || {
        tree_contains_path(&section, &nested)
    });

    row_for_path(&section, &nested)
        .expect("nested directory should be visible")
        .set_expanded(true);
    wait_until(Duration::from_secs(5), || {
        tree_contains_path(&section, &file)
    });

    let activated = Rc::new(RefCell::new(None::<PathBuf>));
    let activated_clone = Rc::clone(&activated);
    section.connect_file_activated(move |path| {
        *activated_clone.borrow_mut() = Some(path.to_path_buf());
    });
    let file_index = tree_model_index_for_path(&section, &file).expect("file should be indexed");
    section
        .imp()
        .file_tree_view
        .emit_by_name::<()>("activate", &[&file_index]);
    flush_events();
    assert_eq!(*activated.borrow(), Some(file.clone()));

    prepare_context_menu_for_path(&section, &file);
    let labels = current_context_menu_labels(&section);
    assert!(labels.iter().any(|label| label == "Rename"));
    assert!(labels.iter().any(|label| label == "Delete"));
    dismiss_context_popovers(&section);

    select_path(&section, &file);
    assert!(section.toggle_peek_for_selection());
    wait_until(Duration::from_secs(5), || {
        section.peek_visible() && section.peeked_path().as_deref() == Some(file.as_path())
    });
    section.dismiss_peek(false);

    section.focus_folder(&nested);
    flush_events();
    assert_eq!(
        section.imp().tree_state.borrow().drilldown_stack.last(),
        Some(&nested),
        "focus-folder should remain reachable outside active reorder drags"
    );
    assert!(
        section
            .imp()
            .tree_state
            .borrow()
            .workspace_folder_ids
            .contains_key(folder.path())
    );
}

#[test]
fn test_workspace_folder_reorder_shield_path_does_not_mutate_filesystem() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::new("drag-fs-safe"));
    let first = tempfile::tempdir().expect("first folder");
    let second = tempfile::tempdir().expect("second folder");
    let third = tempfile::tempdir().expect("third folder");
    let first_file = first.path().join("alpha.txt");
    let second_file = second.path().join("beta.txt");
    let third_file = third.path().join("gamma.txt");
    fixture::write_text(&first_file, "alpha");
    fixture::write_text(&second_file, "beta");
    fixture::write_text(&third_file, "gamma");
    section.load_workspace_folders(&[
        WorkspaceFolder::with_id(WorkspaceFolderId::new("first"), first.path().to_path_buf()),
        WorkspaceFolder::with_id(
            WorkspaceFolderId::new("second"),
            second.path().to_path_buf(),
        ),
        WorkspaceFolder::with_id(WorkspaceFolderId::new("third"), third.path().to_path_buf()),
    ]);
    let _window = present_section_window(&section);

    let reordered = Rc::new(Cell::new(false));
    let reordered_clone = Rc::clone(&reordered);
    section.connect_reorder_folder_to_index_requested(move |_, _, _| {
        reordered_clone.set(true);
    });
    section.with_active_workspace_folder_reorder_drag_for_test(
        &WorkspaceFolderId::new("third"),
        || {
            let hover =
                section.simulate_workspace_folder_reorder_hover_before_for_test(first.path());
            assert!(
                hover.owns_hover,
                "filesystem-safety hover should be shield-owned"
            );
            assert!(
                hover.shows_indicator,
                "filesystem-safety hover should show valid insertion feedback"
            );
            assert!(
                hover.accepts_drop,
                "filesystem-safety hover should accept the metadata-only drop"
            );
            assert!(section.drop_workspace_folder_before_for_test(
                &WorkspaceFolderId::new("third"),
                &WorkspaceFolderId::new("first"),
            ));
        },
    );

    assert!(
        reordered.get(),
        "the normal reorder callback path should still fire"
    );
    assert_eq!(fixture::read_text(&first_file), "alpha");
    assert_eq!(fixture::read_text(&second_file), "beta");
    assert_eq!(fixture::read_text(&third_file), "gamma");
    assert!(
        !fs_metadata::exists(&first.path().join("gamma.txt"))
            && !fs_metadata::exists(&second.path().join("gamma.txt"))
            && fs_metadata::exists(&third_file),
        "reorder must not move, copy, rename, delete, or rewrite user files"
    );
}

#[test]
fn test_workspace_section_header_button_carries_vertical_spacing() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::default());
    assert_eq!(section.imp().file_tree_slice.margin_top(), 0);
    assert_eq!(section.imp().collapse_button.valign(), gtk4::Align::Center);
    assert_eq!(section.imp().collapse_button.margin_top(), 6);
    assert_eq!(section.imp().collapse_button.margin_bottom(), 6);
    assert_eq!(
        section.imp().add_folder_button.valign(),
        gtk4::Align::Center
    );
    assert_eq!(section.imp().add_folder_button.margin_top(), 6);
    assert_eq!(section.imp().add_folder_button.margin_bottom(), 6);
    assert_eq!(section.imp().refresh_button.valign(), gtk4::Align::Center);
    assert_eq!(section.imp().refresh_button.margin_top(), 6);
    assert_eq!(section.imp().refresh_button.margin_bottom(), 6);
}

#[test]
fn test_workspace_section_refresh_button_is_rightmost_header_control() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::default());

    let refresh_widget = section
        .imp()
        .refresh_button
        .clone()
        .upcast::<gtk4::Widget>();
    let mut child = section.imp().header_box.first_child();
    let mut refresh_child = None;
    while let Some(candidate) = child {
        if candidate.as_ptr() == refresh_widget.as_ptr() {
            refresh_child = candidate.downcast::<gtk4::Button>().ok();
            break;
        }
        child = candidate.next_sibling();
    }
    let refresh_child = refresh_child.expect("header should contain the refresh button");

    let add_folder_child = section
        .imp()
        .add_folder_button
        .clone()
        .upcast::<gtk4::Widget>();
    assert!(
        refresh_child
            .prev_sibling()
            .is_some_and(|child| child.as_ptr() == add_folder_child.as_ptr()),
        "refresh should stay after the add-folder control"
    );

    let mut trailing_child = refresh_child.next_sibling();
    while let Some(child) = trailing_child {
        assert!(
            !child.is::<gtk4::Button>(),
            "no workspace-section header button should appear to the right of refresh"
        );
        trailing_child = child.next_sibling();
    }
}

#[test]
fn test_workspace_section_add_folder_button_sits_before_refresh() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::default());

    let collapse_child = section
        .imp()
        .header_box
        .first_child()
        .and_downcast::<gtk4::Button>()
        .expect("first header child should be the collapse button");
    assert_eq!(
        collapse_child.as_ptr(),
        section.imp().collapse_button.as_ptr()
    );

    let add_folder_child = section
        .imp()
        .add_folder_button
        .clone()
        .upcast::<gtk4::Widget>();
    let refresh_child = section
        .imp()
        .refresh_button
        .clone()
        .upcast::<gtk4::Widget>();

    assert!(
        add_folder_child
            .next_sibling()
            .is_some_and(|child| child.as_ptr() == refresh_child.as_ptr()),
        "add-folder should remain immediately before refresh"
    );
}

#[test]
fn test_single_directory_folder_row_keeps_real_folder_presentation() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::default());

    let dir = tempfile::tempdir().expect("expected operation to succeed");
    fixture::write_text(&dir.path().join("main.rs"), "fn main() {}\n");
    section.load_folders(&[FolderTreeEntry::Directory {
        path: dir.path().to_path_buf(),
    }]);

    let (_window, icon, label) = realized_folder_row_widgets(&section);
    assert_eq!(icon.icon_name().as_deref(), Some("folder"));
    assert_eq!(
        label.label().as_str(),
        dir.path()
            .file_name()
            .expect("tempdir should have a folder name")
            .to_string_lossy()
    );
}

#[test]
fn test_drilldown_folder_row_keeps_actual_folder_presentation() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::default());

    let dir = tempfile::tempdir().expect("expected operation to succeed");
    let nested = dir.path().join("nested");
    fixture::create_dir(&nested);
    fixture::write_text(&nested.join("lib.rs"), "pub fn demo() {}\n");
    section.load_folders(&[FolderTreeEntry::Directory {
        path: dir.path().to_path_buf(),
    }]);
    section.focus_folder(&nested);

    let (_window, icon, label) = realized_folder_row_widgets(&section);
    assert_eq!(icon.icon_name().as_deref(), Some("folder"));
    assert_eq!(label.label().as_str(), "nested");
}

#[test]
fn test_file_tree_file_row_uses_regular_content_type_icon() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::default());

    let dir = tempfile::tempdir().expect("expected operation to succeed");
    let image_path = dir.path().join("preview.png");
    fixture::write_bytes(&image_path, b"not a real image, extension is enough");
    section.load_folders(&[FolderTreeEntry::File { path: image_path }]);

    let (_window, icon, label) = realized_folder_row_widgets(&section);
    assert_eq!(label.label().as_str(), "preview.png");
    assert_eq!(icon.storage_type(), gtk4::ImageType::Gicon);

    let gicon = icon
        .gicon()
        .expect("file row should use a content-type icon");
    let names = themed_icon_names(&gicon);
    assert!(
        names.iter().any(|name| name.contains("image")),
        "image file row should use image-themed icon names, got {names:?}"
    );
    assert!(
        names
            .first()
            .is_some_and(|name| !name.ends_with("-symbolic")),
        "file row should prefer a regular themed icon, got {names:?}"
    );
}

#[test]
fn test_workspace_row_state_css_keeps_click_selection_transient() {
    ensure_gtk_init();
    let css = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../resources/style/style.css"
    ));
    assert!(css.contains("listview.workspace-file-tree row:selected"));
    assert!(css.contains("background-color: transparent"));
    assert!(css.contains("listview.workspace-file-tree row:hover"));
    assert!(css.contains("listview.workspace-file-tree row:active"));
    assert!(css.contains("listview.workspace-file-tree row:focus"));

    let section = LushtextWorkspaceSection::new(WorkspaceId::new("row-state-css"));
    let dir = tempfile::tempdir().expect("row state css tempdir");
    let file = dir.path().join("plain.txt");
    fixture::write_text(&file, "plain");
    section.load_folders(&[FolderTreeEntry::File { path: file.clone() }]);
    let _window = present_section_window(&section);

    assert!(
        section
            .imp()
            .file_tree_view
            .has_css_class("workspace-file-tree")
    );
    select_path(&section, &file);
    assert_eq!(
        selected_tree_path(&section).as_deref(),
        Some(file.as_path())
    );
    assert_workspace_row_state(&section, &file, WorkspaceRowMarker::Closed);
}

#[test]
fn test_workspace_row_state_open_and_active_markers_apply_to_files_only() {
    let fixture = make_peek_fixture();
    let _window = present_section_window(&fixture.section);

    assert_workspace_row_state(
        &fixture.section,
        &fixture.text_a,
        WorkspaceRowMarker::Closed,
    );
    assert_workspace_row_state(
        &fixture.section,
        &fixture.text_b,
        WorkspaceRowMarker::Closed,
    );
    assert_workspace_row_state(
        &fixture.section,
        &fixture.directory,
        WorkspaceRowMarker::Closed,
    );

    fixture.section.set_file_row_state_for_test(
        &[fixture.text_a.as_path(), fixture.text_b.as_path()],
        &[fixture.text_b.as_path()],
    );

    assert_workspace_row_state(
        &fixture.section,
        &fixture.text_a,
        WorkspaceRowMarker::OpenInactive,
    );
    assert_workspace_row_state(
        &fixture.section,
        &fixture.text_b,
        WorkspaceRowMarker::OpenActive,
    );
    assert_workspace_row_state(
        &fixture.section,
        &fixture.directory,
        WorkspaceRowMarker::Closed,
    );

    fixture
        .section
        .set_file_row_state_for_test(&[fixture.text_a.as_path()], &[fixture.text_a.as_path()]);
    assert_workspace_row_state(
        &fixture.section,
        &fixture.text_a,
        WorkspaceRowMarker::OpenActive,
    );
    assert_workspace_row_state(
        &fixture.section,
        &fixture.text_b,
        WorkspaceRowMarker::Closed,
    );
}

#[test]
fn test_workspace_row_state_keyboard_peek_preserves_selection_without_open_marker() {
    let fixture = make_peek_fixture();
    let window = present_section_window(&fixture.section);

    select_path(&fixture.section, &fixture.text_a);
    tree_view(&fixture.section).grab_focus();
    assert_workspace_row_state(
        &fixture.section,
        &fixture.text_a,
        WorkspaceRowMarker::Closed,
    );

    emit_key_pressed_on_focus(&window, gtk4::gdk::Key::space);
    wait_until(Duration::from_secs(2), || {
        fixture.section.peek_visible()
            && fixture.section.peeked_path().as_deref() == Some(fixture.text_a.as_path())
            && peek_body_text(&fixture.section).contains("alpha")
    });

    assert_eq!(
        selected_tree_path(&fixture.section).as_deref(),
        Some(fixture.text_a.as_path())
    );
    assert_workspace_row_state(
        &fixture.section,
        &fixture.text_a,
        WorkspaceRowMarker::Closed,
    );
    assert_tree_focus(&window, &fixture.section);
}

#[test]
fn test_workspace_row_state_recycling_clears_stale_marker_after_model_rebuild() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::new("row-state-recycle"));
    let dir = tempfile::tempdir().expect("row state recycle tempdir");
    let first = dir.path().join("first.txt");
    let second = dir.path().join("second.txt");
    fixture::write_text(&first, "first");
    fixture::write_text(&second, "second");
    section.load_folders(&[
        FolderTreeEntry::File {
            path: first.clone(),
        },
        FolderTreeEntry::File { path: second },
    ]);
    let replacement = dir.path().join("replacement.txt");
    fixture::write_text(&replacement, "replacement");
    let _window = present_section_window(&section);

    section.set_file_row_state_for_test(&[first.as_path()], &[first.as_path()]);
    assert_workspace_row_state(&section, &first, WorkspaceRowMarker::OpenActive);

    section.load_folders(&[FolderTreeEntry::File {
        path: replacement.clone(),
    }]);
    wait_until(Duration::from_secs(2), || {
        section.file_row_state_for_test(&replacement).is_some()
    });
    assert_workspace_row_state(&section, &replacement, WorkspaceRowMarker::Closed);

    section.set_file_row_state_for_test(&[replacement.as_path()], &[replacement.as_path()]);
    assert_workspace_row_state(&section, &replacement, WorkspaceRowMarker::OpenActive);
    section.set_file_row_state_for_test(&[], &[]);
    assert_workspace_row_state(&section, &replacement, WorkspaceRowMarker::Closed);
}

#[test]
fn test_workspace_row_state_overlapping_workspace_folders_mark_duplicate_file_rows() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::new("row-state-overlap"));
    let dir = tempfile::tempdir().expect("row state overlap tempdir");
    let parent = dir.path().join("project");
    let child = parent.join("src");
    let file = child.join("main.rs");
    fixture::create_dir_all(&child);
    fixture::write_text(&file, "fn main() {}\n");
    section.load_workspace_folders(&[
        WorkspaceFolder::with_id(WorkspaceFolderId::new("parent"), parent),
        WorkspaceFolder::with_id(WorkspaceFolderId::new("child"), child.clone()),
    ]);
    let _window = present_section_window_with_size(&section, 420, 620);

    section.expand_folders();
    wait_until(Duration::from_secs(3), || {
        row_count_for_path(&section, &child) >= 2
    });
    for child_row in rows_for_path(&section, &child) {
        child_row.set_expanded(true);
    }
    wait_until(Duration::from_secs(3), || {
        row_count_for_path(&section, &file) >= 2
            && realized_workspace_row_state_count(&section, &file, WorkspaceRowMarker::Closed) >= 2
    });

    section.set_file_row_state_for_test(&[file.as_path()], &[]);
    wait_until(Duration::from_secs(2), || {
        realized_workspace_row_state_count(&section, &file, WorkspaceRowMarker::OpenInactive) >= 2
    });
    section.set_file_row_state_for_test(&[file.as_path()], &[file.as_path()]);
    wait_until(Duration::from_secs(2), || {
        realized_workspace_row_state_count(&section, &file, WorkspaceRowMarker::OpenActive) >= 2
    });
}

#[test]
fn test_workspace_section_chrome_icons_remain_symbolic() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::default());

    let dir = tempfile::tempdir().expect("expected operation to succeed");
    let nested = dir.path().join("nested");
    fixture::create_dir(&nested);
    // Non-empty, so its row can be focused.
    fixture::write_text(&nested.join("inside.txt"), "x");
    section.load_folders(&[FolderTreeEntry::Directory {
        path: dir.path().to_path_buf(),
    }]);

    assert_eq!(
        section.imp().collapse_button.icon_name().as_deref(),
        Some("pan-down-symbolic")
    );
    assert_eq!(
        section.imp().add_folder_button.icon_name().as_deref(),
        Some("folder-new-symbolic")
    );
    assert_eq!(
        section.imp().refresh_button.icon_name().as_deref(),
        Some("view-refresh-symbolic")
    );
    assert_eq!(
        section.imp().drilldown_back_button.icon_name().as_deref(),
        Some("go-previous-symbolic")
    );

    let window = present_section_window(&section);
    // The Focus Folder control exists only on rows that can be focused, a
    // non-root directory (D17).
    section.expand_folders();
    wait_until(Duration::from_secs(5), || {
        realized_overlay_for_path(&section, &nested).is_some()
    });
    let overlay = realized_overlay_for_path(&section, &nested)
        .expect("the nested directory row should be realized");
    let mut child = overlay.first_child();
    let mut focus_button = None;
    while let Some(candidate) = child {
        if let Some(button) = candidate.downcast_ref::<gtk4::Button>()
            && button.icon_name().as_deref() == Some("go-next-symbolic")
        {
            focus_button = Some(button.clone());
            break;
        }
        child = candidate.next_sibling();
    }
    let focus_button = focus_button.expect("focus-folder overlay control should be a button");
    assert_eq!(
        focus_button.icon_name().as_deref(),
        Some("go-next-symbolic")
    );
    window.close();
}

#[test]
fn test_file_activation_still_emits_after_regular_icon_binding() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::default());

    let dir = tempfile::tempdir().expect("expected operation to succeed");
    let file_path = dir.path().join("main.rs");
    fixture::write_text(&file_path, "fn main() {}\n");
    section.load_folders(&[FolderTreeEntry::File {
        path: file_path.clone(),
    }]);
    let _window = present_section_window(&section);
    wait_until(Duration::from_secs(2), || {
        section.imp().file_tree_view.first_child().is_some()
    });

    let activated = Rc::new(RefCell::new(None::<PathBuf>));
    {
        let activated = activated.clone();
        section.connect_file_activated(move |path| {
            *activated.borrow_mut() = Some(path.to_path_buf());
        });
    }

    section
        .imp()
        .file_tree_view
        .emit_by_name::<()>("activate", &[&0u32]);
    flush_events();

    assert_eq!(*activated.borrow(), Some(file_path));
}

// --- Context menu ---

#[test]
fn test_workspace_section_file_context_menu_created() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::default());
    assert!(
        section
            .imp()
            .tree_state
            .borrow()
            .context_menus
            .file_menu
            .is_some()
    );
}

#[test]
fn test_workspace_section_context_menu_no_arrow() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::default());
    let popover = section
        .imp()
        .tree_state
        .borrow()
        .context_menus
        .file_menu
        .as_ref()
        .map(|menu| menu.popover.clone());
    let popover = popover.as_ref().expect("expected operation to succeed");
    assert!(!popover.has_arrow());
}

#[test]
fn test_workspace_section_context_menu_lists_local_history() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::new("file-menu-history"));
    let folder = tempfile::tempdir().expect("workspace folder");
    let file = folder.path().join("history.txt");
    fixture::write_text(&file, "history body\n");

    section.load_folders(&[FolderTreeEntry::File { path: file.clone() }]);
    let _window = present_section_window(&section);
    prepare_context_menu_for_path(&section, &file);

    let labels = current_context_menu_labels(&section);
    assert!(
        labels.iter().any(|label| label == "Local History…"),
        "file context menu should advertise Local History"
    );
}

#[test]
fn test_workspace_section_file_context_menu_keeps_file_actions_only() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::new("file-menu-actions"));
    let folder = tempfile::tempdir().expect("workspace folder");
    let file = folder.path().join("file-actions.txt");
    fixture::write_text(&file, "file action body\n");

    section.load_folders(&[FolderTreeEntry::File { path: file.clone() }]);
    let _window = present_section_window(&section);
    prepare_context_menu_for_path(&section, &file);

    let labels = current_context_menu_labels(&section);

    assert!(labels.iter().any(|label| label == "Open Document Note…"));
    assert!(labels.iter().any(|label| label == "Rename"));
    assert!(labels.iter().any(|label| label == "Delete"));
    assert!(!labels.iter().any(|label| label == "Open Folder Note…"));
    assert!(!labels.iter().any(|label| label == "Move Up"));
    assert!(!labels.iter().any(|label| label == "Move Down"));
}

#[test]
fn test_workspace_section_folder_context_menu_lists_membership_actions() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::new("folder-menu-actions"));
    let folder = tempfile::tempdir().expect("workspace folder");

    section.load_workspace_folders(&[WorkspaceFolder::with_id(
        WorkspaceFolderId::new("folder-id"),
        folder.path().to_path_buf(),
    )]);
    let _window = present_section_window(&section);
    wait_until(Duration::from_secs(2), || {
        realized_overlay_for_path(&section, folder.path()).is_some()
    });
    prepare_context_menu_for_path(&section, folder.path());

    let labels = current_context_menu_labels(&section);

    assert!(labels.iter().any(|label| label == "Open Folder Note…"));
    assert!(labels.iter().any(|label| label == "Move Up"));
    assert!(labels.iter().any(|label| label == "Move Down"));
    assert!(labels.iter().any(|label| label == "Remove from Workspace"));
    assert!(labels.iter().any(|label| label == "New File"));
    assert!(labels.iter().any(|label| label == "New Folder"));
    assert!(!labels.iter().any(|label| label == "Delete"));
}

#[test]
fn test_descendant_file_context_menu_keeps_file_actions_under_workspace_folder() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::new("ws-file-actions"));
    let folder = tempfile::tempdir().expect("workspace folder");
    let nested = folder.path().join("src");
    let file = nested.join("main.rs");
    fixture::create_dir_all(&nested);
    fixture::write_text(&file, "fn main() {}\n");

    section.load_workspace_folders(&[WorkspaceFolder::with_id(
        WorkspaceFolderId::new("folder-id"),
        folder.path().to_path_buf(),
    )]);
    let _window = present_section_window(&section);

    section.expand_folders();
    wait_until(Duration::from_secs(5), || {
        tree_contains_path(&section, &nested)
    });
    row_for_path(&section, &nested)
        .expect("nested directory should be visible")
        .set_expanded(true);
    wait_until(Duration::from_secs(5), || {
        tree_contains_path(&section, &file)
    });
    prepare_context_menu_for_path(&section, &file);
    let labels = current_context_menu_labels(&section);
    assert!(labels.iter().any(|label| label == "Open Document Note…"));
    assert!(labels.iter().any(|label| label == "Local History…"));
    assert!(labels.iter().any(|label| label == "New File"));
    assert!(labels.iter().any(|label| label == "New Folder"));
    assert!(labels.iter().any(|label| label == "Rename"));
    assert!(labels.iter().any(|label| label == "Delete"));
    assert!(!labels.iter().any(|label| label == "Open Folder Note…"));
    assert!(!labels.iter().any(|label| label == "Remove from Workspace"));
    assert!(!labels.iter().any(|label| label == "Move Up"));
    assert!(!labels.iter().any(|label| label == "Move Down"));
    let context = section.workspace_section_evidence();
    assert!(context.context_target_workspace_folder_id.is_none());
    assert_eq!(context.context_target_path.as_deref(), Some(file.as_path()));

    let activated = Rc::new(RefCell::new(None::<PathBuf>));
    let activated_clone = Rc::clone(&activated);
    section.connect_file_activated(move |path| {
        *activated_clone.borrow_mut() = Some(path.to_path_buf());
    });
    let file_index =
        tree_model_index_for_path(&section, &file).expect("file should be in the tree model");
    section
        .imp()
        .file_tree_view
        .emit_by_name::<()>("activate", &[&file_index]);
    flush_events();
    assert_eq!(*activated.borrow(), Some(file.clone()));

    let document_note_path = Rc::new(RefCell::new(None::<PathBuf>));
    let document_note_path_clone = Rc::clone(&document_note_path);
    section.connect_document_note_requested(move |path| {
        *document_note_path_clone.borrow_mut() = Some(path.to_path_buf());
    });
    section
        .activate_action("section.document-note", None)
        .expect("document-note action should exist");
    assert_eq!(*document_note_path.borrow(), Some(file.clone()));

    let local_history_path = Rc::new(RefCell::new(None::<PathBuf>));
    let local_history_path_clone = Rc::clone(&local_history_path);
    section.connect_local_history_requested(move |path| {
        *local_history_path_clone.borrow_mut() = Some(path.to_path_buf());
    });
    section
        .activate_action("section.local-history", None)
        .expect("local-history action should exist");
    assert_eq!(*local_history_path.borrow(), Some(file));
}

#[test]
fn test_file_tree_context_menu_opens_from_keyboard_for_selected_row() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::new("keyboard-menu"));
    let folder = tempfile::tempdir().expect("workspace folder");
    let nested = folder.path().join("src");
    fixture::create_dir_all(&nested);
    fixture::write_text(&nested.join("main.rs"), "fn main() {}\n");

    section.load_workspace_folders(&[WorkspaceFolder::with_id(
        WorkspaceFolderId::new("folder-id"),
        folder.path().to_path_buf(),
    )]);
    let _window = present_section_window(&section);
    section.expand_folders();
    wait_until(Duration::from_secs(5), || {
        tree_contains_path(&section, &nested)
    });

    select_path(&section, &nested);
    section.imp().file_tree_view.grab_focus();
    flush_events();
    assert_eq!(
        emit_key_pressed_on_file_tree_with_state(
            &section,
            gtk4::gdk::Key::F10,
            gtk4::gdk::ModifierType::SHIFT_MASK,
        ),
        glib::Propagation::Stop
    );
    wait_until(Duration::from_secs(2), || {
        section
            .imp()
            .tree_state
            .borrow()
            .context_menus
            .file_menu
            .as_ref()
            .is_some_and(|menu| menu.popover.is_visible())
    });
    AccessibleAudit::new()
        .properties(&[
            gtk4::AccessibleProperty::Label,
            gtk4::AccessibleProperty::Description,
        ])
        .assert_on(
            &section
                .imp()
                .tree_state
                .borrow()
                .context_menus
                .file_menu
                .as_ref()
                .expect("file context menu should exist")
                .popover,
        );

    let labels = current_context_menu_labels(&section);
    assert!(labels.iter().any(|label| label == "Focus Folder"));
    assert!(labels.iter().any(|label| label == "Rename"));
    assert!(labels.iter().any(|label| label == "Delete"));
    let context = section.workspace_section_evidence();
    assert_eq!(
        context.context_target_path.as_deref(),
        Some(nested.as_path())
    );
    assert!(context.context_target_workspace_folder_id.is_none());

    section
        .activate_action("section.focus-folder", None)
        .expect("focus-folder action should be reachable from keyboard menu context");
    flush_events();
    assert_eq!(
        section.imp().tree_state.borrow().drilldown_stack,
        vec![nested]
    );
}

#[test]
fn test_file_tree_keyboard_context_menu_exposes_workspace_folder_reorder() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::new("keyboard-reorder"));
    let first = tempfile::tempdir().expect("first workspace folder");
    let second = tempfile::tempdir().expect("second workspace folder");
    let third = tempfile::tempdir().expect("third workspace folder");

    let second_id = WorkspaceFolderId::new("second");
    section.load_workspace_folders(&[
        WorkspaceFolder::with_id(WorkspaceFolderId::new("first"), first.path().to_path_buf()),
        WorkspaceFolder::with_id(second_id.clone(), second.path().to_path_buf()),
        WorkspaceFolder::with_id(WorkspaceFolderId::new("third"), third.path().to_path_buf()),
    ]);
    let _window = present_section_window(&section);
    wait_until(Duration::from_secs(2), || {
        realized_overlay_for_path(&section, second.path()).is_some()
    });

    select_path(&section, second.path());
    section.imp().file_tree_view.grab_focus();
    flush_events();
    assert_eq!(
        emit_key_pressed_on_file_tree(&section, gtk4::gdk::Key::Menu),
        glib::Propagation::Stop
    );
    wait_until(Duration::from_secs(2), || {
        section
            .imp()
            .tree_state
            .borrow()
            .context_menus
            .file_menu
            .as_ref()
            .is_some_and(|menu| menu.popover.is_visible())
    });
    AccessibleAudit::new()
        .properties(&[
            gtk4::AccessibleProperty::Label,
            gtk4::AccessibleProperty::Description,
        ])
        .assert_on(
            &section
                .imp()
                .tree_state
                .borrow()
                .context_menus
                .file_menu
                .as_ref()
                .expect("workspace-folder context menu should exist")
                .popover,
        );

    let labels = current_context_menu_labels(&section);
    assert!(labels.iter().any(|label| label == "Move Up"));
    assert!(labels.iter().any(|label| label == "Move Down"));
    assert!(labels.iter().any(|label| label == "Remove from Workspace"));
    assert_eq!(
        section
            .workspace_section_evidence()
            .context_target_workspace_folder_id
            .as_ref(),
        Some(&second_id)
    );

    let requested = Rc::new(RefCell::new(
        None::<(WorkspaceFolderId, WorkspaceFolderMoveDirection)>,
    ));
    let requested_clone = Rc::clone(&requested);
    section.connect_reorder_folder_requested(move |_, folder_id, direction| {
        requested_clone.replace(Some((folder_id.clone(), direction)));
    });
    section
        .activate_action("section.move-folder-up", None)
        .expect("move-folder-up action should be reachable from keyboard menu context");
    assert_eq!(
        *requested.borrow(),
        Some((second_id, WorkspaceFolderMoveDirection::Up))
    );
}

#[test]
fn test_workspace_header_context_menu_opens_from_keyboard_for_focused_header_child() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::new("keyboard-header-menu"));
    section.set_workspace_name("Keyboard Header");
    let _window = present_section_window(&section);

    section.imp().add_folder_button.grab_focus();
    flush_events();
    assert_eq!(
        emit_key_pressed_on_workspace_header_with_state(
            &section,
            gtk4::gdk::Key::Menu,
            gtk4::gdk::ModifierType::empty(),
        ),
        glib::Propagation::Stop
    );
    wait_until(Duration::from_secs(2), || {
        section
            .imp()
            .tree_state
            .borrow()
            .context_menus
            .header_menu
            .as_ref()
            .is_some_and(|menu| menu.popover.is_visible())
    });
    AccessibleAudit::new()
        .properties(&[
            gtk4::AccessibleProperty::Label,
            gtk4::AccessibleProperty::Description,
        ])
        .assert_on(
            &section
                .imp()
                .tree_state
                .borrow()
                .context_menus
                .header_menu
                .as_ref()
                .expect("workspace header context menu should exist")
                .popover,
        );

    let labels = current_header_context_menu_labels(&section);
    assert!(labels.iter().any(|label| label == "Add Folder…"));
    assert!(labels.iter().any(|label| label == "Open Folder Note…"));
    assert!(labels.iter().any(|label| label == "Rename Workspace"));
    assert!(labels.iter().any(|label| label == "Remove Workspace"));

    section
        .imp()
        .tree_state
        .borrow()
        .context_menus
        .header_menu
        .as_ref()
        .expect("workspace header context menu should exist")
        .popover
        .popdown();
    flush_events();
    assert_eq!(
        emit_key_pressed_on_workspace_header_with_state(
            &section,
            gtk4::gdk::Key::F10,
            gtk4::gdk::ModifierType::SHIFT_MASK,
        ),
        glib::Propagation::Stop
    );

    let called = Rc::new(Cell::new(false));
    let called_clone = Rc::clone(&called);
    section.connect_rename_workspace_requested(move |_| {
        called_clone.set(true);
    });
    section
        .activate_action("ws-header.rename", None)
        .expect("rename workspace action should be reachable from keyboard menu context");
    assert!(called.get());
}

#[test]
fn test_file_tree_inline_rename_entry_exposes_accessibility_metadata() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::new("rename-a11y"));
    let folder = tempfile::tempdir().expect("workspace folder");
    let file = folder.path().join("rename-me.txt");
    fixture::write_text(&file, "rename body\n");

    section.load_folders(&[FolderTreeEntry::File { path: file.clone() }]);
    let _window = present_section_window(&section);
    prepare_context_menu_for_path(&section, &file);

    section
        .activate_action("section.rename", None)
        .expect("rename action should exist");
    wait_until(Duration::from_secs(2), || {
        inline_rename_entry_for_path(&section, &file).is_some()
    });
    let entry =
        inline_rename_entry_for_path(&section, &file).expect("rename entry should be visible");
    AccessibleAudit::new()
        .properties(&[
            gtk4::AccessibleProperty::Label,
            gtk4::AccessibleProperty::Description,
            gtk4::AccessibleProperty::KeyShortcuts,
        ])
        .assert_on(&entry);
    entry.emit_by_name::<()>("activate", &[]);
    wait_until(Duration::from_secs(2), || {
        inline_rename_entry_for_path(&section, &file).is_none()
    });

    prepare_context_menu_for_path(&section, &file);
    section.imp().update_flags(|f| f.is_new_item = true);
    section
        .activate_action("section.rename", None)
        .expect("rename action should exist");
    wait_until(Duration::from_secs(2), || {
        inline_rename_entry_for_path(&section, &file).is_some()
    });
    let new_entry =
        inline_rename_entry_for_path(&section, &file).expect("new-file rename entry should exist");
    AccessibleAudit::new()
        .properties(&[
            gtk4::AccessibleProperty::Label,
            gtk4::AccessibleProperty::Description,
            gtk4::AccessibleProperty::KeyShortcuts,
        ])
        .assert_on(&new_entry);
    section.imp().update_flags(|f| f.is_new_item = false);
}

#[test]
fn test_descendant_focus_folder_does_not_mutate_workspace_folder_membership() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::new("ws-focus-descendant"));
    let folder = tempfile::tempdir().expect("workspace folder");
    let nested = folder.path().join("src");
    fixture::create_dir_all(&nested);
    fixture::write_text(&nested.join("lib.rs"), "pub fn demo() {}\n");

    section.load_workspace_folders(&[WorkspaceFolder::with_id(
        WorkspaceFolderId::new("folder-id"),
        folder.path().to_path_buf(),
    )]);
    let _window = present_section_window(&section);
    section.expand_folders();
    wait_until(Duration::from_secs(5), || {
        tree_contains_path(&section, &nested)
    });

    prepare_context_menu_for_path(&section, &nested);
    let labels = current_context_menu_labels(&section);
    assert!(labels.iter().any(|label| label == "Focus Folder"));
    assert!(labels.iter().any(|label| label == "New File"));
    assert!(labels.iter().any(|label| label == "New Folder"));
    assert!(labels.iter().any(|label| label == "Rename"));
    assert!(labels.iter().any(|label| label == "Delete"));
    assert!(!labels.iter().any(|label| label == "Open Folder Note…"));
    assert!(!labels.iter().any(|label| label == "Remove from Workspace"));
    let context = section.workspace_section_evidence();
    assert!(context.context_target_workspace_folder_id.is_none());
    assert_eq!(
        context.context_target_path.as_deref(),
        Some(nested.as_path())
    );
    section.focus_folder(&nested);
    flush_events();

    assert_eq!(
        section.imp().tree_state.borrow().drilldown_stack,
        vec![nested]
    );
    assert_eq!(
        section.imp().tree_state.borrow().original_folders[0].path(),
        folder.path()
    );
    assert_eq!(
        section
            .imp()
            .tree_state
            .borrow()
            .workspace_folder_ids
            .get(folder.path())
            .map(WorkspaceFolderId::as_str),
        Some("folder-id")
    );

    section.navigate_back();
    flush_events();
    assert_eq!(
        top_level_workspace_folder_ids(&section),
        ["folder-id".to_string()]
    );
}

#[test]
fn test_workspace_section_local_history_action_emits_requested_path() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::default());
    let path = PathBuf::from("/tmp/local-history.txt");
    let requested = Rc::new(RefCell::new(None::<PathBuf>));

    {
        let requested = requested.clone();
        section.connect_local_history_requested(move |requested_path| {
            *requested.borrow_mut() = Some(requested_path.to_path_buf());
        });
    }

    section.set_context_target_for_test(&path, false, None);
    section
        .activate_action("section.local-history", None)
        .expect("local-history widget action should exist");

    assert_eq!(*requested.borrow(), Some(path));
}

#[test]
fn test_workspace_section_peek_popover_uses_horizontal_offset() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::default());
    let binding = section.imp().peek_widgets.popover();
    let popover = binding.as_ref().expect("peek popover should exist");
    assert_eq!(popover.offset(), (15, 0));
}

// --- Model manipulation: remove_from_model ---

#[test]
fn test_remove_from_model_top_level_item() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::default());

    let top_level_store = gio::ListStore::new::<FileTreeItem>();
    top_level_store.append(&FileTreeItem::new(
        PathBuf::from("/tmp/test/a.txt"),
        false,
        DirectoryEmptiness::Unchecked,
    ));
    top_level_store.append(&FileTreeItem::new(
        PathBuf::from("/tmp/test/b.txt"),
        false,
        DirectoryEmptiness::Unchecked,
    ));
    section.imp().tree_state.borrow_mut().top_level_store = Some(top_level_store.clone());

    assert_eq!(top_level_store.n_items(), 2);
    assert!(section.remove_from_model(std::path::Path::new("/tmp/test/a.txt")));
    assert_eq!(top_level_store.n_items(), 1);

    let remaining = top_level_store
        .item(0)
        .and_downcast::<FileTreeItem>()
        .expect("expected operation to succeed");
    assert_eq!(remaining.path(), Some(PathBuf::from("/tmp/test/b.txt")));
}

#[test]
fn test_remove_from_model_nonexistent_is_noop() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::default());

    let top_level_store = gio::ListStore::new::<FileTreeItem>();
    top_level_store.append(&FileTreeItem::new(
        PathBuf::from("/tmp/test/a.txt"),
        false,
        DirectoryEmptiness::Unchecked,
    ));
    section.imp().tree_state.borrow_mut().top_level_store = Some(top_level_store.clone());

    assert!(!section.remove_from_model(std::path::Path::new("/tmp/test/does_not_exist.txt")));
    assert_eq!(top_level_store.n_items(), 1);
}

#[test]
fn test_remove_from_model_child_item() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::default());

    let top_level_store = gio::ListStore::new::<FileTreeItem>();
    let dir_item = FileTreeItem::new(
        PathBuf::from("/tmp/test/src"),
        true,
        DirectoryEmptiness::Unchecked,
    );
    top_level_store.append(&dir_item);
    section.imp().tree_state.borrow_mut().top_level_store = Some(top_level_store.clone());

    let child_store = gio::ListStore::new::<FileTreeItem>();
    child_store.append(&FileTreeItem::new(
        PathBuf::from("/tmp/test/src/main.rs"),
        false,
        DirectoryEmptiness::Unchecked,
    ));
    child_store.append(&FileTreeItem::new(
        PathBuf::from("/tmp/test/src/lib.rs"),
        false,
        DirectoryEmptiness::Unchecked,
    ));

    let child_store_c = child_store.clone();
    let tree_model = gtk4::TreeListModel::new(top_level_store, false, false, move |item| {
        let fi = item.downcast_ref::<FileTreeItem>()?;
        if fi.is_dir() && fi.path().as_deref() == Some(std::path::Path::new("/tmp/test/src")) {
            Some(child_store_c.clone().upcast::<gio::ListModel>())
        } else {
            None
        }
    });
    section.imp().tree_state.borrow_mut().tree_model = Some(tree_model.clone());

    if let Some(row) = tree_model.item(0).and_downcast::<gtk4::TreeListRow>() {
        row.set_expanded(true);
    }

    assert_eq!(child_store.n_items(), 2);
    assert!(section.remove_from_model(std::path::Path::new("/tmp/test/src/main.rs")));
    assert_eq!(child_store.n_items(), 1);

    let remaining = child_store
        .item(0)
        .and_downcast::<FileTreeItem>()
        .expect("expected operation to succeed");
    assert_eq!(
        remaining.path(),
        Some(PathBuf::from("/tmp/test/src/lib.rs"))
    );
}

#[test]
fn test_remove_from_model_removes_duplicate_visible_paths() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::default());
    let target = PathBuf::from("/tmp/test/src");
    let parent = PathBuf::from("/tmp/test");

    let top_level_store = gio::ListStore::new::<FileTreeItem>();
    top_level_store.append(&FileTreeItem::new(
        target.clone(),
        true,
        DirectoryEmptiness::Unchecked,
    ));
    section.imp().tree_state.borrow_mut().top_level_store = Some(top_level_store.clone());

    let child_store = gio::ListStore::new::<FileTreeItem>();
    child_store.append(&FileTreeItem::new(
        target.clone(),
        true,
        DirectoryEmptiness::Unchecked,
    ));
    section
        .imp()
        .tree_state
        .borrow_mut()
        .dir_stores
        .insert(parent, child_store.downgrade());

    assert!(section.remove_from_model(&target));
    assert_eq!(top_level_store.n_items(), 0);
    assert_eq!(child_store.n_items(), 0);
}

// --- Callback wiring ---

#[test]
fn test_rename_callback_fires() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::default());

    let called = Rc::new(Cell::new(false));
    let old_seen = Rc::new(Cell::new(PathBuf::new()));
    let new_seen = Rc::new(Cell::new(PathBuf::new()));

    let called_c = called.clone();
    let old_c = old_seen.clone();
    let new_c = new_seen.clone();
    section.connect_file_renamed(move |old, new| {
        called_c.set(true);
        old_c.set(old.to_path_buf());
        new_c.set(new.to_path_buf());
    });

    section.notify_file_renamed(
        std::path::Path::new("/tmp/old.txt"),
        std::path::Path::new("/tmp/new.txt"),
    );

    assert!(called.get());
    assert_eq!(old_seen.take(), PathBuf::from("/tmp/old.txt"));
    assert_eq!(new_seen.take(), PathBuf::from("/tmp/new.txt"));
}

#[test]
fn test_delete_callback_fires() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::default());

    let called = Rc::new(Cell::new(false));
    let path_seen = Rc::new(Cell::new(PathBuf::new()));

    let called_c = called.clone();
    let path_c = path_seen.clone();
    section.connect_file_deleted(move |path| {
        called_c.set(true);
        path_c.set(path.to_path_buf());
    });

    section.notify_file_deleted(std::path::Path::new("/tmp/deleted.txt"));

    assert!(called.get());
    assert_eq!(path_seen.take(), PathBuf::from("/tmp/deleted.txt"));
}

#[test]
fn test_create_callback_fires() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::default());

    let called = Rc::new(Cell::new(false));
    let path_seen = Rc::new(Cell::new(PathBuf::new()));

    let called_c = called.clone();
    let path_c = path_seen.clone();
    section.connect_file_created(move |path| {
        called_c.set(true);
        path_c.set(path.to_path_buf());
    });

    section.notify_file_created(std::path::Path::new("/tmp/new_file.txt"));

    assert!(called.get());
    assert_eq!(path_seen.take(), PathBuf::from("/tmp/new_file.txt"));
}

// --- Workspace header callbacks ---

#[test]
fn test_rename_workspace_callback_fires() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::new("ws-123"));

    let called = Rc::new(Cell::new(false));
    let id_seen = Rc::new(Cell::new(String::new()));

    let called_c = called.clone();
    let id_c = id_seen.clone();
    section.connect_rename_workspace_requested(move |ws_id| {
        called_c.set(true);
        id_c.set(ws_id.as_str().to_string());
    });

    section.notify_rename_workspace_requested();

    assert!(called.get());
    assert_eq!(id_seen.take(), "ws-123");
}

#[test]
fn test_unlist_workspace_callback_fires() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::new("ws-456"));

    let called = Rc::new(Cell::new(false));
    let id_seen = Rc::new(Cell::new(String::new()));

    let called_c = called.clone();
    let id_c = id_seen.clone();
    section.connect_unlist_workspace_requested(move |ws_id| {
        called_c.set(true);
        id_c.set(ws_id.as_str().to_string());
    });

    section.notify_unlist_workspace_requested();

    assert!(called.get());
    assert_eq!(id_seen.take(), "ws-456");
}

#[test]
fn test_remove_folder_callback_fires_with_stable_folder_id_and_path() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::new("ws-remove"));

    let seen = Rc::new(RefCell::new(None::<(String, String, PathBuf)>));
    let seen_clone = Rc::clone(&seen);
    section.connect_remove_folder_requested(move |ws_id, folder_id, path| {
        *seen_clone.borrow_mut() = Some((
            ws_id.as_str().to_string(),
            folder_id.as_str().to_string(),
            path.to_path_buf(),
        ));
    });

    let folder_id = WorkspaceFolderId::new("folder-a");
    let path = PathBuf::from("/tmp/project");
    section.notify_remove_folder_requested(&folder_id, &path);

    assert_eq!(
        seen.borrow().as_ref(),
        Some(&("ws-remove".to_string(), "folder-a".to_string(), path))
    );
}

#[test]
fn test_folder_note_for_folder_callback_fires_with_exact_path() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::new("ws-note"));
    let seen = Rc::new(RefCell::new(None::<(String, PathBuf)>));
    let seen_clone = Rc::clone(&seen);
    section.connect_folder_note_for_folder_requested(move |ws_id, path| {
        *seen_clone.borrow_mut() = Some((ws_id.as_str().to_string(), path.to_path_buf()));
    });

    let path = PathBuf::from("/tmp/project");
    section.notify_folder_note_for_folder_requested(&path);

    assert_eq!(seen.borrow().as_ref(), Some(&("ws-note".to_string(), path)));
}

#[test]
fn test_reorder_folder_callback_fires_with_stable_id_and_direction() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::new("ws-reorder"));
    let seen = Rc::new(RefCell::new(
        None::<(String, String, WorkspaceFolderMoveDirection)>,
    ));
    let seen_clone = Rc::clone(&seen);
    section.connect_reorder_folder_requested(move |ws_id, folder_id, direction| {
        *seen_clone.borrow_mut() = Some((
            ws_id.as_str().to_string(),
            folder_id.as_str().to_string(),
            direction,
        ));
    });

    section.notify_reorder_folder_requested(
        &WorkspaceFolderId::new("folder-b"),
        WorkspaceFolderMoveDirection::Up,
    );

    assert_eq!(
        seen.borrow().as_ref(),
        Some(&(
            "ws-reorder".to_string(),
            "folder-b".to_string(),
            WorkspaceFolderMoveDirection::Up
        ))
    );
}

#[test]
fn test_drag_reorder_callback_fires_with_stable_id_and_absolute_index() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::new("ws-dnd"));
    let first = tempfile::tempdir().expect("first folder");
    let second = tempfile::tempdir().expect("second folder");
    let third = tempfile::tempdir().expect("third folder");
    section.load_workspace_folders(&[
        WorkspaceFolder::with_id(WorkspaceFolderId::new("first"), first.path().to_path_buf()),
        WorkspaceFolder::with_id(
            WorkspaceFolderId::new("second"),
            second.path().to_path_buf(),
        ),
        WorkspaceFolder::with_id(WorkspaceFolderId::new("third"), third.path().to_path_buf()),
    ]);

    let seen = Rc::new(RefCell::new(None::<(String, String, usize)>));
    let seen_clone = Rc::clone(&seen);
    section.connect_reorder_folder_to_index_requested(move |ws_id, folder_id, index| {
        *seen_clone.borrow_mut() = Some((
            ws_id.as_str().to_string(),
            folder_id.as_str().to_string(),
            index,
        ));
    });

    assert!(section.drop_workspace_folder_before_for_test(
        &WorkspaceFolderId::new("third"),
        &WorkspaceFolderId::new("first"),
    ));

    assert_eq!(
        seen.borrow().as_ref(),
        Some(&("ws-dnd".to_string(), "third".to_string(), 0))
    );
}

#[test]
fn test_drag_reorder_noops_when_folder_already_has_requested_position() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::new("ws-dnd-noop"));
    let first = tempfile::tempdir().expect("first folder");
    let second = tempfile::tempdir().expect("second folder");
    let third = tempfile::tempdir().expect("third folder");
    section.load_workspace_folders(&[
        WorkspaceFolder::with_id(WorkspaceFolderId::new("first"), first.path().to_path_buf()),
        WorkspaceFolder::with_id(
            WorkspaceFolderId::new("second"),
            second.path().to_path_buf(),
        ),
        WorkspaceFolder::with_id(WorkspaceFolderId::new("third"), third.path().to_path_buf()),
    ]);

    let calls = Rc::new(Cell::new(0));
    let calls_clone = Rc::clone(&calls);
    section.connect_reorder_folder_to_index_requested(move |_, _, _| {
        calls_clone.set(calls_clone.get() + 1);
    });

    assert!(section.drop_workspace_folder_after_for_test(
        &WorkspaceFolderId::new("second"),
        &WorkspaceFolderId::new("first"),
    ));

    assert_eq!(
        calls.get(),
        0,
        "dropping a folder where it already belongs should not emit a reorder"
    );
}

#[test]
fn test_load_workspace_folders_preserves_order_and_folder_ids_for_reorder() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::new("ws-order"));
    let first = tempfile::tempdir().expect("first folder");
    let second = tempfile::tempdir().expect("second folder");
    let third = tempfile::tempdir().expect("third folder");

    section.load_workspace_folders(&[
        WorkspaceFolder::with_id(WorkspaceFolderId::new("first"), first.path().to_path_buf()),
        WorkspaceFolder::with_id(
            WorkspaceFolderId::new("second"),
            second.path().to_path_buf(),
        ),
        WorkspaceFolder::with_id(WorkspaceFolderId::new("third"), third.path().to_path_buf()),
    ]);

    let top_level_store = section
        .imp()
        .tree_state
        .borrow()
        .top_level_store
        .as_ref()
        .expect("workspace folders should install a top-level store")
        .clone();
    let ordered_ids = (0..top_level_store.n_items())
        .filter_map(|index| top_level_store.item(index).and_downcast::<FileTreeItem>())
        .filter_map(|item| item.workspace_folder_id())
        .map(|id| id.as_str().to_string())
        .collect::<Vec<_>>();

    assert_eq!(ordered_ids, ["first", "second", "third"]);
}

#[test]
fn test_refresh_reconciles_top_level_rows_without_losing_folder_ids() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::new("ws-refresh-ids"));
    let first = tempfile::tempdir().expect("first folder");
    let second = tempfile::tempdir().expect("second folder");
    let third = tempfile::tempdir().expect("third folder");

    section.load_workspace_folders(&[
        WorkspaceFolder::with_id(WorkspaceFolderId::new("first"), first.path().to_path_buf()),
        WorkspaceFolder::with_id(
            WorkspaceFolderId::new("second"),
            second.path().to_path_buf(),
        ),
        WorkspaceFolder::with_id(WorkspaceFolderId::new("third"), third.path().to_path_buf()),
    ]);
    let window = present_section_window(&section);

    section.imp().tree_state.borrow_mut().original_folders = vec![
        FolderTreeEntry::Directory {
            path: second.path().to_path_buf(),
        },
        FolderTreeEntry::Directory {
            path: first.path().to_path_buf(),
        },
        FolderTreeEntry::Directory {
            path: third.path().to_path_buf(),
        },
    ];
    section.imp().refresh_button.emit_clicked();

    wait_until(Duration::from_secs(5), || {
        top_level_workspace_folder_ids(&section)
            == vec![
                "second".to_string(),
                "first".to_string(),
                "third".to_string(),
            ]
    });
    assert_reorder_handle_visible(&section, second.path(), true);
    assert_reorder_handle_visible(&section, first.path(), true);
    assert_reorder_handle_visible(&section, third.path(), true);

    drop(window);
}

#[test]
fn test_watch_targets_keep_stable_path_order() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::new("ws-watch-targets"));
    let first = tempfile::tempdir().expect("first folder");
    let second = tempfile::tempdir().expect("second folder");

    section.load_workspace_folders(&[
        WorkspaceFolder::with_id(WorkspaceFolderId::new("first"), first.path().to_path_buf()),
        WorkspaceFolder::with_id(
            WorkspaceFolderId::new("second"),
            second.path().to_path_buf(),
        ),
    ]);

    let mut expected = vec![
        WorkspaceWatchTarget::directory(first.path().to_path_buf()),
        WorkspaceWatchTarget::directory(second.path().to_path_buf()),
    ];
    expected.sort();
    assert_eq!(section.workspace_section_evidence().watch_targets, expected);
}

#[test]
fn test_watch_targets_ignore_collapsed_descendants_until_expanded() {
    ensure_gtk_init();
    let parent = tempfile::tempdir().expect("parent folder");
    let nested = parent.path().join("nested");
    fixture::create_dir_all(&nested);
    fixture::write_text(&nested.join("child.txt"), "materialize nested");

    let section = LushtextWorkspaceSection::new(WorkspaceId::new("ws-watch-broad"));
    section.load_workspace_folders(&[WorkspaceFolder::with_id(
        WorkspaceFolderId::new("parent"),
        parent.path().to_path_buf(),
    )]);

    assert_eq!(
        section.workspace_section_evidence().watch_targets,
        vec![WorkspaceWatchTarget::directory(parent.path().to_path_buf())],
        "collapsed broad folders should not recursively watch descendants"
    );

    let _window = present_section_window(&section);
    section.expand_folders();
    wait_until(Duration::from_secs(5), || {
        tree_contains_path(&section, &nested)
    });
    assert_eq!(
        section.workspace_section_evidence().watch_targets,
        vec![WorkspaceWatchTarget::directory(parent.path().to_path_buf())],
        "visible but collapsed descendants remain manual-refresh territory"
    );

    row_for_path(&section, &nested)
        .expect("nested folder should be visible")
        .set_expanded(true);
    wait_until(Duration::from_secs(5), || {
        section
            .workspace_section_evidence()
            .watch_targets
            .contains(&WorkspaceWatchTarget::directory(nested.clone()))
    });
    assert_eq!(
        section.workspace_section_evidence().watch_targets,
        vec![
            WorkspaceWatchTarget::directory(parent.path().to_path_buf()),
            WorkspaceWatchTarget::directory(nested),
        ],
        "expanded descendants become explicit materialized watch targets"
    );
}

#[test]
fn test_inline_rename_refuses_to_replace_an_existing_sibling() {
    // Regression for a CRITICAL pre-existing data-destruction bug found by the
    // slot-5 data-safety pass. The only rename validation was
    // empty-or-unchanged, and `rename_durable` is `rename(2)`, which silently
    // replaces a regular destination. Renaming `draft.md` to the name of an
    // existing `final.md` therefore destroyed `final.md`'s contents with no
    // prompt, no warning, and no undo — reachable in ordinary use.
    ensure_gtk_init();
    let parent = tempfile::tempdir().expect("parent folder");
    let source = parent.path().join("draft.md");
    let victim = parent.path().join("final.md");
    fixture::write_text(&source, "draft body\n");
    fixture::write_text(&victim, "PRECIOUS USER CONTENT\n");

    let section = LushtextWorkspaceSection::new(WorkspaceId::new("rename-collision"));
    section.load_workspace_folders(&[WorkspaceFolder::with_id(
        WorkspaceFolderId::new("parent"),
        parent.path().to_path_buf(),
    )]);
    let messages = Rc::new(RefCell::new(Vec::<String>::new()));
    let messages_sink = Rc::clone(&messages);
    section.connect_message(move |text, _severity| {
        messages_sink.borrow_mut().push(text.to_string());
    });
    let _window = present_section_window(&section);
    section.expand_folders();
    wait_until(Duration::from_secs(5), || {
        tree_contains_path(&section, &source)
    });
    wait_until(Duration::from_secs(5), || {
        tree_contains_path(&section, &victim)
    });

    prepare_context_menu_for_path(&section, &source);
    section
        .activate_action("section.rename", None)
        .expect("rename action should exist");
    wait_until(Duration::from_secs(2), || {
        inline_rename_entry_for_path(&section, &source).is_some()
    });
    let entry =
        inline_rename_entry_for_path(&section, &source).expect("rename entry should be visible");
    flush_after_delay(Duration::from_millis(100));
    entry.set_text("final.md");
    entry.emit_by_name::<()>("activate", &[]);

    wait_until(Duration::from_secs(10), || !messages.borrow().is_empty());

    // The whole point: the destination's bytes are untouched.
    fixture::assert_text(&victim, "PRECIOUS USER CONTENT\n");
    assert!(
        fixture::exists(&source),
        "a refused rename must leave the source in place"
    );
    fixture::assert_text(&source, "draft body\n");
    assert!(
        messages
            .borrow()
            .iter()
            .any(|message| message.contains("already exists")),
        "the user must be told why the rename was refused, got {:?}",
        messages.borrow()
    );
}

#[test]
fn test_inline_rename_of_a_symlink_onto_its_target_refuses_without_hanging() {
    // Regression for a deadlock this change's *own* first fix introduced, found
    // by the post-implementation data-safety pass. `TargetWriteGuard` keys on the
    // **resolved** identity — a symlink canonicalizes to its target — while the
    // first version of the guarded rename sorted the **raw** paths. Renaming the
    // symlink `link` onto the name `target` resolved both paths to one key, so
    // the second acquire blocked on the first for the lifetime of the process,
    // holding one of eight worker slots. A few of those exhaust the pool and all
    // background I/O stalls, including draft autosave.
    ensure_gtk_init();
    let parent = tempfile::tempdir().expect("parent folder");
    let target = parent.path().join("target.txt");
    let link = parent.path().join("link.txt");
    fixture::write_text(&target, "PRECIOUS TARGET CONTENT\n");
    fixture::symlink(&target, &link);

    let section = LushtextWorkspaceSection::new(WorkspaceId::new("rename-symlink"));
    section.load_workspace_folders(&[WorkspaceFolder::with_id(
        WorkspaceFolderId::new("parent"),
        parent.path().to_path_buf(),
    )]);
    let messages = Rc::new(RefCell::new(Vec::<String>::new()));
    let messages_sink = Rc::clone(&messages);
    section.connect_message(move |text, _severity| {
        messages_sink.borrow_mut().push(text.to_string());
    });
    let _window = present_section_window(&section);
    section.expand_folders();
    wait_until(Duration::from_secs(5), || {
        tree_contains_path(&section, &link)
    });

    prepare_context_menu_for_path(&section, &link);
    section
        .activate_action("section.rename", None)
        .expect("rename action should exist");
    wait_until(Duration::from_secs(2), || {
        inline_rename_entry_for_path(&section, &link).is_some()
    });
    let entry =
        inline_rename_entry_for_path(&section, &link).expect("rename entry should be visible");
    flush_after_delay(Duration::from_millis(100));
    entry.set_text("target.txt");
    entry.emit_by_name::<()>("activate", &[]);

    // The refusal must arrive. Pre-fix the worker blocked forever and nothing
    // was ever published, so this wait is the deadlock detector.
    wait_until(Duration::from_secs(10), || !messages.borrow().is_empty());
    assert!(
        messages
            .borrow()
            .iter()
            .any(|message| message.contains("already exists")),
        "renaming a symlink onto its own target must be refused, got {:?}",
        messages.borrow()
    );
    fixture::assert_text(&target, "PRECIOUS TARGET CONTENT\n");
    assert!(fixture::exists(&link), "the symlink must survive a refusal");

    // The worker pool must still be usable: a second, ordinary rename has to
    // complete, which it cannot if the first one is still holding a slot.
    let renamed = parent.path().join("target-renamed.txt");
    prepare_context_menu_for_path(&section, &target);
    section
        .activate_action("section.rename", None)
        .expect("rename action should exist");
    wait_until(Duration::from_secs(5), || {
        inline_rename_entry_for_path(&section, &target).is_some()
    });
    let entry = inline_rename_entry_for_path(&section, &target)
        .expect("second rename entry should be visible");
    flush_after_delay(Duration::from_millis(100));
    entry.set_text("target-renamed.txt");
    entry.emit_by_name::<()>("activate", &[]);
    wait_until(Duration::from_secs(10), || fixture::exists(&renamed));
}

#[test]
fn test_inline_rename_completion_ignores_a_row_retargeted_mid_flight() {
    // Regression for the stale-watch-target and wrong-row defects: the rename
    // completion used to re-read the live `context_target` cell instead of the
    // target the rename was issued for. Retargeting the cell at another row
    // before the worker finished wrote the renamed path onto *that* row's item
    // and inserted it into the directory-row index, so a later Delete on that
    // row targeted the wrong file — and the renamed file's own watch mirror
    // silently kept the old path, ending external-change detection for it.
    ensure_gtk_init();
    let parent = tempfile::tempdir().expect("parent folder");
    let source = parent.path().join("subject.txt");
    let bystander = parent.path().join("bystander.txt");
    let renamed = parent.path().join("subject-renamed.txt");
    fixture::write_text(&source, "subject\n");
    fixture::write_text(&bystander, "bystander\n");

    let section = LushtextWorkspaceSection::new(WorkspaceId::new("rename-retarget"));
    section.load_workspace_folders(&[WorkspaceFolder::with_id(
        WorkspaceFolderId::new("parent"),
        parent.path().to_path_buf(),
    )]);
    let _window = present_section_window(&section);
    section.expand_folders();
    wait_until(Duration::from_secs(5), || {
        tree_contains_path(&section, &source)
    });
    wait_until(Duration::from_secs(5), || {
        tree_contains_path(&section, &bystander)
    });

    prepare_context_menu_for_path(&section, &source);
    section
        .activate_action("section.rename", None)
        .expect("rename action should exist");
    wait_until(Duration::from_secs(2), || {
        inline_rename_entry_for_path(&section, &source).is_some()
    });
    let entry =
        inline_rename_entry_for_path(&section, &source).expect("rename entry should be visible");
    flush_after_delay(Duration::from_millis(100));
    // Hold the rename worker so the retarget below genuinely lands mid-flight.
    lushtext_ui::ui::sidebar::set_workspace_rename_worker_delay_for_test(400);
    entry.set_text("subject-renamed.txt");
    entry.emit_by_name::<()>("activate", &[]);

    // Retarget the live context cell at an unrelated row while the rename
    // worker is still running. The completion must use its captured ticket.
    prepare_context_menu_for_path(&section, &bystander);
    lushtext_ui::ui::sidebar::set_workspace_rename_worker_delay_for_test(0);

    wait_until(Duration::from_secs(10), || fixture::exists(&renamed));
    wait_until(Duration::from_secs(10), || {
        section.workspace_section_evidence().watcher_is_current
    });

    // The bystander row must still describe the bystander file.
    assert!(
        tree_contains_path(&section, &bystander),
        "the retargeted row must keep its own path"
    );
    assert!(
        fixture::exists(&bystander),
        "the bystander file must not be touched"
    );
    fixture::assert_text(&bystander, "bystander\n");
    // The renamed file must be watched, and the old path must not be.
    let targets = section.workspace_section_evidence().watch_targets;
    assert!(
        !targets.contains(&WorkspaceWatchTarget::directory(source.clone())),
        "the stale path must not remain a watch target"
    );
    assert!(
        targets.iter().all(|target| target.path != source),
        "the renamed file's old path must not survive anywhere in the watch mirror"
    );
}

#[test]
fn test_cancelled_new_item_cleanup_never_deletes_a_replacement_file() {
    // Regression for the detached path-only placeholder delete. Cancelling an
    // inline new item used to spawn a plain detached thread that removed the
    // placeholder **by path**, with no inode recheck and no write guard, so a
    // real file created or renamed onto that same name between the cancel and
    // the thread's unlink was destroyed. The repository already states the rule
    // for the analogous draft orphan-body case: record the inode, take the write
    // guard, recheck inode, then delete.
    ensure_gtk_init();
    let folder = tempfile::tempdir().expect("workspace folder");
    let placeholder = folder.path().join("New File");
    let precious = folder.path().join("precious.txt");
    fixture::write_text(&placeholder, "placeholder\n");
    fixture::write_text(&precious, "REPLACEMENT USER CONTENT\n");

    let section = LushtextWorkspaceSection::new(WorkspaceId::new("cancel-new-item"));
    section.load_folders(&[FolderTreeEntry::File {
        path: placeholder.clone(),
    }]);
    let _window = present_section_window(&section);
    prepare_context_menu_for_path(&section, &placeholder);
    section.imp().update_flags(|f| f.is_new_item = true);
    section
        .activate_action("section.rename", None)
        .expect("rename action should exist");
    wait_until(Duration::from_secs(5), || {
        inline_rename_entry_for_path(&section, &placeholder).is_some()
    });
    let entry = inline_rename_entry_for_path(&section, &placeholder)
        .expect("new-item entry should be visible");

    let placeholder_inode =
        lushtext_services::filesystem::metadata::inode(&placeholder).expect("inode");

    // Hold the cleanup worker long enough to interpose the competing rename.
    // Without this the cleanup always wins the race in a headless run and the
    // test cannot distinguish the fixed code from the broken code.
    lushtext_ui::ui::sidebar::set_workspace_placeholder_cleanup_delay_for_test(400);

    // Committing the unchanged name is the production cancel path for a new
    // item, and it is what schedules the placeholder cleanup.
    entry.emit_by_name::<()>("activate", &[]);
    flush_events();

    // Move a real, pre-existing file onto that same name. A rename carries the
    // source's inode, and both files existed at once, so the identity is
    // guaranteed to differ — this is the race the old path-only cleanup lost,
    // and it is deterministic in a way that rewriting the same path is not
    // (an atomic replace can reuse a just-freed inode number).
    lushtext_services::filesystem::write::rename_durable(&precious, &placeholder)
        .expect("move the real file onto the placeholder name");
    let replacement_inode =
        lushtext_services::filesystem::metadata::inode(&placeholder).expect("inode");
    assert_ne!(
        placeholder_inode, replacement_inode,
        "a renamed-in file always has a different identity from the placeholder"
    );

    // Give the guarded, inode-checked cleanup every chance to run.
    flush_after_delay(Duration::from_millis(1_200));
    lushtext_ui::ui::sidebar::set_workspace_placeholder_cleanup_delay_for_test(0);
    assert!(
        fixture::exists(&placeholder),
        "placeholder cleanup must not delete a replacement file at the same path"
    );
    fixture::assert_text(&placeholder, "REPLACEMENT USER CONTENT\n");
    section.imp().update_flags(|f| f.is_new_item = false);
}

#[test]
fn test_inline_rename_refreshes_expanded_directory_watch_target() {
    ensure_gtk_init();
    let parent = tempfile::tempdir().expect("parent folder");
    let nested = parent.path().join("before");
    let renamed = parent.path().join("after");
    fixture::create_dir_all(&nested);
    fixture::write_text(&nested.join("child.txt"), "materialize nested");

    let section = LushtextWorkspaceSection::new(WorkspaceId::new("watch-inline-rename"));
    section.load_workspace_folders(&[WorkspaceFolder::with_id(
        WorkspaceFolderId::new("parent"),
        parent.path().to_path_buf(),
    )]);
    let _window = present_section_window(&section);
    section.expand_folders();
    wait_until(Duration::from_secs(5), || {
        tree_contains_path(&section, &nested)
    });
    row_for_path(&section, &nested)
        .expect("nested folder should be visible")
        .set_expanded(true);
    wait_until(Duration::from_secs(5), || {
        section
            .workspace_section_evidence()
            .watch_targets
            .contains(&WorkspaceWatchTarget::directory(nested.clone()))
    });
    wait_until(Duration::from_secs(5), || {
        tree_contains_path(&section, &nested.join("child.txt"))
    });

    prepare_context_menu_for_path(&section, &nested);
    section
        .activate_action("section.rename", None)
        .expect("rename action should exist");
    wait_until(Duration::from_secs(2), || {
        inline_rename_entry_for_path(&section, &nested).is_some()
    });
    let entry = inline_rename_entry_for_path(&section, &nested)
        .expect("expanded directory rename entry should be visible");
    flush_after_delay(Duration::from_millis(100));
    entry.set_text("after");
    entry.emit_by_name::<()>("activate", &[]);

    wait_until(Duration::from_secs(10), || {
        fixture::exists(&renamed)
            && section
                .workspace_section_evidence()
                .watch_targets
                .contains(&WorkspaceWatchTarget::directory(renamed.clone()))
            && section.workspace_section_evidence().watcher_is_current
    });
    assert!(
        !section
            .workspace_section_evidence()
            .watch_targets
            .contains(&WorkspaceWatchTarget::directory(nested.clone())),
        "the in-place rename must release the stale directory target"
    );
    let live = section.workspace_section_evidence().expanded_paths;
    assert!(
        live.contains(&renamed) && !live.contains(&nested),
        "expansion intent must follow the renamed directory prefix"
    );
    assert_eq!(
        live,
        section
            .derived_expanded_paths_for_test()
            .expect("tree model should be present"),
        "live expansion state must match the full derivation oracle after an inline rename"
    );
}

#[test]
fn test_one_row_collapse_touches_only_its_incremental_watch_delta() {
    ensure_gtk_init();
    let parent = tempfile::tempdir().expect("parent folder");
    let children = (0..32)
        .map(|index| {
            let child = parent.path().join(format!("child-{index:02}"));
            fixture::create_dir_all(&child);
            fixture::write_text(&child.join("entry.txt"), "materialized child");
            child
        })
        .collect::<Vec<_>>();

    let section = LushtextWorkspaceSection::new(WorkspaceId::new("watch-many-expanded"));
    section.load_workspace_folders(&[WorkspaceFolder::with_id(
        WorkspaceFolderId::new("parent"),
        parent.path().to_path_buf(),
    )]);
    let _window = present_section_window(&section);
    section.expand_folders();
    wait_until(Duration::from_secs(5), || {
        children
            .last()
            .is_some_and(|child| tree_contains_path(&section, child))
    });

    for child in &children {
        row_for_path(&section, child)
            .expect("materialized child directory should have a row")
            .set_expanded(true);
    }
    wait_until(Duration::from_secs(5), || {
        section.workspace_section_evidence().watch_targets.len() == children.len() + 1
    });
    wait_until(Duration::from_secs(10), || {
        children
            .iter()
            .all(|child| tree_contains_path(&section, &child.join("entry.txt")))
    });
    flush_events();
    // Reset before the measured collapse. The retired seam was a destructive `take`,
    // whose only purpose here was this reset; the count itself now comes from the
    // evidence surface, which must not mutate what it reports.
    section.reset_watch_target_rows_touched_for_test();

    let collapsed = &children[children.len() / 2];
    row_for_path(&section, collapsed)
        .expect("expanded child should remain materialized")
        .set_expanded(false);
    wait_until(Duration::from_secs(5), || {
        !section
            .workspace_section_evidence()
            .watch_targets
            .contains(&WorkspaceWatchTarget::directory(collapsed.clone()))
    });

    assert!(
        section
            .workspace_section_evidence()
            .watch_target_rows_touched
            <= 2,
        "one collapse should touch only the changed row and its removed child splice"
    );
}

#[test]
fn test_slow_watcher_start_and_teardown_leave_main_loop_schedulable() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::new("watch-slow-worker"));
    let folder = tempfile::tempdir().expect("workspace folder");
    section.set_workspace_watcher_delays_for_test(Duration::from_millis(300), Duration::ZERO);

    let start_tick = Rc::new(Cell::new(false));
    let start_tick_clone = Rc::clone(&start_tick);
    glib::timeout_add_local_once(Duration::from_millis(75), move || {
        start_tick_clone.set(true);
    });
    let started_at = Instant::now();
    section.load_workspace_folders(&[WorkspaceFolder::with_id(
        WorkspaceFolderId::new("folder"),
        folder.path().to_path_buf(),
    )]);
    wait_until(Duration::from_millis(200), || start_tick.get());
    assert!(
        started_at.elapsed() < Duration::from_millis(250),
        "slow backend creation must not occupy the GTK callback"
    );
    wait_until(Duration::from_secs(3), || {
        section
            .imp()
            .watch_runtime
            .lifecycle
            .borrow()
            .watcher
            .is_some()
    });

    section.set_workspace_watcher_delays_for_test(Duration::ZERO, Duration::from_millis(300));
    let drop_tick = Rc::new(Cell::new(false));
    let drop_tick_clone = Rc::clone(&drop_tick);
    glib::timeout_add_local_once(Duration::from_millis(75), move || {
        drop_tick_clone.set(true);
    });
    let retired_at = Instant::now();
    section.load_folders(&[]);
    wait_until(Duration::from_millis(200), || drop_tick.get());
    assert!(
        retired_at.elapsed() < Duration::from_millis(250),
        "slow backend teardown must not occupy the GTK callback"
    );
    assert!(section.imp().refresh_button.is_sensitive());
}

#[test]
fn test_stale_watcher_failure_is_ignored_after_targets_are_superseded() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::new("watch-stale-failure"));
    let parent = tempfile::tempdir().expect("workspace parent");
    let missing = parent.path().join("missing");
    let valid = tempfile::tempdir().expect("valid workspace folder");
    let messages = Rc::new(RefCell::new(Vec::<String>::new()));
    let messages_clone = Rc::clone(&messages);
    section.connect_message(move |message, _| {
        messages_clone.borrow_mut().push(message.to_string());
    });
    section.set_workspace_watcher_delays_for_test(Duration::from_millis(250), Duration::ZERO);

    section.load_folders(&[FolderTreeEntry::Directory { path: missing }]);
    let supersede = Rc::new(Cell::new(false));
    let supersede_clone = Rc::clone(&supersede);
    glib::timeout_add_local_once(Duration::from_millis(75), move || {
        supersede_clone.set(true);
    });
    wait_until(Duration::from_millis(200), || supersede.get());
    section.load_workspace_folders(&[WorkspaceFolder::with_id(
        WorkspaceFolderId::new("valid"),
        valid.path().to_path_buf(),
    )]);

    wait_until(Duration::from_secs(3), || {
        section.workspace_section_evidence().watcher_is_current
    });
    assert!(
        messages
            .borrow()
            .iter()
            .all(|message| !message.contains("Workspace auto-refresh unavailable")),
        "an obsolete startup failure must not surface feedback for current targets"
    );
}

#[test]
fn test_rapid_successful_watcher_generations_install_only_the_latest() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::new("watch-stale-success"));
    let folders = (0..6)
        .map(|_| tempfile::tempdir().expect("workspace folder"))
        .collect::<Vec<_>>();
    section.set_workspace_watcher_delays_for_test(
        Duration::from_millis(500),
        Duration::from_millis(25),
    );

    section.load_workspace_folders(&[WorkspaceFolder::with_id(
        WorkspaceFolderId::new("folder-0"),
        folders[0].path().to_path_buf(),
    )]);
    for (index, folder) in folders.iter().enumerate().skip(1) {
        let supersede = Rc::new(Cell::new(false));
        let supersede_clone = Rc::clone(&supersede);
        glib::timeout_add_local_once(Duration::from_millis(60), move || {
            supersede_clone.set(true);
        });
        wait_until(Duration::from_millis(150), || supersede.get());
        section.load_workspace_folders(&[WorkspaceFolder::with_id(
            WorkspaceFolderId::new(format!("folder-{index}")),
            folder.path().to_path_buf(),
        )]);
    }

    wait_until(Duration::from_secs(4), || {
        section.workspace_section_evidence().watcher_is_current
    });
    assert_eq!(
        section.workspace_section_evidence().watch_targets,
        vec![WorkspaceWatchTarget::directory(
            folders.last().expect("latest folder").path().to_path_buf()
        )]
    );
    assert_eq!(
        section
            .imp()
            .watch_runtime
            .lifecycle
            .borrow()
            .watcher
            .as_ref()
            .map(lushtext_services::watch::workspace_watch::WorkspaceWatcher::watched_target_count),
        Some(1)
    );
    assert_eq!(
        section.workspace_section_evidence().watcher_worker_starts,
        2,
        "one slow generation and one latest handoff should bound worker starts"
    );
}

#[test]
fn test_stopping_section_during_slow_start_rejects_returned_handle() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::new("watch-stop-during-start"));
    let folder = tempfile::tempdir().expect("workspace folder");
    section.set_workspace_watcher_delays_for_test(
        Duration::from_millis(250),
        Duration::from_millis(50),
    );
    section.load_workspace_folders(&[WorkspaceFolder::with_id(
        WorkspaceFolderId::new("folder"),
        folder.path().to_path_buf(),
    )]);

    let stop = Rc::new(Cell::new(false));
    let stop_clone = Rc::clone(&stop);
    glib::timeout_add_local_once(Duration::from_millis(75), move || stop_clone.set(true));
    wait_until(Duration::from_millis(200), || stop.get());
    section.stop_workspace_watch_for_test();

    let completion_window = Rc::new(Cell::new(false));
    let completion_window_clone = Rc::clone(&completion_window);
    glib::timeout_add_local_once(Duration::from_millis(500), move || {
        completion_window_clone.set(true);
    });
    wait_until(Duration::from_secs(1), || completion_window.get());
    assert!(
        section
            .imp()
            .watch_runtime
            .lifecycle
            .borrow()
            .watcher
            .is_none()
    );
    assert!(
        section
            .imp()
            .watch_runtime
            .lifecycle
            .borrow()
            .poll_source_id
            .is_none()
    );
    assert!(!section.workspace_section_evidence().watcher_is_current);
}

#[test]
fn test_workspace_watch_batches_take_one_notice_and_bound_refresh_paths() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::new("watch-bounded-paths"));
    let folder = tempfile::tempdir().expect("workspace folder");
    section.load_workspace_folders(&[WorkspaceFolder::with_id(
        WorkspaceFolderId::new("folder"),
        folder.path().to_path_buf(),
    )]);
    let _window = present_section_window(&section);
    wait_until(Duration::from_secs(5), || {
        section.workspace_section_evidence().watcher_is_current
    });
    section.pause_workspace_watch_polling_for_test();

    let alpha = folder.path().join("alpha.txt");
    let beta = folder.path().join("beta.txt");
    let gamma = folder.path().join("gamma.txt");
    section.merge_workspace_watch_paths_for_test(vec![beta.clone(), alpha, beta]);
    section.merge_workspace_watch_paths_for_test(vec![gamma]);

    let pressure = section.workspace_section_evidence();
    let (mailbox, refresh_paths, refresh_full) = (
        pressure.watch_mailbox,
        pressure.refresh_pending_paths,
        pressure.refresh_pending_full_reload,
    );
    assert_eq!(mailbox.expect("installed mailbox").retained_paths, 3);
    assert_eq!(refresh_paths, 0);
    assert!(!refresh_full);
    assert_eq!(section.poll_workspace_watch_once_for_test(), 1);
    let pressure = section.workspace_section_evidence();
    let (mailbox, refresh_paths, refresh_full, notices) = (
        pressure.watch_mailbox,
        pressure.refresh_pending_paths,
        pressure.refresh_pending_full_reload,
        pressure.watch_last_poll_notices,
    );
    assert_eq!(mailbox.expect("installed mailbox").retained_paths, 0);
    assert_eq!(refresh_paths, 3);
    assert!(!refresh_full);
    assert_eq!(notices, 1);
    assert_eq!(section.poll_workspace_watch_once_for_test(), 0);

    section.queue_auto_refresh_for_test(
        (0..=WORKSPACE_WATCH_PATH_CAP)
            .map(|index| folder.path().join(format!("bulk-{index}")))
            .collect(),
    );
    {
        let evidence = section.workspace_section_evidence();
        assert_eq!(evidence.refresh_pending_paths, 0);
        assert!(evidence.refresh_pending_full_reload);
    }
    section.queue_auto_refresh_for_test(vec![folder.path().join("ignored-later")]);
    let pressure = section.workspace_section_evidence();
    assert_eq!(
        (
            pressure.refresh_pending_paths,
            pressure.refresh_pending_full_reload
        ),
        (0, true),
        "a pending full refresh must not retain later targeted paths"
    );
}

#[test]
fn test_workspace_watch_overflow_promotes_once_before_gtk_poll() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::new("watch-mailbox-overflow"));
    let folder = tempfile::tempdir().expect("workspace folder");
    section.load_workspace_folders(&[WorkspaceFolder::with_id(
        WorkspaceFolderId::new("folder"),
        folder.path().to_path_buf(),
    )]);
    let _window = present_section_window(&section);
    wait_until(Duration::from_secs(5), || {
        section.workspace_section_evidence().watcher_is_current
    });
    section.pause_workspace_watch_polling_for_test();

    section.merge_workspace_watch_paths_for_test(
        (0..=WORKSPACE_WATCH_PATH_CAP)
            .map(|index| folder.path().join(format!("storm-{index}")))
            .collect(),
    );
    let mailbox = section.workspace_section_evidence().watch_mailbox;
    let mailbox = mailbox.expect("installed mailbox");
    assert_eq!(mailbox.retained_paths, 0);
    assert!(mailbox.full_refresh);

    assert_eq!(section.poll_workspace_watch_once_for_test(), 1);
    {
        let evidence = section.workspace_section_evidence();
        assert_eq!(evidence.refresh_pending_paths, 0);
        assert!(evidence.refresh_pending_full_reload);
    }
    assert!(
        section
            .workspace_section_evidence()
            .refresh_blocks_readiness
    );
    section.merge_workspace_watch_paths_for_test(vec![folder.path().join("later")]);
    assert_eq!(section.poll_workspace_watch_once_for_test(), 1);
    {
        let evidence = section.workspace_section_evidence();
        assert_eq!(evidence.refresh_pending_paths, 0);
        assert!(evidence.refresh_pending_full_reload);
    }
}

#[test]
fn test_workspace_readiness_waits_for_active_child_scan_application() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::new("readiness-child-scan"));
    let folder = tempfile::tempdir().expect("workspace folder");
    fixture::write_text(&folder.path().join("child.txt"), "child");
    section.set_child_scan_delay_for_test(Duration::from_millis(100));
    section.load_workspace_folders(&[WorkspaceFolder::with_id(
        WorkspaceFolderId::new("readiness-folder"),
        folder.path().to_path_buf(),
    )]);
    let _window = present_section_window(&section);
    section.expand_folders();
    wait_until(Duration::from_secs(5), || {
        let evidence = section.workspace_section_evidence().scan_pressure;
        evidence.active_scans > 0 || evidence.active_empty_probes > 0
    });

    assert!(
        section
            .workspace_section_evidence()
            .refresh_blocks_readiness
    );

    wait_until(Duration::from_secs(5), || {
        !section
            .workspace_section_evidence()
            .refresh_blocks_readiness
    });
    assert!(
        !section
            .workspace_section_evidence()
            .refresh_blocks_readiness
    );
}

#[test]
fn test_workspace_scan_admission_bounds_multiple_sections_and_keeps_gtk_live() {
    ensure_gtk_init();
    let mut sections = Vec::new();
    let mut windows = Vec::new();
    let mut folders = Vec::new();
    for index in 0..6 {
        let folder = tempfile::tempdir().expect("workspace folder");
        let section =
            LushtextWorkspaceSection::new(WorkspaceId::new(format!("aggregate-scan-{index}")));
        // The saturated-admission state below is transient: it exists only while
        // the first four scans are still inside their injected delay. With a
        // 250ms delay the whole window was under a second, so a loaded machine
        // could finish every scan between two polls of the wait predicate and
        // then never satisfy it again — observed as a suite-level FLAKY retry.
        // One second per scan keeps the window comfortably wider than the poll
        // interval while leaving the test bounded.
        section.set_child_scan_delay_for_test(Duration::from_secs(1));
        section.load_workspace_folders(&[WorkspaceFolder::with_id(
            WorkspaceFolderId::new(format!("aggregate-folder-{index}")),
            folder.path().to_path_buf(),
        )]);
        windows.push(present_section_window(&section));
        sections.push(section);
        folders.push(folder);
    }

    wait_until(Duration::from_secs(10), || {
        let evidence = sections[0].workspace_section_evidence().scan_pressure;
        let waiting = sections
            .iter()
            .map(|section| {
                section
                    .workspace_section_evidence()
                    .scan_pressure
                    .admission_waiting_scans
            })
            .sum::<usize>();
        evidence.process_active_scan_tasks == evidence.process_scan_task_limit && waiting >= 2
    });

    let pressure = sections[0].workspace_section_evidence().scan_pressure;
    let waiting_high_water = sections
        .iter()
        .map(|section| {
            section
                .workspace_section_evidence()
                .scan_pressure
                .admission_waiting_scans
        })
        .sum::<usize>();
    let admission_waiters = sections
        .iter()
        .filter(|section| {
            section
                .workspace_section_evidence()
                .scan_pressure
                .admission_waiting_scans
                > 0
        })
        .collect::<Vec<_>>();
    assert!(admission_waiters.len() >= 2);
    assert!(
        admission_waiters.iter().all(|section| section
            .workspace_section_evidence()
            .refresh_blocks_readiness),
        "sections waiting only for process-wide admission must still block readiness"
    );
    assert_eq!(pressure.process_scan_task_limit, 4);
    assert!(pressure.process_active_scan_tasks <= pressure.process_scan_task_limit);
    assert!(pressure.process_scan_task_high_water <= pressure.process_scan_task_limit);
    let heartbeat = Rc::new(Cell::new(false));
    let heartbeat_clone = Rc::clone(&heartbeat);
    glib::idle_add_local_once(move || heartbeat_clone.set(true));
    wait_until(Duration::from_secs(2), || heartbeat.get());
    wait_until(Duration::from_secs(10), || {
        sections.iter().all(|section| {
            !section
                .workspace_section_evidence()
                .refresh_blocks_readiness
        })
    });

    let terminal = sections[0].workspace_section_evidence().scan_pressure;
    assert_eq!(terminal.process_active_scan_tasks, 0);
    assert!(terminal.process_scan_task_high_water <= terminal.process_scan_task_limit);
    eprintln!(
        "workspace-scan-aggregate-evidence sections={} task_limit={} active_high_water={} admission_waiting={} gtk_heartbeat={} terminal_active={}",
        sections.len(),
        pressure.process_scan_task_limit,
        terminal.process_scan_task_high_water,
        waiting_high_water,
        heartbeat.get(),
        terminal.process_active_scan_tasks,
    );
    drop((windows, folders));
}

#[test]
fn test_slow_directory_refresh_churn_keeps_one_active_and_one_weak_latest_request() {
    ensure_gtk_init();
    let folder = tempfile::tempdir().expect("workspace folder");
    let nested = folder.path().join("nested");
    fixture::create_dir(&nested);
    fixture::write_text(&nested.join("existing.txt"), "existing");
    let latest = nested.join("latest.txt");
    let section = LushtextWorkspaceSection::new(WorkspaceId::new("scan-active-latest"));
    section.load_workspace_folders(&[WorkspaceFolder::with_id(
        WorkspaceFolderId::new("folder"),
        folder.path().to_path_buf(),
    )]);
    let _window = present_section_window(&section);
    section.expand_folders();
    wait_until(Duration::from_secs(5), || {
        tree_contains_path(&section, &nested)
    });
    row_for_path(&section, &nested)
        .expect("nested directory row")
        .set_expanded(true);
    wait_until(Duration::from_secs(5), || {
        tree_contains_path(&section, &nested.join("existing.txt"))
            && !section
                .workspace_section_evidence()
                .refresh_blocks_readiness
    });
    section.stop_workspace_watch_for_test();
    section.set_child_scan_delay_for_test(Duration::from_millis(150));
    let before = section.workspace_section_evidence().scan_pressure;

    section.queue_auto_refresh_for_test(vec![nested.join("first-change")]);
    section.apply_queued_refresh_for_test();
    wait_until(Duration::from_secs(5), || {
        section
            .workspace_section_evidence()
            .scan_pressure
            .active_scans
            == 1
    });
    let admitted = section.workspace_section_evidence().scan_pressure;
    assert_eq!(admitted.mirror_captures, before.mirror_captures + 1);

    fixture::write_text(&latest, "latest");
    for index in 0..12 {
        section.queue_auto_refresh_for_test(vec![nested.join(format!("change-{index}"))]);
        section.apply_queued_refresh_for_test();
    }
    let pressured = section.workspace_section_evidence().scan_pressure;
    assert_eq!(pressured.active_scans, 1);
    assert_eq!(pressured.pending_scans, 1);
    assert_eq!(pressured.active_per_store_high_water, 1);
    assert_eq!(pressured.pending_per_store_high_water, 1);
    assert_eq!(pressured.weak_pending_high_water, 1);
    assert_eq!(
        pressured.mirror_captures, admitted.mirror_captures,
        "queued generations must not capture another full mirror"
    );

    let heartbeat = Rc::new(Cell::new(false));
    let heartbeat_clone = Rc::clone(&heartbeat);
    glib::idle_add_local_once(move || heartbeat_clone.set(true));
    wait_until(Duration::from_secs(2), || heartbeat.get());
    wait_until(Duration::from_secs(10), || {
        tree_contains_path(&section, &latest)
            && !section
                .workspace_section_evidence()
                .refresh_blocks_readiness
    });

    let terminal = section.workspace_section_evidence().scan_pressure;
    assert_eq!(terminal.active_scans, 0);
    assert_eq!(terminal.pending_scans, 0);
    assert_eq!(terminal.mirror_captures, before.mirror_captures + 2);
    assert!(terminal.cancellation_requests >= 1);
    assert!(terminal.cancelled_terminals >= 1);
    assert!(terminal.terminal_publications > before.terminal_publications);
    eprintln!(
        "workspace-scan-flight-evidence active_high_water={} pending_high_water={} weak_pending_high_water={} mirror_captures={} cancellation_requests={} cancelled_terminals={} terminal_publications={}",
        terminal.active_per_store_high_water,
        terminal.pending_per_store_high_water,
        terminal.weak_pending_high_water,
        terminal.mirror_captures - before.mirror_captures,
        terminal.cancellation_requests - before.cancellation_requests,
        terminal.cancelled_terminals - before.cancelled_terminals,
        terminal.terminal_publications - before.terminal_publications,
    );
}

#[test]
fn test_store_removal_cancels_active_and_pending_scans_without_recreating_state() {
    ensure_gtk_init();
    let folder = tempfile::tempdir().expect("workspace folder");
    let nested = folder.path().join("nested");
    fixture::create_dir(&nested);
    fixture::write_text(&nested.join("existing.txt"), "existing");
    let section = LushtextWorkspaceSection::new(WorkspaceId::new("scan-store-removal"));
    section.load_workspace_folders(&[WorkspaceFolder::with_id(
        WorkspaceFolderId::new("folder"),
        folder.path().to_path_buf(),
    )]);
    let _window = present_section_window(&section);
    section.expand_folders();
    wait_until(Duration::from_secs(5), || {
        tree_contains_path(&section, &nested)
    });
    row_for_path(&section, &nested)
        .expect("nested directory row")
        .set_expanded(true);
    wait_until(Duration::from_secs(5), || {
        !section
            .workspace_section_evidence()
            .refresh_blocks_readiness
    });
    section.stop_workspace_watch_for_test();
    section.set_child_scan_delay_for_test(Duration::from_millis(150));
    section.queue_auto_refresh_for_test(vec![nested.join("first")]);
    section.apply_queued_refresh_for_test();
    section.queue_auto_refresh_for_test(vec![nested.join("latest")]);
    section.apply_queued_refresh_for_test();
    wait_until(Duration::from_secs(5), || {
        let evidence = section.workspace_section_evidence().scan_pressure;
        evidence.active_scans == 1 && evidence.pending_scans == 1
    });

    section.load_folders(&[]);

    let cleared = section.workspace_section_evidence().scan_pressure;
    assert_eq!(cleared.active_scans, 0);
    assert_eq!(cleared.pending_scans, 0);
    wait_until(Duration::from_secs(5), || {
        !section
            .workspace_section_evidence()
            .refresh_blocks_readiness
    });
    assert!(!section.has_folders());
    assert!(!tree_contains_path(&section, &nested));
}

#[test]
fn test_stale_empty_folder_probe_cannot_overwrite_newer_nonempty_evidence() {
    ensure_gtk_init();
    let folder = tempfile::tempdir().expect("workspace folder");
    let section = LushtextWorkspaceSection::new(WorkspaceId::new("empty-probe-generation"));
    section.set_child_scan_delay_for_test(Duration::from_millis(150));
    section.load_workspace_folders(&[WorkspaceFolder::with_id(
        WorkspaceFolderId::new("folder"),
        folder.path().to_path_buf(),
    )]);
    let _window = present_section_window(&section);
    wait_until(Duration::from_secs(5), || {
        section
            .workspace_section_evidence()
            .scan_pressure
            .active_empty_probes
            == 1
            && section.workspace_section_evidence().empty_probe_reads >= 1
    });

    fixture::write_text(&folder.path().join("new.txt"), "new");
    section.imp().refresh_button.emit_clicked();
    section.apply_queued_refresh_for_test();
    wait_until(Duration::from_secs(5), || {
        section
            .workspace_section_evidence()
            .scan_pressure
            .pending_empty_probes
            == 1
    });
    wait_until(Duration::from_secs(10), || {
        let evidence = section.workspace_section_evidence().scan_pressure;
        evidence.active_empty_probes == 0
            && evidence.pending_empty_probes == 0
            && !section
                .workspace_section_evidence()
                .refresh_blocks_readiness
    });

    let top_level_store = section
        .imp()
        .tree_state
        .borrow()
        .top_level_store
        .as_ref()
        .cloned()
        .expect("top-level store");
    let item = top_level_store
        .item(0)
        .and_downcast::<FileTreeItem>()
        .expect("configured folder row");
    let evidence = section.workspace_section_evidence().scan_pressure;
    assert_eq!(
        item.emptiness(),
        lushtext_services::workspace::file_tree::DirectoryEmptiness::NonEmpty
    );
    assert!(evidence.empty_probe_stale_rejections >= 1);
    assert!(evidence.empty_probe_terminal_publications >= 1);
}

#[test]
fn test_workspace_watch_error_disconnect_preserves_change_and_manual_recovery() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::new("watch-disconnect-recovery"));
    let folder = tempfile::tempdir().expect("workspace folder");
    let existing = folder.path().join("existing.txt");
    fixture::write_text(&existing, "existing");
    section.load_workspace_folders(&[WorkspaceFolder::with_id(
        WorkspaceFolderId::new("folder"),
        folder.path().to_path_buf(),
    )]);
    let _window = present_section_window(&section);
    section.expand_folders();
    wait_until(Duration::from_secs(5), || {
        section.workspace_section_evidence().watcher_is_current
            && tree_contains_path(&section, &existing)
    });
    section.pause_workspace_watch_polling_for_test();

    let messages = Rc::new(RefCell::new(Vec::<String>::new()));
    let messages_clone = Rc::clone(&messages);
    section.connect_message(move |message, _| {
        messages_clone.borrow_mut().push(message.to_string());
    });
    section.merge_workspace_watch_paths_for_test(vec![folder.path().join("changed.txt")]);
    section.merge_workspace_watch_error_for_test("bounded watcher failure");
    section.disconnect_workspace_watch_for_test();

    assert_eq!(section.poll_workspace_watch_once_for_test(), 1);
    {
        let evidence = section.workspace_section_evidence();
        assert_eq!(evidence.refresh_pending_paths, 1);
        assert!(!evidence.refresh_pending_full_reload);
    }
    assert!(
        section
            .imp()
            .watch_runtime
            .lifecycle
            .borrow()
            .watcher
            .is_none()
    );
    assert!(
        section
            .imp()
            .watch_runtime
            .lifecycle
            .borrow()
            .poll_source_id
            .is_none()
    );
    assert!(
        messages
            .borrow()
            .iter()
            .any(|message| message == "bounded watcher failure")
    );
    assert!(
        messages
            .borrow()
            .iter()
            .any(|message| message == "Workspace auto-refresh disconnected.")
    );

    let recovered = folder.path().join("manual-recovery.txt");
    fixture::write_text(&recovered, "recover");
    section.imp().refresh_button.emit_clicked();
    wait_until(Duration::from_secs(10), || {
        tree_contains_path(&section, &recovered)
    });
    assert!(section.imp().refresh_button.is_sensitive());
    wait_until(Duration::from_secs(5), || {
        !section
            .workspace_section_evidence()
            .refresh_blocks_readiness
    });
}

#[test]
fn test_disconnected_workspace_watcher_settles_as_unavailable() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::new("watch-disconnect-settled"));
    let folder = tempfile::tempdir().expect("workspace folder");
    section.load_workspace_folders(&[WorkspaceFolder::with_id(
        WorkspaceFolderId::new("folder"),
        folder.path().to_path_buf(),
    )]);
    let _window = present_section_window(&section);
    wait_until(Duration::from_secs(5), || {
        section.workspace_section_evidence().watcher_is_current
    });
    section.pause_workspace_watch_polling_for_test();

    section.disconnect_workspace_watch_for_test();
    assert_eq!(section.poll_workspace_watch_once_for_test(), 1);

    assert!(
        section
            .imp()
            .watch_runtime
            .lifecycle
            .borrow()
            .watcher
            .is_none()
    );
    assert!(
        !section
            .workspace_section_evidence()
            .refresh_blocks_readiness,
        "a disconnected watcher has reported terminal unavailability and cannot remain pending"
    );
}

#[test]
fn test_old_watcher_disconnect_does_not_settle_new_target_generation() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::new("watch-disconnect-stale"));
    let first = tempfile::tempdir().expect("first workspace folder");
    let second = tempfile::tempdir().expect("second workspace folder");
    section.load_workspace_folders(&[WorkspaceFolder::with_id(
        WorkspaceFolderId::new("first"),
        first.path().to_path_buf(),
    )]);
    let _window = present_section_window(&section);
    wait_until(Duration::from_secs(5), || {
        section.workspace_section_evidence().watcher_is_current
    });
    section.pause_workspace_watch_polling_for_test();
    let first_generation = section.workspace_section_evidence().watch_target_generation;

    section.load_workspace_folders(&[WorkspaceFolder::with_id(
        WorkspaceFolderId::new("second"),
        second.path().to_path_buf(),
    )]);
    assert_ne!(
        section.workspace_section_evidence().watch_target_generation,
        first_generation,
        "replacement targets must advance before the old watcher disconnects"
    );
    section.disconnect_workspace_watch_for_test();
    assert_eq!(section.poll_workspace_watch_once_for_test(), 1);

    assert!(
        !section
            .workspace_section_evidence()
            .watcher_unavailability_is_current,
        "the disconnected watcher may settle only its installed generation"
    );
    assert!(
        section
            .workspace_section_evidence()
            .refresh_blocks_readiness,
        "the unattempted replacement generation must remain pending"
    );
    wait_until(Duration::from_secs(5), || {
        section.workspace_section_evidence().watcher_is_current
    });
}

#[test]
fn test_hidden_workspace_watch_pressure_stays_bounded_and_retires_cleanly() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::new("watch-hidden-retire"));
    let folder = tempfile::tempdir().expect("workspace folder");
    section.load_workspace_folders(&[WorkspaceFolder::with_id(
        WorkspaceFolderId::new("folder"),
        folder.path().to_path_buf(),
    )]);
    let _window = present_section_window(&section);
    wait_until(Duration::from_secs(5), || {
        section.workspace_section_evidence().watcher_is_current
    });
    section.set_visible(false);
    section.pause_workspace_watch_polling_for_test();
    section.merge_workspace_watch_paths_for_test(
        (0..WORKSPACE_WATCH_PATH_CAP * 2)
            .map(|index| folder.path().join(format!("hidden-{index}")))
            .collect(),
    );

    let mailbox = section.workspace_section_evidence().watch_mailbox;
    let mailbox = mailbox.expect("installed mailbox");
    assert_eq!(mailbox.retained_paths, 0);
    assert!(mailbox.full_refresh);

    section.stop_workspace_watch_for_test();
    assert!(
        section
            .imp()
            .watch_runtime
            .lifecycle
            .borrow()
            .watcher
            .is_none()
    );
    assert!(
        section
            .imp()
            .watch_runtime
            .lifecycle
            .borrow()
            .poll_source_id
            .is_none()
    );
}

#[test]
fn test_manual_refresh_reloads_each_workspace_folder_and_preserves_order() {
    ensure_gtk_init();
    let first = tempfile::tempdir().expect("first folder");
    let second = tempfile::tempdir().expect("second folder");
    let first_existing = first.path().join("alpha.txt");
    let second_existing = second.path().join("beta.txt");
    fixture::write_text(&first_existing, "alpha");
    fixture::write_text(&second_existing, "beta");

    let section = LushtextWorkspaceSection::new(WorkspaceId::new("ws-refresh-multi"));
    section.load_workspace_folders(&[
        WorkspaceFolder::with_id(WorkspaceFolderId::new("first"), first.path().to_path_buf()),
        WorkspaceFolder::with_id(
            WorkspaceFolderId::new("second"),
            second.path().to_path_buf(),
        ),
    ]);

    let _window = present_section_window(&section);
    section.expand_folders();
    wait_until(Duration::from_secs(5), || {
        tree_contains_path(&section, &first_existing)
            && tree_contains_path(&section, &second_existing)
    });

    let first_created = first.path().join("created-a.txt");
    let second_created = second.path().join("created-b.txt");
    fixture::write_text(&first_created, "created a");
    fixture::write_text(&second_created, "created b");
    section.imp().refresh_button.emit_clicked();

    wait_until(Duration::from_secs(5), || {
        tree_contains_path(&section, &first_created)
            && tree_contains_path(&section, &second_created)
            && top_level_workspace_folder_ids(&section)
                == ["first".to_string(), "second".to_string()]
    });
}

#[test]
fn test_overlapping_workspace_folders_render_literal_duplicate_file_rows() {
    ensure_gtk_init();
    let parent = tempfile::tempdir().expect("parent folder");
    let child = parent.path().join("src");
    let shared_file = child.join("main.rs");
    fixture::create_dir_all(&child);
    fixture::write_text(&shared_file, "fn main() {}\n");

    let section = LushtextWorkspaceSection::new(WorkspaceId::new("ws-overlap"));
    section.load_workspace_folders(&[
        WorkspaceFolder::with_id(
            WorkspaceFolderId::new("parent"),
            parent.path().to_path_buf(),
        ),
        WorkspaceFolder::with_id(WorkspaceFolderId::new("child"), child.clone()),
    ]);

    let _window = present_section_window(&section);
    wait_until(Duration::from_secs(2), || {
        top_level_workspace_folder_ids(&section) == ["parent".to_string(), "child".to_string()]
    });
    section.expand_folders();
    wait_until(Duration::from_secs(10), || {
        row_count_for_path(&section, &child) >= 2
    });

    for child_row in rows_for_path(&section, &child) {
        child_row.set_expanded(true);
    }

    wait_until(Duration::from_secs(10), || {
        row_count_for_path(&section, &shared_file) >= 2
    });

    assert_eq!(
        row_count_for_path(&section, &shared_file),
        2,
        "overlapping workspace folders should render the shared file once per visible folder tree"
    );
    assert_eq!(
        top_level_workspace_folder_ids(&section),
        ["parent".to_string(), "child".to_string()]
    );
    assert_reorder_handle_visible(&section, parent.path(), true);
    assert_reorder_handle_visible(&section, &child, true);
}

#[test]
fn test_auto_refresh_updates_overlapping_expanded_folder_trees() {
    ensure_gtk_init();
    let parent = tempfile::tempdir().expect("parent folder");
    let child = parent.path().join("src");
    let existing = child.join("main.rs");
    fixture::create_dir_all(&child);
    fixture::write_text(&existing, "fn main() {}\n");

    let section = LushtextWorkspaceSection::new(WorkspaceId::new("ws-overlap-refresh"));
    section.load_workspace_folders(&[
        WorkspaceFolder::with_id(
            WorkspaceFolderId::new("parent"),
            parent.path().to_path_buf(),
        ),
        WorkspaceFolder::with_id(WorkspaceFolderId::new("child"), child.clone()),
    ]);

    let _window = present_section_window(&section);
    section.expand_folders();
    wait_until(Duration::from_secs(10), || {
        row_count_for_path(&section, &child) >= 2
    });
    for child_row in rows_for_path(&section, &child) {
        child_row.set_expanded(true);
    }
    wait_until(Duration::from_secs(10), || {
        row_count_for_path(&section, &existing) == 2
    });

    let created = child.join("lib.rs");
    fixture::write_text(&created, "pub fn lib() {}\n");
    section.queue_auto_refresh_for_test(vec![created.clone()]);

    wait_until(Duration::from_secs(10), || {
        row_count_for_path(&section, &created) == 2
            && rows_for_path(&section, &child)
                .into_iter()
                .all(|row| row.is_expanded())
    });
    assert_eq!(
        top_level_workspace_folder_ids(&section),
        ["parent".to_string(), "child".to_string()]
    );
}

fn top_level_workspace_folder_ids(section: &LushtextWorkspaceSection) -> Vec<String> {
    let Some(top_level_store) = section
        .imp()
        .tree_state
        .borrow()
        .top_level_store
        .as_ref()
        .cloned()
    else {
        return Vec::new();
    };

    (0..top_level_store.n_items())
        .filter_map(|index| top_level_store.item(index).and_downcast::<FileTreeItem>())
        .filter_map(|item| item.workspace_folder_id())
        .map(|id| id.as_str().to_string())
        .collect()
}

// --- FileTreeItem pending_rename ---

#[test]
fn test_file_tree_item_pending_rename_default_false() {
    ensure_gtk_init();
    let item = FileTreeItem::new(
        PathBuf::from("/tmp/test.txt"),
        false,
        DirectoryEmptiness::Unchecked,
    );
    assert!(!item.is_pending_rename());
}

#[test]
fn test_file_tree_item_pending_rename_set_and_clear() {
    ensure_gtk_init();
    let item = FileTreeItem::new(
        PathBuf::from("/tmp/test.txt"),
        false,
        DirectoryEmptiness::Unchecked,
    );
    item.set_pending_rename(true);
    assert!(item.is_pending_rename());
    item.set_pending_rename(false);
    assert!(!item.is_pending_rename());
}

// --- ListView property ---

#[test]
fn test_workspace_section_double_click_activate_property() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::default());
    assert!(!section.imp().file_tree_view.is_single_click_activate());
}

// --- add_folder ---

#[test]
fn test_add_folder_initializes_tree() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::default());

    let dir = tempfile::tempdir().expect("expected operation to succeed");
    section.add_folder(dir.path(), true);

    assert!(section.imp().tree_state.borrow().top_level_store.is_some());
    let top_level_store = section.imp().tree_state.borrow().top_level_store.clone();
    let top_level_store = top_level_store
        .as_ref()
        .expect("expected operation to succeed");
    assert_eq!(top_level_store.n_items(), 1);
}

#[test]
fn test_add_folder_deduplicates() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::default());

    let dir = tempfile::tempdir().expect("expected operation to succeed");
    section.add_folder(dir.path(), true);
    section.add_folder(dir.path(), true); // duplicate

    let top_level_store = section.imp().tree_state.borrow().top_level_store.clone();
    let top_level_store = top_level_store
        .as_ref()
        .expect("expected operation to succeed");
    assert_eq!(top_level_store.n_items(), 1);
}

#[test]
fn test_add_folder_appends_multiple() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::default());

    let dir1 = tempfile::tempdir().expect("expected operation to succeed");
    let dir2 = tempfile::tempdir().expect("expected operation to succeed");
    section.add_folder(dir1.path(), true);
    section.add_folder(dir2.path(), true);

    let top_level_store = section.imp().tree_state.borrow().top_level_store.clone();
    let top_level_store = top_level_store
        .as_ref()
        .expect("expected operation to succeed");
    assert_eq!(top_level_store.n_items(), 2);
}

// --- Button state toggle ---

#[test]
fn test_refresh_button_stays_available_when_no_folders() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::default());
    assert!(
        section.imp().refresh_button.is_sensitive(),
        "refresh should stay reachable for an empty workspace section"
    );
}

#[test]
fn test_load_empty_folders_shows_empty_folder_set_state() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::default());

    section.load_folders(&[]);

    assert!(!section.has_folders());
    assert!(
        section.imp().refresh_button.is_sensitive(),
        "empty workspaces should remain refreshable without filesystem work"
    );
    assert!(
        section.imp().empty_folder_set_label.is_visible(),
        "empty workspaces should show an explicit empty folder-set state"
    );
    assert!(
        !section.imp().file_tree_slice.is_visible(),
        "empty folder sets should not show an empty file tree"
    );
    let top_level_store = section.imp().tree_state.borrow().top_level_store.clone();
    assert_eq!(
        top_level_store
            .as_ref()
            .expect("empty folder set should still install a top-level store")
            .n_items(),
        0
    );
    assert!(
        section
            .imp()
            .watch_runtime
            .lifecycle
            .borrow()
            .watcher
            .is_none()
    );
    assert!(
        section
            .imp()
            .watch_runtime
            .lifecycle
            .borrow()
            .poll_source_id
            .is_none()
    );
    assert_eq!(
        section.workspace_section_evidence().watch_targets,
        Vec::<WorkspaceWatchTarget>::new()
    );
}

#[test]
fn test_workspace_body_collapse_hides_folder_tree_without_clearing_folders() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::new("collapse-with-folders"));
    let folder = tempfile::tempdir().expect("workspace folder");
    section.load_workspace_folders(&[WorkspaceFolder::with_id(
        WorkspaceFolderId::new("folder"),
        folder.path().to_path_buf(),
    )]);

    assert!(section.has_folders());
    assert!(section.imp().file_tree_slice.property::<bool>("visible"));

    section.set_section_body_collapsed(true);

    assert!(section.is_section_body_collapsed());
    assert!(
        !section.imp().file_tree_slice.property::<bool>("visible"),
        "workspace collapse should hide the folder tree body"
    );
    assert!(
        !section
            .imp()
            .empty_folder_set_label
            .property::<bool>("visible"),
        "workspace collapse should hide the empty-state body too"
    );
    assert!(section.imp().header_box.property::<bool>("visible"));
    assert!(section.imp().add_folder_button.property::<bool>("visible"));
    assert!(section.imp().refresh_button.property::<bool>("visible"));
    assert_eq!(
        section.imp().collapse_button.tooltip_text().as_deref(),
        Some("Expand Workspace")
    );

    section.set_section_body_collapsed(false);

    assert!(!section.is_section_body_collapsed());
    assert!(section.imp().file_tree_slice.property::<bool>("visible"));
    assert_eq!(
        section.imp().collapse_button.tooltip_text().as_deref(),
        Some("Collapse Workspace")
    );
}

#[test]
fn test_workspace_body_collapse_hides_and_restores_empty_state() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::new("collapse-empty"));
    section.load_workspace_folders(&[]);

    assert!(
        section
            .imp()
            .empty_folder_set_label
            .property::<bool>("visible")
    );

    section.toggle_section_body_collapsed();

    assert!(section.is_section_body_collapsed());
    assert!(
        !section
            .imp()
            .empty_folder_set_label
            .property::<bool>("visible")
    );
    assert!(!section.imp().file_tree_slice.property::<bool>("visible"));

    section.toggle_section_body_collapsed();

    assert!(!section.is_section_body_collapsed());
    assert!(
        section
            .imp()
            .empty_folder_set_label
            .property::<bool>("visible")
    );
}

#[test]
fn test_workspace_body_collapse_survives_section_model_reload() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::new("collapse-reload"));
    let first = tempfile::tempdir().expect("first folder");
    let second = tempfile::tempdir().expect("second folder");
    section.load_workspace_folders(&[WorkspaceFolder::with_id(
        WorkspaceFolderId::new("first"),
        first.path().to_path_buf(),
    )]);
    section.set_section_body_collapsed(true);

    section.load_workspace_folders(&[
        WorkspaceFolder::with_id(WorkspaceFolderId::new("first"), first.path().to_path_buf()),
        WorkspaceFolder::with_id(
            WorkspaceFolderId::new("second"),
            second.path().to_path_buf(),
        ),
    ]);

    assert!(section.is_section_body_collapsed());
    assert!(
        !section.imp().file_tree_slice.property::<bool>("visible"),
        "ordinary section reloads should preserve the workspace body collapse state"
    );
    assert!(section.has_folders());

    section.set_section_body_collapsed(false);
    let window = present_section_window(&section);
    wait_until(Duration::from_secs(5), || {
        realized_drag_handle_for_path(&section, first.path()).is_some()
            && realized_drag_handle_for_path(&section, second.path()).is_some()
    });
    assert_reorder_handle_visible(&section, first.path(), true);
    assert_reorder_handle_visible(&section, second.path(), true);

    drop(window);
}

#[test]
fn test_empty_workspace_manual_refresh_noops_without_feedback_or_watchers() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::new("empty-refresh"));
    section.load_folders(&[]);
    let top_level_store_ptr = section
        .imp()
        .tree_state
        .borrow()
        .top_level_store
        .as_ref()
        .expect("empty folder set should still install a top-level store")
        .as_ptr();

    let messages = Rc::new(RefCell::new(Vec::<String>::new()));
    let messages_clone = Rc::clone(&messages);
    section.connect_message(move |message, _| {
        messages_clone.borrow_mut().push(message.to_string());
    });

    section.imp().refresh_button.emit_clicked();

    wait_until(Duration::from_secs(2), || {
        !section.imp().refresh_runtime.is_full_reload_pending()
    });

    assert!(messages.borrow().is_empty());
    assert!(
        section
            .imp()
            .refresh_runtime
            .pending_paths
            .borrow()
            .is_empty(),
        "empty manual refresh should not enqueue filesystem paths"
    );
    assert_eq!(
        section
            .imp()
            .tree_state
            .borrow()
            .top_level_store
            .as_ref()
            .expect("top-level store should remain installed")
            .as_ptr(),
        top_level_store_ptr,
        "empty manual refresh should not rebuild the top-level store"
    );
    assert!(
        section
            .imp()
            .watch_runtime
            .lifecycle
            .borrow()
            .watcher
            .is_none()
    );
    assert!(
        section
            .imp()
            .watch_runtime
            .lifecycle
            .borrow()
            .poll_source_id
            .is_none()
    );
}

#[test]
fn test_watcher_start_failure_surfaces_recoverable_feedback() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::new("watch-failure"));
    let dir = tempfile::tempdir().expect("workspace parent");
    let missing = dir.path().join("missing-folder");

    let messages = Rc::new(RefCell::new(Vec::<String>::new()));
    let messages_clone = Rc::clone(&messages);
    section.connect_message(move |message, _| {
        messages_clone.borrow_mut().push(message.to_string());
    });

    section.load_folders(&[FolderTreeEntry::Directory {
        path: missing.clone(),
    }]);

    wait_until(Duration::from_secs(5), || {
        messages
            .borrow()
            .iter()
            .any(|message| message.contains("Workspace auto-refresh unavailable"))
    });

    assert!(
        section.imp().refresh_button.is_sensitive(),
        "manual refresh should remain available after watcher startup fails"
    );
    assert!(
        messages
            .borrow()
            .iter()
            .any(|message| message.contains(missing.to_string_lossy().as_ref())),
        "watcher feedback should identify the folder that could not be watched"
    );
    assert!(gtk4::test_accessible_has_state(
        &*section.imp().file_tree_view,
        gtk4::AccessibleState::Invalid
    ));
    assert!(
        !section
            .workspace_section_evidence()
            .refresh_blocks_readiness,
        "a terminal watcher startup failure must settle readiness as unavailable"
    );

    section.load_folders(&[]);
    flush_events();
    assert!(!gtk4::test_accessible_has_state(
        &*section.imp().file_tree_view,
        gtk4::AccessibleState::Invalid
    ));
}

#[test]
fn test_manual_refresh_failure_reports_feedback_and_keeps_existing_tree() {
    ensure_gtk_init();
    let dir = tempfile::tempdir().expect("workspace folder");
    let existing = dir.path().join("visible-before-failure.txt");
    fixture::write_text(&existing, "still visible");

    let section = LushtextWorkspaceSection::new(WorkspaceId::new("manual-refresh-failure"));
    section.load_workspace_folders(&[WorkspaceFolder::with_id(
        WorkspaceFolderId::new("folder"),
        dir.path().to_path_buf(),
    )]);

    let _window = present_section_window(&section);
    section.expand_folders();
    wait_until(Duration::from_secs(5), || {
        tree_contains_path(&section, &existing)
    });
    section.stop_workspace_watch_for_test();

    let messages = Rc::new(RefCell::new(Vec::<String>::new()));
    let messages_clone = Rc::clone(&messages);
    section.connect_message(move |message, _| {
        messages_clone.borrow_mut().push(message.to_string());
    });

    fixture::remove_dir_all(dir.path());
    section.imp().refresh_button.emit_clicked();

    wait_until(Duration::from_secs(5), || {
        messages
            .borrow()
            .iter()
            .any(|message| message.contains("Workspace refresh failed"))
    });

    assert!(
        messages
            .borrow()
            .iter()
            .any(|message| message.contains(dir.path().to_string_lossy().as_ref())),
        "manual refresh failure feedback should identify the folder"
    );
    assert!(
        tree_contains_path(&section, &existing),
        "failed manual refresh should keep the previous visible tree mounted"
    );
    assert!(
        section.imp().refresh_button.is_sensitive(),
        "manual refresh should remain retryable after a scan failure"
    );
    assert!(gtk4::test_accessible_has_state(
        &*section.imp().file_tree_view,
        gtk4::AccessibleState::Invalid
    ));

    fixture::create_dir_all(dir.path());
    section.imp().refresh_button.emit_clicked();
    wait_until(Duration::from_secs(2), || {
        !gtk4::test_accessible_has_state(
            &*section.imp().file_tree_view,
            gtk4::AccessibleState::Invalid,
        )
    });
}

#[test]
fn test_add_folder_button_emits_workspace_callback() {
    ensure_gtk_init();
    let workspace_id = WorkspaceId::new("add-folder-ws");
    let section = LushtextWorkspaceSection::new(workspace_id.clone());
    let received = Rc::new(RefCell::new(None::<WorkspaceId>));

    let received_clone = Rc::clone(&received);
    section.connect_add_folder_requested(move |id| {
        received_clone.replace(Some(id.clone()));
    });
    section.imp().add_folder_button.emit_clicked();

    assert_eq!(received.borrow().as_ref(), Some(&workspace_id));
}

#[test]
fn test_refresh_button_becomes_enabled_after_load_folders() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::default());

    let dir = tempfile::tempdir().expect("expected operation to succeed");
    section.load_folders(&[FolderTreeEntry::Directory {
        path: dir.path().to_path_buf(),
    }]);

    assert!(
        section.imp().refresh_button.is_sensitive(),
        "refresh should become available once the section has folders"
    );
    assert!(
        !section.imp().empty_folder_set_label.is_visible(),
        "loaded folder sets should hide the empty state"
    );
    assert!(
        section.imp().file_tree_slice.is_visible(),
        "loaded folder sets should show the file tree"
    );
}

#[test]
fn test_refresh_button_becomes_enabled_after_add_folder() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::default());

    let dir = tempfile::tempdir().expect("expected operation to succeed");
    section.add_folder(dir.path(), true);

    assert!(section.imp().refresh_button.is_sensitive());
}

#[test]
fn test_has_folders_false_initially() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::default());
    assert!(!section.has_folders());
}

#[test]
fn test_has_folders_true_after_load() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::default());

    let dir = tempfile::tempdir().expect("expected operation to succeed");
    section.load_folders(&[FolderTreeEntry::Directory {
        path: dir.path().to_path_buf(),
    }]);
    assert!(section.has_folders());
}

#[test]
fn test_manual_refresh_keeps_selection_and_expansion() {
    ensure_gtk_init();
    let dir = tempfile::tempdir().expect("expected operation to succeed");
    let nested = dir.path().join("nested");
    fixture::create_dir(&nested);
    let existing = nested.join("alpha.txt");
    fixture::write_text(&existing, "alpha");

    let section = LushtextWorkspaceSection::new(WorkspaceId::new("refresh-ws"));
    section.load_folders(&[FolderTreeEntry::Directory {
        path: dir.path().to_path_buf(),
    }]);
    section.stop_workspace_watch_for_test();

    let _window = present_section_window(&section);
    section.expand_folders();
    wait_until(Duration::from_secs(5), || {
        tree_contains_path(&section, &nested)
    });
    row_for_path(&section, &nested)
        .expect("nested directory should exist")
        .set_expanded(true);
    wait_until(Duration::from_secs(5), || {
        tree_contains_path(&section, &existing)
    });
    select_path(&section, &existing);

    let created = nested.join("beta.txt");
    fixture::write_text(&created, "beta");
    section.imp().refresh_button.emit_clicked();

    wait_until(Duration::from_secs(5), || {
        tree_contains_path(&section, &created)
            && selected_tree_path(&section).as_deref() == Some(existing.as_path())
    });
    assert_eq!(
        selected_tree_path(&section).as_deref(),
        Some(existing.as_path())
    );
    assert!(
        row_for_path(&section, &nested)
            .expect("nested directory should still exist")
            .is_expanded(),
        "expanded directories should stay expanded after refresh"
    );
}

#[test]
fn test_refresh_updates_tree_after_external_rename() {
    ensure_gtk_init();
    let dir = tempfile::tempdir().expect("expected operation to succeed");
    let nested = dir.path().join("nested");
    fixture::create_dir(&nested);
    let original = nested.join("before.txt");
    fixture::write_text(&original, "before");
    let section = LushtextWorkspaceSection::new(WorkspaceId::new("refresh-flow-ws"));
    section.load_folders(&[FolderTreeEntry::Directory {
        path: dir.path().to_path_buf(),
    }]);
    section.stop_workspace_watch_for_test();

    let _window = present_section_window(&section);
    section.expand_folders();
    wait_until(Duration::from_secs(5), || {
        tree_contains_path(&section, &nested)
    });
    row_for_path(&section, &nested)
        .expect("nested directory should exist")
        .set_expanded(true);
    wait_until(Duration::from_secs(5), || {
        tree_contains_path(&section, &original)
    });
    let renamed = nested.join("renamed.txt");
    fixture::rename(&original, &renamed);
    section.imp().refresh_button.emit_clicked();
    wait_until(Duration::from_secs(5), || {
        !tree_contains_path(&section, &original) && tree_contains_path(&section, &renamed)
    });
}

#[test]
fn test_refresh_updates_tree_after_external_delete() {
    ensure_gtk_init();
    let dir = tempfile::tempdir().expect("expected operation to succeed");
    let nested = dir.path().join("nested");
    fixture::create_dir(&nested);
    let deleted = nested.join("delete-me.txt");
    fixture::write_text(&deleted, "delete");
    let section = LushtextWorkspaceSection::new(WorkspaceId::new("refresh-delete-ws"));
    section.load_folders(&[FolderTreeEntry::Directory {
        path: dir.path().to_path_buf(),
    }]);
    section.stop_workspace_watch_for_test();

    let _window = present_section_window(&section);
    section.expand_folders();
    wait_until(Duration::from_secs(5), || {
        tree_contains_path(&section, &nested)
    });
    row_for_path(&section, &nested)
        .expect("nested directory should exist")
        .set_expanded(true);
    wait_until(Duration::from_secs(5), || {
        tree_contains_path(&section, &deleted)
    });

    fixture::remove_file(&deleted);
    section.imp().refresh_button.emit_clicked();
    wait_until(Duration::from_secs(5), || {
        !tree_contains_path(&section, &deleted)
    });
}

#[test]
fn test_live_expansion_state_matches_full_oracle_across_tree_mutations() {
    ensure_gtk_init();
    let dir = tempfile::tempdir().expect("expansion oracle tempdir");
    let alpha = dir.path().join("alpha");
    let alpha_inner = alpha.join("inner");
    let beta = dir.path().join("beta");
    fixture::create_dir_all(&alpha_inner);
    fixture::create_dir(&beta);
    fixture::write_text(&alpha.join("one.txt"), "one");
    fixture::write_text(&alpha_inner.join("deep.txt"), "deep");
    fixture::write_text(&beta.join("two.txt"), "two");

    let section = LushtextWorkspaceSection::new(WorkspaceId::new("ws-expansion-oracle"));
    section.load_folders(&[FolderTreeEntry::Directory {
        path: dir.path().to_path_buf(),
    }]);
    section.stop_workspace_watch_for_test();
    let _window = present_section_window(&section);

    let assert_matches_oracle = |context: &str| {
        let live = section.workspace_section_evidence().expanded_paths;
        let derived = section
            .derived_expanded_paths_for_test()
            .expect("tree model should be present");
        assert_eq!(
            live, derived,
            "live expansion state must match the full derivation oracle after {context}"
        );
    };

    assert_matches_oracle("initial load");

    section.expand_folders();
    wait_until(Duration::from_secs(5), || {
        tree_contains_path(&section, &alpha) && tree_contains_path(&section, &beta)
    });
    assert_matches_oracle("top-level expansion");

    row_for_path(&section, &alpha)
        .expect("alpha row")
        .set_expanded(true);
    wait_until(Duration::from_secs(5), || {
        tree_contains_path(&section, &alpha_inner)
    });
    row_for_path(&section, &alpha_inner)
        .expect("alpha inner row")
        .set_expanded(true);
    wait_until(Duration::from_secs(5), || {
        tree_contains_path(&section, &alpha_inner.join("deep.txt"))
    });
    assert_matches_oracle("nested expansion");

    // Targeted auto refresh that splices a created file into an expanded dir.
    let created = alpha_inner.join("fresh.txt");
    fixture::write_text(&created, "fresh");
    section.queue_auto_refresh_for_test(vec![created.clone()]);
    wait_until(Duration::from_secs(10), || {
        tree_contains_path(&section, &created)
    });
    assert_matches_oracle("targeted refresh splice");

    // Accepted reconciliation that removes an expanded directory.
    fixture::remove_dir_all(&alpha_inner);
    section.queue_auto_refresh_for_test(vec![alpha.clone()]);
    wait_until(Duration::from_secs(10), || {
        !tree_contains_path(&section, &alpha_inner)
    });
    assert_matches_oracle("expanded directory removal");
    assert!(
        !section
            .workspace_section_evidence()
            .expanded_paths
            .contains(&alpha_inner),
        "a later refresh must not resurrect a removed expanded path"
    );

    // Ancestor collapse retires descendant restoration intent.
    row_for_path(&section, &alpha)
        .expect("alpha row after removal")
        .set_expanded(false);
    flush_events();
    assert_matches_oracle("ancestor collapse");

    // Broad manual reload still resynchronizes through the full derivation.
    // The old model already shows `beta`, so wait for the refresh itself: the
    // click queues a pending full reload synchronously, and readiness stays
    // blocked through its debounce, its emptiness probes, and every child scan
    // and reconciliation it dispatches.
    section.imp().refresh_button.emit_clicked();
    assert!(
        section
            .workspace_section_evidence()
            .refresh_blocks_readiness,
        "the manual refresh must be pending as soon as the button is clicked"
    );
    wait_until(Duration::from_secs(10), || {
        !section
            .workspace_section_evidence()
            .refresh_blocks_readiness
    });
    flush_events();
    assert!(tree_contains_path(&section, &beta));
    assert_matches_oracle("manual full refresh");

    // A generated toggle sequence (deterministic LCG) must keep the live set
    // equal to the oracle after every transition.
    let toggle_targets = [dir.path().to_path_buf(), alpha, beta];
    let mut lcg_state: u64 = 0x2545_F491_4F6C_DD1D;
    for step in 0..32 {
        lcg_state = lcg_state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        let target = &toggle_targets[(lcg_state >> 33) as usize % toggle_targets.len()];
        let expand = lcg_state & 1 == 0;
        if let Some(row) = row_for_path(&section, target) {
            row.set_expanded(expand);
            flush_events();
        }
        let live = section.workspace_section_evidence().expanded_paths;
        let derived = section
            .derived_expanded_paths_for_test()
            .expect("tree model should be present");
        assert_eq!(
            live, derived,
            "live expansion state diverged from the oracle at generated step {step}"
        );
    }
}

#[test]
fn test_folder_empty_probe_landing_after_expansion_keeps_folder_expanded() {
    ensure_gtk_init();
    let dir = tempfile::tempdir().expect("empty-probe race tempdir");
    let alpha = dir.path().join("alpha");
    fixture::create_dir(&alpha);
    fixture::write_text(&alpha.join("one.txt"), "one");

    let section = LushtextWorkspaceSection::new(WorkspaceId::new("ws-empty-probe-race"));
    section.load_folders(&[FolderTreeEntry::Directory {
        path: dir.path().to_path_buf(),
    }]);
    section.stop_workspace_watch_for_test();
    let _window = present_section_window(&section);
    wait_until(Duration::from_secs(10), || {
        !section
            .workspace_section_evidence()
            .refresh_blocks_readiness
    });
    let rejections_before = section
        .workspace_section_evidence()
        .scan_pressure
        .empty_probe_stale_rejections;

    // A manual refresh probes the still-collapsed workspace folder for
    // emptiness. Hold that probe in its worker, then expand the folder before
    // it lands: the expansion's own child scan runs undelayed and settles
    // first, so nothing but the probe completion touches the row afterwards.
    section.set_child_scan_delay_for_test(Duration::from_millis(400));
    section.imp().refresh_button.emit_clicked();
    wait_until(Duration::from_secs(10), || {
        section
            .workspace_section_evidence()
            .scan_pressure
            .active_empty_probes
            == 1
    });
    section.set_child_scan_delay_for_test(Duration::ZERO);
    row_for_path(&section, dir.path())
        .expect("workspace folder row")
        .set_expanded(true);
    wait_until(Duration::from_secs(10), || {
        !section
            .workspace_section_evidence()
            .refresh_blocks_readiness
    });
    flush_events();

    let evidence = section.workspace_section_evidence();
    assert!(
        row_for_path(&section, dir.path()).is_some_and(|row| row.is_expanded()),
        "an emptiness probe that lands after the user expanded the folder must not collapse it"
    );
    assert!(
        tree_contains_path(&section, &alpha),
        "the expanded folder's children must stay visible"
    );
    assert_eq!(
        evidence.expanded_paths,
        section
            .derived_expanded_paths_for_test()
            .expect("tree model should be present"),
        "settled expansion intent must match the model"
    );
    assert_eq!(
        evidence.scan_pressure.empty_probe_stale_rejections,
        rejections_before + 1,
        "the superseded probe must reach a stale terminal instead of publishing"
    );
}

#[test]
fn test_targeted_refresh_skips_full_expansion_capture_in_large_tree() {
    ensure_gtk_init();
    let dir = tempfile::tempdir().expect("expansion cost tempdir");
    let bulk = dir.path().join("bulk");
    let mut bulk_dirs = Vec::new();
    for index in 0..24 {
        let sub = bulk.join(format!("dir-{index:02}"));
        fixture::create_dir_all(&sub);
        fixture::write_text(&sub.join("file.txt"), "row");
        bulk_dirs.push(sub);
    }
    let target = dir.path().join("target");
    fixture::create_dir_all(&target);
    let seed = target.join("seed.txt");
    fixture::write_text(&seed, "seed");

    let section = LushtextWorkspaceSection::new(WorkspaceId::new("ws-expansion-cost"));
    section.load_folders(&[FolderTreeEntry::Directory {
        path: dir.path().to_path_buf(),
    }]);
    section.stop_workspace_watch_for_test();
    let _window = present_section_window(&section);

    section.expand_folders();
    wait_until(Duration::from_secs(5), || {
        tree_contains_path(&section, &bulk) && tree_contains_path(&section, &target)
    });
    row_for_path(&section, &bulk)
        .expect("bulk row")
        .set_expanded(true);
    wait_until(Duration::from_secs(10), || {
        bulk_dirs
            .iter()
            .all(|sub| tree_contains_path(&section, sub))
    });
    for sub in &bulk_dirs {
        row_for_path(&section, sub)
            .expect("bulk child row")
            .set_expanded(true);
    }
    row_for_path(&section, &target)
        .expect("target row")
        .set_expanded(true);
    wait_until(Duration::from_secs(10), || {
        tree_contains_path(&section, &seed)
            && bulk_dirs
                .iter()
                .all(|sub| tree_contains_path(&section, &sub.join("file.txt")))
    });
    select_path(&section, &seed);

    let materialized_rows = section
        .imp()
        .tree_state
        .borrow()
        .tree_model
        .as_ref()
        .map_or(0, gtk4::TreeListModel::n_items);
    assert!(
        materialized_rows > 50,
        "the unrelated materialized tree must dominate the affected directory, got {materialized_rows}"
    );
    let before = section.workspace_section_evidence();
    let (scans_before, rows_before) = (
        before.expansion_capture_scans,
        before.expansion_capture_rows,
    );

    // One-directory targeted refresh among many unrelated materialized rows.
    let created = target.join("created.txt");
    fixture::write_text(&created, "created");
    section.queue_auto_refresh_for_test(vec![created.clone()]);
    wait_until(Duration::from_secs(10), || {
        tree_contains_path(&section, &created)
    });

    let after = section.workspace_section_evidence();
    let (scans_after, rows_after) = (after.expansion_capture_scans, after.expansion_capture_rows);
    assert_eq!(
        scans_after, scans_before,
        "a targeted in-place refresh must not run a full expansion derivation"
    );
    assert_eq!(
        rows_after, rows_before,
        "expansion capture must not visit unrelated flattened rows"
    );

    // Reconciliation work stays bounded by the affected directory.
    let reconcile = section.workspace_section_evidence();
    let (max_batch_rows, live_sources) = (
        reconcile.reconcile_max_batch_rows,
        reconcile.child_reconcile_sources,
    );
    assert!(
        max_batch_rows <= 4,
        "the accepted splice must stay proportional to the affected directory, got {max_batch_rows}"
    );
    assert_eq!(live_sources, 0);

    // Unchanged expansion, selection, and readiness behavior is preserved.
    assert!(
        bulk_dirs
            .iter()
            .all(|sub| { row_for_path(&section, sub).is_some_and(|row| row.is_expanded()) }),
        "unrelated expanded directories must stay expanded"
    );
    assert_eq!(
        selected_tree_path(&section).as_deref(),
        Some(seed.as_path())
    );
    wait_until(Duration::from_secs(5), || {
        !section
            .workspace_section_evidence()
            .refresh_blocks_readiness
    });
    let live = section.workspace_section_evidence().expanded_paths;
    let derived = section
        .derived_expanded_paths_for_test()
        .expect("tree model should be present");
    assert_eq!(live, derived);
    eprintln!(
        "workspace-expansion-capture-evidence materialized_rows={materialized_rows} capture_scans_before={scans_before} capture_scans_after={scans_after} capture_rows_after={rows_after} max_batch_rows={max_batch_rows}"
    );
}

#[test]
fn test_workspace_section_toggle_folders() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::default());

    let dir = tempfile::tempdir().expect("expected operation to succeed");
    // Must have at least one visible entry to not be detected as empty
    fixture::write_text(&dir.path().join("file.txt"), "content");

    section.load_folders(&[FolderTreeEntry::Directory {
        path: dir.path().to_path_buf(),
    }]);

    let tree_model = section.imp().tree_state.borrow().tree_model.clone();
    let tree_model = tree_model.as_ref().expect("expected operation to succeed");

    let row = tree_model
        .item(0)
        .and_downcast::<gtk4::TreeListRow>()
        .expect("expected operation to succeed");

    // Initial state is collapsed (new default behavior)
    assert!(!row.is_expanded());

    // Toggle should expand
    section.toggle_folders();
    assert!(row.is_expanded());

    // Toggle should collapse
    section.toggle_folders();
    assert!(!row.is_expanded());
}

#[test]
fn test_manual_refresh_keeps_collapsed_top_level_folder_collapsed() {
    ensure_gtk_init();
    let section = LushtextWorkspaceSection::new(WorkspaceId::default());

    let dir = tempfile::tempdir().expect("expected operation to succeed");
    fixture::write_text(&dir.path().join("file.txt"), "content");

    section.load_folders(&[FolderTreeEntry::Directory {
        path: dir.path().to_path_buf(),
    }]);

    let _window = present_section_window(&section);
    {
        let tree_model = section.imp().tree_state.borrow().tree_model.clone();
        let tree_model = tree_model.as_ref().expect("expected operation to succeed");
        let row = tree_model
            .item(0)
            .and_downcast::<gtk4::TreeListRow>()
            .expect("expected operation to succeed");

        row.set_expanded(true);
        row.set_expanded(false);
        assert!(
            !row.is_expanded(),
            "folder should start collapsed before refresh"
        );
    }

    section.imp().refresh_button.emit_clicked();
    wait_until(Duration::from_secs(2), || {
        section
            .imp()
            .tree_state
            .borrow()
            .tree_model
            .as_ref()
            .and_then(|tree_model| tree_model.item(0))
            .and_downcast::<gtk4::TreeListRow>()
            .is_some_and(|row| !row.is_expanded())
    });

    let tree_model = section.imp().tree_state.borrow().tree_model.clone();
    let tree_model = tree_model.as_ref().expect("expected operation to succeed");
    let row = tree_model
        .item(0)
        .and_downcast::<gtk4::TreeListRow>()
        .expect("expected operation to succeed");
    assert!(
        !row.is_expanded(),
        "manual refresh should not re-expand a folder the user collapsed"
    );
}

#[test]
fn test_manual_refresh_keeps_top_level_models_mounted() {
    ensure_gtk_init();
    let dir = tempfile::tempdir().expect("expected operation to succeed");
    let nested = dir.path().join("nested");
    fixture::create_dir(&nested);
    let existing = nested.join("alpha.txt");
    fixture::write_text(&existing, "alpha");

    let section = LushtextWorkspaceSection::new(WorkspaceId::new("manual-model-stability"));
    section.load_folders(&[FolderTreeEntry::Directory {
        path: dir.path().to_path_buf(),
    }]);
    section.stop_workspace_watch_for_test();

    let _window = present_section_window(&section);
    section.expand_folders();
    wait_until(Duration::from_secs(5), || {
        tree_contains_path(&section, &nested)
    });
    row_for_path(&section, &nested)
        .expect("nested directory should exist")
        .set_expanded(true);
    wait_until(Duration::from_secs(5), || {
        tree_contains_path(&section, &existing)
    });
    let top_level_store_ptr = section
        .imp()
        .tree_state
        .borrow()
        .top_level_store
        .as_ref()
        .expect("top-level store should exist")
        .as_ptr();
    let tree_model_ptr = section
        .imp()
        .tree_state
        .borrow()
        .tree_model
        .as_ref()
        .expect("tree model should exist")
        .as_ptr();

    let created = nested.join("beta.txt");
    fixture::write_text(&created, "beta");
    section.imp().refresh_button.emit_clicked();

    wait_until(Duration::from_secs(5), || {
        tree_contains_path(&section, &created)
    });

    assert_eq!(
        section
            .imp()
            .tree_state
            .borrow()
            .top_level_store
            .as_ref()
            .expect("top-level store should still exist")
            .as_ptr(),
        top_level_store_ptr,
        "manual refresh should keep the existing top-level store mounted",
    );
    assert_eq!(
        section
            .imp()
            .tree_state
            .borrow()
            .tree_model
            .as_ref()
            .expect("tree model should still exist")
            .as_ptr(),
        tree_model_ptr,
        "manual refresh should keep the existing tree model mounted",
    );
}

#[test]
fn test_large_reconciliation_is_batched_supersedable_and_preserves_state() {
    ensure_gtk_init();
    let dir = tempfile::tempdir().expect("large reconciliation tempdir");
    let nested = dir.path().join("nested");
    fixture::create_dir(&nested);
    for index in 0..500 {
        fixture::write_text(&nested.join(format!("row-{index:05}.txt")), "");
    }
    let selected = nested.join("row-00450.txt");
    let removed = nested.join("row-00100.txt");
    let middle = nested.join("mid-00100.txt");
    let latest = nested.join("aaa-latest.txt");

    let section = LushtextWorkspaceSection::new(WorkspaceId::new("large-reconciliation"));
    section.load_folders(&[FolderTreeEntry::Directory {
        path: dir.path().to_path_buf(),
    }]);
    let window = present_section_window(&section);
    // Without an outer scroller the slice bin allocates the list only the
    // window height, which already bounds this lifecycle fixture's rendering.
    section.expand_folders();
    wait_until(Duration::from_secs(10), || {
        tree_contains_path(&section, &nested)
    });
    row_for_path(&section, &nested)
        .expect("nested directory row")
        .set_expanded(true);
    wait_until(Duration::from_secs(30), || {
        tree_contains_path(&section, &nested.join("row-00499.txt"))
            && !section
                .workspace_section_evidence()
                .refresh_blocks_readiness
    });
    // Model completeness above is not rendering: the list stays virtualized,
    // realizing only the rows the window can show rather than all 500.
    let realized_rows = realized_list_rows(&section.imp().file_tree_view).len();
    assert!(
        (1..200).contains(&realized_rows),
        "a 500-row directory must realize only visible rows, got {realized_rows}"
    );
    section.stop_workspace_watch_for_test();
    // Hold the first reconciliation between two of its batches until the
    // latest refresh supersedes it: a batch delay far beyond any wait keeps it
    // in flight however slowly this host dispatches. With a 20 ms gap the wait
    // below had to sample the in-flight state between two batches, and
    // `wait_until` drains the main loop to exhaustion: on a loaded host each
    // dispatch outlasts the gap, one drain applies every batch, and the state
    // is never seen (a suite-level FLAKY, `quiet-headless-session-services`
    // 6.2, reproduced with a drain that adds 25 ms per dispatch).
    section.set_reconciliation_batch_delay_for_test(Duration::from_secs(3600));
    select_path(&section, &selected);
    let reconcile_before = section.workspace_section_evidence();
    let (terminal_before, superseded_before) = (
        reconcile_before.reconcile_terminal_count,
        reconcile_before.reconcile_superseded_count,
    );

    for index in 100..400 {
        fixture::remove_file(&nested.join(format!("row-{index:05}.txt")));
        fixture::write_text(&nested.join(format!("mid-{index:05}.txt")), "");
    }
    section.imp().refresh_button.emit_clicked();
    wait_until(Duration::from_secs(30), || {
        let reconcile = section.workspace_section_evidence();
        let (batches, max_batch, sources) = (
            reconcile.reconcile_batch_count,
            reconcile.reconcile_max_batch_rows,
            reconcile.child_reconcile_sources,
        );
        batches > 0
            && max_batch <= 256
            && sources > 0
            && section
                .workspace_section_evidence()
                .refresh_blocks_readiness
    });

    // The latest plan applies its own batches at a 20 ms cadence.
    section.set_reconciliation_batch_delay_for_test(Duration::from_millis(20));
    fixture::write_text(&latest, "latest");
    section.imp().refresh_button.emit_clicked();
    section.apply_queued_refresh_for_test();

    let main_loop_progressed = Rc::new(Cell::new(false));
    let main_loop_progressed_clone = Rc::clone(&main_loop_progressed);
    glib::timeout_add_local_once(Duration::from_millis(1), move || {
        main_loop_progressed_clone.set(true);
    });
    wait_until(Duration::from_secs(5), || main_loop_progressed.get());

    let deadline = Instant::now() + Duration::from_secs(30);
    while Instant::now() < deadline
        && !(tree_contains_path(&section, &latest)
            && tree_contains_path(&section, &middle)
            && !tree_contains_path(&section, &removed))
    {
        flush_after_delay(Duration::from_millis(10));
    }
    assert!(
        tree_contains_path(&section, &latest)
            && tree_contains_path(&section, &middle)
            && !tree_contains_path(&section, &removed),
        "latest={}, middle={}, removed={}, metrics={:?}, readiness={}",
        tree_contains_path(&section, &latest),
        tree_contains_path(&section, &middle),
        tree_contains_path(&section, &removed),
        // All five reconciliation metrics, as the pre-migration
        // `reconciliation_metrics_for_test()` 5-tuple reported. Reading one field of the
        // surface and still labelling it `metrics` would leave a diagnostic that names
        // more than it shows — the failure this message exists to explain is about
        // batching and supersession, not about the batch count alone.
        {
            let metrics = section.workspace_section_evidence();
            (
                metrics.reconcile_batch_count,
                metrics.reconcile_max_batch_rows,
                metrics.reconcile_terminal_count,
                metrics.reconcile_superseded_count,
                metrics.child_reconcile_sources,
            )
        },
        section
            .workspace_section_evidence()
            .refresh_blocks_readiness,
    );
    wait_until(Duration::from_secs(30), || {
        !section
            .workspace_section_evidence()
            .refresh_blocks_readiness
    });
    assert_eq!(
        selected_tree_path(&section).as_deref(),
        Some(selected.as_path())
    );

    let reconcile_after = section.workspace_section_evidence();
    let (max_batch, terminal_after, superseded_after, sources) = (
        reconcile_after.reconcile_max_batch_rows,
        reconcile_after.reconcile_terminal_count,
        reconcile_after.reconcile_superseded_count,
        reconcile_after.child_reconcile_sources,
    );
    // The path caches follow each applied batch (`bound-lists-by-budget-not-count`
    // D6): no batch falls back to a whole-directory rebuild, and one batch's
    // cache work is bounded by its rows plus the siblings after it.
    let cache = section.workspace_section_evidence();
    let (full_rebuilds, cache_operations) = (
        cache.cache_full_rebuilds,
        cache.cache_batch_operations_high_water,
    );
    assert!(
        max_batch <= 256,
        "GTK changed-row batches must remain bounded"
    );
    assert_eq!(
        sources, 0,
        "terminal refresh must release every GLib source"
    );
    assert_eq!(full_rebuilds, 0, "no batch rebuilt the directory's caches");
    assert!(
        cache_operations > 0 && cache_operations <= 2 * (256 + 501),
        "one batch's cache work stays within its rows and the siblings after it: {cache_operations}"
    );
    eprintln!(
        "workspace-cache-runtime-evidence batch_operations_high_water={cache_operations} full_rebuilds={full_rebuilds}"
    );
    assert!(
        terminal_after > terminal_before,
        "the accepted latest plan must publish a terminal"
    );
    assert_eq!(
        superseded_after,
        superseded_before + 1,
        "exactly the in-progress child plan should be superseded"
    );
    assert!(
        row_for_path(&section, &nested)
            .expect("nested directory should survive reconciliation")
            .is_expanded()
    );

    for index in 100..400 {
        fixture::remove_file(&nested.join(format!("mid-{index:05}.txt")));
    }
    // The wait below samples a *transient*: an in-flight child-reconcile source,
    // which exists only between batches. `wait_until` polls every
    // `DEFAULT_POLL_INTERVAL` (20 ms) and then drains every ready source to
    // exhaustion, so a batch delay of 20 ms is exactly the poll interval and the
    // transient becomes unobservable whenever applying a batch makes one drain
    // span the next timer: the drain consumes the final batch, the source is
    // released, and no later poll can ever see a non-zero count. Widening the
    // delay past one poll-plus-drain decouples the two and makes the in-flight
    // window deterministic, without weakening what the drop assertion below
    // proves — that disposal releases a genuinely live source's weak owner.
    section.set_reconciliation_batch_delay_for_test(Duration::from_millis(200));
    section.imp().refresh_button.emit_clicked();
    wait_until(Duration::from_secs(30), || {
        section.workspace_section_evidence().child_reconcile_sources > 0
    });
    let section_weak = section.downgrade();
    window.set_child(gtk4::Widget::NONE);
    window.close();
    drop(window);
    drop(section);
    flush_after_delay(Duration::from_millis(20));
    assert!(
        section_weak.upgrade().is_none(),
        "disposing the section must release the active batch source's weak owner"
    );
}

#[test]
fn test_file_peek_space_opens_for_selected_file_and_keeps_sidebar_focus() {
    let fixture = make_peek_fixture();
    let window = present_section_window(&fixture.section);

    select_path(&fixture.section, &fixture.text_a);
    tree_view(&fixture.section).grab_focus();
    flush_events();

    emit_key_pressed_on_focus(&window, gtk4::gdk::Key::space);
    wait_until(Duration::from_secs(2), || {
        fixture.section.peek_visible()
            && fixture.section.peeked_path().as_deref() == Some(fixture.text_a.as_path())
            && peek_body_text(&fixture.section).contains("alpha")
    });

    assert_tree_focus(&window, &fixture.section);
    assert!(crate::common::assert_monospace_widgets_registered("file peek") >= 2);
}

#[test]
fn test_file_peek_selection_change_refreshes_preview_in_place() {
    let fixture = make_peek_fixture();
    let window = present_section_window(&fixture.section);

    select_path(&fixture.section, &fixture.text_a);
    tree_view(&fixture.section).grab_focus();
    emit_key_pressed_on_focus(&window, gtk4::gdk::Key::space);
    wait_until(Duration::from_secs(2), || fixture.section.peek_visible());

    select_path(&fixture.section, &fixture.text_b);
    wait_until(Duration::from_secs(2), || {
        fixture.section.peeked_path().as_deref() == Some(fixture.text_b.as_path())
            && peek_body_text(&fixture.section).contains("beta")
    });

    assert_tree_focus(&window, &fixture.section);
}

#[test]
fn test_file_peek_escape_dismisses_and_restores_sidebar_focus() {
    let fixture = make_peek_fixture();
    let window = present_section_window(&fixture.section);

    select_path(&fixture.section, &fixture.text_a);
    tree_view(&fixture.section).grab_focus();
    emit_key_pressed_on_focus(&window, gtk4::gdk::Key::space);
    wait_until(Duration::from_secs(2), || fixture.section.peek_visible());

    emit_key_pressed_on_focus(&window, gtk4::gdk::Key::Escape);
    wait_until(Duration::from_secs(2), || !fixture.section.peek_visible());

    assert_tree_focus(&window, &fixture.section);
}

#[test]
fn test_file_peek_repeated_space_dismisses_current_preview() {
    let fixture = make_peek_fixture();
    let window = present_section_window(&fixture.section);

    select_path(&fixture.section, &fixture.text_a);
    tree_view(&fixture.section).grab_focus();
    emit_key_pressed_on_focus(&window, gtk4::gdk::Key::space);
    wait_until(Duration::from_secs(2), || fixture.section.peek_visible());

    emit_key_pressed_on_focus(&window, gtk4::gdk::Key::space);
    wait_until(Duration::from_secs(2), || !fixture.section.peek_visible());

    assert_tree_focus(&window, &fixture.section);
}

#[test]
fn test_file_peek_click_away_close_restores_sidebar_focus() {
    let fixture = make_peek_fixture();
    let window = present_section_window(&fixture.section);

    select_path(&fixture.section, &fixture.text_a);
    tree_view(&fixture.section).grab_focus();
    emit_key_pressed_on_focus(&window, gtk4::gdk::Key::space);
    wait_until(Duration::from_secs(2), || fixture.section.peek_visible());

    fixture
        .section
        .imp()
        .peek_widgets
        .popover()
        .expect("peek popover should exist")
        .popdown();
    wait_until(Duration::from_secs(2), || !fixture.section.peek_visible());

    assert_tree_focus(&window, &fixture.section);
}

#[test]
fn test_file_peek_enter_promotes_selected_file() {
    let fixture = make_peek_fixture();
    let window = present_section_window(&fixture.section);

    let promoted_path = Rc::new(RefCell::new(None::<PathBuf>));
    let promoted_path_clone = promoted_path.clone();
    fixture.section.connect_peek_promoted(move |path| {
        promoted_path_clone.replace(Some(path.to_path_buf()));
    });

    select_path(&fixture.section, &fixture.text_a);
    tree_view(&fixture.section).grab_focus();
    emit_key_pressed_on_focus(&window, gtk4::gdk::Key::space);
    wait_until(Duration::from_secs(2), || {
        fixture.section.peek_visible()
            && fixture
                .section
                .imp()
                .peek_widgets
                .open_button()
                .as_ref()
                .is_some_and(gtk4::Button::is_sensitive)
    });

    emit_key_pressed_on_focus(&window, gtk4::gdk::Key::Return);
    wait_until(Duration::from_secs(2), || !fixture.section.peek_visible());

    assert_eq!(promoted_path.take(), Some(fixture.text_a));
}

#[test]
fn test_file_peek_open_button_promotes_selected_file() {
    let fixture = make_peek_fixture();
    let window = present_section_window(&fixture.section);

    let promoted_path = Rc::new(RefCell::new(None::<PathBuf>));
    let promoted_path_clone = promoted_path.clone();
    fixture.section.connect_peek_promoted(move |path| {
        promoted_path_clone.replace(Some(path.to_path_buf()));
    });

    select_path(&fixture.section, &fixture.text_b);
    tree_view(&fixture.section).grab_focus();
    emit_key_pressed_on_focus(&window, gtk4::gdk::Key::space);
    wait_until(Duration::from_secs(2), || {
        fixture.section.peek_visible()
            && fixture
                .section
                .imp()
                .peek_widgets
                .open_button()
                .as_ref()
                .is_some_and(gtk4::Button::is_sensitive)
    });

    AccessibleAudit::new()
        .properties(&[
            gtk4::AccessibleProperty::Label,
            gtk4::AccessibleProperty::Description,
        ])
        .assert_on(
            &fixture
                .section
                .imp()
                .peek_widgets
                .popover()
                .expect("peek popover should exist"),
        );
    AccessibleAudit::new()
        .properties(&[
            gtk4::AccessibleProperty::Label,
            gtk4::AccessibleProperty::Description,
        ])
        .assert_on(
            &fixture
                .section
                .imp()
                .peek_widgets
                .body_stack()
                .expect("peek body stack should exist"),
        );
    AccessibleAudit::new()
        .properties(&[
            gtk4::AccessibleProperty::Label,
            gtk4::AccessibleProperty::Description,
            gtk4::AccessibleProperty::ReadOnly,
            gtk4::AccessibleProperty::MultiLine,
        ])
        .assert_on(
            &fixture
                .section
                .imp()
                .peek_widgets
                .text_view()
                .expect("peek text view should exist"),
        );
    AccessibleAudit::new()
        .properties(&[
            gtk4::AccessibleProperty::Label,
            gtk4::AccessibleProperty::Description,
            gtk4::AccessibleProperty::ValueText,
        ])
        .assert_on(
            &fixture
                .section
                .imp()
                .peek_widgets
                .open_button()
                .expect("peek open button should exist"),
        );

    fixture
        .section
        .imp()
        .peek_widgets
        .open_button()
        .expect("peek open button should exist")
        .emit_clicked();
    wait_until(Duration::from_secs(2), || !fixture.section.peek_visible());

    assert_eq!(promoted_path.take(), Some(fixture.text_b));
}

#[test]
fn test_file_peek_binary_fallback_disables_open() {
    let fixture = make_peek_fixture();
    let window = present_section_window(&fixture.section);

    select_path(&fixture.section, &fixture.binary);
    tree_view(&fixture.section).grab_focus();
    emit_key_pressed_on_focus(&window, gtk4::gdk::Key::space);
    wait_until(Duration::from_secs(2), || {
        fixture.section.peek_visible()
            && fixture.section.peeked_path().as_deref() == Some(fixture.binary.as_path())
            && !peek_fallback_text(&fixture.section).0.is_empty()
    });

    let (title, body) = peek_fallback_text(&fixture.section);
    assert!(title.contains("Inline preview unavailable"));
    assert!(body.contains("UTF-8 text"));
    assert!(
        !fixture
            .section
            .imp()
            .peek_widgets
            .open_button()
            .expect("peek open button should exist")
            .is_sensitive()
    );
    AccessibleAudit::new()
        .properties(&[
            gtk4::AccessibleProperty::Label,
            gtk4::AccessibleProperty::Description,
            gtk4::AccessibleProperty::ValueText,
        ])
        .states(&[gtk4::AccessibleState::Disabled])
        .assert_on(
            &fixture
                .section
                .imp()
                .peek_widgets
                .open_button()
                .expect("peek open button should exist"),
        );
}

#[test]
fn test_file_peek_selecting_directory_dismisses_preview() {
    let fixture = make_peek_fixture();
    let window = present_section_window(&fixture.section);

    select_path(&fixture.section, &fixture.text_a);
    tree_view(&fixture.section).grab_focus();
    emit_key_pressed_on_focus(&window, gtk4::gdk::Key::space);
    wait_until(Duration::from_secs(2), || fixture.section.peek_visible());

    select_path(&fixture.section, &fixture.directory);
    wait_until(Duration::from_secs(2), || !fixture.section.peek_visible());

    assert_eq!(
        selected_tree_path(&fixture.section).as_deref(),
        Some(fixture.directory.as_path())
    );
    assert_tree_focus(&window, &fixture.section);
}

#[test]
fn test_scrolling_and_collapsing_300_directories_starts_no_bind_time_child_scans() {
    ensure_gtk_init();
    lushtext_ui::ui::settings_writes::set_uint(
        lushtext_ui::config::keys::WORKSPACE_EMPTY_FOLDER_LOOKAHEAD_CAP,
        100,
    );

    let iso = crate::common::isolated_data_dir();
    let dir = tempfile::tempdir().expect("300-dir tempdir");
    let root = dir.path().join("workspace-folder");
    fixture::create_dir_all(&root);
    let mut subdirs = Vec::with_capacity(300);
    for index in 0..300 {
        let sub = root.join(format!("dir-{index:03}"));
        fixture::create_dir(&sub);
        fixture::write_text(&sub.join("file.txt"), "x\n");
        subdirs.push(sub);
    }

    let window = crate::common::test_window();
    window.set_default_size(1200, 480);
    let sidebar = window.imp().sidebar.clone();
    present_window(&window);
    crate::common::wait_for_startup_data_flow(&window);

    let mut workspaces = lushtext_model::workspace::WorkspacesFile::default();
    workspaces
        .workspaces
        .push(lushtext_model::workspace::WorkspaceConfig::with_one_folder(
            WorkspaceId::new("ws-300-dirs"),
            "300-dirs",
            root.clone(),
        ));
    lushtext_services::workspace::workspace_manager::save(iso.path(), &workspaces)
        .expect("save workspaces.json");
    sidebar.load_workspaces();
    wait_until(Duration::from_secs(10), || {
        let sections = sidebar.imp().sections.borrow();
        sections.len() == 1
            && sections[0].workspace_id() == WorkspaceId::new("ws-300-dirs")
            && sections[0].is_mapped()
    });
    let section = sidebar.imp().sections.borrow()[0].clone();
    wait_until(Duration::from_secs(10), || {
        !sidebar.workspace_tree_evidence().refresh_blocks_readiness
    });

    // Helper: pump main-loop sources for `duration`, tracking whether file_tree_view ever reports Busy
    // and recording the slowest single main-context iteration in microseconds.
    let pump_observing_busy = |view: &gtk4::ListView, duration: Duration| -> (bool, u128) {
        let deadline = Instant::now() + duration;
        let ctx = glib::MainContext::default();
        let mut busy = gtk4::test_accessible_has_state(view, gtk4::AccessibleState::Busy);
        let mut max_iter_us = 0u128;
        while Instant::now() < deadline {
            while ctx.pending() {
                let start = Instant::now();
                ctx.iteration(false);
                max_iter_us = max_iter_us.max(start.elapsed().as_micros());
                busy |= gtk4::test_accessible_has_state(view, gtk4::AccessibleState::Busy);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        while ctx.pending() {
            let start = Instant::now();
            ctx.iteration(false);
            max_iter_us = max_iter_us.max(start.elapsed().as_micros());
            busy |= gtk4::test_accessible_has_state(view, gtk4::AccessibleState::Busy);
        }
        (busy, max_iter_us)
    };

    // Expand the workspace folder and wait for its 300 subdirectories to bind
    // and lay out inside the outer scroller.
    let bind_start = Instant::now();
    section.expand_folders();
    let adjustment = sidebar.imp().outer_scrolled_window.vadjustment();
    wait_until(Duration::from_secs(10), || {
        tree_contains_path(&section, &subdirs[299])
            && !sidebar.workspace_tree_evidence().refresh_blocks_readiness
            && adjustment.upper() > adjustment.page_size()
    });
    let (busy_bind, max_bind_iter_us) =
        pump_observing_busy(&section.imp().file_tree_view, Duration::from_millis(200));
    let bind_elapsed_us = bind_start.elapsed().as_micros();

    // Read each subdirectory row's actual lookahead hint instead of assuming positions.
    let mut hinted_nonempty_paths = Vec::new();
    let mut unhinted_paths = Vec::new();
    {
        let tree_model = section
            .imp()
            .tree_state
            .borrow()
            .tree_model
            .as_ref()
            .cloned()
            .expect("tree model");
        for i in 0..tree_model.n_items() {
            if let Some(row) = tree_model.item(i).and_downcast::<gtk4::TreeListRow>()
                && let Some(item) = row.item().and_downcast::<FileTreeItem>()
                && item.is_dir()
                && let Some(path) = item.path()
                && path != root
            {
                match item.emptiness() {
                    lushtext_services::workspace::file_tree::DirectoryEmptiness::NonEmpty => {
                        hinted_nonempty_paths.push(path);
                    }
                    lushtext_services::workspace::file_tree::DirectoryEmptiness::Unchecked => {
                        unhinted_paths.push(path);
                    }
                    lushtext_services::workspace::file_tree::DirectoryEmptiness::Empty => panic!(
                        "synthetic non-empty subdir marked empty: {}",
                        path.display()
                    ),
                }
            }
        }
    }
    assert_eq!(
        hinted_nonempty_paths.len(),
        100,
        "lookahead cap 100 should hint exactly 100 subdirectories Some(false)"
    );
    assert_eq!(
        unhinted_paths.len(),
        200,
        "remaining 200 subdirectories should have None hint"
    );

    let step1 = section.workspace_section_evidence();
    eprintln!(
        "d4-step1-bind elapsed_us={bind_elapsed_us} max_iter_us={max_bind_iter_us} busy={busy_bind} creations={} probes_discarded={} materializations={} pending_mat={} scan_submissions={} registered_stores={} dir_stores_len={} live_dir_stores={} process_hw={}",
        step1.scan_pressure.child_model_creations,
        step1.scan_pressure.child_model_probes_discarded,
        step1.scan_pressure.child_materializations,
        step1.scan_pressure.pending_materializations,
        step1.scan_pressure.scan_submissions,
        step1.scan_pressure.registered_child_stores,
        step1.dir_store_liveness.len(),
        step1
            .dir_store_liveness
            .values()
            .filter(|live| **live)
            .count(),
        step1.scan_pressure.process_scan_task_high_water,
    );

    // Step 2: scroll to the end through the outer scroller, observing Busy and dispatches.
    let upper = adjustment.upper();
    let page = adjustment.page_size();
    assert!(
        upper > page,
        "300-row tree must overflow outer scroller (upper={upper}, page={page})"
    );
    let mut busy_scroll_end = false;
    let mut max_scroll_end_iter_us = 0u128;
    let scroll_steps = 8;
    for s in 1..=scroll_steps {
        let target = ((upper - page) * f64::from(s)) / f64::from(scroll_steps);
        adjustment.set_value(target);
        let (busy, iter_us) =
            pump_observing_busy(&section.imp().file_tree_view, Duration::from_millis(60));
        busy_scroll_end |= busy;
        max_scroll_end_iter_us = max_scroll_end_iter_us.max(iter_us);
    }
    wait_until(Duration::from_secs(10), || {
        !sidebar.workspace_tree_evidence().refresh_blocks_readiness
    });
    let (busy_tail, tail_iter_us) =
        pump_observing_busy(&section.imp().file_tree_view, Duration::from_millis(100));
    busy_scroll_end |= busy_tail;
    max_scroll_end_iter_us = max_scroll_end_iter_us.max(tail_iter_us);

    let step2 = section.workspace_section_evidence();
    eprintln!(
        "d4-step2-scroll-end max_iter_us={max_scroll_end_iter_us} busy={busy_scroll_end} creations={} probes_discarded={} materializations={} pending_mat={} scan_submissions={} registered_stores={} dir_stores_len={} live_dir_stores={} process_hw={}",
        step2.scan_pressure.child_model_creations,
        step2.scan_pressure.child_model_probes_discarded,
        step2.scan_pressure.child_materializations,
        step2.scan_pressure.pending_materializations,
        step2.scan_pressure.scan_submissions,
        step2.scan_pressure.registered_child_stores,
        step2.dir_store_liveness.len(),
        step2
            .dir_store_liveness
            .values()
            .filter(|live| **live)
            .count(),
        step2.scan_pressure.process_scan_task_high_water,
    );

    // Step 3: scroll back to the top.
    let mut busy_scroll_back = false;
    let mut max_scroll_back_iter_us = 0u128;
    for s in (0..scroll_steps).rev() {
        let target = ((upper - page) * f64::from(s)) / f64::from(scroll_steps);
        adjustment.set_value(target);
        let (busy, iter_us) =
            pump_observing_busy(&section.imp().file_tree_view, Duration::from_millis(60));
        busy_scroll_back |= busy;
        max_scroll_back_iter_us = max_scroll_back_iter_us.max(iter_us);
    }
    wait_until(Duration::from_secs(10), || {
        !sidebar.workspace_tree_evidence().refresh_blocks_readiness
    });
    let step3 = section.workspace_section_evidence();
    eprintln!(
        "d4-step3-scroll-back max_iter_us={max_scroll_back_iter_us} busy={busy_scroll_back} creations={} probes_discarded={} materializations={} pending_mat={} scan_submissions={} registered_stores={} dir_stores_len={} live_dir_stores={} process_hw={}",
        step3.scan_pressure.child_model_creations,
        step3.scan_pressure.child_model_probes_discarded,
        step3.scan_pressure.child_materializations,
        step3.scan_pressure.pending_materializations,
        step3.scan_pressure.scan_submissions,
        step3.scan_pressure.registered_child_stores,
        step3.dir_store_liveness.len(),
        step3
            .dir_store_liveness
            .values()
            .filter(|live| **live)
            .count(),
        step3.scan_pressure.process_scan_task_high_water,
    );

    // Step 4: expand one hinted directory, wait, then collapse it.
    let first_expand_dir = hinted_nonempty_paths[0].clone();
    let first_expand_file = first_expand_dir.join("file.txt");
    let before_step4 = step3.clone();
    row_for_path(&section, &first_expand_dir)
        .expect("first expand dir row")
        .set_expanded(true);
    wait_until(Duration::from_secs(10), || {
        tree_contains_path(&section, &first_expand_file)
            && !sidebar.workspace_tree_evidence().refresh_blocks_readiness
    });
    let after_expand1 = section.workspace_section_evidence();

    row_for_path(&section, &first_expand_dir)
        .expect("first expand dir row before collapse")
        .set_expanded(false);
    let (_busy_collapse, max_collapse_iter_us) =
        pump_observing_busy(&section.imp().file_tree_view, Duration::from_millis(150));
    wait_until(Duration::from_secs(10), || {
        !sidebar.workspace_tree_evidence().refresh_blocks_readiness
    });
    let step4 = section.workspace_section_evidence();
    eprintln!(
        "d4-step4-expand-collapse max_collapse_iter_us={max_collapse_iter_us} after_expand_submissions={} after_collapse_submissions={} after_expand_mat={} after_collapse_mat={} probes_discarded={} registered_stores={}",
        after_expand1.scan_pressure.scan_submissions,
        step4.scan_pressure.scan_submissions,
        after_expand1.scan_pressure.child_materializations,
        step4.scan_pressure.child_materializations,
        step4.scan_pressure.child_model_probes_discarded,
        step4.scan_pressure.registered_child_stores,
    );

    // Step 5: expand one unhinted (`None` lookahead) directory.
    let second_expand_dir = unhinted_paths[0].clone();
    let second_expand_file = second_expand_dir.join("file.txt");
    row_for_path(&section, &second_expand_dir)
        .expect("second expand dir row")
        .set_expanded(true);
    wait_until(Duration::from_secs(10), || {
        tree_contains_path(&section, &second_expand_file)
            && !sidebar.workspace_tree_evidence().refresh_blocks_readiness
    });
    let step5 = section.workspace_section_evidence();
    eprintln!(
        "d4-step5-expand-none creations={} probes_discarded={} materializations={} pending_mat={} scan_submissions={} registered_stores={} dir_stores_len={} live_dir_stores={}",
        step5.scan_pressure.child_model_creations,
        step5.scan_pressure.child_model_probes_discarded,
        step5.scan_pressure.child_materializations,
        step5.scan_pressure.pending_materializations,
        step5.scan_pressure.scan_submissions,
        step5.scan_pressure.registered_child_stores,
        step5.dir_store_liveness.len(),
        step5
            .dir_store_liveness
            .values()
            .filter(|live| **live)
            .count(),
    );

    // Target assertions (fail on current tree, pass after deferred materialization):
    assert_eq!(
        step1.scan_pressure.scan_submissions, 1,
        "first bind of 300 collapsed subdirectories must submit only the workspace folder scan (got {})",
        step1.scan_pressure.scan_submissions
    );
    assert_eq!(
        step1.scan_pressure.registered_child_stores, 1,
        "first bind must register only the workspace folder store (got {})",
        step1.scan_pressure.registered_child_stores
    );
    assert_eq!(
        step3.scan_pressure.scan_submissions, 1,
        "scrolling to the end and back across 300 collapsed subdirectories must submit zero extra scans (got {})",
        step3.scan_pressure.scan_submissions
    );
    assert_eq!(
        step3.scan_pressure.registered_child_stores, 1,
        "scrolling must register zero subdirectory stores (got {})",
        step3.scan_pressure.registered_child_stores
    );
    assert_eq!(
        step3.registered_child_store_paths,
        std::collections::HashSet::from([root.clone()]),
        "only the workspace folder may be in child_store_paths after bind and scroll"
    );
    assert_eq!(
        step3.scan_submissions_by_path.keys().collect::<Vec<_>>(),
        vec![&root],
        "only the workspace folder may have scan submissions after bind and scroll"
    );
    for sub in &subdirs {
        assert_ne!(
            step3.dir_store_liveness.get(sub),
            Some(&true),
            "never-expanded directory {} must not have a live dir_stores entry",
            sub.display()
        );
        assert!(
            !step3.dir_store_liveness.contains_key(sub),
            "never-expanded directory {} must not appear in dir_stores",
            sub.display()
        );
    }
    assert!(
        !busy_bind && !busy_scroll_end && !busy_scroll_back,
        "file tree accessible Busy state must stay false through bind ({busy_bind}), scroll-end ({busy_scroll_end}), and scroll-back ({busy_scroll_back})"
    );
    assert_eq!(
        after_expand1.scan_pressure.child_materializations,
        before_step4.scan_pressure.child_materializations + 1,
        "expanding one directory must cause exactly one materialization"
    );
    assert_eq!(
        after_expand1.scan_pressure.scan_submissions,
        before_step4.scan_pressure.scan_submissions + 1,
        "expanding one directory must submit exactly one scan"
    );
    assert_eq!(
        step4.scan_pressure.scan_submissions, after_expand1.scan_pressure.scan_submissions,
        "collapsing an expanded directory must add zero scan submissions"
    );
    assert!(
        !tree_contains_path(&section, &first_expand_file),
        "collapsing must remove the directory's children from the flattened tree"
    );
    assert_eq!(
        step5.scan_pressure.child_materializations,
        step4.scan_pressure.child_materializations + 1,
        "expanding an unhinted (None) directory must cause exactly one materialization"
    );
    assert_eq!(
        step5.scan_pressure.scan_submissions,
        step4.scan_pressure.scan_submissions + 1,
        "expanding an unhinted (None) directory must submit exactly one scan"
    );
    assert!(
        tree_contains_path(&section, &second_expand_file),
        "expanding an unhinted directory must display its children"
    );
    assert!(
        !sidebar.workspace_tree_evidence().refresh_blocks_readiness,
        "readiness must settle after expansion completes"
    );
}

fn realized_row_label_and_focus_button(
    section: &LushtextWorkspaceSection,
    target_path: &Path,
) -> (gtk4::Label, Option<gtk4::Button>) {
    let overlay = realized_overlay_for_path(section, target_path)
        .unwrap_or_else(|| panic!("realized overlay missing for {}", target_path.display()));
    let expander = overlay
        .child()
        .and_downcast::<gtk4::TreeExpander>()
        .expect("overlay child should be TreeExpander");
    let content_box = expander
        .child()
        .and_downcast::<gtk4::Box>()
        .expect("expander child should be Box");
    let mut label = None;
    let mut child = content_box.first_child();
    while let Some(widget) = child {
        child = widget.next_sibling();
        if let Ok(found) = widget.downcast::<gtk4::Label>() {
            label = Some(found);
            break;
        }
    }
    let label = label.expect("content box should hold row label");
    let mut focus_btn = None;
    let mut sibling = overlay.first_child();
    while let Some(child) = sibling {
        if let Ok(button) = child.clone().downcast::<gtk4::Button>() {
            focus_btn = Some(button);
            break;
        }
        sibling = child.next_sibling();
    }
    (label, focus_btn)
}

#[test]
fn test_emptiness_hints_watch_deltas_and_same_turn_refresh_under_deferred_materialization() {
    ensure_gtk_init();
    let _iso = crate::common::isolated_data_dir();
    lushtext_ui::ui::settings_writes::set_uint(
        lushtext_ui::config::keys::WORKSPACE_EMPTY_FOLDER_LOOKAHEAD_CAP,
        100,
    );

    let small_root = tempfile::tempdir().expect("small tempdir");
    let empty_dir = small_root.path().join("a-empty");
    let nonempty_dir = small_root.path().join("b-nonempty");
    fixture::create_dir(&empty_dir);
    fixture::create_dir(&nonempty_dir);
    fixture::write_text(&nonempty_dir.join("one.txt"), "1\n");

    let large_root = tempfile::tempdir().expect("large tempdir");
    let mut large_subdirs = Vec::with_capacity(105);
    for idx in 0..105 {
        let sub = large_root.path().join(format!("sub-{idx:03}"));
        fixture::create_dir(&sub);
        fixture::write_text(&sub.join("two.txt"), "2\n");
        large_subdirs.push(sub);
    }

    let section = LushtextWorkspaceSection::new(WorkspaceId::new("ws-task-4-2"));
    section.load_workspace_folders(&[
        WorkspaceFolder::with_id(
            WorkspaceFolderId::new("small"),
            small_root.path().to_path_buf(),
        ),
        WorkspaceFolder::with_id(
            WorkspaceFolderId::new("large"),
            large_root.path().to_path_buf(),
        ),
    ]);
    let window = present_section_window_with_size(&section, 420, 480);
    section.expand_folders();
    wait_until(Duration::from_secs(10), || {
        let evidence = section.workspace_section_evidence();
        tree_contains_path(&section, &empty_dir)
            && tree_contains_path(&section, &nonempty_dir)
            && tree_contains_path(&section, &large_subdirs[104])
            && !evidence.refresh_blocks_readiness
            && evidence.scan_pressure.active_empty_probes == 0
            && evidence.scan_pressure.pending_empty_probes == 0
            && realized_overlay_for_path(&section, &empty_dir).is_some()
            && realized_overlay_for_path(&section, &nonempty_dir).is_some()
    });
    let _ = &window;

    let empty_row = row_for_path(&section, &empty_dir).expect("empty row");
    let empty_item = empty_row
        .item()
        .and_downcast::<FileTreeItem>()
        .expect("empty item");
    assert_eq!(
        empty_item.emptiness(),
        lushtext_services::workspace::file_tree::DirectoryEmptiness::Empty
    );
    assert!(!empty_row.is_expandable(), "Some(true) row has no expander");
    let (empty_label, empty_focus) = realized_row_label_and_focus_button(&section, &empty_dir);
    assert!(
        empty_label.uses_markup() && empty_label.text().contains("(Empty)"),
        "Some(true) row should display (Empty) label, got {:?}",
        empty_label.text()
    );
    assert!(
        empty_focus.as_ref().is_none_or(|btn| {
            !btn.has_css_class("can-focus")
                && !btn.is_visible()
                && gtk4::test_accessible_has_state(btn, gtk4::AccessibleState::Hidden)
                && gtk4::test_accessible_has_state(btn, gtk4::AccessibleState::Disabled)
        }),
        "Some(true) row must omit or disable hover Focus Folder button"
    );

    let nonempty_row = row_for_path(&section, &nonempty_dir).expect("nonempty row");
    let nonempty_item = nonempty_row
        .item()
        .and_downcast::<FileTreeItem>()
        .expect("nonempty item");
    assert_eq!(
        nonempty_item.emptiness(),
        lushtext_services::workspace::file_tree::DirectoryEmptiness::NonEmpty
    );
    assert!(
        nonempty_row.is_expandable(),
        "Some(false) row keeps expander"
    );
    let (nonempty_label, nonempty_focus) =
        realized_row_label_and_focus_button(&section, &nonempty_dir);
    let nonempty_focus = nonempty_focus.expect("overlay should own Focus Folder button");
    assert!(
        !nonempty_label.uses_markup() && !nonempty_label.text().contains("(Empty)"),
        "Some(false) row must not show (Empty)"
    );
    assert!(
        nonempty_focus.has_css_class("can-focus")
            && !gtk4::test_accessible_has_state(&nonempty_focus, gtk4::AccessibleState::Hidden)
            && !gtk4::test_accessible_has_state(&nonempty_focus, gtk4::AccessibleState::Disabled),
        "Some(false) row enables Focus Folder"
    );

    let unhinted_dir = large_subdirs
        .iter()
        .find(|path| {
            row_for_path(&section, path)
                .and_then(|r| r.item().and_downcast::<FileTreeItem>())
                .is_some_and(|i| !i.emptiness().is_checked())
        })
        .expect("lookahead cap 100 over 105 subdirs leaves at least one None row")
        .clone();
    let unhinted_row = row_for_path(&section, &unhinted_dir).expect("unhinted row");
    let unhinted_item = unhinted_row
        .item()
        .and_downcast::<FileTreeItem>()
        .expect("unhinted item");
    assert_eq!(
        unhinted_item.emptiness(),
        lushtext_services::workspace::file_tree::DirectoryEmptiness::Unchecked
    );
    assert!(unhinted_row.is_expandable(), "None row keeps expander");
    section.imp().file_tree_view.scroll_to(
        unhinted_row.position(),
        gtk4::ListScrollFlags::NONE,
        None,
    );
    wait_until(Duration::from_secs(5), || {
        realized_overlay_for_path(&section, &unhinted_dir).is_some()
    });
    let (unhinted_label, unhinted_focus) =
        realized_row_label_and_focus_button(&section, &unhinted_dir);
    let unhinted_focus = unhinted_focus.expect("overlay should own Focus Folder button");
    assert!(
        !unhinted_label.uses_markup() && !unhinted_label.text().contains("(Empty)"),
        "None row must not show (Empty)"
    );
    assert!(
        unhinted_focus.has_css_class("can-focus")
            && !gtk4::test_accessible_has_state(&unhinted_focus, gtk4::AccessibleState::Hidden)
            && !gtk4::test_accessible_has_state(&unhinted_focus, gtk4::AccessibleState::Disabled),
        "None row enables Focus Folder"
    );

    // Watch target appears on expand and disappears on collapse.
    assert!(
        !section
            .workspace_section_evidence()
            .watch_targets
            .contains(&WorkspaceWatchTarget::directory(nonempty_dir.clone()))
    );
    nonempty_row.set_expanded(true);
    wait_until(Duration::from_secs(5), || {
        tree_contains_path(&section, &nonempty_dir.join("one.txt"))
            && section
                .workspace_section_evidence()
                .watch_targets
                .contains(&WorkspaceWatchTarget::directory(nonempty_dir.clone()))
            && !section
                .workspace_section_evidence()
                .refresh_blocks_readiness
    });
    nonempty_row.set_expanded(false);
    wait_until(Duration::from_secs(5), || {
        !section
            .workspace_section_evidence()
            .watch_targets
            .contains(&WorkspaceWatchTarget::directory(nonempty_dir.clone()))
            && !section
                .workspace_section_evidence()
                .refresh_blocks_readiness
    });

    // A refresh in the same turn as an expansion yields one active scan, not two.
    let before_same_turn = section.workspace_section_evidence();
    let created_in_same_turn = unhinted_dir.join("same-turn.txt");
    fixture::write_text(&created_in_same_turn, "same turn\n");
    row_for_path(&section, &unhinted_dir)
        .expect("unhinted row before same-turn refresh")
        .set_expanded(true);
    section.queue_auto_refresh_for_test(vec![created_in_same_turn.clone()]);
    section.apply_queued_refresh_for_test();
    wait_until(Duration::from_secs(5), || {
        tree_contains_path(&section, &unhinted_dir.join("two.txt"))
            && tree_contains_path(&section, &created_in_same_turn)
            && !section
                .workspace_section_evidence()
                .refresh_blocks_readiness
    });
    let after_same_turn = section.workspace_section_evidence();
    assert_eq!(
        after_same_turn.scan_pressure.scan_submissions,
        before_same_turn.scan_pressure.scan_submissions + 1,
        "refresh in the same turn as expansion must submit exactly one scan"
    );
    assert_eq!(
        after_same_turn.scan_submissions_by_path.get(&unhinted_dir),
        Some(&1),
        "expanded directory should be scanned once when refresh runs in the same turn"
    );
}

#[test]
fn test_same_turn_expand_then_collapse_retires_pending_materialization_and_starts_no_scan() {
    ensure_gtk_init();
    let dir = tempfile::tempdir().expect("same-turn expand+collapse tempdir");
    let nested = dir.path().join("nested");
    let child_file = nested.join("file.txt");
    fixture::create_dir(&nested);
    fixture::write_text(&child_file, "hello\n");

    let section = LushtextWorkspaceSection::new(WorkspaceId::new("ws-same-turn-expand-collapse"));
    section.load_workspace_folders(&[WorkspaceFolder::with_id(
        WorkspaceFolderId::new("root"),
        dir.path().to_path_buf(),
    )]);
    let _window = present_section_window(&section);
    section.expand_folders();
    wait_until(Duration::from_secs(5), || {
        tree_contains_path(&section, &nested)
            && !section
                .workspace_section_evidence()
                .refresh_blocks_readiness
    });

    let before = section.workspace_section_evidence().scan_pressure;
    let nested_row = row_for_path(&section, &nested).expect("nested folder row");
    nested_row.set_expanded(true);
    nested_row.set_expanded(false);
    assert!(
        !section
            .workspace_section_evidence()
            .refresh_blocks_readiness,
        "same-turn collapse must retire pending materialization immediately so readiness stays false"
    );

    wait_until(Duration::from_secs(5), || {
        let ev = section.workspace_section_evidence();
        ev.scan_pressure.pending_materializations == 0
            && ev.child_reconcile_sources == 0
            && !ev.refresh_blocks_readiness
    });
    flush_after_delay(Duration::from_millis(50));

    let after = section.workspace_section_evidence();
    assert_eq!(
        after.scan_pressure.child_materializations, before.child_materializations,
        "same-turn expand+collapse must produce zero child_materializations"
    );
    assert_eq!(
        after.scan_pressure.scan_submissions, before.scan_submissions,
        "same-turn expand+collapse must produce zero scan_submissions"
    );
    assert!(
        !after.refresh_blocks_readiness,
        "same-turn expand+collapse must leave child_scans_pending() / refresh_blocks_readiness false"
    );
    assert!(
        !tree_contains_path(&section, &child_file),
        "collapsed child entries must not materialize"
    );
}

fn find_popover_button_with_label(container: &gtk4::Box, target: &str) -> Option<gtk4::Button> {
    let mut child = container.first_child();
    while let Some(widget) = child {
        if let Ok(button) = widget.clone().downcast::<gtk4::Button>()
            && button.label().as_deref() == Some(target)
        {
            return Some(button);
        }
        if let Ok(inner_box) = widget.clone().downcast::<gtk4::Box>()
            && let Some(found) = find_popover_button_with_label(&inner_box, target)
        {
            return Some(found);
        }
        child = widget.next_sibling();
    }
    None
}

#[test]
fn test_file_tree_move_to_folder_menu_visibility_and_accessibility() {
    ensure_gtk_init();
    let dir = tempfile::tempdir().expect("tempdir");
    let sub = dir.path().join("sub");
    let nested = sub.join("notes.txt");
    fixture::create_dir_all(&sub);
    fixture::write_text(&nested, "hello\n");

    let section = LushtextWorkspaceSection::new(WorkspaceId::new("ws-move-menu"));
    section.load_workspace_folders(&[WorkspaceFolder::with_id(
        WorkspaceFolderId::new("root"),
        dir.path().to_path_buf(),
    )]);
    let _window = present_section_window(&section);
    section.expand_folders();
    wait_until(Duration::from_secs(5), || {
        tree_contains_path(&section, &sub)
    });
    row_for_path(&section, &sub)
        .expect("sub folder row")
        .set_expanded(true);
    wait_until(Duration::from_secs(5), || {
        tree_contains_path(&section, &nested)
    });

    // Root row must not offer Move to Folder.
    prepare_context_menu_for_path(&section, dir.path());
    {
        let tree = section.imp().tree_state.borrow();
        let menu = tree
            .context_menus
            .file_menu
            .as_ref()
            .expect("file context menu");
        assert!(
            find_popover_button_with_label(&menu.menu_box, "Move to Folder…").is_none(),
            "top-level workspace folder context menu must not expose Move to Folder…"
        );
    }

    // Nested file and nested directory rows must expose an accessible Move to Folder… button.
    for target in [&nested, &sub] {
        prepare_context_menu_for_path(&section, target);
        let button = {
            let tree = section.imp().tree_state.borrow();
            let menu = tree
                .context_menus
                .file_menu
                .as_ref()
                .expect("file context menu");
            find_popover_button_with_label(&menu.menu_box, "Move to Folder…")
                .expect("non-root row context menu must expose Move to Folder…")
        };
        assert!(button.is_sensitive());
        AccessibleAudit::new()
            .properties(&[
                gtk4::AccessibleProperty::Label,
                gtk4::AccessibleProperty::Description,
            ])
            .assert_on(&button);
    }
}

#[test]
fn test_move_to_folder_across_folders_updates_tree_open_tab_monitor_and_sidecars() {
    let iso = crate::common::isolated_data_dir();
    let ws_root = tempfile::tempdir().expect("ws root");
    let src_dir = ws_root.path().join("src");
    let dst_dir = ws_root.path().join("dst");
    let src_file = src_dir.join("guide.md");
    let dst_file = dst_dir.join("guide.md");
    fixture::create_dir_all(&src_dir);
    fixture::create_dir_all(&dst_dir);
    fixture::write_text(&dst_dir.join("existing.txt"), "keep\n");
    fixture::write_text(&src_file, "initial guide\n");
    fixture::set_modified(
        &src_file,
        std::time::SystemTime::now() - Duration::from_secs(10),
    );

    let mut workspaces = lushtext_model::workspace::WorkspacesFile::default();
    workspaces
        .workspaces
        .push(lushtext_model::workspace::WorkspaceConfig::with_one_folder(
            WorkspaceId::new("ws-move-live"),
            "MoveLive",
            ws_root.path().to_path_buf(),
        ));
    lushtext_services::workspace::workspace_manager::save(iso.path(), &workspaces)
        .expect("save workspaces.json");

    // Seed bookmarks, document note, and local history on src_file before moving.
    lushtext_services::notes::bookmark_service::save_for_path(
        iso.path(),
        &src_file,
        &[lushtext_model::persistence::bookmark::BookmarkRecord::new(
            lushtext_model::values::LineIndex::new(0),
            Some("Anchor".to_string()),
        )],
    )
    .expect("save bookmark");
    lushtext_services::notes::document_note_service::save_for_path(
        iso.path(),
        &src_file,
        &lushtext_model::persistence::note::RichNoteBody::new("Guide note"),
    )
    .expect("save doc note");
    lushtext_services::persistence::local_history_service::capture_snapshot_for_path(
        iso.path(),
        &src_file,
        "initial guide\n",
        lushtext_model::persistence::local_history::LocalHistorySnapshotOrigin::Save,
        lushtext_services::persistence::local_history_service::LocalHistoryCapturePolicy::PreserveDuplicate,
    )
    .expect("capture history");

    let window = crate::common::test_window();
    present_window(&window);
    crate::common::wait_for_startup_data_flow(&window);
    wait_until(Duration::from_secs(10), || {
        window.imp().sidebar.imp().sections.borrow().len() == 1
    });
    let section = window.imp().sidebar.imp().sections.borrow()[0].clone();
    section.expand_folders();
    wait_until(Duration::from_secs(5), || {
        tree_contains_path(&section, &src_dir) && tree_contains_path(&section, &dst_dir)
    });
    row_for_path(&section, &src_dir)
        .expect("src folder row")
        .set_expanded(true);
    row_for_path(&section, &dst_dir)
        .expect("dst folder row")
        .set_expanded(true);
    wait_until(Duration::from_secs(5), || {
        tree_contains_path(&section, &src_file) && tree_contains_path(&section, &dst_dir)
    });

    window.select_open_file_for_test(&src_file);
    wait_until(Duration::from_secs(5), || {
        window
            .imp()
            .tab_view
            .selected_page()
            .and_then(|page| {
                page.child()
                    .downcast::<lushtext_ui::ui::editor_page::LushtextEditorPage>()
                    .ok()
            })
            .is_some_and(|editor| {
                editor.file_path().as_deref() == Some(src_file.as_path())
                    && editor.load_state() == lushtext_ui::ui::editor_page::EditorLoadState::Loaded
                    && editor.imp().monitor.last_known_mtime.get().is_some()
            })
    });

    section.move_item_to_folder(&src_file, &dst_dir);

    wait_until(Duration::from_secs(5), || {
        !tree_contains_path(&section, &src_file)
            && tree_contains_path(&section, &dst_file)
            && fs_metadata::exists(&dst_file)
            && !fs_metadata::exists(&src_file)
    });

    let active_editor = window
        .imp()
        .tab_view
        .selected_page()
        .and_then(|page| {
            page.child()
                .downcast::<lushtext_ui::ui::editor_page::LushtextEditorPage>()
                .ok()
        })
        .expect("active editor should remain open");
    assert_eq!(
        active_editor.file_path().as_deref(),
        Some(dst_file.as_path())
    );
    assert_eq!(
        lushtext_services::notes::bookmark_service::load_for_path(iso.path(), &dst_file)
            .expect("load moved bookmarks")
            .bookmarks
            .len(),
        1
    );
    assert_eq!(
        lushtext_services::notes::document_note_service::load_for_path(iso.path(), &dst_file)
            .expect("load moved doc note")
            .map(|doc| doc.note.text)
            .as_deref(),
        Some("Guide note")
    );
    assert_eq!(
        lushtext_services::persistence::local_history_service::list_snapshots_for_path(
            iso.path(),
            &dst_file
        )
        .expect("list moved local history")
        .len(),
        1
    );

    // Verify file monitor re-armed on the moved destination path.
    fixture::write_text(&dst_file, "externally updated after move\n");
    wait_until(Duration::from_secs(5), || {
        active_editor.info_bar().imp().alert_title.label() == "File Has Changed on Disk"
    });
}

#[test]
fn test_move_to_folder_refuses_invalid_targets_without_mutation() {
    ensure_gtk_init();
    let dir = tempfile::tempdir().expect("tempdir");
    let src_dir = dir.path().join("src");
    let sub_dir = src_dir.join("sub");
    let sub_child = sub_dir.join("child");
    let dst_dir = dir.path().join("dst");
    let src_file = src_dir.join("item.txt");
    let colliding = dst_dir.join("item.txt");
    fixture::create_dir_all(&sub_child);
    fixture::create_dir_all(&dst_dir);
    fixture::write_text(&src_file, "original source\n");
    fixture::write_text(&colliding, "existing destination\n");

    let section = LushtextWorkspaceSection::new(WorkspaceId::new("ws-move-refuse"));
    section.load_workspace_folders(&[WorkspaceFolder::with_id(
        WorkspaceFolderId::new("root"),
        dir.path().to_path_buf(),
    )]);
    let _window = present_section_window(&section);
    section.expand_folders();
    wait_until(Duration::from_secs(5), || {
        tree_contains_path(&section, &src_dir) && tree_contains_path(&section, &dst_dir)
    });
    row_for_path(&section, &src_dir)
        .expect("src folder row")
        .set_expanded(true);
    wait_until(Duration::from_secs(5), || {
        tree_contains_path(&section, &src_file) && tree_contains_path(&section, &dst_dir)
    });

    let messages: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let messages_c = messages.clone();
    section.connect_message(move |msg, _| {
        messages_c.borrow_mut().push(msg.to_string());
    });

    // Root cannot move.
    section.move_item_to_folder(dir.path(), &dst_dir);
    // Same parent is a no-op refusal.
    section.move_item_to_folder(&src_file, &src_dir);
    // Self and descendant moves are refused before touching disk.
    section.move_item_to_folder(&sub_dir, &sub_dir);
    section.move_item_to_folder(&sub_dir, &sub_child);
    // Collision on worker is refused cleanly.
    section.move_item_to_folder(&src_file, &dst_dir);

    wait_until(Duration::from_secs(5), || messages.borrow().len() >= 5);
    assert_eq!(fixture::read_text(&src_file), "original source\n");
    assert_eq!(fixture::read_text(&colliding), "existing destination\n");
    assert!(fs_metadata::exists(&sub_child));
}
