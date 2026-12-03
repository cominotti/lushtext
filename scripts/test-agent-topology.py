#!/usr/bin/env python3
"""Adversarial tests for layout-independent agent topology discovery."""

from __future__ import annotations

import importlib.util
import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock


SCRIPT = Path(__file__).with_name("agent-topology.py")
SPEC = importlib.util.spec_from_file_location("agent_topology", SCRIPT)
if SPEC is None or SPEC.loader is None:  # pragma: no cover
    raise RuntimeError(f"Could not load {SCRIPT}")
TOPOLOGY = importlib.util.module_from_spec(SPEC)
sys.modules[SPEC.name] = TOPOLOGY
SPEC.loader.exec_module(TOPOLOGY)


class AgentTopologyTests(unittest.TestCase):
    def setUp(self) -> None:
        self.tempdir = tempfile.TemporaryDirectory()
        self.root = Path(self.tempdir.name)
        self.policy = {
            "performance": {
                "package_metadata_namespace": "lushtext-agent",
                "package_metadata_key": "performance-roots",
                "fallback_suffixes": ["src/ui", "src/services", "src/model", "benches"],
            },
            "release": {
                "workflow_role_marker": "agent-release-role",
                "required_workflow_roles": ["publication", "benchmark-report"],
            },
        }
        engine = self.root / "components" / "renamed-editor"
        platform = self.root / "libraries" / "renamed-platform"
        for directory in (engine, platform):
            directory.mkdir(parents=True)
            (directory / "Cargo.toml").write_text("[package]\nname='fixture'\n", encoding="utf-8")
        self.metadata = {
            "workspace_root": str(self.root),
            "workspace_members": ["engine-id", "platform-id"],
            "packages": [
                {
                    "id": "engine-id",
                    "name": "text-engine-after-rename",
                    "manifest_path": str(engine / "Cargo.toml"),
                    "metadata": {
                        "lushtext-agent": {
                            "performance-roots": ["source/presentation", "source/io"],
                            "release-ui-roots": ["source/presentation"],
                            "release-service-roots": ["source/io"],
                            "release-model-roots": ["source/domain"],
                        }
                    },
                    "targets": [
                        {
                            "name": "renamed-widget-suite",
                            "kind": ["test"],
                            "src_path": str(engine / "verification" / "widgets.rs"),
                            "required-features": ["gtk-tests"],
                            "test": True,
                        }
                    ],
                },
                {
                    "id": "platform-id",
                    "name": "platform-after-rename",
                    "manifest_path": str(platform / "Cargo.toml"),
                    "metadata": {"lushtext-agent": {"performance-roots": ["code"]}},
                    "targets": [],
                },
            ],
        }
        self.topology = TOPOLOGY.WorkspaceTopology(self.metadata, self.policy, self.root)

    def tearDown(self) -> None:
        self.tempdir.cleanup()

    def test_performance_scope_survives_package_and_directory_renames(self) -> None:
        self.assertTrue(
            self.topology.performance_path(
                "components/renamed-editor/source/presentation/window.rs"
            )
        )
        self.assertTrue(
            self.topology.performance_path("libraries/renamed-platform/code/lib.rs")
        )
        self.assertTrue(
            self.topology.performance_path("components/renamed-editor/Cargo.toml")
        )
        self.assertTrue(self.topology.performance_path("Cargo.lock"))
        self.assertFalse(
            self.topology.performance_path("components/renamed-editor/docs/design.md")
        )

    def test_release_categories_use_roles_and_file_types_not_fixed_names(self) -> None:
        self.assertEqual(
            self.topology.release_categories(
                "components/renamed-editor/source/presentation/window.rs"
            ),
            {"ui"},
        )
        self.assertEqual(
            self.topology.release_categories("packaging/org.example.Editor.metainfo.xml.in"),
            {"packaging"},
        )
        self.assertEqual(
            self.topology.release_categories(".github/workflows/publish-renamed.yaml"),
            {"release-automation"},
        )

    def test_test_target_discovery_uses_cargo_target_metadata(self) -> None:
        self.assertEqual(
            self.topology.testing_surfaces(),
            [
                {
                    "package": "text-engine-after-rename",
                    "manifest": "components/renamed-editor/Cargo.toml",
                    "target": "renamed-widget-suite",
                    "kind": ["test"],
                    "src_path": "components/renamed-editor/verification/widgets.rs",
                    "required_features": ["gtk-tests"],
                }
            ],
        )

    def test_metainfo_discovery_accepts_an_alternate_name_and_location(self) -> None:
        clean_env = {
            **TOPOLOGY._clean_git_env(),
            "GIT_CONFIG_GLOBAL": "/dev/null",
            "GIT_CONFIG_NOSYSTEM": "1",
        }
        subprocess.run(["git", "init", "-q"], cwd=self.root, env=clean_env, check=True)
        metainfo = self.root / "packaging" / "org.example.Editor.metainfo.xml.in"
        metainfo.parent.mkdir()
        metainfo.write_text("<component/>\n", encoding="utf-8")
        subprocess.run(
            ["git", "add", str(metainfo.relative_to(self.root))],
            cwd=self.root,
            env=clean_env,
            check=True,
        )
        with mock.patch.dict(
            os.environ,
            {
                "GIT_DIR": str(TOPOLOGY.DEFAULT_REPO_ROOT / ".git"),
                "GIT_INDEX_FILE": str(TOPOLOGY.DEFAULT_REPO_ROOT / ".git" / "index"),
            },
        ):
            self.assertEqual(
                TOPOLOGY.discover_metainfo(self.root),
                ["packaging/org.example.Editor.metainfo.xml.in"],
            )

    def test_metadata_fixture_round_trips_through_loader(self) -> None:
        metadata_path = self.root / "metadata.json"
        metadata_path.write_text(json.dumps(self.metadata), encoding="utf-8")
        self.assertEqual(
            TOPOLOGY.load_cargo_metadata(self.root, metadata_path)["workspace_members"],
            ["engine-id", "platform-id"],
        )

    def test_release_workflow_roles_survive_file_and_display_name_renames(self) -> None:
        workflows = self.root / ".github" / "workflows"
        workflows.mkdir(parents=True)
        (workflows / "publish-any-name.yaml").write_text(
            "# agent-release-role: publication\n"
            "name: Ship Renamed Product\n"
            "on:\n  push:\n    tags: ['v*']\n",
            encoding="utf-8",
        )
        (workflows / "measure-any-name.yml").write_text(
            "# agent-release-role: benchmark-report\n"
            'name: "Measure Renamed Product"\n'
            "on:\n  push:\n    tags:\n      - 'v*'\n",
            encoding="utf-8",
        )
        discovered = TOPOLOGY.discover_release_workflows(self.root, self.policy)
        self.assertEqual(
            [(item["role"], item["name"]) for item in discovered],
            [
                ("benchmark-report", "Measure Renamed Product"),
                ("publication", "Ship Renamed Product"),
            ],
        )

    def test_stale_registered_root_fails_instead_of_hiding_scope(self) -> None:
        errors = self.topology.validation_errors()
        self.assertIn(
            "text-engine-after-rename: performance-roots root does not exist: source/presentation",
            errors,
        )


class LensFixture(unittest.TestCase):
    """A small workspace and policy shared by the review-lens tests; it has no tests of its own."""

    POLICY = {
        "performance": {
            "package_metadata_namespace": "lushtext-agent",
            "package_metadata_key": "performance-roots",
            "fallback_suffixes": ["src/ui", "src/services", "src/model", "benches"],
        },
        "data_safety": {
            "skill": "data-safety",
            "path_suffixes": ["src/ui", "src/services", "src/model"],
            "content_patterns": [
                {"keyword": "spawn_blocking_then", "pattern": "spawn_blocking_then"},
                {"keyword": "persistence", "pattern": "json_store|durable_write"},
            ],
        },
        "architecture": {
            "skill": "rust-hex-arch",
            "path_suffixes": [
                "lushtext-model/src",
                "lushtext-services/src",
                "lushtext-ui/src",
                "lushtext/src",
            ],
        },
    }

    def setUp(self) -> None:
        self.tempdir = tempfile.TemporaryDirectory()
        self.root = Path(self.tempdir.name)
        packages = []
        for name, root, roots in (
            ("lushtext-ui", "crates/lushtext-ui", ["src/ui", "src/services", "src/model"]),
            ("gtk-lush-settle", "crates/gtk-lush/settle", ["src"]),
            ("gtk-lush-tasks", "crates/gtk-lush/tasks", []),
        ):
            directory = self.root / root
            directory.mkdir(parents=True)
            (directory / "Cargo.toml").write_text("[package]\nname='fixture'\n", encoding="utf-8")
            packages.append(
                {
                    "id": name,
                    "name": name,
                    "manifest_path": str(directory / "Cargo.toml"),
                    "metadata": {"lushtext-agent": {"performance-roots": roots}},
                    "targets": [],
                }
            )
        metadata = {
            "workspace_root": str(self.root),
            "workspace_members": [package["id"] for package in packages],
            "packages": packages,
        }
        self.topology = TOPOLOGY.WorkspaceTopology(metadata, self.POLICY, self.root)

    def tearDown(self) -> None:
        self.tempdir.cleanup()



class ReviewLensTests(LensFixture):
    """The review fan-out flags of `review-lenses`, from the skills' declared triggers."""

    def lenses(self, *changes: tuple[str, str], texts: dict[str, str] | None = None) -> dict[str, object]:
        return TOPOLOGY.review_lenses(
            self.topology,
            self.POLICY,
            [TOPOLOGY.ChangedPath(status, path) for status, path in changes],
            texts or {},
        )

    def flags(self, result: dict[str, object]) -> tuple[bool, bool, bool, bool]:
        return (
            result["architecture"],
            result["data"],
            result["performance"],
            result["modules_moved"],
        )

    def test_draft_service_edit_is_architecture_data_and_performance(self) -> None:
        result = self.lenses(("M", "crates/lushtext-ui/src/services/draft_service.rs"))
        self.assertEqual(self.flags(result), (True, True, True, False))

    def test_extracted_model_crate_edit_is_data_and_performance(self) -> None:
        policy = {
            **self.POLICY,
            "data_safety": {
                **self.POLICY["data_safety"],
                "path_suffixes": ["src/ui", "src/services", "src/model", "lushtext-model/src"],
            },
        }
        result = TOPOLOGY.review_lenses(
            self.topology,
            policy,
            [TOPOLOGY.ChangedPath("M", "crates/lushtext-model/src/draft.rs")],
            {},
        )
        self.assertTrue(result["data"])

    def test_extracted_services_crate_edit_is_data(self) -> None:
        policy = {
            **self.POLICY,
            "data_safety": {
                **self.POLICY["data_safety"],
                "path_suffixes": [
                    "src/ui",
                    "src/services",
                    "src/model",
                    "lushtext-model/src",
                    "lushtext-services/src",
                ],
            },
        }
        result = TOPOLOGY.review_lenses(
            self.topology,
            policy,
            [TOPOLOGY.ChangedPath("M", "crates/lushtext-services/src/draft_service.rs")],
            {},
        )
        self.assertTrue(result["data"])

    def test_docs_edit_needs_no_domain_lens(self) -> None:
        result = self.lenses(("M", "docs/memorials/x.md"), ("A", "openspec/changes/x/design.md"))
        self.assertEqual(self.flags(result), (False, False, False, False))

    def test_gtk_lush_settle_edit_is_performance_only(self) -> None:
        result = self.lenses(
            ("M", "crates/gtk-lush/settle/src/lib.rs"),
            texts={"crates/gtk-lush/settle/src/lib.rs": "fn debounce() {}"},
        )
        self.assertEqual(self.flags(result), (False, False, True, False))

    def test_application_crate_edit_sets_architecture_without_module_move(self) -> None:
        for path in (
            "crates/lushtext-model/src/values/mod.rs",
            "crates/lushtext-services/src/persistence/draft_service.rs",
            "crates/lushtext-ui/src/ui/sidebar/policy.rs",
            "crates/lushtext/src/main.rs",
        ):
            result = self.lenses(("M", path))
            self.assertTrue(result["architecture"], f"{path} should set architecture=True")
            self.assertFalse(result["modules_moved"], f"{path} should not set modules_moved")
        for non_app_path in (
            "crates/lushtext/tests/widget/window.rs",
            "crates/lushtext-model/tests/x.rs",
            "crates/lushtext-ui/benches/benchmarks.rs",
            "crates/gtk-lush/settle/src/lib.rs",
        ):
            result = self.lenses(("M", non_app_path))
            self.assertFalse(result["architecture"], f"{non_app_path} must stay architecture=False")

    def test_renamed_module_is_a_module_move(self) -> None:
        result = self.lenses(
            ("R", "crates/lushtext-ui/src/model/old_name.rs"),
            ("R", "crates/lushtext-ui/src/model/new_name.rs"),
        )
        self.assertEqual(self.flags(result), (True, True, True, True))
        result = self.lenses(("A", "crates/gtk-lush/settle/tests/new_test.rs"))
        self.assertFalse(result["modules_moved"], "a test file outside src/ is not a module move")

    def test_content_pattern_outside_the_suffixes_is_data(self) -> None:
        path = "crates/gtk-lush/tasks/src/lib.rs"
        result = self.lenses(("M", path), texts={path: "pub fn spawn_blocking_then<S>() {}"})
        self.assertEqual(self.flags(result), (False, True, False, False))
        self.assertEqual(result["data_content_hits"], {path: ["spawn_blocking_then"]})
        result = self.lenses(("M", path), texts={path: "pub fn unrelated() {}"})
        self.assertEqual(self.flags(result), (False, False, False, False))

    def test_collect_changes_reads_renames_uncommitted_and_untracked(self) -> None:
        env = dict(TOPOLOGY.scrubbed_git_env(), GIT_CONFIG_GLOBAL="/dev/null", GIT_CONFIG_NOSYSTEM="1")

        def git(*args: str) -> None:
            subprocess.run(
                ["git", "-C", str(self.root), "-c", "core.hooksPath=/dev/null", "-c", "user.name=t",
                 "-c", "user.email=t@example.invalid", "-c", "commit.gpgsign=false", *args],
                check=True, capture_output=True, env=env,
            )

        subprocess.run(["git", "init", "-q", "-b", "main", str(self.root)], check=True, env=env)
        source = self.root / "crates" / "gtk-lush" / "tasks" / "src"
        source.mkdir(parents=True)
        (source / "lib.rs").write_text("pub fn a() {}\npub fn b() {}\npub fn c() {}\n", encoding="utf-8")
        git("add", "-A")
        git("commit", "-q", "-m", "base")
        git("checkout", "-q", "-b", "change")
        git("mv", "crates/gtk-lush/tasks/src/lib.rs", "crates/gtk-lush/tasks/src/core.rs")
        git("commit", "-q", "-m", "rename")
        (source / "core.rs").write_text(
            "pub fn a() {}\npub fn b() {}\npub fn c() {}\npub fn spawn_blocking_then() {}\n", encoding="utf-8"
        )
        (source / "fresh.rs").write_text("pub fn json_store() {}\n", encoding="utf-8")
        changes, texts = TOPOLOGY.collect_changes(self.root, "main")
        by_path = {change.path: change.status for change in changes}
        self.assertEqual(by_path.get("crates/gtk-lush/tasks/src/lib.rs"), "R")
        self.assertEqual(by_path.get("crates/gtk-lush/tasks/src/core.rs"), "R")
        self.assertEqual(by_path.get("crates/gtk-lush/tasks/src/fresh.rs"), "A")
        self.assertIn("spawn_blocking_then", texts["crates/gtk-lush/tasks/src/core.rs"])
        self.assertIn("json_store", texts["crates/gtk-lush/tasks/src/fresh.rs"])
        result = TOPOLOGY.review_lenses(self.topology, self.POLICY, changes, texts)
        self.assertEqual(self.flags(result), (False, True, False, True))

    def test_a_policy_without_the_data_safety_table_fails(self) -> None:
        # A branch that predates the [data_safety] table must not read as
        # "no data lens owed" (Fable review M2): the selector refuses instead.
        change = [TOPOLOGY.ChangedPath("M", "crates/lushtext-ui/src/services/draft_service.rs")]
        for policy in (
            {key: value for key, value in self.POLICY.items() if key != "data_safety"},
            {**self.POLICY, "data_safety": {"skill": "data-safety", "content_patterns": []}},
            {**self.POLICY, "data_safety": {"skill": "data-safety", "path_suffixes": []}},
        ):
            with self.assertRaises(ValueError):
                TOPOLOGY.review_lenses(self.topology, policy, change, {})

    def test_a_policy_without_the_architecture_table_fails(self) -> None:
        change = [TOPOLOGY.ChangedPath("M", "crates/lushtext-ui/src/ui/sidebar/policy.rs")]
        for policy in (
            {key: value for key, value in self.POLICY.items() if key != "architecture"},
            {**self.POLICY, "architecture": "not-a-dict"},
            {**self.POLICY, "architecture": {"skill": "   ", "path_suffixes": ["lushtext-ui/src"]}},
            {**self.POLICY, "architecture": {"skill": "rust-hex-arch", "path_suffixes": []}},
            {**self.POLICY, "architecture": {"skill": "rust-hex-arch", "path_suffixes": "lushtext-ui/src"}},
            {**self.POLICY, "architecture": {"skill": "rust-hex-arch", "path_suffixes": 123}},
            {**self.POLICY, "architecture": {"skill": "rust-hex-arch", "path_suffixes": ["lushtext-ui/src/"]}},
        ):
            with self.assertRaises(ValueError):
                TOPOLOGY.review_lenses(self.topology, policy, change, {})

    def test_the_cli_exits_non_zero_without_the_architecture_table(self) -> None:
        policy_file = self.root / "policy-no-arch.toml"
        policy_file.write_text(
            "[performance]\npackage_metadata_namespace = 'lushtext-agent'\n"
            "package_metadata_key = 'performance-roots'\nfallback_suffixes = []\n"
            "[data_safety]\nskill = 'data-safety'\npath_suffixes = ['src/ui']\n"
            "content_patterns = [{ keyword = 'persistence', pattern = 'json_store' }]\n"
            "[release]\nworkflow_role_marker = 'agent-release-role'\nrequired_workflow_roles = []\n",
            encoding="utf-8",
        )
        metadata_file = self.root / "metadata-no-arch.json"
        metadata_file.write_text(
            json.dumps({"workspace_root": str(self.root), "workspace_members": [], "packages": []}),
            encoding="utf-8",
        )
        env = dict(TOPOLOGY.scrubbed_git_env(), GIT_CONFIG_GLOBAL="/dev/null", GIT_CONFIG_NOSYSTEM="1")
        subprocess.run(["git", "init", "-q", "-b", "main", str(self.root)], check=True, env=env)
        subprocess.run(
            ["git", "-C", str(self.root), "-c", "user.name=t", "-c", "user.email=t@example.invalid",
             "-c", "commit.gpgsign=false", "-c", "core.hooksPath=/dev/null", "commit", "-q",
             "--allow-empty", "-m", "base"],
            check=True, capture_output=True, env=env,
        )
        run = subprocess.run(
            [sys.executable, str(SCRIPT), "--repo-root", str(self.root), "--metadata-json",
             str(metadata_file), "--policy", str(policy_file), "review-lenses", "--base", "main"],
            capture_output=True, text=True, env=env,
        )
        self.assertNotEqual(run.returncode, 0, run.stdout)
        self.assertIn("architecture", run.stderr)

    def test_the_cli_exits_non_zero_without_the_data_safety_table(self) -> None:
        policy_file = self.root / "policy.toml"
        policy_file.write_text(
            "[performance]\npackage_metadata_namespace = 'lushtext-agent'\n"
            "package_metadata_key = 'performance-roots'\nfallback_suffixes = []\n"
            "[release]\nworkflow_role_marker = 'agent-release-role'\nrequired_workflow_roles = []\n",
            encoding="utf-8",
        )
        metadata_file = self.root / "metadata.json"
        metadata_file.write_text(
            json.dumps({"workspace_root": str(self.root), "workspace_members": [], "packages": []}),
            encoding="utf-8",
        )
        env = dict(TOPOLOGY.scrubbed_git_env(), GIT_CONFIG_GLOBAL="/dev/null", GIT_CONFIG_NOSYSTEM="1")
        subprocess.run(["git", "init", "-q", "-b", "main", str(self.root)], check=True, env=env)
        subprocess.run(
            ["git", "-C", str(self.root), "-c", "user.name=t", "-c", "user.email=t@example.invalid",
             "-c", "commit.gpgsign=false", "-c", "core.hooksPath=/dev/null", "commit", "-q",
             "--allow-empty", "-m", "base"],
            check=True, capture_output=True, env=env,
        )
        run = subprocess.run(
            [sys.executable, str(SCRIPT), "--repo-root", str(self.root), "--metadata-json",
             str(metadata_file), "--policy", str(policy_file), "review-lenses", "--base", "main"],
            capture_output=True, text=True, env=env,
        )
        self.assertNotEqual(run.returncode, 0, run.stdout)
        self.assertIn("data_safety", run.stderr)

    def test_flags_only_prints_one_line_with_the_four_flags(self) -> None:
        # The workflow's scope reading copies this line; it must be short.
        line = TOPOLOGY.flags_line(
            self.lenses(("M", "crates/lushtext-ui/src/services/draft_service.rs"))
        )
        self.assertNotIn("\n", line)
        self.assertEqual(
            json.loads(line),
            {"architecture": True, "data": True, "modules_moved": False, "performance": True},
        )



class LensTriggerDriftTests(LensFixture):
    """The lens selector and the skills' trigger text agree in both directions."""

    DATA = (
        "Data-loss guard. Applies to Rust changes under ui/, services/ or model/ and to any code "
        "touching spawn_blocking_then or persistence; invoke $data-safety by name."
    )
    PERF = (
        "Performance entry point. Use for Rust changes in ui, services, model, benches or the GTK Lush "
        "settle crates, their Cargo dependency changes, and search/replace questions."
    )
    ARCH = (
        "Architecture review for LushText Rust under lushtext-model/, lushtext-services/, "
        "lushtext-ui/ or lushtext/: dependency direction, value types and ports."
    )

    def errors(
        self, data: str | None = None, perf: str | None = None, arch: str | None = None
    ) -> list[str]:
        policy = dict(self.POLICY)
        policy["performance"] = {**self.POLICY["performance"], "umbrella": "gtk-perf-review"}
        return TOPOLOGY.lens_trigger_errors(
            self.topology,
            policy,
            {
                "data-safety": self.DATA if data is None else data,
                "gtk-perf-review": self.PERF if perf is None else perf,
                "rust-hex-arch": self.ARCH if arch is None else arch,
            },
        )

    def test_matching_triggers_pass(self) -> None:
        self.assertEqual(self.errors(), [])

    def test_a_data_path_the_description_names_must_be_selected(self) -> None:
        errors = self.errors(data=self.DATA.replace("model/ and", "model/, tests/ and"))
        self.assertTrue(any("tests/" in e and "not in [data_safety].path_suffixes" in e for e in errors), errors)

    def test_a_selected_data_path_must_be_named(self) -> None:
        errors = self.errors(data=self.DATA.replace(", services/ or model/", " or services/"))
        self.assertTrue(any("model/" in e and "not named" in e for e in errors), errors)

    def test_a_data_keyword_the_description_names_must_be_selected(self) -> None:
        errors = self.errors(data=self.DATA.replace("spawn_blocking_then or", "spawn_blocking_then, buffer state or"))
        self.assertTrue(any("buffer state" in e and "no content pattern" in e for e in errors), errors)

    def test_a_selected_data_keyword_must_be_named(self) -> None:
        errors = self.errors(data=self.DATA.replace("spawn_blocking_then or persistence", "spawn_blocking_then"))
        self.assertTrue(any("persistence" in e and "not named" in e for e in errors), errors)

    def test_a_missing_data_trigger_clause_fails(self) -> None:
        errors = self.errors(data="Data-loss guard for drafts.")
        self.assertTrue(any("touching" in e for e in errors), errors)

    def test_a_performance_area_the_description_names_must_be_selected(self) -> None:
        errors = self.errors(perf=self.PERF.replace("settle crates", "settle and viewport crates"))
        self.assertTrue(any("viewport" in e and "not in the performance scope" in e for e in errors), errors)

    def test_a_selected_performance_area_must_be_named(self) -> None:
        errors = self.errors(perf=self.PERF.replace("or the GTK Lush settle crates", "crates"))
        self.assertTrue(any("settle" in e and "not named" in e for e in errors), errors)

    def test_an_architecture_path_the_description_names_must_be_selected(self) -> None:
        errors = self.errors(arch=self.ARCH.replace("lushtext/", "lushtext/, benches/"))
        self.assertTrue(any("benches/" in e and "not in [architecture].path_suffixes" in e for e in errors), errors)

    def test_a_selected_architecture_path_must_be_named(self) -> None:
        errors = self.errors(arch=self.ARCH.replace("lushtext-model/, ", ""))
        self.assertTrue(any("lushtext-model/" in e and "not named" in e for e in errors), errors)

    def test_missing_or_malformed_architecture_table_fails_trigger_validation(self) -> None:
        for broken in (
            {k: v for k, v in self.POLICY.items() if k != "architecture"},
            {**self.POLICY, "architecture": "not-a-dict"},
            {**self.POLICY, "architecture": {"skill": "rust-hex-arch", "path_suffixes": "lushtext-ui/src"}},
            {**self.POLICY, "architecture": {"skill": "rust-hex-arch", "path_suffixes": 123}},
        ):
            broken_policy = dict(broken)
            broken_policy["performance"] = {**self.POLICY["performance"], "umbrella": "gtk-perf-review"}
            errors = TOPOLOGY.lens_trigger_errors(
                self.topology,
                broken_policy,
                {"data-safety": self.DATA, "gtk-perf-review": self.PERF, "rust-hex-arch": self.ARCH},
            )
            self.assertTrue(any("architecture" in e for e in errors), errors)


if __name__ == "__main__":
    unittest.main()
