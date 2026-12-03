// SPDX-License-Identifier: GPL-3.0-or-later

// Common envelope, digest, timestamp, and file-identity schemas for LushText
// v1 persistent JSON metadata (`crates/lushtext-services/src/persistence/json_format.rs`).
package persistentjson

// Lowercase 64-hex SHA-256 content digest (`lushtext_model::values::ContentSha256`).
#ContentSha256: string & =~"^[0-9a-f]{64}$"

// Lowercase 32-hex truncated SHA-256 path digest (`lushtext_model::values::SidecarId`).
#SidecarId: string & =~"^[0-9a-f]{32}$"

// Non-empty path string.
#PathString: string & !=""

// Advisory POSIX `(device, inode)` identity (`lushtext_model::values::FileIdentity`).
#FileIdentity: {
	device!: uint64
	inode!:  uint64
}

#FileIdentityOpen: {
	device!: uint64
	inode!:  uint64
	...
}

// Subsecond modification timestamp (`lushtext_model::values::FileTimestamp`).
#FileTimestamp: {
	secs!:  uint64
	nanos!: uint32 & <1000000000
}

#FileTimestampOpen: {
	secs!:  uint64
	nanos!: uint32 & <1000000000
	...
}

// Closed writer v1 envelope (`JsonEnvelopeRef`).
#Envelope: {
	kind!:    string & !=""
	version!: 1
	data!:    _
}

// Open reader v1 envelope permitting additive unknown envelope fields (`parse_v1_payload`).
#EnvelopeOpen: {
	kind!:    string & !=""
	version!: 1
	data!:    _
	...
}
