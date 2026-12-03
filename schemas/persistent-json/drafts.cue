// SPDX-License-Identifier: GPL-3.0-or-later

// Schema for `KIND_DRAFT_MANIFEST` (`drafts/manifest.json`).
// Source of truth: `crates/lushtext-model/src/persistence/draft.rs`.
package persistentjson

#BackingFreshnessVerified: {
	kind!:           "verified"
	mtime!:          #FileTimestamp
	byte_size!:      uint64
	file_identity?:  #FileIdentity | null
	backing_sha256?: #ContentSha256 | null
}

#BackingFreshnessVerifiedOpen: {
	kind!:           "verified"
	mtime!:          #FileTimestampOpen
	byte_size!:      uint64
	file_identity?:  #FileIdentityOpen | null
	backing_sha256?: #ContentSha256 | null
	...
}

#BackingFreshnessUnknown: {
	kind!: "unknown_at_save"
}

#BackingFreshnessUnknownOpen: {
	kind!: "unknown_at_save"
	...
}

#BackingFreshnessLeftover: {
	kind!: "unproven_leftover"
}

#BackingFreshnessLeftoverOpen: {
	kind!: "unproven_leftover"
	...
}

#BackingFreshness: #BackingFreshnessVerified | #BackingFreshnessUnknown | #BackingFreshnessLeftover

#BackingFreshnessOpen: #BackingFreshnessVerifiedOpen | #BackingFreshnessUnknownOpen | #BackingFreshnessLeftoverOpen

#DraftEntryUntitled: {
	draft_id!:          string & !=""
	original_path!:     null
	backing_freshness?: null
	saved_at_secs!:     uint64
}

#DraftEntryUntitledOpen: {
	draft_id!:          string & !=""
	original_path!:     null
	backing_freshness?: null
	saved_at_secs!:     uint64
	...
}

#DraftEntryFileBacked: {
	draft_id!:          string & !=""
	original_path!:     #PathString
	backing_freshness!: #BackingFreshness
	saved_at_secs!:     uint64
}

#DraftEntryFileBackedOpen: {
	draft_id!:          string & !=""
	original_path!:     #PathString
	backing_freshness!: #BackingFreshnessOpen
	saved_at_secs!:     uint64
	...
}

#DraftEntry: #DraftEntryUntitled | #DraftEntryFileBacked

#DraftEntryOpen: #DraftEntryUntitledOpen | #DraftEntryFileBackedOpen

#DraftCleanupContinuation: {
	last_completed_file_name!: string & !=""
	wraparound_pending?:       bool
}

#DraftCleanupContinuationOpen: {
	last_completed_file_name!: string & !=""
	wraparound_pending?:       bool
	...
}

#DraftManifest: {
	drafts!: [...#DraftEntry]
	cleanup_continuation?: #DraftCleanupContinuation | null
}

#DraftManifestOpen: {
	drafts!: [...#DraftEntryOpen]
	cleanup_continuation?: #DraftCleanupContinuationOpen | null
	...
}

#DraftManifestV1: #Envelope & {
	kind!: "dev.cominotti.lushtext.draft-manifest"
	data!: #DraftManifest
}

#DraftManifestV1Open: #EnvelopeOpen & {
	kind!: "dev.cominotti.lushtext.draft-manifest"
	data!: #DraftManifestOpen
}
