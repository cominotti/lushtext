// SPDX-License-Identifier: GPL-3.0-or-later

// Schema for `KIND_SESSION` (`session.json`).
// Source of truth: `crates/lushtext-model/src/persistence/session.rs`.
package persistentjson

#SessionTab: {
	path!:        #PathString | null
	draft_id?:    (string & !="") | null
	cursor_line!: uint32
	cursor_col!:  uint32
	scroll_line!: uint32
	pinned?:      bool
}

#SessionTabOpen: {
	path!:        #PathString | null
	draft_id?:    (string & !="") | null
	cursor_line!: uint32
	cursor_col!:  uint32
	scroll_line!: uint32
	pinned?:      bool
	...
}

#SessionData: {
	tabs!: [...#SessionTab]
	active_tab_index!: uint | null
}

#SessionDataOpen: {
	tabs!: [...#SessionTabOpen]
	active_tab_index!: uint | null
	...
}

#SessionV1: #Envelope & {
	kind!: "dev.cominotti.lushtext.session"
	data!: #SessionData
}

#SessionV1Open: #EnvelopeOpen & {
	kind!: "dev.cominotti.lushtext.session"
	data!: #SessionDataOpen
}
