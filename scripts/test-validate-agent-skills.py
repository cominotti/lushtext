#!/usr/bin/env python3
"""Adversarial tests for the dependency-free agent-skill validator."""

from __future__ import annotations

import importlib.util
import tempfile
import unittest
from pathlib import Path


SCRIPT = Path(__file__).with_name("validate-agent-skills.py")
SPEC = importlib.util.spec_from_file_location("validate_agent_skills", SCRIPT)
if SPEC is None or SPEC.loader is None:  # pragma: no cover - import machinery failure
    raise RuntimeError(f"Could not load {SCRIPT}")
VALIDATOR = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(VALIDATOR)


class ValidatorFixture:
    """Build one isolated skills tree without touching the repository."""

    def __init__(self, root: Path) -> None:
        self.root = root

    def add_skill(
        self,
        name: str,
        *,
        frontmatter: str | None = None,
        body: str = "# Instructions\n\nDo the bounded task.\n",
        openai: str | None = None,
    ) -> Path:
        skill = self.root / name
        (skill / "agents").mkdir(parents=True)
        metadata = frontmatter or f'name: {name}\ndescription: "Use for deterministic {name} work."'
        (skill / "SKILL.md").write_text(
            f"---\n{metadata}\n---\n\n{body}", encoding="utf-8"
        )
        interface = openai or (
            "interface:\n"
            f'  display_name: "{name.title()}"\n'
            '  short_description: "Run one deterministic repository workflow"\n'
            f'  default_prompt: "Use ${name} to complete this bounded workflow."\n'
        )
        (skill / "agents" / "openai.yaml").write_text(interface, encoding="utf-8")
        return skill

    def write_policy(
        self,
        *,
        implicit: dict[str, bool],
        umbrella: str,
        leaves: tuple[str, ...] = (),
        data_safety_skill: str = "routing-root",
        data_safety_suffixes: tuple[str, ...] = ("src/ui",),
        data_safety_keywords: tuple[str, ...] = ("file I/O",),
        architecture_skill: str = "routing-root",
        architecture_suffixes: tuple[str, ...] = ("src/ui",),
    ) -> None:
        implicit_rows = "\n".join(
            f'{name} = {str(value).lower()}' for name, value in implicit.items()
        )
        leaf_rows = ", ".join(f'"{name}"' for name in leaves)
        suffix_rows = ", ".join(f'"{suffix}"' for suffix in data_safety_suffixes)
        pattern_rows = ", ".join(
            f'{{ keyword = "{keyword}", pattern = "fixture_{index}" }}'
            for index, keyword in enumerate(data_safety_keywords)
        )
        arch_suffix_rows = ", ".join(f'"{suffix}"' for suffix in architecture_suffixes)
        (self.root / "skill-policy.toml").write_text(
            "schema_version = 1\n"
            'excluded_prefixes = ["openspec-", "speckit-"]\n\n'
            "[implicit_invocation]\n"
            f"{implicit_rows}\n\n"
            "[performance]\n"
            f'umbrella = "{umbrella}"\n'
            f"leaves = [{leaf_rows}]\n"
            'package_metadata_namespace = "lushtext-agent"\n'
            'package_metadata_key = "performance-roots"\n'
            'fallback_suffixes = ["src/ui", "src/services", "src/model", "benches"]\n\n'
            "[data_safety]\n"
            f'skill = "{data_safety_skill}"\n'
            f"path_suffixes = [{suffix_rows}]\n"
            f"content_patterns = [{pattern_rows}]\n\n"
            "[architecture]\n"
            f'skill = "{architecture_skill}"\n'
            f"path_suffixes = [{arch_suffix_rows}]\n\n"
            "[filesystem_contract]\n"
            "paths = []\n\n"
            "[release]\n"
            'workflow_role_marker = "agent-release-role"\n'
            'required_workflow_roles = ["publication", "benchmark-report"]\n',
            encoding="utf-8",
        )


class AgentSkillValidatorTests(unittest.TestCase):
    def setUp(self) -> None:
        self.tempdir = tempfile.TemporaryDirectory()
        self.root = Path(self.tempdir.name) / "skills"
        self.root.mkdir()
        self.fixture = ValidatorFixture(self.root)
        self.fixture.add_skill(
            "routing-root",
            frontmatter=(
                "name: routing-root\n"
                'description: "Route deterministic fixture work on ui/ code and file I/O."'
            ),
            openai=(
                "interface:\n"
                '  display_name: "Routing Root"\n'
                '  short_description: "Provide the fixture routing umbrella policy"\n'
                '  default_prompt: "Use $routing-root for fixture routing."\n'
                "policy:\n"
                "  allow_implicit_invocation: true\n"
            ),
        )
        self.fixture.write_policy(implicit={"routing-root": True}, umbrella="routing-root")

    def tearDown(self) -> None:
        self.tempdir.cleanup()

    def errors(self) -> list[str]:
        return VALIDATOR.validate_skills(self.root)

    def test_valid_tree_accepts_images_anchors_spaces_parentheses_and_exclusions(self) -> None:
        skill = self.fixture.add_skill(
            "valid-skill",
            body=(
                "# Instructions\n\n"
                "See [the guide](<references/Space (Guide).md#section-one> \"Guide title\"), "
                "[the local section](#local-section), and ![diagram](assets/diagram.png).\n\n"
                "Inline code is not a link: `[ignored](references/missing.md)`.\n\n"
                "Reference forms also work: [guide][guide-ref] and ![diagram][diagram-ref].\n\n"
                "[guide-ref]: <references/Space (Guide).md#section-one> \"Reference title\"\n"
                "[diagram-ref]: assets/diagram.png \"Diagram title\"\n\n"
                "## Local section\n\nUse the evidence.\n"
            ),
        )
        (skill / "references").mkdir()
        (skill / "references" / "Space (Guide).md").write_text(
            "# Guide\n\n## Section one\n\nCurrent guidance.\n", encoding="utf-8"
        )
        (skill / "assets").mkdir()
        (skill / "assets" / "diagram.png").write_bytes(b"fixture")

        # These families are generated or externally maintained and deliberately excluded.
        (self.root / "openspec-invalid").mkdir()
        (self.root / "speckit-invalid").mkdir()

        self.assertEqual(self.errors(), [])

    def test_rejects_duplicate_and_malformed_yaml_deterministically(self) -> None:
        self.fixture.add_skill(
            "duplicate-yaml",
            frontmatter=(
                "name: duplicate-yaml\n"
                "name: duplicate-yaml\n"
                'description: "Duplicate metadata."'
            ),
        )
        self.fixture.add_skill(
            "malformed-yaml",
            frontmatter=(
                "name: malformed-yaml\n"
                ' description: "Odd indentation is invalid."'
            ),
        )

        first = self.errors()
        second = self.errors()
        self.assertEqual(first, second)
        self.assertEqual(first, sorted(set(first)))
        self.assertTrue(any("duplicate key 'name'" in error for error in first))
        self.assertTrue(any("indentation must use two-space steps" in error for error in first))

    def test_rejects_missing_body_and_missing_interface_metadata(self) -> None:
        self.fixture.add_skill("empty-body", body="   \n")
        self.fixture.add_skill(
            "missing-interface",
            openai=(
                "interface:\n"
                '  display_name: "Missing Interface"\n'
                '  short_description: "Missing its required default prompt"\n'
            ),
        )
        missing_file = self.fixture.add_skill("missing-metadata-file")
        (missing_file / "agents" / "openai.yaml").unlink()

        errors = self.errors()
        self.assertTrue(any("instruction body must not be empty" in error for error in errors))
        self.assertTrue(any("missing interface keys: default_prompt" in error for error in errors))
        self.assertTrue(
            any("missing-metadata-file/agents/openai.yaml: required file is missing" in error for error in errors)
        )

    def test_rejects_icons_outside_assets_or_outside_skill(self) -> None:
        outside = self.root / "outside.svg"
        outside.write_text("<svg/>", encoding="utf-8")
        skill = self.fixture.add_skill(
            "escaped-icon",
            openai=(
                "interface:\n"
                '  display_name: "Escaped Icon"\n'
                '  short_description: "Reject escaped icon metadata paths"\n'
                '  default_prompt: "Use $escaped-icon to validate icon containment."\n'
                '  icon_small: "../outside.svg"\n'
                '  icon_large: "icon.svg"\n'
            ),
        )
        local = skill / "icon.svg"
        local.write_text("<svg/>", encoding="utf-8")

        errors = self.errors()
        containment_errors = [error for error in errors if "contained in assets/" in error]
        self.assertEqual(len(containment_errors), 2)
        self.assertTrue(any("../outside.svg" in error for error in containment_errors))
        self.assertTrue(any("icon.svg" in error for error in containment_errors))

    def test_rejects_broken_file_image_and_heading_links(self) -> None:
        skill = self.fixture.add_skill(
            "broken-links",
            body=(
                "# Instructions\n\n"
                "[missing](references/missing.md)\n\n"
                "![missing image](assets/missing.png)\n\n"
                "[bad anchor](references/guide.md#absent-heading)\n"
                "[missing reference][missing-ref]\n\n"
                "![missing reference image][missing-image-ref]\n\n"
                "[missing-ref]: references/reference-missing.md \"Missing\"\n"
                "[missing-image-ref]: assets/reference-missing.png\n"
            ),
        )
        (skill / "references").mkdir()
        (skill / "references" / "guide.md").write_text(
            "# Guide\n\n## Present heading\n", encoding="utf-8"
        )

        errors = self.errors()
        self.assertTrue(any("references/missing.md" in error for error in errors))
        self.assertTrue(any("assets/missing.png" in error for error in errors))
        self.assertTrue(any("references/reference-missing.md" in error for error in errors))
        self.assertTrue(any("assets/reference-missing.png" in error for error in errors))
        self.assertTrue(any("broken Markdown anchor" in error for error in errors))

    def test_rejects_oversized_skill_and_long_reference_without_contents(self) -> None:
        body = "# Instructions\n" + "\nReasoned rule." * 500 + "\n"
        skill = self.fixture.add_skill("oversized-skill", body=body)
        (skill / "references").mkdir()
        (skill / "references" / "long.md").write_text(
            "# Long reference\n" + "\nEvidence." * 101 + "\n", encoding="utf-8"
        )

        errors = self.errors()
        self.assertTrue(any("500-line ceiling" in error for error in errors))
        self.assertTrue(any("need a Contents section" in error for error in errors))

    def test_rejects_broken_automatic_invocation_topology(self) -> None:
        self.fixture.add_skill(
            "learn",
            openai=(
                "interface:\n"
                '  display_name: "Learn"\n'
                '  short_description: "Review durable repository learning candidates"\n'
                '  default_prompt: "Use $learn to review completed work."\n'
                "policy:\n"
                "  allow_implicit_invocation: false\n"
            ),
        )
        self.fixture.add_skill(
            "gtk-perf-review",
            openai=(
                "interface:\n"
                '  display_name: "GTK Performance Review"\n'
                '  short_description: "Review GTK Rust performance across domains"\n'
                '  default_prompt: "Use $gtk-perf-review to review this change."\n'
                "policy:\n"
                "  allow_implicit_invocation: false\n"
            ),
        )
        for name in ("gtk-perf-rust-optimize", "gtk-perf-scale", "gtk-responsiveness"):
            self.fixture.add_skill(name)

        self.fixture.write_policy(
            implicit={
                "learn": True,
                "gtk-perf-review": True,
                "gtk-perf-rust-optimize": False,
                "gtk-perf-scale": False,
                "gtk-responsiveness": False,
            },
            umbrella="gtk-perf-review",
            leaves=("gtk-perf-rust-optimize", "gtk-perf-scale", "gtk-responsiveness"),
        )

        errors = self.errors()
        self.assertTrue(any("learn must set allow_implicit_invocation: true" in error for error in errors))
        self.assertTrue(
            any("gtk-perf-review must set allow_implicit_invocation: true" in error for error in errors)
        )
        for name in ("gtk-perf-rust-optimize", "gtk-perf-scale", "gtk-responsiveness"):
            self.assertTrue(
                any(f"{name} must set allow_implicit_invocation: false" in error for error in errors)
            )

    def test_registry_makes_a_skill_rename_fail_loudly(self) -> None:
        self.fixture.write_policy(implicit={"renamed-away": True}, umbrella="renamed-away")
        errors = self.errors()
        self.assertTrue(
            any("registered skill is missing: renamed-away" in error for error in errors)
        )


    def test_data_safety_triggers_must_stay_inside_the_skill_description(self) -> None:
        self.assertEqual(self.errors(), [])
        self.fixture.write_policy(
            implicit={"routing-root": True},
            umbrella="routing-root",
            data_safety_suffixes=("src/ui", "src/model"),
            data_safety_keywords=("file I/O", "persistence"),
        )
        errors = self.errors()
        self.assertTrue(
            any("data_safety path suffix 'src/model' is not named" in error for error in errors), errors
        )
        self.assertTrue(
            any("data_safety keyword 'persistence' is not in" in error for error in errors), errors
        )
        self.assertFalse(any("'src/ui'" in error or "'file I/O'" in error for error in errors), errors)

    def test_data_safety_skill_must_exist_and_patterns_must_compile(self) -> None:
        self.fixture.write_policy(
            implicit={"routing-root": True}, umbrella="routing-root", data_safety_skill="gone-away"
        )
        errors = self.errors()
        self.assertTrue(any("registered skill is missing: gone-away" in error for error in errors), errors)
        policy = self.root / "skill-policy.toml"
        policy.write_text(
            policy.read_text(encoding="utf-8").replace('pattern = "fixture_0"', 'pattern = "("'),
            encoding="utf-8",
        )
        errors = VALIDATOR.validate_skills(self.root)
        self.assertTrue(any("is not a regex" in error for error in errors), errors)

    def test_architecture_triggers_must_stay_inside_the_skill_description(self) -> None:
        self.assertEqual(self.errors(), [])
        self.fixture.write_policy(
            implicit={"routing-root": True},
            umbrella="routing-root",
            architecture_suffixes=("src/ui", "lushtext-model/src"),
        )
        errors = self.errors()
        self.assertTrue(
            any("architecture path suffix 'lushtext-model/src' is not named" in error for error in errors),
            errors,
        )
        self.assertFalse(any("architecture path suffix 'src/ui'" in error for error in errors), errors)

        self.fixture.write_policy(
            implicit={"routing-root": True},
            umbrella="routing-root",
            architecture_skill="gone-away",
        )
        errors = self.errors()
        self.assertTrue(any("registered skill is missing: gone-away" in error for error in errors), errors)

        self.fixture.write_policy(
            implicit={"routing-root": True},
            umbrella="routing-root",
        )
        policy_path = self.root / "skill-policy.toml"
        raw_policy = policy_path.read_text(encoding="utf-8")
        for target, replacement, expected_error in (
            ('path_suffixes = ["src/ui"]\n', "path_suffixes = []\n", "architecture.path_suffixes"),
            ('path_suffixes = ["src/ui"]\n', 'path_suffixes = "src/ui"\n', "architecture.path_suffixes"),
            ('path_suffixes = ["src/ui"]\n', "path_suffixes = 123\n", "architecture.path_suffixes"),
            ('path_suffixes = ["src/ui"]\n', 'path_suffixes = ["src/ui/"]\n', "architecture.path_suffixes"),
            ('skill = "routing-root"\npath_suffixes = ["src/ui"]\n', 'skill = "   "\npath_suffixes = ["src/ui"]\n', "architecture.skill"),
            ('[architecture]\nskill = "routing-root"\npath_suffixes = ["src/ui"]\n', '[architecture]\nskill = "routing-root"\npath_suffixes = ["src/ui"]\nextra = true\n', "architecture policy has unsupported shape"),
            ('[architecture]\nskill = "routing-root"\npath_suffixes = ["src/ui"]\n', "", "unsupported or missing top-level registry keys"),
        ):
            policy_path.write_text(raw_policy.replace(target, replacement), encoding="utf-8")
            errors = VALIDATOR.validate_skills(self.root)
            self.assertTrue(any(expected_error in error for error in errors), f"{target!r}: {errors}")

        self.fixture.add_skill(
            "rust-hex-arch",
            frontmatter=(
                "name: rust-hex-arch\n"
                'description: "Architecture review under ui/ code."'
            ),
            openai=(
                "interface:\n"
                '  display_name: "Rust Hex Architecture"\n'
                '  short_description: "Review Rust boundaries, CQS, and domain design"\n'
                '  default_prompt: "Use $rust-hex-arch to review boundaries."\n'
                "policy:\n"
                "  allow_implicit_invocation: false\n"
            ),
        )
        self.fixture.write_policy(
            implicit={"routing-root": True, "rust-hex-arch": True},
            umbrella="routing-root",
            architecture_skill="rust-hex-arch",
        )
        errors = self.errors()
        self.assertTrue(
            any("rust-hex-arch must set allow_implicit_invocation: true" in error for error in errors),
            errors,
        )

    def test_rejects_oversized_or_angle_bracket_skill_description(self) -> None:
        self.fixture.add_skill(
            "too-long",
            frontmatter=f'name: too-long\ndescription: "{"x" * 1025}"',
        )
        self.fixture.add_skill(
            "angle-brackets",
            frontmatter='name: angle-brackets\ndescription: "Use for <bad> descriptions."',
        )
        errors = self.errors()
        self.assertTrue(any("too-long" in e and "1024 characters" in e for e in errors), errors)
        self.assertTrue(any("angle-brackets" in e and "angle brackets" in e for e in errors), errors)


class RuleFrontmatterTests(unittest.TestCase):
    """Prove each rule-scope finding fires, and that a conforming tree passes.

    A frontmatter check that matches nothing does not fail -- it passes while
    enforcing nothing -- so both directions are asserted for every finding.
    """

    # Injected rather than read from git, so the fixtures assert the glob
    # semantics instead of the repository's current file list.
    TRACKED = (
        "crates/lushtext-ui/src/ui/window/mod.rs",
        "crates/lushtext/tests/widget/window.rs",
        "resources/ui/window.blp",
        "scripts/check-workflow-boundaries.py",
    )

    def setUp(self) -> None:
        self.tempdir = tempfile.TemporaryDirectory()
        self.root = Path(self.tempdir.name) / "rules"
        self.root.mkdir()

    def tearDown(self) -> None:
        self.tempdir.cleanup()

    def write_rule(self, name: str, text: str) -> Path:
        path = self.root / name
        path.write_text(text, encoding="utf-8")
        return path

    def errors(self, tracked: tuple[str, ...] | None = None) -> list[str]:
        return VALIDATOR.validate_rules(
            self.root, self.TRACKED if tracked is None else tracked
        )

    def test_scoped_and_global_rules_both_pass(self) -> None:
        self.write_rule(
            "scoped.md",
            "---\n"
            "description: Scoped fixture rule\n"
            "paths:\n"
            '  - "crates/**/src/ui/**"\n'
            '  - "resources/ui/**"\n'
            "---\n\n# Scoped\n",
        )
        self.write_rule(
            "global-with-frontmatter.md",
            "---\ndescription: Global fixture rule\n---\n"
            f"{VALIDATOR.GLOBAL_RULE_MARKER}\n\n# Global\n",
        )
        self.write_rule(
            "global-without-frontmatter.md",
            f"{VALIDATOR.GLOBAL_RULE_MARKER}\n\n# Global, no frontmatter\n",
        )
        self.assertEqual(self.errors(), [])

    def test_cursor_globs_key_is_rejected(self) -> None:
        self.write_rule(
            "cursor.md",
            "---\ndescription: Cursor-style rule\nglobs: \"**/*.rs\"\n---\n\n# Body\n",
        )
        errors = self.errors()
        self.assertTrue(
            any("`globs:` is not a scoping key the agent recognizes" in error for error in errors),
            errors,
        )

    def test_unscoped_and_unmarked_rule_is_rejected(self) -> None:
        self.write_rule("silent.md", "---\ndescription: Silent scope\n---\n\n# Body\n")
        errors = self.errors()
        self.assertTrue(any("its scope is unstated" in error for error in errors), errors)

    def test_rule_with_no_frontmatter_and_no_marker_is_rejected(self) -> None:
        self.write_rule("bare.md", "# Body only\n")
        errors = self.errors()
        self.assertTrue(any("its scope is unstated" in error for error in errors), errors)

    def test_malformed_paths_value_is_rejected(self) -> None:
        self.write_rule(
            "scalar-paths.md",
            "---\ndescription: Scalar paths\npaths: \"**/*.rs\"\n---\n\n# Body\n",
        )
        self.write_rule(
            "empty-item.md",
            "---\ndescription: Empty item\npaths:\n  - \" \"\n---\n\n# Body\n",
        )
        errors = self.errors()
        self.assertEqual(
            sum("must be a non-empty list of glob strings" in error for error in errors),
            2,
            errors,
        )

    def test_paths_list_and_global_marker_together_are_rejected(self) -> None:
        self.write_rule(
            "both.md",
            "---\n"
            "description: Scope stated twice\n"
            "paths:\n"
            '  - "crates/**/src/ui/**"\n'
            "---\n"
            f"{VALIDATOR.GLOBAL_RULE_MARKER}\n\n# Body\n",
        )
        errors = self.errors()
        self.assertTrue(
            any("its scope is stated twice" in error for error in errors), errors
        )
        # And the conforming halves stay clean, so the finding is about the
        # combination rather than about either key on its own.
        self.write_rule(
            "scoped-only.md",
            "---\ndescription: Scoped only\npaths:\n"
            '  - "resources/ui/**"\n---\n\n# Body\n',
        )
        self.write_rule(
            "global-only.md",
            "---\ndescription: Global only\n---\n"
            f"{VALIDATOR.GLOBAL_RULE_MARKER}\n\n# Body\n",
        )
        twice = [error for error in self.errors() if "its scope is stated twice" in error]
        self.assertEqual(len(twice), 1, twice)
        self.assertIn("both.md", twice[0])

    def test_dead_paths_glob_is_reported_and_live_globs_are_not(self) -> None:
        self.write_rule(
            "live.md",
            "---\ndescription: Live scope\npaths:\n"
            '  - "crates/**/src/ui/**"\n'
            '  - "scripts/check-workflow-boundaries.py"\n'
            # One brace branch matching is enough for the glob to be live.
            '  - "resources/ui/**.{blp,css}"\n'
            "---\n\n# Body\n",
        )
        self.write_rule(
            "dead.md",
            "---\ndescription: Dead scope\npaths:\n"
            '  - "crates/lushtext/tests/widget/**"\n'
            '  - "crates/renamed-away/**"\n'
            '  - "resources/ui/**.{css,svg}"\n'
            "---\n\n# Body\n",
        )
        errors = self.errors()
        dead = [error for error in errors if "matches no tracked file" in error]
        self.assertEqual(len(dead), 2, errors)
        self.assertTrue(all("dead.md" in error for error in dead), dead)
        self.assertTrue(any("crates/renamed-away/**" in error for error in dead), dead)
        self.assertTrue(any("resources/ui/**.{css,svg}" in error for error in dead), dead)

    def test_dead_scope_half_is_skipped_when_the_tracked_set_is_unknown(self) -> None:
        # git failing must not invent a dead-scope finding, and must not suppress
        # the findings that do not depend on the tracked set.
        self.write_rule(
            "unanswerable.md",
            "---\ndescription: Unanswerable scope\npaths:\n"
            '  - "crates/renamed-away/**"\n---\n\n# Body\n',
        )
        self.write_rule("silent.md", "---\ndescription: Silent scope\n---\n\n# Body\n")
        original = VALIDATOR.tracked_repository_files
        VALIDATOR.tracked_repository_files = lambda: None
        try:
            errors = VALIDATOR.validate_rules(self.root)
        finally:
            VALIDATOR.tracked_repository_files = original
        self.assertEqual([e for e in errors if "matches no tracked file" in e], [])
        self.assertTrue(any("its scope is unstated" in error for error in errors), errors)

    def test_missing_or_empty_rules_root_is_reported(self) -> None:
        self.assertTrue(any("no rule files found" in error for error in self.errors()))
        empty = Path(self.tempdir.name) / "absent"
        self.assertTrue(any("rules root is missing" in error for error in VALIDATOR.validate_rules(empty)))

    def test_openspec_paths_globs_pass_dead_glob_validation(self) -> None:
        self.write_rule(
            "openspec-aware.md",
            "---\n"
            "description: OpenSpec-aware rule\n"
            "paths:\n"
            '  - "**/*.rs"\n'
            '  - "openspec/changes/**/*.md"\n'
            '  - "openspec/specs/**/*.md"\n'
            "---\n\n# Body\n",
        )
        tracked_with_openspec = (
            *self.TRACKED,
            "openspec/changes/archive/2026-04-14-add-minimap/design.md",
            "openspec/specs/agent-guidance-loading/spec.md",
        )
        self.assertEqual(self.errors(tracked=tracked_with_openspec), [])
        dead = [e for e in self.errors() if "matches no tracked file" in e]
        self.assertEqual(len(dead), 2, dead)


if __name__ == "__main__":
    unittest.main()
