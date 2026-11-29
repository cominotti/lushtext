//! Policy configuration deserialization for `lushtext-lint`.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde::Deserialize;

/// Enumerates every AST policy rule implemented by `lushtext-lint`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RuleId {
    MutableStateBag,
    ImpBoxedCallbacks,
    KindTaggedUnion,
    BoundaryPrimitiveUnits,
    UngatedTestSeams,
    RawWidgetPtrCast,
    GtkLushStateSentinels,
    BoundaryOptionResultBool,
}

impl RuleId {
    /// Returns all supported rules in canonical order.
    #[must_use]
    pub const fn all() -> &'static [Self] {
        &[
            Self::MutableStateBag,
            Self::ImpBoxedCallbacks,
            Self::KindTaggedUnion,
            Self::BoundaryPrimitiveUnits,
            Self::UngatedTestSeams,
            Self::RawWidgetPtrCast,
            Self::GtkLushStateSentinels,
            Self::BoundaryOptionResultBool,
        ]
    }

    /// Returns the kebab-case / snake-case rule key used in TOML and CLI output.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::MutableStateBag => "mutable_state_bag",
            Self::ImpBoxedCallbacks => "imp_boxed_callbacks",
            Self::KindTaggedUnion => "kind_tagged_union",
            Self::BoundaryPrimitiveUnits => "boundary_primitive_units",
            Self::UngatedTestSeams => "ungated_test_seams",
            Self::RawWidgetPtrCast => "raw_widget_ptr_cast",
            Self::GtkLushStateSentinels => "gtk_lush_state_sentinels",
            Self::BoundaryOptionResultBool => "boundary_option_result_bool",
        }
    }

    /// Parses a rule identifier from its TOML key.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        Self::all()
            .iter()
            .copied()
            .find(|rule| rule.as_str() == name)
    }
}

/// Per-rule ceiling and allowlist configuration loaded from TOML.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RulePolicy {
    /// Maximum tolerated findings for non-allowlisted code during ratchet mode.
    #[serde(default)]
    pub max_count: usize,
    /// Relative paths (exact file path or prefix ended with `/`) excluded with justification.
    #[serde(default)]
    pub allowlist_paths: Vec<String>,
    /// Optional human justification for active ceiling or allowlist entries.
    #[serde(default)]
    pub notes: String,
}

/// Numeric thresholds loaded from TOML so Rust source stays free of bare policy integers.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ThresholdSettings {
    /// Minimum interior-mutable (`RefCell`/`Cell`/`Mutex`/`Atomic*`) fields on a UI/runtime bag.
    pub mutable_state_bag_min_fields: usize,
    /// Minimum optional fields paired with a non-enum or enum tag field in `kind_tagged_union`.
    pub tagged_union_min_option_fields: usize,
    /// Minimum sentinel/cell flags on a `gtk-lush` widget/state struct to flag sentinel encoding.
    pub gtk_lush_min_sentinel_cells: usize,
}

impl Default for ThresholdSettings {
    fn default() -> Self {
        Self {
            mutable_state_bag_min_fields: 5,
            tagged_union_min_option_fields: 3,
            gtk_lush_min_sentinel_cells: 2,
        }
    }
}

/// Top-level TOML configuration for `scripts/rust-ast-policy.toml`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LintConfig {
    /// Workspace-relative directories scanned when no CLI paths are provided.
    #[serde(default = "default_scan_roots")]
    pub scan_roots: Vec<String>,
    /// Rule detection thresholds.
    #[serde(default)]
    pub thresholds: ThresholdSettings,
    /// Policies keyed by rule identifier string.
    #[serde(default)]
    pub rules: BTreeMap<String, RulePolicy>,
}

impl Default for LintConfig {
    fn default() -> Self {
        Self {
            scan_roots: default_scan_roots(),
            thresholds: ThresholdSettings::default(),
            rules: BTreeMap::new(),
        }
    }
}

impl LintConfig {
    /// Loads policy settings from a TOML file on disk.
    ///
    /// # Errors
    /// Returns an error if reading or parsing the TOML file fails, or if an unknown rule key appears.
    pub fn from_file(path: &Path) -> Result<Self, String> {
        let raw = fs::read_to_string(path)
            .map_err(|err| format!("failed to read config {}: {err}", path.display()))?;
        let config: Self = toml::from_str(&raw)
            .map_err(|err| format!("failed to parse config {}: {err}", path.display()))?;
        config.validate()?;
        Ok(config)
    }

    /// Validates that every configured rule key maps to a known `RuleId`.
    ///
    /// # Errors
    /// Returns an error if any rule key in `[rules]` is unrecognized.
    pub fn validate(&self) -> Result<(), String> {
        for key in self.rules.keys() {
            if RuleId::parse(key).is_none() {
                return Err(format!("unknown rule key in config: '{key}'"));
            }
        }
        Ok(())
    }

    /// Returns the configured policy for a rule, falling back to strict zero defaults.
    #[must_use]
    pub fn policy_for(&self, rule: RuleId) -> RulePolicy {
        self.rules.get(rule.as_str()).cloned().unwrap_or_default()
    }

    /// Checks whether a normalized relative path matches an entry in `allowlist_paths`.
    #[must_use]
    pub fn is_allowlisted(&self, rule: RuleId, rel_path: &str) -> bool {
        let Some(policy) = self.rules.get(rule.as_str()) else {
            return false;
        };
        policy.allowlist_paths.iter().any(|pattern| {
            let clean = pattern.trim_start_matches("./");
            if clean.ends_with('/') {
                rel_path.starts_with(clean)
            } else {
                rel_path == clean
            }
        })
    }
}

fn default_scan_roots() -> Vec<String> {
    vec![String::from("crates")]
}
