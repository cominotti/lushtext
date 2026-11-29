// SPDX-License-Identifier: GPL-3.0-or-later

//! Adoption-lab page for headless proof-harness contracts.

use gtk_lush_proof_harness::{HarnessConfig, RegisteredTest, recommended_pre_gtk_environment};

use crate::shared_ui::{append_body, append_fact, scroll_page, workflow_box};

/// Keeps proof-harness configuration alive for shell lifecycle reporting.
pub(crate) struct ProofHarnessOwners {
    config: HarnessConfig,
}

impl ProofHarnessOwners {
    /// Return the harness environment pair shown in the shell lifecycle summary.
    pub(crate) fn attempt_summary(&self) -> String {
        format!(
            "{}:{}",
            self.config.child_test_env(),
            self.config.headless_runner_env()
        )
    }
}

/// Build the page that demonstrates headless proof-harness configuration.
pub(crate) fn build_proof_harness_page() -> (gtk4::Widget, ProofHarnessOwners) {
    let content = workflow_box("Headless Proof Harness Contract");
    append_body(
        &content,
        "The lab keeps test registration, waits, and child-process environment \
         settings outside LushText resources.",
    );

    let config = adoption_harness_config();
    let registered = RegisteredTest::new("adoption-lab-smoke", harness_smoke_test);
    let env_summary = recommended_pre_gtk_environment()
        .into_iter()
        .map(|entry| format!("{}={}", entry.key, entry.value))
        .collect::<Vec<_>>()
        .join(", ");

    append_fact(&content, "child env", config.child_test_env());
    append_fact(&content, "runner env", config.headless_runner_env());
    append_fact(&content, "monitor env", config.headless_monitor_env());
    append_fact(&content, "registered test", registered.name());
    append_fact(&content, "recommended env", &env_summary);

    (scroll_page(&content), ProofHarnessOwners { config })
}

fn adoption_harness_config() -> HarnessConfig {
    HarnessConfig::new(
        "GTK_LUSH_ADOPTION_LAB_CHILD_TEST",
        "GTK_LUSH_ADOPTION_LAB_HEADLESS",
        "GTK_LUSH_ADOPTION_LAB_MONITOR",
    )
    .with_default_headless_monitor("1280x900")
    .with_test_attempts(1)
    .with_runner_label("GTK Lush adoption lab")
}

fn harness_smoke_test() {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proof_harness_config_uses_lab_environment_names() {
        let config = adoption_harness_config();

        assert_eq!(config.child_test_env(), "GTK_LUSH_ADOPTION_LAB_CHILD_TEST");
        assert_eq!(
            config.headless_runner_env(),
            "GTK_LUSH_ADOPTION_LAB_HEADLESS"
        );
        assert_eq!(recommended_pre_gtk_environment().len(), 7);
    }
}
