# LushText

A fast, minimalist text editor for GNOME built with Rust, GTK4, Libadwaita,
and GtkSourceView. LushText keeps the editing surface quiet while adding
project-friendly workspaces, document metadata, Markdown preview, notes,
local history, and careful recovery behavior.

![LushText editing a text file with the workspace sidebar](data/screenshots/editor.png)

## Features

### Everyday Editing

- **GtkSourceView editor** with syntax highlighting, dark-mode-aware schemes,
  line numbers, current-line highlighting, word wrap, global zoom (`Ctrl++`,
  `Ctrl+-`, `Ctrl+0`, `Ctrl+Scroll`, two-finger pinch, status-bar non-default
  zoom indicator with click-reset and `100%` linger, Focus Mode bottom-right
  pill, and proportional Markdown preview scaling), print, and custom
  monospace font support.
- **Tabs and sessions** with restored open tabs, pinned state, cursor
  positions, scroll offsets, workspace state, search state, and recoverable
  drafts after restart or crash. When a file changed on disk since its draft
  was written, the draft is not applied over it: its unsaved edits are kept as
  a "While editing" Local History snapshot of that file (or in
  `drafts/set-aside/` when Local History cannot hold them), and the inline
  alert offers **Show in Local History**.
- **Safe file handling** with external-change detection, graceful large-file
  degradation, atomic saves, symlink-aware writes, and explicit durability
  warnings when the system cannot confirm a write fully reached storage.
- **Stays responsive with very long lines.** Each document is profiled while it
  loads (its longest paragraph, how densely long lines pack, and its size), and
  features whose cost grows with line length are turned off for that document
  before they meet it: syntax highlighting and bracket matching (paragraphs over
  2,000 characters, or files over a per-language size measured so that opening
  and typing stay smooth: from about 10 KB for TypeScript and 16 KB for HTML to
  320 KB for Markdown, 48 KB for languages not measured, and 1 MiB for plain
  text), the minimap (paragraphs over 22,000
  characters or files over 10 MB), automatic search highlighting (over 16,384),
  and invisible-character drawing (over 50,000). Edits that create such a
  paragraph, a paste or a joined line, turn the feature off in the same
  keystroke, and nothing comes back on until the file is reopened. After every
  edit in a highlighted document, LushText re-highlights the changed text itself
  in short steps before GtkSourceView would, so no keystroke stalls the editor;
  if an edit needs more re-highlighting than a 16 ms allowance (opening a
  comment at the top of a large file, or typing near the start of a large
  TypeScript file), syntax highlighting is turned off for that document until
  it is reopened, instead of stuttering on every key. One inline
  notice says which features are off and why. Undo is off and Local History is
  unavailable above 64 MiB, files above 512 MiB are refused, and the file's bytes
  are never changed. Documents separated only by `\r` or by U+2029 now load in
  bounded slices like any other. A paragraph longer than 8,192 characters is
  shown unwrapped (it wraps again once it is 1,024 characters shorter), while
  every other paragraph keeps your wrap setting, because GTK lays out the whole
  edited paragraph on every keystroke and an unwrapped layout costs about half.
  The input method is given a bounded window of text around the cursor rather
  than the whole paragraph.
- **Protected View for giant paragraphs.** A document with a paragraph longer
  than 50,000 characters opens view-only: no caret, nothing can change it, and
  each giant paragraph shows its first 10,000 characters with the rest folded
  away, so scrolling and selecting stay fast. Find still searches every
  character, hidden ones included; copying a selection copies the folded text
  too; and saving writes the original bytes unchanged. A paste or join that
  pushes a paragraph past the limit enters Protected View at once, and `Ctrl+Z`
  undoes that one edit and leaves it again. Reopening the file after shortening
  it elsewhere makes it editable. **Inspect Line** (`Ctrl+Alt+I`, the alert,
  the right-click menu, a click on a `⋯` gutter marker, or a find match in a
  folded part) reads any line in windows of 512 characters, page by page, and
  steps between folded lines with `Alt+Down`/`Alt+Up`; **Copy Whole Line**
  copies a whole giant line without slowing the editor. Save As of an
  unchanged document writes a byte-for-byte copy of its file. Local-history
  previews and notes with giant paragraphs open folded too, load in the
  background, and copy a selection in full. Even a single 500 MB line opens,
  recovers and reloads in small steps, so the window keeps responding while
  it loads.
- **Typing while a document opens is kept.** Text you type while a large
  document is still loading, being restored or being saved appears at the
  cursor once the document is ready, as one undo step; Backspace corrects it
  before then. Other edits made meanwhile (Delete, undo, typing over a
  selection) are not applied, and a status message says so. Typed text is
  never lost: if the document fails to load or opens view-only, the text opens
  in a new Untitled tab and a message says so, and closing or quitting
  (Ctrl+Q included) asks to save it first.
  A document that is still loading is never saved half-loaded: closing it
  asks nothing, and Save and Save As wait until it has finished loading.
- **EditorConfig support** for indentation and save-policy overrides, with
  Preferences values used as fallback.

### Workspaces and Navigation

- **Persistent workspaces** made of named, ordered folder sets. Use the
  workspace selector to view `All workspaces` or focus one workspace.
- **Workspace sidebar** with automatic refresh for visible folders, manual
  refresh buttons, deep-folder focus, file/folder creation, rename, delete,
  and a quick `Space` file peek before opening a tab. Directories of any size
  are listed in full (131,072 entries and far beyond): entries load in small
  batches from the top while the first screen is already usable, and only a
  directory past a 512 MiB memory budget ends with a "Showing X of Y entries"
  row.
- **Hidden files and excluded names** as one workspace-wide rule: `Show Hidden
  Files` (`Ctrl+Shift+H`, main menu, or Preferences) reveals dotfiles in the
  sidebar, the command palette, and workspace search together, while an
  editable `Always Excluded Names` list (default `.git`) keeps chosen names out
  of every surface regardless.
- **Overflowing tab strip navigation**: when the tabs do not fit, Scroll Tabs
  Back and Forward buttons at the strip's trailing end move it by about one
  visible width (holding one keeps scrolling) without changing the selected
  tab, and an **All Tabs** button with the open-tab count (`Ctrl+Shift+O`)
  opens a searchable list of every open tab, filtered by name or folder; Enter
  selects the best match, brings its tab into view and focuses its editor.
- **Recent Open and command palette** via `Ctrl+K` and `Ctrl+Shift+P` for
  recent documents, workspace files, note records, and commands. A result group
  that has more matches than it shows ends with a **"N more…"** row; Enter on it
  opens that category's view, which lists its best 131,072 results (saying
  "Showing X of Y results" when a query matches more) ranked as the group was,
  keeps filtering as you type, pages with Page Up/Page Down, and returns to all
  results with Escape or Backspace on an empty query. The palette indexes
  workspaces of up to 1,048,576 files.
- **Stays current with the outside world**: switch a git branch, run a build, or
  create a file from a terminal, and both the command palette and the workspace
  sidebar pick it up when you come back to the window — no restart, no manual
  refresh.
- **Workspace search** with streaming results, literal or regex modes,
  whole-word matching, `.gitignore` support, glob filters, saved searches,
  search history (the last 32 searches), match navigation, and previewable
  multi-file Replace All with undo during the active safety window. Replace
  All streams each file, so it rewrites files up to 512 MiB without holding
  them in memory, reports its progress, can be cancelled (every file it
  already rewrote is restored), and lists any file it skipped, with the
  reason, behind Show Skipped Files; activating a listed file opens it at its
  first skipped line with the in-tab replace bar ready, prefilled from the run
  (regex replacements translated for the editor). With several windows, the
  undo journal is one per application: a run in one window retires the others'
  Undo and refuses a second run or Undo until it finishes. A Replace All
  confirmed while memory is short waits and starts on its own once memory
  frees up, with Cancel Replace All offered; nothing is lost and the preview
  does not need to be made again. A search has no match limit: it keeps results within a
  memory budget (256 MiB, far above what the old 16,384-match cap kept), and
  past it says how many matches are shown and how many more were found.

### Writing, Notes, and History

- **Markdown support** with emphasized source headings plus side-by-side or
  full-width native preview for headings, links, lists, task lists, callouts,
  footnotes, tables, fenced code, and local images.
- **Focus Mode** via `Ctrl+Shift+F11`, with a reversible fullscreen writing
  shell, target column width, optional typewriter scrolling, and `Alt+P`
  preview-only support.
- **Bookmarks and rich notes** for saved files and workspace folders, including
  gutter marks, labels, bookmark navigation, document notes, folder notes, and
  a unified notes browser that lists every note and bookmark (tens of
  thousands and beyond) in sections, and says "Showing X of Y" only if a
  memory budget leaves some out.
- **Local history** for saved files, with automatic baseline, periodic, and
  save-boundary snapshots, a read-only preview browser, restore safety
  snapshots, and one-click undo of a restore.

### Hidden Strengths

- **Accessibility and keyboard coverage** use GTK-native roles, names, states,
  keyboard parity, bounded announcements, AT-SPI smoke artifacts, and manual
  Orca guidance for the major app surfaces.
- **Automation spine** exposes a documented, read-only D-Bus snapshot and
  action catalog for same-user smoke tools without exposing document text,
  note bodies, drafts, local-history contents, or private sidecar IDs.
- **GTK Lush** is an in-tree internal platform for hardened GTK4/Libadwaita
  patterns, proof helpers, and adoption experiments. It is useful contributor
  context even though it is not published as stable external crates.
- **Soft live-editor memory budget** reacts to untitled and growing buffers,
  evicts only clean inactive files that can be reloaded, and preserves active,
  modified, loading, saving, failed-load, or otherwise non-recoverable work.

## Installation

### Cominotti Flatpak

Install the current public Flatpak from the Cominotti remote:

```sh
flatpak install --user https://flatpak.cominotti.dev/lushtext.flatpakref
flatpak run dev.cominotti.lushtext
```

The `.flatpakref` and shared `.flatpakrepo` include the Cominotti public GPG
key, so public install instructions should keep normal GPG verification
enabled.

Manual remote setup is also supported:

```sh
flatpak remote-add --user --if-not-exists --from cominotti https://flatpak.cominotti.dev/cominotti.flatpakrepo
flatpak install --user cominotti dev.cominotti.lushtext
```

### From This Checkout

Build and install the Flatpak from the current source tree:

```sh
invowk cmd flatpak install
flatpak run dev.cominotti.lushtext
```

The Flatpak uses `org.gnome.Platform` 51 and the matching GNOME SDK.
`invowk cmd flatpak install` adds the user Flathub remote when needed and installs
missing runtime, SDK, and Rust SDK-extension dependencies before building.
Every checkout and worktree installs through one shared local repository,
`~/.local/share/lushtext-flatpak-install/repo`, so deleting a checkout never
leaves GNOME Software reporting "server has no summary file" for the
development build's `lushtext-origin` remote.
Both targets build a staged copy of what git sees in the checkout (tracked
files with your local edits, plus untracked files that are not ignored), so
build output and other ignored files never enter the Flatpak build.
Use `invowk cmd flatpak build` for a build-only check. After dependency changes, refresh
the vendored Cargo sources with:

```sh
invowk cmd flatpak cargo-sources
```

To refresh the lockfile itself, use `invowk cmd dev update-deps-cooldown`: it updates
under a 7-day publish-age cooldown at the 1.98.0 MSRV (it needs the Rust
1.100.0 toolchain for that), then regenerates `workspace-hack` and the vendored
sources, checks the workspace with Rust 1.98.0, and runs `cargo deny`.

Release, Cominotti repository, and Cloudflare Pages hosting details live in
[`docs/next/flatpak-packaging.md`](docs/next/flatpak-packaging.md) and
[`docs/next/cominotti-flatpak-hosting.md`](docs/next/cominotti-flatpak-hosting.md).

### Snap Status

An Ubuntu Snap scaffold exists at `snap/snapcraft.yaml`, but it is not ready
for users yet. LushText ships on the GNOME 51 runtime (GTK 4.24, Libadwaita
1.10, GtkSourceView 5.22) and keeps the GNOME 50 stack (GTK 4.22, Libadwaita
1.9, GtkSourceView 5.18 API floor, 5.20 at runtime) as its source floor, which
the Snap targets; Snapcraft's GNOME extension/content-snap support
must also support the `core26`/GNOME 50 platform before the scaffold can become
a real release build.

Check the current external gates without mutating Snap Store state:

```sh
invowk cmd snap readiness
```

When the Snap becomes buildable, the intended posture is strict confinement,
Unlisted visibility, and the `edge` channel first.

## First Run

1. Open a file with `Ctrl+O`, search recent documents from the header-bar Open
   button or `Ctrl+K`, launch `lushtext PATH` from a source/host install, or
   use `flatpak run dev.cominotti.lushtext PATH` from the Flatpak.
2. Add a workspace folder from the left sidebar to browse a project directory.
3. Use the workspace selector to choose `All workspaces` or one workspace.
4. Open the command palette with `Ctrl+Shift+P` to search files, note records,
   and commands.
5. Open **Main Menu > Keyboard Shortcuts** for the built-in shortcut reference.

## Preferences

Preferences are stored with GSettings under `dev.cominotti.lushtext`.
A change takes effect in every open window at once and is written to disk
shortly afterwards (at most once every half second, and at once when the last
window closes or the app quits), so opening a window and resizing or toggling
panels never waits for the settings file to be synced.

### Editor

- **Color Scheme** selects the base GtkSourceView style scheme. Dark variants
  are chosen automatically when GNOME is in dark mode.
- **Use System Monospace Font** and **Custom Font** control the editor's font
  and the monospace text of search results, the file peek, the minimap,
  Markdown code blocks and the note and history previews.
- **Background Opacity** adjusts editor and Markdown preview document
  backgrounds without making window chrome or side panels transparent.
- **Focus Mode** preferences set the target column width and optional
  typewriter scrolling.
- **Minimap** preferences control whether the document overview and long-line
  markers appear on supported files.
- **Use EditorConfig**, **Word Wrap**, **Tab Width**, **Insert Spaces Instead
  of Tabs**, **Show Line Numbers**, **Highlight Current Line**, and
  **Show Bookmark Gutter** control editing behavior and editor decorations.

### Workspace

- **Sidebar Width** chooses the `Small`, `Comfy`, or `Large` workspace sidebar
  preset.
- **Auto-Collapse Workspaces** collapses other workspace sections when focusing
  a folder.
- **Empty Folder Lookahead Cap** controls how many subdirectories LushText peeks
  into when deciding whether a folder should be marked `(Empty)`.
- **Show Hidden Files** reveals dotfiles in the sidebar, the command palette
  file index, and workspace search. The same switch is the main menu's
  `Show Hidden Files` check item and `Ctrl+Shift+H`.
- **Always Excluded Names** lists exact file or folder names that are never
  shown, indexed, or searched even with hidden files on. It ships with `.git`;
  add names with the entry row, remove them per row, or reset to the default.
  Workspace search keeps its own per-search `Hidden files` override, seeded from
  the switch each time the panel opens.

### Data

- **Data Format** checks LushText-owned app data for the current metadata
  format.
- **Rescan data formats** reruns that check from the Preferences dialog.
- **Update Data** appears only when supported older app data can be converted
  safely to the current format.
- **Preserved Drafts** lists unsaved changes LushText kept aside instead of
  restoring them (for example when the file changed on disk first). A summary
  row shows how many are kept, their total size, and whether that is over the
  suggested limit (128 drafts or 256 MiB); the newest 256 are listed. Each row
  shows the original file when known, when the changes were kept, and their
  size; **Open** puts them in a new untitled tab, and **Delete** removes them
  after a confirmation. **Delete All Preserved Drafts…** removes every listed
  draft after a confirmation that states the exact count and size; a draft
  kept after that dialog opened is not touched. LushText never deletes a
  preserved draft on its own: past the suggested limit it shows one status
  message pointing to **Review Preserved Drafts** (command palette), which
  opens this group. The group is hidden when nothing is set aside.
- **Orphaned History & Notes** lists saved local history, bookmarks, document
  notes, and folder notes whose original path no longer exists on disk (hidden
  when none exist). **Relink…** offers bounded advisory candidate matches when
  available or lets you choose the relocated file or folder manually, while
  preserving any existing destination note on conflict; **Delete** removes an
  orphaned entry after confirmation.
- **Pending Rename Migrations** lists interrupted or failed file/folder rename
  and `Move to Folder…` metadata migrations (hidden when empty), offering
  **Retry** and **Dismiss** per entry.

Advanced users can inspect or reset settings with:

```sh
gsettings list-recursively dev.cominotti.lushtext
gsettings reset-recursively dev.cominotti.lushtext
```

For Flatpak installs, run GSettings commands inside the sandbox:

```sh
flatpak run --command=gsettings dev.cominotti.lushtext list-recursively dev.cominotti.lushtext
flatpak run --command=gsettings dev.cominotti.lushtext reset-recursively dev.cominotti.lushtext
```

## Data, Privacy, and Reset

LushText keeps application state under `$XDG_DATA_HOME/lushtext` for source and
host installs. On typical systems this is `~/.local/share/lushtext`. Flatpak
installs keep app data inside the sandbox, normally under
`~/.var/app/dev.cominotti.lushtext/data/lushtext`.

Stored state can include document text:

| Path | Contains |
|------|----------|
| `session.json` | Open tabs, pinned state, cursor positions, and scroll offsets |
| `workspaces.json` | Saved workspace names and ordered folder sets |
| `recent-documents.json` | App-owned recent-document paths and timestamps |
| `drafts/` | Plain-text autosaved drafts for unsaved changes |
| `drafts/set-aside/` | Draft bodies kept byte-identically after leaving the draft journal (never deleted by LushText on its own; only a confirmed Delete or Delete All on `Preferences > Data` removes them) |
| `style-schemes/` | Generated opacity-aware GtkSourceView style schemes |
| `bookmarks/` | Saved-file bookmark metadata |
| `document-notes/` | Per-file document notes |
| `folder-notes/` | Per-folder note sidecars |
| `workspace-notes/` | Legacy-compatible folder-note sidecars from older releases |
| `local-history/` | Local-history snapshots for saved files |
| `migration-ledger.json` | Retryable sidecar and local-history migration work after in-app renames and moves |
| `recovery-quarantine/` | Preserved malformed or unsupported app-owned recovery metadata |
| `search-history.json` | Recent workspace search queries and options |
| `saved-searches.json` | Named saved searches |
| `replace-backup-journal/` | Temporary per-file undo journal for multi-file Replace All |
| `replace-backup.json` | Legacy temporary Replace All undo file, cleared with stale journal state |
| `format-upgrade-backups/` | Preserved app-data files and manifests from Convert or Start Fresh format actions |

From a source checkout, the safest reset entry point is:

```sh
invowk cmd dev clear-xdg --dry-run
invowk cmd dev clear-xdg
```

The target removes only LushText-owned XDG paths and the Flatpak app-private
directory, then resets the `dev.cominotti.lushtext` GSettings schema when
available. Close LushText before resetting state.

It lists every path it is about to delete and asks for confirmation first. Pass
`ASSUME_YES=1` (or `--yes` when calling `scripts/clear-lushtext-xdg.sh`
directly) for non-interactive use; without it, a non-TTY invocation refuses to
delete anything. `--help` prints usage and removes nothing.

Without a source checkout, close the app, remove the relevant app-data
directory, and reset GSettings if you also want preferences back at defaults.

## Flatpak Permissions

The Flatpak manifest grants host filesystem access because LushText is a local
workspace text editor that must open, save, search, rename, delete, and monitor
user-selected files and workspace folders across local paths, not only under
the home directory. It does not request network access.

Portal and sandbox diagnostics are intentionally observability-only for this
release line. `invowk cmd check flatpak-permissions` validates the source manifest,
and `invowk cmd smoke portal-sandbox` records runtime permission artifacts without
migrating LushText to portals-only access.

| Permission | Why it is used |
|------------|----------------|
| `--filesystem=host` | Open, save, search, rename, delete, and monitor user-selected local files and workspace folders across host paths |
| `--socket=wayland` | Native Wayland display support |
| `--socket=fallback-x11` and `--share=ipc` | X11 fallback support |
| `--device=dri` | GTK hardware-accelerated rendering |

The planned Snap uses strict confinement plus xdg portals instead. It declares
only the `home` and `removable-media` interfaces directly; paths outside those
locations must go through portals or surface a clear access error.

## Common Shortcuts

The built-in shortcut dialog is available in **Main Menu > Keyboard Shortcuts**.
Common accelerators include:

| Workflow | Shortcut |
|----------|----------|
| New file | `Ctrl+N` |
| Open file | `Ctrl+O` |
| Open recent documents | `Ctrl+K` |
| Save / Save As | `Ctrl+S` / `Ctrl+Shift+S` |
| Close tab | `Ctrl+W` |
| All Tabs (list and search the open tabs) | `Ctrl+Shift+O` |
| Print | `Ctrl+P` |
| Find / Find and Replace | `Ctrl+F` / `Ctrl+H` |
| Next / previous find match | `Ctrl+G` / `Ctrl+Shift+G` |
| Command palette | `Ctrl+Shift+P` |
| Workspace search | `Ctrl+Shift+F` |
| Workspace search next / previous match | `F4` / `Shift+F4` |
| Show / hide hidden files | `Ctrl+Shift+H` |
| Local History | `Ctrl+Alt+L` |
| Browse bookmarks / notes | `Ctrl+Alt+B` / `Ctrl+Alt+A` |
| Toggle / edit bookmark | `Ctrl+F2` / `Ctrl+Shift+F2` |
| Next / previous bookmark | `F2` / `Shift+F2` |
| Toggle minimap | `Ctrl+Shift+M` |
| Cycle invisible characters | `Ctrl+Shift+I` |
| Document properties | `F9` |
| Fullscreen | `F11` |
| Focus Mode | `Ctrl+Shift+F11` |
| Markdown preview-only mode | `Alt+P` |
| Zoom in / out / reset | `Ctrl++` / `Ctrl+-` / `Ctrl+0` |

## EditorConfig

LushText reads `.editorconfig` files from the opened file's directory upward.
Closer files take priority, and `root = true` stops the search.

| Property | Behavior |
|----------|----------|
| `indent_style` | `insert-spaces-instead-of-tabs` |
| `tab_width` | `tab-width` (clamped 1-12) |
| `indent_size` | `indent-width` (clamped 1-12) |
| `end_of_line` | Save-time line ending (`lf`, `crlf`, or `cr`) |
| `charset` | Save encoding for `utf-8`, `utf-8-bom`, `utf-16be`, and `utf-16le`; `latin1` is ignored rather than approximated |
| `trim_trailing_whitespace` | Save-time removal of trailing spaces and tabs |
| `insert_final_newline` | Save-time final-newline policy for non-empty documents |

`max_line_length` is not yet enforced. See
[`docs/next/editorconfig-future.md`](docs/next/editorconfig-future.md) for
planned follow-up work and remaining caveats.

## Notes, History, and Preview

Bookmarks and document notes require a saved file path. Folder notes require a
concrete workspace folder. `All workspaces` keeps the unified notes browser
available, but direct folder-note editing is enabled only when a concrete
workspace folder is selected.

Sidecars live under `$XDG_DATA_HOME/lushtext/bookmarks/`,
`$XDG_DATA_HOME/lushtext/document-notes/`, and
`$XDG_DATA_HOME/lushtext/folder-notes/`; older
`$XDG_DATA_HOME/lushtext/workspace-notes/` folder-note sidecars remain
legacy-compatible. **Save As** starts a new file-backed identity, while sidebar
renames inside LushText migrate file-backed and folder-note sidecars.

Local history is available for saved files. It captures a baseline when a clean
saved document first becomes modified, captures additional modified-session
snapshots at a bounded cadence, and records successful save-boundary snapshots.
Files above 16 MiB use save-boundary capture only, and files above 64 MiB
disable local history. Each file keeps its newest 64 snapshots and the store
its newest 256.

Markdown preview is available for Markdown files from **Main Menu > Markdown
Preview** or `Alt+P` for preview-only mode. Canonical sample content lives in
[`samples/markdown-test.md`](samples/markdown-test.md). Document alerts (a file
changed on disk, a restored draft, a load error) stay visible above the preview
in preview-only mode, with the same buttons as in the editor.

The preview renders in bounded slices so a long document never blocks the UI,
and a large table, list, code block, blockquote, or definition list is rendered
completely across those slices as one continuous block. When a single unit is
too dense to render — one enormous paragraph, heading, or table row — only that
unit is replaced by an in-place marker; its siblings and the rest of the
document still render, and the preview reports that it completed with a count of
simplified units. A very large table or code block keeps its existing behavior
of being replaced by one summary widget naming its true size. Whole-document
ceilings (4 MiB of source, 50,000 parser elements, 128 levels of nesting) still
stop the preview and say so.

## Building from Source

### Dependencies

- Rust 1.98.0+ (the pinned toolchain is 1.98.0, the compiler the GNOME 51 SDK ships)
- GTK4 development libraries
- Libadwaita development libraries
- GtkSourceView 5 development libraries
- GLib development tools (`glib-compile-schemas`)

On Fedora:

```sh
sudo dnf install gtk4-devel libadwaita-devel gtksourceview5-devel glib2-devel
```

On Ubuntu/Debian:

```sh
sudo apt install libgtk-4-dev libadwaita-1-dev libgtksourceview-5-dev libglib2.0-dev
```

Prepare the full local development environment, including Flatpak runtime/SDK
dependencies, Blueprint tooling, headless GTK test helpers, and desktop
debugging tools:

```sh
invowk cmd dev tools
```

On Fedora Toolbx this uses `sudo dnf install`. It does not layer packages onto
a Silverblue host unless `LUSHTEXT_DEV_TOOLS_ALLOW_RPM_OSTREE=1` is set.

### Common Developer Commands

```sh
invowk cmd build             # Release build
invowk cmd build debug       # Debug build
invowk cmd run               # Debug build + fresh GNOME desktop staging
invowk cmd test              # Unit + integration + widget tests
invowk cmd fmt               # Apply rustfmt everywhere, including widget tests cargo fmt cannot reach
invowk cmd check             # fmt + all-feature Clippy + fast policy audits (+ clean-tree stamp)
invowk cmd verify pre-commit        # repo static pre-commit gate
invowk cmd check json-schemas      # validate all 18 persistent v1 KIND_* CUE schemas & fixtures
invowk cmd smoke ui          # Pre-build once + run accessibility, visual, and visual-geometry smokes
invowk cmd check smoke-proof # Verify branch-level live smoke freshness (zero-Cargo on non-visual diffs)
invowk cmd verify fast # check + bins check + strict rustdoc + bench --no-run
invowk cmd verify local      # Full local CI parity (docs-only fast path, auto-selected smokes)
invowk cmd dev install-hooks
```

Fast local commands (`check fmt`, `check pkg`, `test pkg`, `test unit`, `test fast`,
`build fast`, and `blueprint generate`) define scoped `watch` patterns so
`invowk cmd -W <command>` re-runs on relevant edits, and `invowk completion <bash|zsh|fish> --alias <name> --prefix "cmd"` generates wrapper shell completions.

`invowk cmd run` asks any already-running LushText instance to quit before launching
the freshly built debug binary. If the existing app refuses to close, the
launcher fails instead of activating stale code.

Run `invowk cmd dev install-hooks` once per checkout to configure the repo-managed
hooks in `.githooks/`. `.githooks/pre-commit` runs `invowk cmd verify pre-commit` (reusing a
30-minute clean-worktree `git write-tree` stamp when `invowk cmd check` already
passed on that exact tree), except that a commit touching only documentation
(`docs/`, `openspec/`, `.claude/`, `.agents/`, root `*.md`) skips the Clippy
step (`invowk cmd verify pre-commit-docs`). `.githooks/pre-push` runs `invowk cmd check smoke-proof`
so UI branches cannot be pushed without fresh smokes (`invowk cmd smoke ui`);
`invowk cmd check` always runs the full static gate.

Local mutation runs (`invowk cmd mutants smoke|diff|full`), the proof-strength
worktree and the Flatpak builder state keep their build trees outside the
checkout, in the build cache root `~/.cache/lushtext-build`
(`LUSHTEXT_BUILD_CACHE` or `XDG_CACHE_HOME` move it; `scripts/build-cache.sh`).
Mutation runs use a small host-wide pool of in-place slots there and exit with
status 75 when every slot is busy. `invowk cmd cache prune` removes the
directories of checkouts that no longer exist.

On a workstation shared by several agents or terminals, run heavy commands
through `scripts/heavy.sh -- <command>` (commands that admit their own memory
scopes, such as `invowk cmd test`, `invowk cmd mutants *`, `invowk cmd kani` and
`invowk cmd kani proof-strength`, through `scripts/heavy.sh --envelope <size> --
<command>`), timing measurements through
`scripts/measure.sh -- <command>`, and waits through `scripts/wait-for.sh`; they
implement the lock protocol in `.agents/rules/verification-runs.md`
("Shared-machine agent work"), and `invowk cmd check agent-helpers` self-tests them.
Programme changes run one agent per stage through the versioned workflow
`.claude/workflows/programme-change.js`, with tested helpers for
implementation slots (`scripts/impl-slots.sh`), append-only tree-keyed gate
records (`scripts/gate-trees.sh`), the drain-first quiet gate of timing verdicts
(`scripts/quiet-gate.py`) and fast-lane eligibility
(`scripts/check-fast-lane.py`); `invowk cmd check workflow-scripts` checks the
workflow scripts and runs their stub-agent harnesses. The rules are in `.agents/rules/parallel-agent-work.md`.

### UI Templates

UI templates are authored in Blueprint (`resources/ui/*.blp`). The generated
GtkBuilder XML files (`resources/ui/*.ui`) stay committed and remain the
runtime GResource inputs for direct Cargo, Meson, Flatpak, and Snap builds.
Do not hand-edit generated `.ui` files; edit the matching `.blp`, then run:

```sh
invowk cmd blueprint generate
invowk cmd check blueprint
```

## Contributor Map

Cargo workspace:

- `crates/lushtext-build-support` - build-script helper crate.
- `crates/lushtext-model` - pure GTK-free domain types and verified policy.
- `crates/lushtext-services` - GTK-free application services and I/O adapters.
- `crates/lushtext-ui` - GTK widgets consuming `lushtext-model` and `lushtext-services`. Its main-window adapter keeps pure responsive policy in
  `ui/window/geometry/policy.rs`, keeps draft intent epochs in
  `ui/window/drafts/`, bounds progressive tab restoration in
  `ui/window/session_restore/`, composes each window in bounded stages
  (build whole, realize and present in one dispatch, reveal the staged
  content in one dispatch after the first frame) in
  `ui/window/composition/`, and divides note workflows across the private
  `ui/window/notes/` role home. The Markdown preview
  adapter is likewise split under `ui/markdown_preview/` into behavior-neutral
  workflow siblings (`images.rs`, `tables.rs`, `code_blocks.rs`, `links.rs`,
  plus `continuation.rs` for the generation-owned
  cross-turn projection state and `text_flow.rs` for its stateless text-flow
  primitives) around the render-orchestration `mod.rs`. Recycled workspace
  row wiring is split under `ui/sidebar/workspace_section/` into
  `row_factory.rs`, `row_accessibility.rs`, and `context_menus.rs`. The workspace
  tree workflow follows the workflow-readability convention with a **nested** role
  home: `ui/sidebar/mod.rs` is its narrative facade, `policy.rs`, `evidence.rs`, and
  `seams.rs` sit beside it, and the per-section coordination roles
  (`scan_admission.rs`, `scan_execution.rs`, `refresh_execution.rs`,
  `folder_execution.rs`, `file_execution.rs`, `move_execution.rs`, `peek_execution.rs`,
  `reorder_execution.rs`, `watch.rs`) live in `workspace_section/`. Plain policy
  for weighted disposal and workspace search lives in
  `crates/lushtext-model/src/{workspace/workspace_search.rs,document/plain_disposal.rs}`, while the
  workspace tree workflow's own pure policy — per-store scan ownership,
  workspace-save generations, close guards (`in_flight_membership_ops`),
  inline-rename intent, `Move to Folder…` target validation, and the
  confirmed-delete identity verdict — lives beside that workflow in
  `ui/sidebar/policy.rs`.
  The Browse Notes and command palette rows draw their text with
  `ui/row_text/` (`LushtextRowText`, a label-role widget measured without
  shaping when its font covers the text), retire their rows in bounded turns
  outside the input dispatch through `ui/list_retirement.rs`, and the notes
  browser lists a large first result in a few frames through
  `ui/list_growth.rs`; the pure planning behind both is in
  `crates/lushtext-model/src/budgets/list_budget.rs`.
- `crates/lushtext` - thin binary entry point plus integration tests.
- `crates/gtk-lush/` - governed `0.0.0` GTK Lush family crates for extracting
  reusable GTK4/Libadwaita patterns. These are functional in-tree APIs, not
  stable external dependencies. `gtk-lush-widgets::ViewportSliceBin` is what
  keeps the workspace sidebar's file tree virtualized inside the sidebar
  scroller, so directories of any size render every row instead of stopping
  at `GtkListView`'s 200-widget realized cap.
- `crates/gtk-axioms` - workspace verification crate (`gtk-lush-axioms`) outside
  the GTK Lush family that holds an isolated probe, the `axiom_probes` runner,
  and a unified runnable sample (`sample --axiom <id>`) for each GTK behaviour
  LushText designs rely on (the GTK axiom ledger), so each belief about GTK
  can be watched on a desktop (`invowk cmd gtk-axioms sample --axiom <id>`) and checked
  headless (`invowk cmd gtk-axioms`) without building LushText.
- `crates/gtk-lush-adoption-lab` - maintained second-consumer GTK app for GTK
  Lush adoption validation.
- `crates/cargo-gtk-proof` - workspace visual proof tool outside the GTK Lush
  family.
- `workspace-hack` - generated cargo-hakari crate for unified dependency
  features.

Inside that layering, one *workflow* — a single user-initiated operation with
ordered stages, such as save, workspace search, or draft recovery — is arranged by
role so its whole story stays in one place:

- a **narrative facade** (the workflow's public module surface) that narrates the
  ordered stages, delegates each one, and names every point where control resumes
  from an idle drain, timer, or worker completion;
- **seam value objects** for identity/freshness/intent bundles that cross two or
  more boundaries, constructed once at the entry point and validated as a unit;
- co-located pure **`policy.rs`** with no GTK-family imports, which keeps it in
  mutation-testing scope wherever its workflow lives;
- **coordination** modules named for the job they do (`admission`, `execution`,
  `retirement`, `watch`, `journal`), optionally prefixed with the stage order
  served when one workflow owns several stage orders that need the same role;
- one typed **`evidence.rs`** surface that is the workflow's observable state:
  tests read it, and the read-only D-Bus automation snapshots project from it
  without changing the exported contract.

`crates/lushtext-ui/src/ui/search_panel/` is the first workflow arranged this
way, the reference example, and the first migrated end to end: `mod.rs` narrates
the search and Replace All stages, `policy.rs` holds the pure single-flight,
retirement-budget, preview-freshness, and Replace All admission policy (plus
the skip report wording and the Open and Replace in Editor translation),
`execution.rs`/`retirement.rs`/`replace_execution.rs`/`replace_admission.rs`/`journal.rs`
are its coordination jobs — `journal.rs` owning the durable, generation-guarded undo
record that Undo restores from — and `evidence.rs` is the surface its widget
tests and the `window.content_search` automation snapshot both read.

`crates/lushtext-ui/src/ui/command_palette/` is the second: `mod.rs` narrates
*two* stage orders — the query flight and the incremental file-index mutation —
with all eight of their control-flow inversions named,
`query_execution.rs`/`index_admission.rs`/`index_execution.rs`/`retirement.rs`
are its coordination jobs, and `evidence.rs` backs both its widget tests and the
`window.command_palette` automation snapshot. It is also where the facade line
budget became normative, at 370 physical lines.

`crates/lushtext-ui/src/ui/editor_page/save/` is the third, and the first
migrated on a path that replaces the user's file bytes: `mod.rs` narrates Ctrl+S,
Save As, and close-with-changes with all five of their control-flow inversions
named, `admission.rs` owns the compact queue and its shared byte budget,
`execution.rs` owns buffer capture and the durable write, and `policy.rs` holds
the admission accounting plus the `QueuedSaveTicket` seam whose predicate decides
whether a queued save still describes its editor. It is also the first workflow
to keep its roles in a **per-workflow subdirectory**, because `ui/editor_page/`
hosts eight workflows and the `policy.rs` and `evidence.rs` names are fixed at
one each per workflow; a workflow-prefixed policy file would leave the
`ui/**/policy.rs` mutation scope.

`crates/lushtext-ui/src/ui/editor_page/load/` and
`crates/lushtext-ui/src/ui/editor_page/buffer_replacement/` follow the same
shape as the second and third adopters of that per-workflow subdirectory. The
buffer-replacement one is worth reading for the smallest complete example: a
168-line facade narrating one stage order, one `execution.rs`, and a `policy.rs`
holding the decisions that keep a half-replaced document from ever being visible.
The direct-versus-sliced threshold and the paragraph-boundary arithmetic it
depends on stay cross-cutting in `crates/lushtext-model/src/document/buffer_replacement.rs`, called by three
owning workflows and copied by none — a forked shared limit can drift while both
copies still read as correct.

`crates/lushtext-ui/src/ui/window/notes/` is worth reading for the two things
it adds. It is the first migrated workflow whose roles sit **flat** in a
directory under `ui/window/` — the migrated siblings there all took per-workflow
subdirectories, which left the `policy.rs` and `evidence.rs` names free — and it
is the clearest example of the fourth category: `browser.rs`, `menu.rs`,
`chrome.rs`, and `targets.rs` are **called presentation surfaces**, which carry
*no* role. A module that only projects the workflow onto widgets is outside the
role taxonomy, takes none of its names, and owns no `policy.rs` or `evidence.rs`;
it is recorded in its own module doc and in the workflow's matrix row. `mod.rs`
narrates five stage orders in 178 lines, `journal.rs` owns the sidecar migration
ledger whose control resumes **in a later app launch**, and `seams.rs` holds a
freshness ticket that is phantom-typed by flight so one coordinator's generation
cannot be validated against another's state.

Four smaller workflows are worth reading together, because they show what the
convention looks like when a workflow is *simple*.
`crates/lushtext-ui/src/ui/window/print/` narrates one stage order with **no
inversion at all** in 105 lines — `PrintOperation::run` blocks on the native
dialog and returns to the same call, so nothing resumes elsewhere and no
generation counter is needed. `crates/lushtext-ui/src/ui/search_bar/` has
exactly **one** inversion, GtkSourceView's asynchronous match scan, and a
`policy.rs` that owns every word the match counter and the screen reader say.
`crates/lushtext-ui/src/ui/window/notifications/` is the workflow every *other*
workflow finishes in, with `ui/status_bar/` and `ui/info_bar/` as called
presentation surfaces. `crates/lushtext-ui/src/ui/window/encoding/` is the
opposite extreme for a "simple" row: three stage orders, one of which leaves the
GTK thread twice and rechecks the same freshness triple at all three of its
resumption points, including inside a confirmation dialog the user can leave open
while they keep typing.

All four were recorded by the census as owning **no** pure policy, and all four
own a `policy.rs`. Probing an adapter for separable decisions before accepting
that conclusion is a requirement of the convention precisely because "the census
said none" keeps turning out to be wrong.

The convention is normative in
[`.agents/rules/workflow-convention.md`](.agents/rules/workflow-convention.md),
with the ordered procedure in the `lushtext-workflow` agent skill. Per-workflow
status, owned pure policy, seam value objects, and risk tiers live in
[`docs/workflow-readability-matrix.md`](docs/workflow-readability-matrix.md), and
`invowk cmd check workflow-boundaries` checks conformance — including that every module
in a migrated role home is declared by its row and that the externally reachable
`*_for_test` count stays within the recorded ceiling. The migration programme is
closed; its rationale, measured baseline, and deferred work are recorded in
[`docs/next/workflow-readability.md`](docs/next/workflow-readability.md).

The formal-verification programme — its phases, GTK and POSIX axiom ledgers,
draft-journal invariants, and deferral inventory — is recorded in
[`docs/next/formal-verification.md`](docs/next/formal-verification.md). Its
primary maintained verifier is [Kani](https://github.com/model-checking/kani):
`#[cfg(kani)]` harnesses beside the code they check prove the slice-bin geometry
and feedback loop (`gtk-lush-widgets`), `GenerationGate` and `RestState`/`rests_at_lower`
primitives (`gtk-lush-settle`, `gtk-lush-viewport`), the held-typing buffer and
dispositions (`held_input`), single-flight core transitions
(`single_flight::core`), the draft journal's decision core under crashes and
restarts (with one window and with two windows of one application, including
draft-id claim and orphan-cleanup ownership), and the
durable-write and Replace All protocols' crash atomicity, plus the pure policies with the
longest visual-bug and data-safety history: the live editor-memory budget, the
minimap fit functions, the adaptive-shell layout and breakpoint, the
workspace-sidebar width presets, the side-by-side preview-width clamp, and the
document scale policy (its monotonicity, the GTK-matching paragraph-boundary
function and slice choice, the paragraph profile's independence of slicing,
and the edit-time paragraph watch against recomputation), and persistence
v1 policies (draft backing freshness, local-history retention, legacy
converter chains, and `.instance.lock` admission in `core-persistence-policies`).
`invowk cmd kani` runs them with the pinned Kani version; ordinary builds and tests
need no Kani install. CI runs every shard of the lane weekly and on dispatch,
and the fast shards gated `pull-request` (among them `widgets-geometry` and
`core-geometry-policies`) on every pull request, within per-shard wall-time and
memory budgets measured on the CI runner and recorded in
`scripts/kani-shards.py`. Three measured, local-only evaluations kept Kani as
the core bit-precise prover and motivated two promoted complementary lanes: Quint vs TLA+
([`docs/next/formal-verification-quint-vs-tlaplus.md`](docs/next/formal-verification-quint-vs-tlaplus.md)),
Verus on unbounded claims
([`docs/next/formal-verification-verus.md`](docs/next/formal-verification-verus.md)),
and complementary ESBMC / shared-model `stateright` + `loom` / ASan+LSan lanes
([`docs/next/formal-verification-complementary-lanes.md`](docs/next/formal-verification-complementary-lanes.md)),
still reproducible for remaining evaluation targets through `invowk cmd formal eval` (`invowk cmd kani formal-eval` alias)
over disposable models in `formal/evaluation/`. A surgical Miri UB lane
(`invowk cmd formal miri`, `.github/workflows/miri.yml`) complements Kani on unsafe
AVX2 scans (`+avx2,+popcnt` anti-false-green guard) and pure model/service cores
under Stacked and Tree Borrows, and the promoted Track B2 lanes in `formal/models/`
(`invowk cmd formal stateright`, `invowk cmd formal loom`, `.github/workflows/formal-concurrency.yml`)
check the live `draft_service::journal_model` state space (`stateright 0.31.0` via the
non-shipping `formal-models` feature) and `gtk-lush-tasks` wakeup/slab/unwind
protocol (`stateright 0.31.0` + `loom 0.7.3`) inside an isolated excluded Cargo workspace.

Kani proves the pure cores; shell conformance checks that the imperative code
driving them obeys them. A test-only tap at the one protocol loop and at every
fallible filesystem call records each action and injects faults and crashes,
and `crates/lushtext-services/src/instrumentation/conformance/` replays the real
durable-write primitives (`write_shell.rs`), draft journal (`draft_service.rs`),
Replace All files/backup (`replace_shell.rs`), and local-history store
(`local_history.rs`) through their proven cores and shared/reference models
after every action (an exhaustive enumeration in `invowk cmd test`, generated
properties `shell_conformance_write.rs`, `shell_conformance_drafts.rs`,
`shell_conformance_replace.rs`, and `shell_conformance_local_history.rs` plus
their reach tests in `invowk cmd test prop`).

`invowk cmd kani proof-strength` measures how much of each Kani-checked module the
proofs actually pin: it runs cargo-mutants' mutants of the module against its
Kani harnesses and against the tests, and reports the kill rates of both; see
[`docs/mutation-testing.md`](docs/mutation-testing.md). It is a local
measurement lane, not a gate.

Automation surfaces are documented in [`docs/automation.md`](docs/automation.md)
and [`docs/automation-reference.md`](docs/automation-reference.md). The
developer/agent client is `scripts/lushtext-automation.py`.

GTK Lush governance lives in
[`crates/gtk-lush/GOVERNANCE.md`](crates/gtk-lush/GOVERNANCE.md), with the
umbrella vision in [`docs/next/gtk-lush.md`](docs/next/gtk-lush.md). Adoption
evidence lives in [`docs/gtk-lush-adoption/`](docs/gtk-lush-adoption/). Use the
family-specific checks when touching that area:

```sh
invowk cmd check gtk-lush-policy
invowk cmd gtk-lush adoption
invowk cmd gtk-lush doctests
invowk cmd gtk-lush examples
invowk cmd gtk-lush msrv
invowk cmd gtk-lush api-advisory
invowk cmd gtk-axioms                        # every GTK axiom probe + sample --check, headless (GTK_LUSH_AXIOMS_INCLUDE_SLOW=0 skips slow probes)
invowk cmd gtk-axioms sample --axiom A9         # watch one axiom on your desktop (CHECK=1: headless verdict)
invowk cmd gtk-axioms runtimes               # local only: rerun the samples inside installed GNOME SDKs, with a per-SDK summary (GTK_AXIOMS_ONLY=A28,A79 for a subset)
```

On any GTK or Libadwaita version change, run `invowk cmd gtk-axioms` first: a failing
probe is an axiom change to review against its dependent designs before
anything else (`.agents/rules/build.md`, "GTK Axioms and Toolkit Updates").

## Testing and Proof

The normal local baseline is:

```sh
invowk cmd test
invowk cmd check
```

Widget tests require a display server; the repo runner uses the private
headless Mutter path for deterministic full-suite runs. Every private test
session starts through one session helper (`scripts/headless-session`, the
`gtk-lush-session` binary of `gtk-lush-proof-harness`): it gives the session a
private, monitored system bus, so no test reaches the host's RealtimeKit or
Bluetooth daemons, quiet media only where a screenshot needs them, and an
AT-SPI bus only in accessibility sessions. A session that touched the host
fails with `SESSION-HYGIENE:` lines and status 93, and `invowk cmd check session-hygiene` keeps every lane on the helper. CI splits the widget
suite into the shards of `scripts/widget-shards.py`, one job each; `invowk cmd check widget-shards` fails when a widget test belongs to no shard or to two,
and `invowk cmd test widget-shard --shard <shard>` reproduces one. Locally,
`invowk cmd test` and `invowk cmd test widget` run those shards in parallel, each in its
own memory-capped headless session (needs a systemd user manager), and end
with a per-shard summary; `WIDGET_PARALLEL=0` runs the whole suite in one
serial session instead. A widget failure seen only on CI is reproduced first
with `scripts/ci-image-widget-test.sh`, which runs the widget binary built
here in the CI widget job's own image under a CPU limit (Docker;
`.agents/rules/build.md`, "CI image lane"). For host-sensitive
risks that the widget harness cannot honestly prove, use the smoke lanes in
[`docs/end-user-coverage.md`](docs/end-user-coverage.md), including visual,
automation, crash-recovery, portal/sandbox, accessibility, and performance
smoke coverage.

Responsiveness with long-line documents is measured by `invowk cmd smoke responsiveness` (`RESPONSIVENESS_TIER=quick|full`): it builds a separate
measurement binary with the smoke-only `responsiveness-probes` feature into
`target/responsiveness/` (`invowk cmd smoke responsiveness-build`), runs it headless on
synthetic fixtures from `scripts/generate-long-line-fixtures.py`, and reports
main-loop stalls, frame gaps and input-to-frame latency against the budgets in
`crates/lushtext-model/src/budgets/responsiveness_budget.rs`. It runs nightly and on demand, never as a
pull-request gate, and is not part of `invowk cmd smoke end-user`; the measured
values live in [`docs/next/long-line-documents.md`](docs/next/long-line-documents.md).

Every test lane runs under `scripts/with-temp-scope.sh`, which gives it a
private `TMPDIR`, removes it afterwards, and fails the run with `TEMP-LEAK:` if
anything was left behind; the widget harness additionally gives each per-test
child process its own temporary directory and removes it when the child exits.
The widget and GTK axiom runners scan the output they stream for warnings
without storing it: a bounded stage keeps an exact count of unexpected lines
and the first 64 KiB of them, so a test that floods warnings fails with that
count instead of filling `/tmp`.
Tests never touch your real LushText data: every widget-test process points
`LUSHTEXT_DATA_DIR` and the XDG base directories into that temporary directory
before any test runs, and in test builds the app-data path resolver panics
rather than resolve into `~/.local/share/lushtext`, the other XDG directories
under your home, or the Flatpak's `~/.var/app/dev.cominotti.lushtext`.

Benchmarks cover performance-sensitive service code such as bounded command
palette ranking and cancellation, fuzzy search, file indexing, directory
scanning, save admission, Markdown planning, workspace-search ownership,
result retirement, editor residency, and encoding analysis. The palette guide
lives in [`docs/benchmarks/search-pipeline.md`](docs/benchmarks/search-pipeline.md),
and the cross-pipeline resource evidence lives in
[`docs/benchmarks/bounded-interactive-pipelines.md`](docs/benchmarks/bounded-interactive-pipelines.md):

```sh
invowk cmd bench
invowk cmd bench report
```

Benchmarks seed their data through test-only fixture helpers, so a direct
Cargo invocation needs the feature: `cargo bench -p lushtext-ui --features test-utils`.

## Tech Stack

| Component | Technology |
|-----------|------------|
| Language | Rust 1.98.0+, Edition 2024 |
| GUI | GTK4 0.11 + Libadwaita 0.9 + GtkSourceView 5 0.11 |
| Config | GSettings |
| Build | Cargo workspace + Invowk (`invowkfile.cue`, dev), Meson (Flatpak/installed) |
| Toolkit | Ships on the GNOME 51 runtime (GTK 4.24, Libadwaita 1.10, GtkSourceView 5.22); source floor GNOME 50 (GTK 4.22, Libadwaita 1.9, GtkSourceView 5.20) |
| Packaging | Flatpak (`org.gnome.Platform` 51); Snap scaffold in preparation (GNOME 50 platform) |
| License | GPL-3.0-or-later |

## License

LushText is licensed under the
[GNU General Public License v3.0 or later](https://www.gnu.org/licenses/gpl-3.0.html).
