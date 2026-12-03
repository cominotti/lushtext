// SPDX-License-Identifier: GPL-3.0-or-later

// Schema for `KIND_LOCAL_HISTORY_INDEX` (`local-history/<sidecar_id>/index.json`).
// Source of truth: `crates/lushtext-model/src/persistence/local_history.rs`.
package persistentjson

#LocalHistorySnapshotOrigin: "Baseline" | "Periodic" | "Save" | "RestoreSafety" | "Recovered"

#LocalHistorySnapshotMeta: {
	snapshot_id!:        string & !=""
	captured_at_millis!: uint64
	origin!:             #LocalHistorySnapshotOrigin
	byte_len!:           uint64
	content_sha256!:     #ContentSha256
}

#LocalHistorySnapshotMetaOpen: {
	snapshot_id!:        string & !=""
	captured_at_millis!: uint64
	origin!:             #LocalHistorySnapshotOrigin
	byte_len!:           uint64
	content_sha256!:     #ContentSha256
	...
}

#LocalHistoryDocument: {
	identity!: #DocumentSidecarIdentity
	snapshots!: [...#LocalHistorySnapshotMeta]
}

#LocalHistoryDocumentOpen: {
	identity!: #DocumentSidecarIdentityOpen
	snapshots!: [...#LocalHistorySnapshotMetaOpen]
	...
}

#LocalHistoryIndexV1: #Envelope & {
	kind!: "dev.cominotti.lushtext.local-history-index"
	data!: #LocalHistoryDocument
}

#LocalHistoryIndexV1Open: #EnvelopeOpen & {
	kind!: "dev.cominotti.lushtext.local-history-index"
	data!: #LocalHistoryDocumentOpen
}
