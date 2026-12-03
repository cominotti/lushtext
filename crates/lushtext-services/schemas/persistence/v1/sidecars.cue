// SPDX-License-Identifier: GPL-3.0-or-later

// Schemas for bookmark, document-note, folder-note, and legacy workspace-note sidecars.
// Source of truth: `crates/lushtext-model/src/persistence/{sidecar_identity,bookmark,document_note,folder_note,note}.rs`.
package persistentjson

#DocumentSidecarIdentity: {
	display_path!:       #PathString
	canonical_path!:     #PathString
	sidecar_id!:         #SidecarId
	last_file_identity?: #FileIdentity | null
}

#DocumentSidecarIdentityOpen: {
	display_path!:       #PathString
	canonical_path!:     #PathString
	sidecar_id!:         #SidecarId
	last_file_identity?: #FileIdentityOpen | null
	...
}

#FolderNoteIdentity: {
	display_folder!:   #PathString
	canonical_folder!: #PathString
	sidecar_id!:       #SidecarId
}

#FolderNoteIdentityOpen: {
	display_folder!:   #PathString
	canonical_folder!: #PathString
	sidecar_id!:       #SidecarId
	display_root?:     _|_
	canonical_root?:   _|_
	...
}

#LegacyFolderNoteIdentityRoot: {
	display_root!:   #PathString
	canonical_root!: #PathString
	sidecar_id!:     #SidecarId
}

#LegacyFolderNoteIdentityRootOpen: {
	display_root!:     #PathString
	canonical_root!:   #PathString
	sidecar_id!:       #SidecarId
	display_folder?:   _|_
	canonical_folder?: _|_
	...
}

#LegacyFolderNoteIdentity: #FolderNoteIdentity | #LegacyFolderNoteIdentityRoot

#LegacyFolderNoteIdentityOpen: #FolderNoteIdentityOpen | #LegacyFolderNoteIdentityRootOpen

#RichNoteBody: {
	text!:            string
	created_at_secs!: uint64
	updated_at_secs!: uint64
}

#RichNoteBodyOpen: {
	text!:            string
	created_at_secs!: uint64
	updated_at_secs!: uint64
	...
}

#BookmarkRecord: {
	id!:              string & !=""
	line!:            uint32
	label!:           string | null
	created_at_secs!: uint64
	updated_at_secs!: uint64
}

#BookmarkRecordOpen: {
	id!:              string & !=""
	line!:            uint32
	label!:           string | null
	created_at_secs!: uint64
	updated_at_secs!: uint64
	...
}

#BookmarkDocument: {
	identity!: #DocumentSidecarIdentity
	bookmarks!: [...#BookmarkRecord]
}

#BookmarkDocumentOpen: {
	identity!: #DocumentSidecarIdentityOpen
	bookmarks!: [...#BookmarkRecordOpen]
	...
}

#DocumentNoteDocument: {
	identity!: #DocumentSidecarIdentity
	note!:     #RichNoteBody
}

#DocumentNoteDocumentOpen: {
	identity!: #DocumentSidecarIdentityOpen
	note!:     #RichNoteBodyOpen
	...
}

#FolderNoteDocument: {
	identity!: #FolderNoteIdentity
	note!:     #RichNoteBody
}

#FolderNoteDocumentOpen: {
	identity!: #FolderNoteIdentityOpen
	note!:     #RichNoteBodyOpen
	...
}

#LegacyFolderNoteDocument: {
	identity!: #LegacyFolderNoteIdentity
	note!:     #RichNoteBody
}

#LegacyFolderNoteDocumentOpen: {
	identity!: #LegacyFolderNoteIdentityOpen
	note!:     #RichNoteBodyOpen
	...
}

#BookmarkSidecarV1: #Envelope & {
	kind!: "dev.cominotti.lushtext.bookmark-sidecar"
	data!: #BookmarkDocument
}

#BookmarkSidecarV1Open: #EnvelopeOpen & {
	kind!: "dev.cominotti.lushtext.bookmark-sidecar"
	data!: #BookmarkDocumentOpen
}

#DocumentNoteSidecarV1: #Envelope & {
	kind!: "dev.cominotti.lushtext.document-note-sidecar"
	data!: #DocumentNoteDocument
}

#DocumentNoteSidecarV1Open: #EnvelopeOpen & {
	kind!: "dev.cominotti.lushtext.document-note-sidecar"
	data!: #DocumentNoteDocumentOpen
}

#FolderNoteSidecarV1: #Envelope & {
	kind!: "dev.cominotti.lushtext.folder-note-sidecar"
	data!: #FolderNoteDocument
}

#FolderNoteSidecarV1Open: #EnvelopeOpen & {
	kind!: "dev.cominotti.lushtext.folder-note-sidecar"
	data!: #FolderNoteDocumentOpen
}

#LegacyWorkspaceNoteSidecarV1: #Envelope & {
	kind!: "dev.cominotti.lushtext.workspace-note-sidecar"
	data!: #LegacyFolderNoteDocument
}

#LegacyWorkspaceNoteSidecarV1Open: #EnvelopeOpen & {
	kind!: "dev.cominotti.lushtext.workspace-note-sidecar"
	data!: #LegacyFolderNoteDocumentOpen
}
