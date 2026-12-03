// SPDX-License-Identifier: GPL-3.0-or-later

// Schemas for Replace All undo journal envelopes and `.jsonl` stream records.
// Source of truth: `crates/lushtext-services/src/search/search_backup.rs` and `search_backup/target_identity.rs`.
package persistentjson

#ReplaceJournalManifestEntry: {
	path!:       #PathString
	entry_file!: string & !=""
}

#ReplaceJournalManifestEntryOpen: {
	path!:       #PathString
	entry_file!: string & !=""
	...
}

#ReplaceJournalManifest: {
	incremental?: bool
	entries!: [...#ReplaceJournalManifestEntry]
	pid?:          uint32 | null
	launch_nonce?: uint32 | null
}

#ReplaceJournalManifestOpen: {
	incremental?: bool
	entries!: [...#ReplaceJournalManifestEntryOpen]
	pid?:          uint32 | null
	launch_nonce?: uint32 | null
	...
}

#ReplaceBackupDiskEntry: {
	path!:             #PathString
	original_content!: string
	replaced_content!: string
}

#ReplaceBackupDiskEntryOpen: {
	path!:             #PathString
	original_content!: string
	replaced_content!: string
	...
}

#DiskDigest: {
	len!:    uint64
	sha256!: #ContentSha256
}

#DiskDigestOpen: {
	len!:    uint64
	sha256!: #ContentSha256
	...
}

#TargetIdentity: {
	dev!:      uint64
	ino!:      uint64
	size!:     uint64
	mtime_ns!: uint64
}

#TargetIdentityOpen: {
	dev!:      uint64
	ino!:      uint64
	size!:     uint64
	mtime_ns!: uint64
	...
}

#ReplaceStreamDiskEntry: {
	path!:      #PathString
	body_file!: string & !=""
	original!:  #DiskDigest
	replaced!:  #DiskDigest
	identity!:  #TargetIdentity
}

#ReplaceStreamDiskEntryOpen: {
	path!:      #PathString
	body_file!: string & !=""
	original!:  #DiskDigestOpen
	replaced!:  #DiskDigestOpen
	identity!:  #TargetIdentityOpen
	...
}

#ReplaceJournalCleanupMarker: {
	reason!: string
}

#ReplaceJournalCleanupMarkerOpen: {
	reason!: string
	...
}

#ReplaceUndoManifestV1: #Envelope & {
	kind!: "dev.cominotti.lushtext.replace-all-undo-manifest"
	data!: #ReplaceJournalManifest
}

#ReplaceUndoManifestV1Open: #EnvelopeOpen & {
	kind!: "dev.cominotti.lushtext.replace-all-undo-manifest"
	data!: #ReplaceJournalManifestOpen
}

#ReplaceUndoEntryV1: #Envelope & {
	kind!: "dev.cominotti.lushtext.replace-all-undo-entry"
	data!: #ReplaceBackupDiskEntry
}

#ReplaceUndoEntryV1Open: #EnvelopeOpen & {
	kind!: "dev.cominotti.lushtext.replace-all-undo-entry"
	data!: #ReplaceBackupDiskEntryOpen
}

#ReplaceUndoStreamEntryV1: #Envelope & {
	kind!: "dev.cominotti.lushtext.replace-all-undo-stream-entry"
	data!: #ReplaceStreamDiskEntry
}

#ReplaceUndoStreamEntryV1Open: #EnvelopeOpen & {
	kind!: "dev.cominotti.lushtext.replace-all-undo-stream-entry"
	data!: #ReplaceStreamDiskEntryOpen
}

// NDJSON (`.jsonl`) line record schema for streamed Replace All undo entries.
#ReplaceUndoStreamEntryJsonlV1: #ReplaceUndoStreamEntryV1

#ReplaceUndoStreamEntryJsonlV1Open: #ReplaceUndoStreamEntryV1Open

#ReplaceUndoCleanupMarkerV1: #Envelope & {
	kind!: "dev.cominotti.lushtext.replace-all-undo-cleanup-marker"
	data!: #ReplaceJournalCleanupMarker
}

#ReplaceUndoCleanupMarkerV1Open: #EnvelopeOpen & {
	kind!: "dev.cominotti.lushtext.replace-all-undo-cleanup-marker"
	data!: #ReplaceJournalCleanupMarkerOpen
}

// Reserved kind used only to classify retired pre-public single-file undo backups.
#RetiredReplaceUndoBackupV1: #Envelope & {
	kind!: "dev.cominotti.lushtext.retired-replace-all-undo-backup"
	data!: _
}

#RetiredReplaceUndoBackupV1Open: #EnvelopeOpen & {
	kind!: "dev.cominotti.lushtext.retired-replace-all-undo-backup"
	data!: _
}
