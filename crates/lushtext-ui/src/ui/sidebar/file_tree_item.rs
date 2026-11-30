// SPDX-License-Identifier: GPL-3.0-or-later

//! GObject wrapper for a file tree entry (file or directory).
//!
//! Used as the item model in `GtkTreeListModel`. Must be a GObject
//! so GTK can hold references to it.

use glib::subclass::prelude::*;
use gtk4::glib;
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};

use lushtext_model::values::SharedPath;
use lushtext_model::workspace::WorkspaceFolderId;
pub use lushtext_services::workspace::file_tree::DirectoryEmptiness;
use lushtext_services::workspace::file_tree::DirectoryPlaceholder;

enum FileTreeNodeKind {
    File,
    Directory {
        emptiness: DirectoryEmptiness,
        workspace_folder_id: Option<WorkspaceFolderId>,
    },
}

enum FileTreeEntryData {
    Entry {
        path: SharedPath,
        display_name: String,
        kind: FileTreeNodeKind,
    },
    Placeholder {
        display_name: String,
        placeholder: DirectoryPlaceholder,
    },
}

impl Default for FileTreeEntryData {
    fn default() -> Self {
        Self::Placeholder {
            display_name: String::new(),
            placeholder: DirectoryPlaceholder::Loading,
        }
    }
}

// Private implementation module. In GTK's GObject system, every type has
// a private struct (imp) holding data and a public wrapper providing the API.
mod imp {
    use super::{Cell, FileTreeEntryData, ObjectImpl, ObjectSubclass, RefCell, glib};

    // GObject methods take &self (not &mut self) because GTK's list model
    // infrastructure holds multiple references to each item. Interior
    // mutability via Cell/RefCell allows mutation through shared references.
    #[derive(Default)]
    pub struct FileTreeItem {
        /// Consolidated variant payload (entry vs placeholder) for this tree row.
        pub(super) data: RefCell<FileTreeEntryData>,
        /// Flag set on freshly created items (New File/Folder) to trigger
        /// inline rename in `connect_bind`. Cleared after rename begins.
        pub pending_rename: Cell<bool>,
    }

    // ObjectSubclass registers this struct with GLib's runtime type system.
    #[glib::object_subclass]
    impl ObjectSubclass for FileTreeItem {
        const NAME: &str = "LushtextFileTreeItem";
        type Type = super::FileTreeItem;
        type ParentType = glib::Object;
    }

    impl ObjectImpl for FileTreeItem {}
}

// glib::wrapper! generates the public wrapper type. Since FileTreeItem is a
// pure data GObject (not a widget), the @extends chain is empty.
glib::wrapper! {
    /// Public GObject row model used by the workspace file tree.
    ///
    /// The wrapper lets GTK list and tree models hold files, directories, and
    /// placeholder rows while the sidebar adapter owns all presentation logic.
    pub struct FileTreeItem(ObjectSubclass<imp::FileTreeItem>);
}

impl FileTreeItem {
    #[must_use]
    pub fn new(path: PathBuf, is_dir: bool, emptiness: DirectoryEmptiness) -> Self {
        Self::from_shared(SharedPath::from(path), is_dir, emptiness)
    }

    #[must_use]
    pub(super) fn from_shared(
        path: SharedPath,
        is_dir: bool,
        emptiness: DirectoryEmptiness,
    ) -> Self {
        let obj: Self = glib::Object::builder().build();
        let display_name = display_name_for_path(&path);
        let kind = if is_dir {
            FileTreeNodeKind::Directory {
                emptiness,
                workspace_folder_id: None,
            }
        } else {
            FileTreeNodeKind::File
        };
        obj.imp().data.replace(FileTreeEntryData::Entry {
            path,
            display_name,
            kind,
        });
        obj
    }

    #[must_use]
    pub fn new_workspace_folder(
        path: PathBuf,
        folder_id: WorkspaceFolderId,
        emptiness: DirectoryEmptiness,
    ) -> Self {
        let obj: Self = glib::Object::builder().build();
        let shared = SharedPath::from(path);
        let display_name = display_name_for_path(&shared);
        obj.imp().data.replace(FileTreeEntryData::Entry {
            path: shared,
            display_name,
            kind: FileTreeNodeKind::Directory {
                emptiness,
                workspace_folder_id: Some(folder_id),
            },
        });
        obj
    }

    /// A synthetic row of kind `placeholder`, labelled `display_name`.
    pub fn new_placeholder(
        display_name: impl Into<String>,
        placeholder: DirectoryPlaceholder,
    ) -> Self {
        let obj: Self = glib::Object::builder().build();
        obj.imp().data.replace(FileTreeEntryData::Placeholder {
            display_name: display_name.into(),
            placeholder,
        });
        obj
    }

    /// The synthetic row this is, if it is one.
    #[must_use]
    pub fn placeholder(&self) -> Option<DirectoryPlaceholder> {
        match &*self.imp().data.borrow() {
            FileTreeEntryData::Placeholder { placeholder, .. } => Some(*placeholder),
            FileTreeEntryData::Entry { .. } => None,
        }
    }

    /// Relabel a placeholder row (the loading row's progress).
    pub fn set_placeholder_label(&self, display_name: impl Into<String>) {
        if let FileTreeEntryData::Placeholder {
            display_name: name, ..
        } = &mut *self.imp().data.borrow_mut()
        {
            *name = display_name.into();
        }
    }

    #[must_use]
    pub fn path(&self) -> Option<PathBuf> {
        match &*self.imp().data.borrow() {
            FileTreeEntryData::Entry { path, .. } => Some(path.to_path_buf()),
            FileTreeEntryData::Placeholder { .. } => None,
        }
    }

    #[must_use]
    pub(super) fn shared_path(&self) -> Option<SharedPath> {
        match &*self.imp().data.borrow() {
            FileTreeEntryData::Entry { path, .. } => Some(path.clone()),
            FileTreeEntryData::Placeholder { .. } => None,
        }
    }

    #[must_use]
    pub fn name(&self) -> String {
        match &*self.imp().data.borrow() {
            FileTreeEntryData::Entry { display_name, .. }
            | FileTreeEntryData::Placeholder { display_name, .. } => display_name.clone(),
        }
    }

    pub fn set_path(&self, new_path: PathBuf) {
        self.set_shared_path(SharedPath::from(new_path));
    }

    pub(super) fn set_shared_path(&self, new_path: SharedPath) {
        let new_name = display_name_for_path(&new_path);
        let mut data = self.imp().data.borrow_mut();
        match &mut *data {
            FileTreeEntryData::Entry {
                path, display_name, ..
            } => {
                *path = new_path;
                *display_name = new_name;
            }
            FileTreeEntryData::Placeholder { .. } => {
                *data = FileTreeEntryData::Entry {
                    path: new_path,
                    display_name: new_name,
                    kind: FileTreeNodeKind::File,
                };
            }
        }
    }

    #[must_use]
    pub fn is_dir(&self) -> bool {
        matches!(
            &*self.imp().data.borrow(),
            FileTreeEntryData::Entry {
                kind: FileTreeNodeKind::Directory { .. },
                ..
            }
        )
    }

    #[must_use]
    pub fn emptiness(&self) -> DirectoryEmptiness {
        match &*self.imp().data.borrow() {
            FileTreeEntryData::Entry {
                kind: FileTreeNodeKind::Directory { emptiness, .. },
                ..
            } => *emptiness,
            FileTreeEntryData::Entry {
                kind: FileTreeNodeKind::File,
                ..
            }
            | FileTreeEntryData::Placeholder { .. } => DirectoryEmptiness::Unchecked,
        }
    }

    /// Update the empty-directory hint after an async top-level or child scan finishes.
    pub fn set_emptiness(&self, new_emptiness: DirectoryEmptiness) {
        if let FileTreeEntryData::Entry {
            kind: FileTreeNodeKind::Directory { emptiness, .. },
            ..
        } = &mut *self.imp().data.borrow_mut()
        {
            *emptiness = new_emptiness;
        }
    }

    #[must_use]
    pub fn is_placeholder(&self) -> bool {
        matches!(
            &*self.imp().data.borrow(),
            FileTreeEntryData::Placeholder { .. }
        )
    }

    #[must_use]
    pub fn is_pending_rename(&self) -> bool {
        self.imp().pending_rename.get()
    }

    pub fn set_pending_rename(&self, pending: bool) {
        self.imp().pending_rename.set(pending);
    }

    #[must_use]
    pub fn workspace_folder_id(&self) -> Option<WorkspaceFolderId> {
        match &*self.imp().data.borrow() {
            FileTreeEntryData::Entry {
                kind:
                    FileTreeNodeKind::Directory {
                        workspace_folder_id,
                        ..
                    },
                ..
            } => workspace_folder_id.clone(),
            _ => None,
        }
    }
}

pub(crate) fn display_name_for_path(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}
