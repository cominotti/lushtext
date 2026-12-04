# Release Workflow

## Table of Contents

- [Preflight](#preflight)
- [Choose Version](#choose-version)
- [Build Release Context](#build-release-context)
- [Draft Notes](#draft-notes)
- [Dry Run](#dry-run)
- [Real Release](#real-release)
- [Monitor All Remote Workflows](#monitor-all-remote-workflows)
- [GitHub Release Notes](#github-release-notes)
- [Cominotti Flatpak Publication](#cominotti-flatpak-publication)
- [Flathub Is Not Planned](#flathub-is-not-planned)
- [Final Verification](#final-verification)

Use this as the release runbook. Prefer dry runs and read-only inspection until the version, notes, and release scope are clear.

## Preflight

1. Confirm branch, cleanliness, remotes, and tags:

```bash
git fetch --tags --prune origin
git status --short --branch
git tag --list 'v*' --sort=-v:refname | head -10
```

For a strict read-only planning pass, use `git ls-remote --tags origin 'v*'` instead of mutating local refs with `git fetch`. Before a real release, fetch tags locally.

2. If the default Git SSH path falls into askpass trouble, use the known fallback for fetch or push:

```bash
GIT_SSH_COMMAND='ssh -F /dev/null -i ~/.ssh/id_cominotti_code_signing -o IdentitiesOnly=yes -o HostName=ssh.github.com -o Port=443 -o BatchMode=yes' git fetch --tags --prune origin
```

3. Confirm tool availability before a real release:

```bash
command -v gh jq appstreamcli desktop-file-validate flatpak-builder flatpak-cargo-generator
```

The helper also needs Cargo/Rust, Git signing, and reachable `origin`.

## Choose Version

- Use explicit versions when the user gives one: `VERSION=vX.Y.Z`.
- Use `invowk cmd release bump --type patch --dry-run` to preview the next stable patch.
- If no stable tags exist, prefer an explicit `VERSION=` over `release-bump`; the bump helper starts from `v0.0.0` and may not match the package version already in the source tree.
- Use `PRERELEASE=alpha|beta|rc` for prereleases.
- Use `PROMOTE=1` when stable release promotion follows existing prerelease tags for that target.
- Never guess through an invalid semver or existing tag; stop and report the blocker.

## Build Release Context

Gather the raw context first:

```bash
.agents/skills/publish-release/scripts/collect-release-context.sh > /tmp/lushtext-release-context.md
```

If the base tag is unusual, pass it explicitly:

```bash
PREVIOUS_TAG="${PREVIOUS_TAG:?set PREVIOUS_TAG to the confirmed previous v* tag}"
.agents/skills/publish-release/scripts/collect-release-context.sh "$PREVIOUS_TAG" HEAD > /tmp/lushtext-release-context.md
```

If there is no previous `v*` tag, stop and clarify the baseline. Do not invent a last release from AppStream metadata or package versions. For the first public release, either confirm that no prior-release diff exists or ask the user for the commit/tag that represents the previous shipped code.

Then do semantic analysis:

- Inspect changed files and meaningful hunks, not just commit subjects.
- Classify user-visible features, behavior changes, fixes, packaging changes, data/schema changes, performance changes, accessibility changes, and risk.
- Check AppStream, Flatpak, desktop, GSettings, migrations, file I/O, draft/session persistence, and user data paths for manual actions or warnings.
- Use subagents when available:
  - Semantic diff pass: ask for user-visible changes, behavior changes, risks, manual actions, and bug fixes since the previous tag.
  - Release packaging pass: ask for LushText-specific release blockers, Cominotti Flatpak repository/GitHub failure modes, and rollback concerns.

## Draft Notes

Follow [release-notes.md](release-notes.md). Keep the notes file outside the repo:

```bash
NOTES=/tmp/lushtext-release-vX.Y.Z.md
```

Validate required sections and local stanza reuse:

```bash
.agents/skills/publish-release/scripts/validate-release-notes.py "$NOTES"
```

Double-check GitHub Release bodies when `gh` is available:

```bash
.agents/skills/publish-release/scripts/validate-release-notes.py "$NOTES" --gh-repo cominotti/lushtext
```

If this fails because GitHub is unreachable, do not treat stanza uniqueness as confirmed. Either restore access and rerun or clearly ask the user whether to proceed with only local evidence.

## Dry Run

Run a no-mutation release preview before any real release:

```bash
RELEASE_NOTES_FILE="$NOTES" invowk cmd release --release-version vX.Y.Z --dry-run
```

or:

```bash
RELEASE_NOTES_FILE="$NOTES" invowk cmd release bump --type patch --dry-run
```

The dry run does not prove the worktree is clean, because the real release checks that later. Verify cleanliness separately before the real run.

To prove a change to `release.yml` itself before merge, dispatch it from the branch with `dry_run` true and an **untagged** version (for example `v0.8.4-dryrun.1`; `invowk cmd release --dry-run` refuses an existing tag). The dispatch builds the dispatched commit: release metadata validates, the Flathub artifact is generated from `HEAD`, and `Release Flatpak Build` runs, while the Cominotti repository, deploy and publish jobs stay skipped. Confirm afterwards that no tag or release appeared. A dispatch with `dry_run` false is refused unless it comes from `main`.

## Real Release

Real releases must run from clean `main`. Use `YES=1` only after the user has clearly asked to proceed or confirmed the release.

```bash
RELEASE_NOTES_FILE="$NOTES" invowk cmd release --release-version vX.Y.Z --yes
```

The helper should:

- update `meson.build`;
- update `crates/lushtext/Cargo.toml`, `crates/lushtext-model/Cargo.toml`, `crates/lushtext-services/Cargo.toml`, and `crates/lushtext-ui/Cargo.toml`;
- refresh `Cargo.lock`, `formal/models/Cargo.lock`, and `fuzz/Cargo.lock`;
- insert AppStream release notes in `data/dev.cominotti.lushtext.metainfo.xml.in`;
- regenerate `build-aux/cargo-sources.json`;
- validate version surfaces, vendored sources, AppStream, desktop metadata, and Flatpak build;
- commit `chore(release): vX.Y.Z`;
- create a signed `vX.Y.Z` tag;
- push `main` and the tag to `origin`.

## Monitor All Remote Workflows

After the tag push, identify the exact release commit and monitor every GitHub Actions run created for both the pushed `main` commit and the pushed release tag. Resolve required release roles first with `scripts/agent-topology.py release-workflows`; do not assume workflow filenames or watch only the publication role.

```bash
VERSION=vX.Y.Z
RELEASE_SHA="$(git rev-list -n 1 "$VERSION")"
REMOTE_MAIN_SHA="$(git ls-remote origin refs/heads/main | awk '{print $1}')"
REMOTE_TAG_OBJECT_SHA="$(git ls-remote origin "refs/tags/$VERSION" | awk '{print $1}')"
REMOTE_TAG_COMMIT_SHA="$(git ls-remote origin "refs/tags/$VERSION^{}" | awk '{print $1}')"
test -n "$REMOTE_TAG_OBJECT_SHA"
test "$REMOTE_MAIN_SHA" = "$RELEASE_SHA"
test "$REMOTE_TAG_COMMIT_SHA" = "$RELEASE_SHA"
gh run list --commit "$RELEASE_SHA" --limit 50 \
  --json databaseId,name,displayTitle,event,headBranch,headSha,status,conclusion,url
gh run list --branch "$VERSION" --limit 50 \
  --json databaseId,name,displayTitle,event,headBranch,headSha,status,conclusion,url
```

Signed releases use annotated tags, so `refs/tags/$VERSION` identifies the tag
object rather than the release commit. The peeled `refs/tags/$VERSION^{}` ref
must exist and equal `RELEASE_SHA`; comparing only the tag-object SHA is not a
remote release-commit proof.

Required release-critical runs are the tag-triggered workflows discovered for the `publication` and `benchmark-report` roles. The helper fails if either role is missing, duplicated, or no longer triggered by `v*` tags. Push-triggered workflows for the release commit, such as CI, Flatpak, Snap, and Release Dry Run, are also part of the green release surface whenever GitHub starts them. Recovery commits or manual recovery dispatches become part of the same surface and must also finish green. The 30-minute timeout ceiling is in the skill's Non-Negotiables.

Watch every discovered run until it is completed:

```bash
gh run watch <run-id> --exit-status
```

Then re-query by exact commit, tag branch, and any recovery commit SHA, and judge the result against the skill's green standard (Non-Negotiables and Completion Standard).

If any workflow is not successful, read its logs, fix the underlying issue, and rerun. If the public tag already exists and the fix is only in release tooling or workflow configuration, keep the tag immutable and dispatch the repaired workflow from `main` once the fix is merged there: a `release.yml` dispatch that is not a dry run is refused off `main`, it builds the dispatched commit, and its Flathub artifact still resolves the public tag's commit. Prove a fix to `release.yml` first with a dry-run dispatch from its branch (see Dry Run). Repeat the workflow sweep after each fix until the surface is fully green or an external maintainer-controlled blocker prevents repair. When a replacement run supersedes a failed, cancelled, or timed-out run, keep both run IDs in the final report.

Do not answer "CI is green" or "release complete" from local validation, a successful push, or a single successful workflow. Always name the exact SHA, workflow names, run IDs, and conclusions you checked.

## GitHub Release Notes

If the GitHub Release exists, replace generated notes with the authored notes:

```bash
gh release edit vX.Y.Z --title "LushText vX.Y.Z" --notes-file "$NOTES"
```

If it does not exist after the workflow is complete:

```bash
gh release create vX.Y.Z --verify-tag --title "LushText vX.Y.Z" --notes-file "$NOTES"
```

For prerelease tags, mark the GitHub Release as prerelease:

```bash
gh release edit vX.Y.Z-alpha.1 --prerelease --latest=false
```

Stable releases can let GitHub choose `latest` automatically unless the user asks otherwise.

## Cominotti Flatpak Publication

The release workflow treats the Cominotti Flatpak repository at `https://flatpak.cominotti.dev/` as the primary Flatpak channel. When `COMINOTTI_FLATPAK_PRIVATE_KEY_B64`, `COMINOTTI_FLATPAK_PUBLIC_KEY_B64`, and `COMINOTTI_FLATPAK_GPG_KEY` are configured, it generates and verifies the signed repository artifact for the release tag.

The default hosted backend is Cloudflare Pages direct upload. Configure `CLOUDFLARE_API_TOKEN`, `CLOUDFLARE_ACCOUNT_ID`, and optionally `COMINOTTI_FLATPAK_CLOUDFLARE_PAGES_PROJECT` (default `cominotti-sw-flatpak`) for automatic deployment. If `COMINOTTI_FLATPAK_DEPLOY_COMMAND` is configured, the workflow uses that command instead with `COMINOTTI_FLATPAK_STAGING_DIR` pointing at the generated staging directory. If deploy config is missing, report the uploaded `cominotti-flatpak-repository` artifact as the manual publication handoff.

Local generation uses the public Git tag and commit, produces signed remote descriptors, and should never ask users to install with `--no-gpg-verify`:

```bash
invowk cmd cominotti-flatpak repo --release-version vX.Y.Z COMINOTTI_FLATPAK_PUBLIC_KEY=/path/to/public.asc COMINOTTI_FLATPAK_GPG_KEY=<fingerprint-or-keyid>
invowk cmd cominotti-flatpak verify
invowk cmd cominotti-flatpak limits
```

For CI-style metadata checks without building the full repository, use:

```bash
COMINOTTI_FLATPAK_SKIP_BUILD=1 invowk cmd cominotti-flatpak repo --release-version vX.Y.Z COMINOTTI_FLATPAK_PUBLIC_KEY=/path/to/public.asc
invowk cmd cominotti-flatpak verify
invowk cmd cominotti-flatpak limits
```

If the Pages-limit check fails, use Cloudflare R2 behind `flatpak.cominotti.dev` before falling back to GitHub Pages or Netlify.

## Flathub Is Not Planned

The Cominotti remote at `https://flatpak.cominotti.dev/` is the only Flatpak
channel; the skipped Flathub PR step needs no report, and `invowk cmd flathub manifest`
/ `invowk cmd flathub verify` are not part of a release (see the skill and
`openspec/specs/flathub-publication/spec.md`).

## Final Verification

Report:

- release commit SHA and tag;
- GitHub Release URL or exact blocker;
- every GitHub Actions workflow run checked by exact release SHA, tag branch, and recovery SHA if applicable, with run ID and conclusion;
- any failed, cancelled, timed-out, skipped-required, or missing release workflow responsibility, plus the successful replacement run ID that superseded it when recovery succeeded;
- Cominotti Flatpak repository artifact/deploy result or exact skipped/manual action;
- any AppStream, Flatpak, or packaging caveats;
- any user-facing manual actions, warnings, deprecations, or rollback notes.
