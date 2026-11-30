// SPDX-License-Identifier: GPL-3.0-or-later

//! Command palette service — fuzzy matching, file indexing, and command registry.
//!
//! This module stays GTK-free and fully unit-testable. The implementation is
//! split by workflow so file indexing, command registry maintenance, and fuzzy
//! scoring can evolve independently without one giant service file.

mod category;
mod charge_scope;
mod commands;
mod fuzzy;
pub mod fuzzy_query;
mod grouped;
mod index;
mod notes;
mod runtime;
#[cfg(any(test, feature = "test-utils"))]
pub mod workspace_index_fixture;

pub use category::{
    CategoryRanking, CategorySearchInput, PALETTE_CATEGORY_CANDIDATE_BYTES, category_search,
};
pub use commands::{
    NoteCommandSection, all_commands, is_note_command, note_command_section, search_all,
    search_commands, search_non_note_commands, search_note_commands,
    search_note_commands_for_section, search_open_files,
};
#[cfg(feature = "property-tests")]
pub use commands::{
    OpenFileSelectionEvidence, merge_sorted_for_property_test,
    open_file_selection_equivalence_for_property_test,
};
pub use fuzzy::{PALETTE_CANCEL_CHECK_INTERVAL, compare_palette_rank, fuzzy_score};
pub use grouped::{GroupedSearchInput, grouped_search, hidden_matches};
pub use index::{
    FileIndex, FileIndexBuildCoordinator, FileIndexBuildCoordinatorSnapshot, FileIndexBuildMetrics,
    FileIndexBuildOutcome, FileIndexBuildRequest, FileIndexBuildStart, FileIndexTruncationReason,
    INDEX_INCREMENTAL_GROWTH_DIVISOR, IndexedFile, MAX_FILE_INDEX_BUILD_RETAINED_BYTES,
    MAX_FILE_INDEX_RETAINED_BYTES, MAX_INDEXED_DIRECTORIES, MAX_INDEXED_FILES, OpenTabExclusion,
};
pub use index::{FileIndexMutationBatch, FileIndexMutationLedger};
#[cfg(any(test, feature = "test-utils"))]
pub use index::{OwnedIndexedFile, reference};
#[cfg(test)]
pub use notes::load_note_entries_for_scope;
pub use notes::{
    ByteRefusal, MAX_PALETTE_NOTE_CONSTRUCTION_BYTES, MAX_PALETTE_NOTE_RETAINED_BYTES,
    MAX_PALETTE_NOTE_SIDECAR_PATH_BYTES, MAX_PALETTE_NOTE_TEXT_BYTES, NoteSourceLimits,
    NoteSourceMetrics, NoteSourceRefreshCoordinator, NoteSourceRefreshCoordinatorSnapshot,
    NoteSourceRefreshRequest, NoteSourceRefreshStart, NoteSourceTruncationReason, NotesBrowserMode,
    NotesBrowserQueryCoordinator, NotesBrowserQueryRequest, NotesBrowserQueryResult,
    NotesPaletteError, PALETTE_NOTE_SOURCE_LIMITS, PaletteNoteSourceLoad, PaletteNoteSourceOutcome,
    admit_synthetic_note_bodies_for_benchmark, bookmark_display_label, build_note_entries,
    format_line_label, load_note_entries_bounded_for_scope, load_palette_note_entries_for_scope,
    open_tab_source_for_path, path_is_in_folders, query_notes_browser_source, search_note_entries,
    search_note_entries_in_category,
};
#[cfg(feature = "property-tests")]
pub use notes::{
    NoteScoredIdentity, NoteScoringEquivalenceEvidence, note_scoring_equivalence_for_property_test,
};
#[cfg(feature = "test-utils")]
pub use notes::{set_note_source_delay_for_test, set_notes_browser_query_delay_for_test};
pub use runtime::{
    PaletteSearchCancellation, PaletteSearchCoordinator, PaletteSearchCoordinatorSnapshot,
    PaletteSearchMetrics, PaletteSearchOutcome, PaletteSearchStart,
};

#[cfg(test)]
mod index_scale_tests;
#[cfg(test)]
mod tests;
