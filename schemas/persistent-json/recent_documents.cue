// SPDX-License-Identifier: GPL-3.0-or-later

// Schema for `KIND_RECENT_DOCUMENTS` (`recent-documents.json`).
// Source of truth: `crates/lushtext-model/src/persistence/recent_document.rs`.
package persistentjson

#RecentDocumentEntry: {
	path!:             #PathString
	canonical_path?:   #PathString | null
	last_opened_secs!: uint64
}

#RecentDocumentEntryOpen: {
	path!:             #PathString
	canonical_path?:   #PathString | null
	last_opened_secs!: uint64
	...
}

#RecentDocumentFile: {
	entries!: [...#RecentDocumentEntry]
}

#RecentDocumentFileOpen: {
	entries!: [...#RecentDocumentEntryOpen]
	...
}

#RecentDocumentsV1: #Envelope & {
	kind!: "dev.cominotti.lushtext.recent-documents"
	data!: #RecentDocumentFile
}

#RecentDocumentsV1Open: #EnvelopeOpen & {
	kind!: "dev.cominotti.lushtext.recent-documents"
	data!: #RecentDocumentFileOpen
}
