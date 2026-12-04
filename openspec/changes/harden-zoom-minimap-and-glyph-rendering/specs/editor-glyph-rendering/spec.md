# Spec Delta: editor-glyph-rendering

## MODIFIED Requirements

### Requirement: Main editor font metrics are scoped and safe
The system SHALL apply the selected editor font through a main-editor-specific metric contract using `WrapMode::WordChar` when word wrap is enabled. Editor-only line-height guards MUST NOT leak into minimap, sidebar, or other auxiliary monospace surfaces.

#### Scenario: Selected monospace font still applies
- **WHEN** the user selects a custom editor font or zoom level
- **THEN** the main editor applies that effective font through its editor surface class
- **AND** the editor remains visually monospaced even though `GtkTextView:monospace` is disabled

#### Scenario: Editor line-height protects top ink
- **WHEN** the main editor renders Adwaita Mono at the default font size
- **THEN** the editor line box leaves enough room for upper bracket ink
- **AND** normal editor row spacing remains compact

#### Scenario: Auxiliary monospace surfaces keep their own metrics
- **WHEN** the minimap, file tree, labels, or other widgets use `.monospace`
- **THEN** they do not inherit the main editor's line-height guard
- **AND** their existing compact layout contracts remain unchanged

#### Scenario: Long unbreakable tokens wrap cleanly at high zoom
- **WHEN** word wrap is enabled and a line contains a long unbreakable URL or identifier wider than the zoomed viewport
- **THEN** the editor uses `WrapMode::WordChar` to wrap the token within the right margin
- **AND** no word overflows or clips past the editor right edge

### Requirement: Every font-following surface takes the zoom through its class
Zoom-following document surfaces SHALL register with `ui/font_zoom.rs` on creation to track `zoom-level` via preloaded CSS classes without provider reloads and queue `queue_allocate()` on zoomed mapped `GtkTextView`s. Sidebar chrome `.monospace` labels SHALL use unzoomed custom-font registration, and `GtkSourceMap` MUST NOT register with `font_zoom`.

#### Scenario: A widget created after a zoom step takes the current size
- **WHEN** the user zooms to 130 % and renders a new tab, Markdown preview, or file peek body
- **THEN** those zoom-following document surfaces receive the `130%` zoom class on creation and compute the zoomed font size

#### Scenario: The default state is unchanged
- **WHEN** the system font is used at 100 %
- **THEN** document code blocks and previews keep GTK's default monospace font, the minimap keeps its `BuilderBlocks` pixel size, and the editor keeps the system family with its line-height guard

#### Scenario: Focus Mode margins follow the zoom as on main
- **WHEN** Focus Mode is active and the user zooms from 100 % to 130 %
- **THEN** the editor's readable-column margins recalculate from the zoomed Pango character width and match `main` at 130 %

#### Scenario: No monospace widget is left unregistered at run time
- **WHEN** a window with a populated search panel, file peek, Markdown preview, notes browser, local-history browser, and Line Inspector is walked
- **THEN** every managed `.monospace` or `TextView:monospace` widget is registered in either the zoom-following set or the unzoomed chrome set, while `GtkSourceMap` is never registered in `font_zoom` and carries zero `lushtext-font-*` or `lushtext-chrome-font-*` classes (keeping only `libgtksourceview-5`'s native `.monospace` overridden by `.minimap-view`)

#### Scenario: An unregistered monospace widget fails the policy check
- **WHEN** application code adds `.monospace` or `TextView:monospace` outside `ui/font_zoom.rs`'s explicit helpers
- **THEN** `invowk cmd check font-zoom-registration` fails and names the call site

#### Scenario: Minimap and sidebar chrome stay decoupled from document zoom
- **WHEN** global zoom changes to `200%` or `400%`
- **THEN** search-panel result labels and file-peek path headers keep their unzoomed font size without overflowing the sidebar
- **AND** the minimap remains completely unaffected by `zoom-level` and custom font classes

#### Scenario: Registering GtkSourceMap with font zoom fails policy and runtime checks
- **WHEN** code attempts to register `sourceview5::Map` in `ui/font_zoom.rs`
- **THEN** the static policy check and runtime/widget guards reject the registration

## ADDED Requirements

### Requirement: GPU glyph rendering avoids top-stroke clipping across zoom levels and fonts
The application SHALL configure display-wide `GtkSettings` (`gtk-font-rendering = Manual` and `gtk-hint-font-metrics = true`) on startup so GPU glyph atlas allocation matches hinted glyph bitmaps and prevents upper-stroke clipping across zoom levels and fonts.

#### Scenario: Adwaita Mono at 110% and 12pt preserves full top ink under Vulkan and GL
- **WHEN** LushText renders `Adwaita Mono` at `110%` zoom (`12.1pt`) or `12.0pt` under `GskVulkanRenderer` or `GskGLRenderer`
- **THEN** uppercase letters (`R`, `E`, `D`, `T`, `P`), brackets, and accented characters (`Á`, `Ã`) retain full upper-bar ink parity with `GskCairoRenderer`
- **AND** no top pixel row is clipped by the GPU glyph atlas

#### Scenario: Other monospace fonts avoid GPU atlas clipping across zoomed sizes
- **WHEN** `DejaVu Sans Mono`, `Noto Sans Mono`, `JetBrains Mono`, or `Liberation Mono` renders across `7.0pt–24.0pt` (including `11.5pt` and `21.5pt`) under Vulkan or GL
- **THEN** top horizontal strokes remain intact with zero clipped glyphs

#### Scenario: GPU glyph regression smoke catches atlas clipping that Cairo misses
- **WHEN** the GPU glyph verification check runs across `[80, 100, 110, 120, 150]`% zoom on a supported GPU renderer
- **THEN** it fails if any upper glyph stroke loses ink relative to its bottom stroke or Cairo reference
- **AND** hosts lacking a GPU renderer report an explicit `unsupported-host` skip instead of claiming GPU coverage from Cairo
