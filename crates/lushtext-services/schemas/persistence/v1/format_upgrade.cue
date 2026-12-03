// SPDX-License-Identifier: GPL-3.0-or-later

// Schema for `KIND_FORMAT_UPGRADE_BACKUP_MANIFEST` (`format-upgrade-backups/<run>/manifest.json`).
// Source of truth: `crates/lushtext-services/src/persistence/format_upgrade/backup.rs`.
package persistentjson

#BackupRecordClassificationLabel:
	"missing" |
	"current" |
	"upgradeable" |
	"future-version" |
	"unsupported-old" |
	"damaged" |
	"unsafe-to-replace"

#FormatBackupRecordCopied: {
	original_relative_path!:  string & !=""
	metadata_kind!:           string & !=""
	original_classification!: #BackupRecordClassificationLabel
	original_version!:        uint64 | null
	backup_relative_path!:    string & !=""
	result!:                  "copied-to-backup"
	detail!:                  null
}

#FormatBackupRecordFailed: {
	original_relative_path!:  string & !=""
	metadata_kind!:           string & !=""
	original_classification!: #BackupRecordClassificationLabel
	original_version!:        uint64 | null
	backup_relative_path!:    null
	result!:                  "failed"
	detail!:                  string
}

#FormatBackupRecord: #FormatBackupRecordCopied | #FormatBackupRecordFailed

#FormatBackupRecordOpen: {
	original_relative_path!:  string & !=""
	metadata_kind!:           string & !=""
	original_classification!: #BackupRecordClassificationLabel
	original_version!:        uint64 | null
	backup_relative_path!:    (string & !="") | null
	result!:                  "copied-to-backup" | "failed"
	detail!:                  string | null
	...
}

#FormatBackupManifest: {
	lushtext_version!:     string & !=""
	created_at_unix_secs!: uint64
	action!:               string & !=""
	records!: [...#FormatBackupRecord]
}

#FormatBackupManifestOpen: {
	lushtext_version!:     string & !=""
	created_at_unix_secs!: uint64
	action!:               string & !=""
	records!: [...#FormatBackupRecordOpen]
	...
}

#FormatUpgradeBackupManifestV1: #Envelope & {
	kind!: "dev.cominotti.lushtext.format-upgrade-backup-manifest"
	data!: #FormatBackupManifest
}

#FormatUpgradeBackupManifestV1Open: #EnvelopeOpen & {
	kind!: "dev.cominotti.lushtext.format-upgrade-backup-manifest"
	data!: #FormatBackupManifestOpen
}
