---
name: release
description: Prepare or publish a Yian Assets GitHub release, including version updates, three-platform builds, release notes, and verification. Use when asked to prepare or ship a new version of this repository.
---

# Yian Assets release

Use this workflow for `jitwxs/yian-assets`. Read the current `.github/workflows/build.yml`, `Cargo.toml`, `scripts/build.sh`, and `crates/workbench/src/update.rs` first; they define the actual version, asset names, and update contract. Preserve unrelated local changes and do not assume that preparing a release authorizes publishing it.

1. Establish the requested version and scope. Check branch and working tree, existing local and remote tags, and the latest published release. Do not overwrite or move an existing release tag. Compare changes since the previous release for accurate notes; do not invent fixes.
2. Set `[workspace.package].version` in `Cargo.toml` to the requested stable SemVer and update the workspace entries in `Cargo.lock`. Confirm version, lockfile, and tag `v<version>` agree. Review the diff, run `./scripts/build.sh check`, and validate modified workflows with `actionlint` when available.
3. If the user authorized pushing, commit the intended changes, push the intended branch, then create and push the exact `v<version>` tag. The tag triggers `.github/workflows/build.yml`; pushing the branch alone does not create a release. The repository uses SHA-256 Git objects, so keep the workflow's SHA-256 checkout rather than replacing it blindly with a default checkout action.
4. Monitor the tag-triggered Actions run until the three build jobs and draft job finish. Investigate failures from the job logs; do not claim a release exists just because a tag was pushed. The workflow currently builds macOS ARM64, Windows x64 (MSVC), and Linux x64 on separate GitHub-hosted runners. A successful run creates a draft release and uploads the packages plus `SHA256SUMS`; manual runs on branches only upload temporary Actions artifacts.
5. Verify the draft's tag, version, release notes, assets and checksums. Keep filenames consistent with both the workflow and the exact platform/architecture matching in `update.rs`. Inspect downloaded archives and test on the target systems when available; CI compilation alone does not prove they launch. macOS packages currently use an ad hoc signature, not Developer ID signing or notarization. A checksum stored beside an asset detects corruption but does not establish publisher identity.
6. Write Chinese release notes using the established `**(1) Feature**` and `**(2) Fix Bugs**` sections, grouped by user-facing changes. If there are no relevant fixes, say so rather than manufacturing a comparison. Mention material distribution limitations. Review the draft before publishing; publish only when authorized in the current task, then verify the published release and exact assets. The application checks published stable releases and opens the release page; it does not install updates itself.

If a build, asset verification, signature check, or publication fails, report the exact remaining state and preserve the existing tag and draft. Do not delete or recreate a release or tag without explicit authorization.
