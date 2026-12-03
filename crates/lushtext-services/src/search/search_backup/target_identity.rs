// SPDX-License-Identifier: GPL-3.0-or-later

//! Persisted target file identity snapshot for Replace All undo journal entries.

use lushtext_model::values::{Bytes, FileIdentity, FileTimestamp};
use serde::{Deserialize, Serialize};

/// The target's identity facts when its entry was written (design D3).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TargetIdentity {
    /// Platform `(device, inode)` identity when available.
    pub file_identity: FileIdentity,
    /// Byte size.
    pub byte_size: Bytes,
    /// Subsecond modification timestamp.
    pub modified_at: FileTimestamp,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
struct RawTargetIdentity {
    dev: u64,
    ino: u64,
    size: u64,
    mtime_ns: u64,
}

impl Serialize for TargetIdentity {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        RawTargetIdentity {
            dev: self.file_identity.device,
            ino: self.file_identity.inode,
            size: self.byte_size.as_bytes(),
            mtime_ns: u64::try_from(self.modified_at.as_unix_nanos()).unwrap_or(u64::MAX),
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for TargetIdentity {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = RawTargetIdentity::deserialize(deserializer)?;
        Ok(Self {
            file_identity: FileIdentity {
                device: raw.dev,
                inode: raw.ino,
            },
            byte_size: Bytes::from_bytes(raw.size),
            modified_at: FileTimestamp::from_unix_nanos(u128::from(raw.mtime_ns))
                .unwrap_or(FileTimestamp::ZERO),
        })
    }
}
