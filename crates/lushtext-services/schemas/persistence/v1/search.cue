// SPDX-License-Identifier: GPL-3.0-or-later

// Schemas for `KIND_SAVED_SEARCHES` and `KIND_SEARCH_HISTORY`.
// Source of truth: `crates/lushtext-model/src/workspace/content_search.rs`.
package persistentjson

#SavedSearch: {
	name!:           string
	query!:          string
	case_sensitive!: bool
	regex!:          bool
	whole_word!:     bool
	gitignore!:      bool
	glob?:           string | null
	hidden?:         bool
}

#SavedSearchOpen: {
	name!:           string
	query!:          string
	case_sensitive!: bool
	regex!:          bool
	whole_word!:     bool
	gitignore!:      bool
	glob?:           string | null
	hidden?:         bool
	...
}

#SearchHistoryEntry: {
	query!:          string
	case_sensitive!: bool
	regex!:          bool
	whole_word!:     bool
	gitignore!:      bool
	glob?:           string | null
	hidden?:         bool
}

#SearchHistoryEntryOpen: {
	query!:          string
	case_sensitive!: bool
	regex!:          bool
	whole_word!:     bool
	gitignore!:      bool
	glob?:           string | null
	hidden?:         bool
	...
}

#SavedSearchesV1: #Envelope & {
	kind!: "dev.cominotti.lushtext.saved-searches"
	data!: [...#SavedSearch]
}

#SavedSearchesV1Open: #EnvelopeOpen & {
	kind!: "dev.cominotti.lushtext.saved-searches"
	data!: [...#SavedSearchOpen]
}

#SearchHistoryV1: #Envelope & {
	kind!: "dev.cominotti.lushtext.search-history"
	data!: [...#SearchHistoryEntry]
}

#SearchHistoryV1Open: #EnvelopeOpen & {
	kind!: "dev.cominotti.lushtext.search-history"
	data!: [...#SearchHistoryEntryOpen]
}
