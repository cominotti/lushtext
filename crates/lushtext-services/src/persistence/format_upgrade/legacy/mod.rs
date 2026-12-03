// SPDX-License-Identifier: GPL-3.0-or-later

//! Legacy converter registry for app-owned metadata formats.
//!
//! Future old-version payload structs and conversion functions belong in this
//! module tree, never in ordinary runtime readers. The current public baseline
//! is v1, so the production registry is intentionally empty until a later
//! release introduces v2 or newer metadata.

use std::collections::HashMap;
#[cfg(any(test, feature = "test-utils"))]
use std::sync::Mutex;

#[cfg(any(test, feature = "test-utils"))]
use crate::persistence::json_format::KIND_SESSION;
use crate::persistence::json_format::supported_version;

#[cfg(kani)]
mod kani_proofs;

/// Typed errors returned by format-upgrade legacy converters and registry dispatch.
#[derive(Debug, thiserror::Error)]
pub enum FormatConverterError {
    /// No converter was registered for the requested document kind and source version.
    #[error("no converter registered for {kind} v{from_version}")]
    NoConverter {
        /// Stable JSON envelope kind string.
        kind: &'static str,
        /// Source format version requested for conversion.
        from_version: u32,
    },
    /// The document kind has no registered latest version in [`supported_version`].
    #[error("unsupported format kind {kind}")]
    UnsupportedKind {
        /// Stable JSON envelope kind string.
        kind: &'static str,
    },
    /// A registered converter step did not strictly advance the format version.
    #[error("converter step for {kind} v{from_version} targets non-increasing v{to_version}")]
    NonIncreasingStep {
        /// Stable JSON envelope kind string.
        kind: &'static str,
        /// Source format version passed to the converter.
        from_version: u32,
        /// Non-increasing target version returned by the converter entry.
        to_version: u32,
    },
    /// Converter chain traversal detected a cycle or exceeded the registry bound.
    #[error("converter chain for {kind} detected a cycle at v{version}")]
    CycleDetected {
        /// Stable JSON envelope kind string.
        kind: &'static str,
        /// Format version where the cycle or step-bound exhaustion occurred.
        version: u32,
    },
    /// A registered converter targeted a version past the target supported version.
    #[error(
        "converter for {kind} v{from_version} targets v{to_version}, expected v{expected_version}"
    )]
    UnexpectedTargetVersion {
        /// Stable JSON envelope kind string.
        kind: &'static str,
        /// Source format version handled by the converter.
        from_version: u32,
        /// Target version declared in the converter entry.
        to_version: u32,
        /// Target format version.
        expected_version: u32,
    },
    /// The registered converter failed while transforming the payload.
    #[error("failed to convert {kind} v{from_version}: {source}")]
    StepFailed {
        /// Stable JSON envelope kind string.
        kind: &'static str,
        /// Source format version passed to the converter.
        from_version: u32,
        /// Error returned by the converter function.
        #[source]
        source: Box<FormatConverterError>,
    },
    /// A test or fixture converter hit a JSON syntax or serialization failure.
    #[error("JSON conversion error: {0}")]
    Json(#[from] serde_json::Error),
    /// A test or converter hit an I/O failure.
    #[error("I/O conversion error: {0}")]
    Io(#[from] std::io::Error),
    /// The manual v0 session fixture input was not valid JSON.
    #[error("manual session v0 fixture is not valid JSON: {source}")]
    InvalidFixtureJson {
        /// Underlying JSON parse error.
        #[source]
        source: serde_json::Error,
    },
}

/// Manual-test switch that registers a synthetic v0 session converter.
///
/// This is compiled only with `test-utils`, so release builds do not learn any
/// fake old format while `invowk cmd dev manual-format-upgrade --mode older` can still
/// exercise the startup Convert path in a real GUI session.
#[cfg(any(test, feature = "test-utils"))]
const MANUAL_SESSION_V0_FIXTURE_ENV: &str = "LUSHTEXT_FORMAT_UPGRADE_MANUAL_SESSION_V0";

/// Function pointer that converts one recognized older envelope to latest bytes.
pub type ConverterFn = fn(&[u8]) -> Result<Vec<u8>, FormatConverterError>;

#[derive(Clone, Copy)]
struct ConverterEntry {
    to_version: u32,
    convert: ConverterFn,
}

/// Converter lookup table used by planning and apply commands.
#[derive(Clone, Default)]
pub struct ConverterRegistry {
    converters: HashMap<(&'static str, u32), ConverterEntry>,
}

#[cfg(any(test, feature = "test-utils"))]
static TEST_PRODUCTION_REGISTRY: Mutex<Option<ConverterRegistry>> = Mutex::new(None);

/// Scoped override for widget tests that need the production scan/apply path to
/// see a synthetic legacy converter.
#[cfg(any(test, feature = "test-utils"))]
pub struct ProductionRegistryOverride {
    previous: Option<ConverterRegistry>,
}

#[cfg(any(test, feature = "test-utils"))]
impl Drop for ProductionRegistryOverride {
    fn drop(&mut self) {
        let mut guard = TEST_PRODUCTION_REGISTRY
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *guard = self.previous.take();
    }
}

impl ConverterRegistry {
    /// Return the production converter registry.
    ///
    /// It is empty while v1 remains the latest supported format. Future format
    /// bumps add one converter per supported version step here.
    #[must_use]
    pub fn production() -> Self {
        #[cfg(any(test, feature = "test-utils"))]
        {
            if let Some(registry) = TEST_PRODUCTION_REGISTRY
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone()
            {
                return registry;
            }
        }
        let registry = Self::default();
        #[cfg(any(test, feature = "test-utils"))]
        {
            if std::env::var_os(MANUAL_SESSION_V0_FIXTURE_ENV).is_some()
                && let Some(latest) = supported_version(KIND_SESSION)
            {
                return registry.with_converter(
                    KIND_SESSION,
                    0,
                    latest,
                    convert_manual_session_v0_fixture_to_v1,
                );
            }
        }
        registry
    }

    /// Temporarily replace the production registry for end-to-end widget tests.
    #[cfg(any(test, feature = "test-utils"))]
    #[must_use]
    pub fn override_production_for_test(registry: Self) -> ProductionRegistryOverride {
        let previous = TEST_PRODUCTION_REGISTRY
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .replace(registry);
        ProductionRegistryOverride { previous }
    }

    /// Register a converter for tests or future version-step modules.
    #[must_use]
    #[cfg(any(test, feature = "test-utils"))]
    pub fn with_converter(
        mut self,
        kind: &'static str,
        from_version: u32,
        to_version: u32,
        convert: ConverterFn,
    ) -> Self {
        self.converters.insert(
            (kind, from_version),
            ConverterEntry {
                to_version,
                convert,
            },
        );
        self
    }

    /// Return the resolved target version when an acyclic converter chain reaches
    /// [`supported_version(kind)`] from `from_version`.
    #[must_use]
    pub fn target_version(&self, kind: &'static str, from_version: u32) -> Option<u32> {
        let target = supported_version(kind)?;
        self.target_version_towards(kind, from_version, target)
    }

    /// Return `Some(target_version)` iff an acyclic strictly-increasing converter
    /// chain reaches `target_version` from `from_version`.
    #[must_use]
    pub fn target_version_towards(
        &self,
        kind: &'static str,
        from_version: u32,
        target_version: u32,
    ) -> Option<u32> {
        self.resolve_chain(kind, from_version, target_version)
            .ok()
            .map(|_| target_version)
    }

    /// Convert bytes through the registered converter chain to [`supported_version(kind)`].
    ///
    /// # Errors
    ///
    /// Returns an error if `kind` is unregistered, no acyclic chain reaches its
    /// latest version, a converter targets a non-increasing or overshooting
    /// version, or a converter step fails.
    pub fn convert(
        &self,
        kind: &'static str,
        from_version: u32,
        bytes: &[u8],
    ) -> Result<Vec<u8>, FormatConverterError> {
        let target_version =
            supported_version(kind).ok_or(FormatConverterError::UnsupportedKind { kind })?;
        self.convert_to_target(kind, from_version, target_version, bytes)
    }

    /// Convert bytes through an acyclic chain from `from_version` to `target_version`.
    ///
    /// # Errors
    ///
    /// Returns an error if no chain reaches `target_version`, if any step is
    /// non-increasing, cyclic, or overshoots `target_version`, or if a step fails.
    pub fn convert_to_target(
        &self,
        kind: &'static str,
        from_version: u32,
        target_version: u32,
        bytes: &[u8],
    ) -> Result<Vec<u8>, FormatConverterError> {
        let steps = self.resolve_chain(kind, from_version, target_version)?;
        let mut current = bytes.to_vec();
        for (step_from, convert) in steps {
            current = convert(&current).map_err(|source| FormatConverterError::StepFailed {
                kind,
                from_version: step_from,
                source: Box::new(source),
            })?;
        }
        Ok(current)
    }

    fn resolve_chain(
        &self,
        kind: &'static str,
        from_version: u32,
        target_version: u32,
    ) -> Result<Vec<(u32, ConverterFn)>, FormatConverterError> {
        let max_steps = self.converters.len();
        let mut current = from_version;
        let mut visited = Vec::with_capacity(max_steps.saturating_add(1));
        visited.push(from_version);
        let mut steps = Vec::new();

        for _ in 0..max_steps {
            let Some(entry) = self.converters.get(&(kind, current)) else {
                return Err(FormatConverterError::NoConverter {
                    kind,
                    from_version: current,
                });
            };
            if entry.to_version <= current {
                return Err(FormatConverterError::NonIncreasingStep {
                    kind,
                    from_version: current,
                    to_version: entry.to_version,
                });
            }
            if visited.contains(&entry.to_version) {
                return Err(FormatConverterError::CycleDetected {
                    kind,
                    version: entry.to_version,
                });
            }
            if entry.to_version > target_version {
                return Err(FormatConverterError::UnexpectedTargetVersion {
                    kind,
                    from_version: current,
                    to_version: entry.to_version,
                    expected_version: target_version,
                });
            }
            steps.push((current, entry.convert));
            if entry.to_version == target_version {
                return Ok(steps);
            }
            visited.push(entry.to_version);
            current = entry.to_version;
        }

        Err(if steps.is_empty() {
            FormatConverterError::NoConverter {
                kind,
                from_version: current,
            }
        } else {
            FormatConverterError::CycleDetected {
                kind,
                version: current,
            }
        })
    }
}

/// Pure, allocation-free fixed-table transition rejection reason for Kani verification.
#[cfg(any(kani, test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChainResolutionReject {
    /// No transition exists from the current version.
    NoConverter,
    /// Transition targets `to_version <= from_version`.
    NonIncreasingStep,
    /// Transition revisits a version or exhausts table capacity.
    CycleDetected,
    /// Transition overshoots `target_version`.
    UnexpectedTargetVersion,
}

/// Allocation-free chain planner over a fixed transition table, mirroring [`ConverterRegistry::resolve_chain`].
///
/// # Errors
///
/// Returns [`ChainResolutionReject`] whenever no strictly increasing, acyclic
/// chain reaches `target_version` within `N` steps.
#[cfg(any(kani, test))]
pub fn plan_version_chain_fixed<const N: usize>(
    from_versions: &[u32; N],
    to_versions: &[u32; N],
    valid: &[bool; N],
    start_version: u32,
    target_version: u32,
) -> Result<usize, ChainResolutionReject> {
    let mut current = start_version;
    let mut visited = [0u32; N];
    let mut visited_len = 0usize;
    let mut steps = 0usize;

    while steps < N {
        let mut found_to: Option<u32> = None;
        let mut idx = 0usize;
        while idx < N {
            if valid[idx] && from_versions[idx] == current {
                found_to = Some(to_versions[idx]);
                break;
            }
            idx += 1;
        }
        let Some(next_version) = found_to else {
            return Err(ChainResolutionReject::NoConverter);
        };
        if next_version <= current {
            return Err(ChainResolutionReject::NonIncreasingStep);
        }
        if next_version == start_version {
            return Err(ChainResolutionReject::CycleDetected);
        }
        let mut v = 0usize;
        while v < visited_len {
            if visited[v] == next_version {
                return Err(ChainResolutionReject::CycleDetected);
            }
            v += 1;
        }
        if next_version > target_version {
            return Err(ChainResolutionReject::UnexpectedTargetVersion);
        }
        steps += 1;
        if next_version == target_version {
            return Ok(steps);
        }
        visited[visited_len] = next_version;
        visited_len += 1;
        current = next_version;
    }

    Err(ChainResolutionReject::CycleDetected)
}

/// Wrap the manual v0 session fixture payload in the current v1 envelope.
///
/// The fixture intentionally preserves only the generic `data` value; real
/// historical converters should live beside this module with typed old-format
/// structs and release-specific tests.
#[cfg(any(test, feature = "test-utils"))]
fn convert_manual_session_v0_fixture_to_v1(bytes: &[u8]) -> Result<Vec<u8>, FormatConverterError> {
    let value: serde_json::Value = serde_json::from_slice(bytes)
        .map_err(|source| FormatConverterError::InvalidFixtureJson { source })?;
    let data = value
        .get("data")
        .cloned()
        .unwrap_or_else(|| serde_json::json!({"tabs": [], "active_tab_index": null}));
    let session_version = supported_version(KIND_SESSION).unwrap_or(1);
    Ok(serde_json::to_vec_pretty(&serde_json::json!({
        "kind": KIND_SESSION,
        "version": session_version,
        "data": data,
    }))?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::persistence::json_format::KIND_SESSION;

    fn passthrough(bytes: &[u8]) -> Result<Vec<u8>, FormatConverterError> {
        Ok(bytes.to_vec())
    }

    #[test]
    fn production_registry_override_is_visible_and_restored_on_drop() {
        assert_eq!(
            ConverterRegistry::production().target_version(KIND_SESSION, 0),
            None
        );

        let session_v = supported_version(KIND_SESSION).expect("session kind supported");
        {
            let _override = ConverterRegistry::override_production_for_test(
                ConverterRegistry::default().with_converter(
                    KIND_SESSION,
                    0,
                    session_v,
                    passthrough,
                ),
            );
            assert_eq!(
                ConverterRegistry::production().target_version(KIND_SESSION, 0),
                Some(session_v)
            );
        }

        assert_eq!(
            ConverterRegistry::production().target_version(KIND_SESSION, 0),
            None
        );
    }

    #[test]
    fn manual_session_v0_fixture_converter_wraps_payload_in_current_envelope() {
        let session_v = supported_version(KIND_SESSION).expect("session kind supported");
        let converted = convert_manual_session_v0_fixture_to_v1(
            br#"{"data":{"tabs":[{"path":"/tmp/a.txt"}]}}"#,
        )
        .expect("convert manual fixture");
        let value: serde_json::Value = serde_json::from_slice(&converted).expect("json");

        assert_eq!(value["kind"], KIND_SESSION);
        assert_eq!(value["version"], session_v);
        assert_eq!(value["data"]["tabs"][0]["path"], "/tmp/a.txt");
    }

    #[test]
    fn registry_convert_returns_structured_errors_on_missing_mismatch_and_invalid_json() {
        let session_v = supported_version(KIND_SESSION).expect("session kind supported");
        let registry = ConverterRegistry::default();
        assert!(matches!(
            registry.convert(KIND_SESSION, 0, b"{}"),
            Err(FormatConverterError::NoConverter {
                kind: KIND_SESSION,
                from_version: 0
            })
        ));

        let bad_target = ConverterRegistry::default().with_converter(
            KIND_SESSION,
            0,
            session_v + 1,
            passthrough,
        );
        assert!(matches!(
            bad_target.convert(KIND_SESSION, 0, b"{}"),
            Err(FormatConverterError::UnexpectedTargetVersion {
                kind: KIND_SESSION,
                from_version: 0,
                ..
            })
        ));

        let fixture_registry = ConverterRegistry::default().with_converter(
            KIND_SESSION,
            0,
            session_v,
            convert_manual_session_v0_fixture_to_v1,
        );
        let err = fixture_registry
            .convert(KIND_SESSION, 0, b"{not json")
            .expect_err("corrupt JSON should fail");
        assert!(matches!(
            err,
            FormatConverterError::StepFailed {
                kind: KIND_SESSION,
                from_version: 0,
                ..
            }
        ));
    }

    #[test]
    fn chained_converter_lookup_reaches_v3_and_rejects_cycles() {
        fn bump_v1_to_v2(bytes: &[u8]) -> Result<Vec<u8>, FormatConverterError> {
            let mut out = bytes.to_vec();
            out.extend_from_slice(b"->v2");
            Ok(out)
        }
        fn bump_v2_to_v3(bytes: &[u8]) -> Result<Vec<u8>, FormatConverterError> {
            let mut out = bytes.to_vec();
            out.extend_from_slice(b"->v3");
            Ok(out)
        }

        let chained = ConverterRegistry::default()
            .with_converter(KIND_SESSION, 1, 2, bump_v1_to_v2)
            .with_converter(KIND_SESSION, 2, 3, bump_v2_to_v3);
        let converted = chained
            .convert_to_target(KIND_SESSION, 1, 3, b"v1")
            .expect("chained v1 -> v2 -> v3 conversion should succeed");
        assert_eq!(converted, b"v1->v2->v3");

        let cyclic = ConverterRegistry::default()
            .with_converter(KIND_SESSION, 1, 2, bump_v1_to_v2)
            .with_converter(KIND_SESSION, 2, 1, passthrough);
        let err = cyclic
            .convert_to_target(KIND_SESSION, 1, 3, b"v1")
            .expect_err("non-increasing/cyclic converter chain must fail");
        assert!(matches!(
            err,
            FormatConverterError::NonIncreasingStep {
                kind: KIND_SESSION,
                from_version: 2,
                to_version: 1,
            } | FormatConverterError::CycleDetected {
                kind: KIND_SESSION,
                ..
            }
        ));
        assert_eq!(
            plan_version_chain_fixed(
                &[1, 2, 0, 0],
                &[2, 3, 0, 0],
                &[true, true, false, false],
                1,
                3
            ),
            Ok(2)
        );
        assert_eq!(
            plan_version_chain_fixed(
                &[1, 2, 0, 0],
                &[2, 1, 0, 0],
                &[true, true, false, false],
                1,
                3
            ),
            Err(ChainResolutionReject::NonIncreasingStep)
        );
    }
}
