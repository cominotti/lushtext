// SPDX-License-Identifier: GPL-3.0-or-later

// Schema for `KIND_MIGRATION_LEDGER` (`migration-ledger.json`).
// Source of truth: `crates/lushtext-model/src/persistence/migration_ledger.rs`.
package persistentjson

#MigrationKind: "Bookmarks" | "DocumentNotes" | "FolderNotes" | "LocalHistory" | "ClosedDrafts" | "RecentDocuments"

#MigrationKindReader: #MigrationKind | "WorkspaceNotes"

#MigrationStagePreRename: {
	stage!:             "pre_rename"
	expected_identity?: #FileIdentity | null
}

#MigrationStagePreRenameOpen: {
	stage!:             "pre_rename"
	expected_identity?: #FileIdentityOpen | null
	...
}

#MigrationStageCommitted: {
	stage!: "committed"
}

#MigrationStageCommittedOpen: {
	stage!: "committed"
	...
}

#MigrationStageNeedsAttention: {
	stage!:             "needs_attention"
	reason!:            string
	expected_identity?: #FileIdentity | null
}

#MigrationStageNeedsAttentionOpen: {
	stage!:             "needs_attention"
	reason!:            string
	expected_identity?: #FileIdentityOpen | null
	...
}

#MigrationStage: #MigrationStagePreRename | #MigrationStageCommitted | #MigrationStageNeedsAttention

#MigrationStageOpen: #MigrationStagePreRenameOpen | #MigrationStageCommittedOpen | #MigrationStageNeedsAttentionOpen

#MigrationKindOutcomeCompleted: {
	kind!:              #MigrationKind
	completed!:         true
	exhausted?:         false
	attempts!:          uint32
	last_attempt_secs!: uint64 | null
	last_error!:        null
}

#MigrationKindOutcomeIncomplete: {
	kind!:              #MigrationKind
	completed!:         false
	exhausted?:         bool
	attempts!:          uint32
	last_attempt_secs!: uint64 | null
	last_error!:        string | null
}

#MigrationKindOutcome: #MigrationKindOutcomeCompleted | #MigrationKindOutcomeIncomplete

#MigrationKindState: #MigrationKindOutcome

#MigrationKindStateOpen: {
	kind!:              #MigrationKindReader
	completed!:         bool
	exhausted?:         bool
	attempts!:          uint32
	last_attempt_secs!: uint64 | null
	last_error!:        string | null
	...
}

#MigrationEntry: {
	generation!:      uint64
	old_path!:        #PathString
	new_path!:        #PathString
	stage?:           #MigrationStage
	created_at_secs!: uint64
	updated_at_secs!: uint64
	kinds!: [...#MigrationKindState]
}

#MigrationEntryOpen: {
	generation!:      uint64
	old_path!:        #PathString
	new_path!:        #PathString
	stage?:           #MigrationStageOpen
	created_at_secs!: uint64
	updated_at_secs!: uint64
	kinds!: [...#MigrationKindStateOpen]
	...
}

#MigrationLedgerDocument: {
	next_generation!: uint64
	entries!: [...#MigrationEntry]
}

#MigrationLedgerDocumentOpen: {
	next_generation!: uint64
	entries!: [...#MigrationEntryOpen]
	...
}

#MigrationLedgerV1: #Envelope & {
	kind!: "dev.cominotti.lushtext.migration-ledger"
	data!: #MigrationLedgerDocument
}

#MigrationLedgerV1Open: #EnvelopeOpen & {
	kind!: "dev.cominotti.lushtext.migration-ledger"
	data!: #MigrationLedgerDocumentOpen
}
