# Safe Workspace Removal Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Let Delete Workspace remove a managed workspace while preserving real projects and unrelated OpenIDEA metadata in place.

**Architecture:** Keep the existing `DELETE_WORKSPACE_SCRIPT` and `DELETE_WORKSPACE_PS_SCRIPT` command boundary. Both scripts will delete only managed links plus `workspace.json`, then remove metadata and root directories only when empty; no Rust API or command-signature changes are needed.

**Tech Stack:** Rust 2024, POSIX `sh`, Windows PowerShell, existing `cargo test` integration tests.

**Spec:** `docs/superpowers/specs/2026-12-23-safe-workspace-removal-design.md`

## Global Constraints

- Never delete or relocate real files, real directories, or metadata other than `.openidea/workspace.json`.
- Preserve the existing guards rejecting a missing/symlinked workspace root and a missing manifest.
- Keep POSIX and PowerShell behavior equivalent.
- Preserve the user's existing uncommitted `src/lib.rs` changes outside the deletion assertions being updated.

## Review Focus

- Real project content: must remain byte-for-byte unchanged after successful removal; pinned by the POSIX and Windows preserved-content tests.
- Extra IDE metadata: `changelists.json` and `.gitignore` must remain, preventing root cleanup; pinned by the same tests.
- Clean workspaces: links, manifest, metadata directory, and root must still disappear; pinned by the existing clean deletion phase.
- Reparse-point safety: PowerShell must skip non-reparse entries explicitly after its refusal guard is removed; pinned by the Windows real-directory assertion.
- Genuine deletion failures: command stderr must still reach the Workspace view; retained by `delete_workspace_failure_is_reported_to_the_view` with a generic permission-denied fixture.

---

### Task 1: Preserve Content During Workspace Removal

**Files:**
- Modify: `src/projection.rs:424-475,1086-1115`
- Modify: `src/lib.rs:3176-3235`
- Modify: `README.md:14`

**Interfaces:**
- Consumes: `delete_workspace_command_args(dir: &str) -> Vec<String>` and `delete_workspace_powershell_command(dir: &str) -> (Vec<String>, String)`.
- Produces: unchanged public signatures; successful script output remains the resolved workspace directory followed by a newline.

- [ ] **Step 1: Write failing preserved-content regression tests**

Rework the existing POSIX deletion test into `delete_workspace_script_preserves_real_content_and_metadata`. Keep its clean-workspace deletion phase, then create a second workspace containing one managed symlink, a real `openidea-py-playground/README.md`, and `.openidea/changelists.json` plus `.openidea/.gitignore`. Assert exit status 0, managed link and manifest absence, unchanged real file and metadata contents, and continued existence of the non-empty root.

Add the equivalent `#[cfg(windows)]` PowerShell deletion test using `delete_workspace_powershell_command`, a junction, a real project file, and extra metadata. Assert the same observable outcomes.

Update the stale `src/lib.rs` assertion that requires the old refusal text; change the generic error-propagation fixture to `permission denied` without altering its error-handling assertions.

- [ ] **Step 2: Run the POSIX regression test and verify the old behavior fails**

Run: `cargo test delete_workspace_script_preserves_real_content_and_metadata`

Expected: FAIL with the old `Refusing to delete real file or directory` refusal; the real project and metadata remain untouched.

- [ ] **Step 3: Implement the minimal POSIX and PowerShell deletion changes**

In `DELETE_WORKSPACE_SCRIPT`, delete the two refusal-scan loops, retain root/manifest validation and symlink-only removal, delete the manifest, and make `rmdir` cleanup conditional on the directories being empty.

In `DELETE_WORKSPACE_PS_SCRIPT`, delete the two refusal loops. In the item-removal loop, skip `.openidea` and every non-reparse entry before deleting managed links. Delete the manifest, then call `Directory.Delete` on `.openidea` and the root only when a fresh `GetFileSystemInfos()` enumeration returns no entries.

Update `README.md` to say real content and additional metadata are preserved and may leave the directory in place; remove the obsolete refusal claim.

- [ ] **Step 4: Run targeted deletion verification**

Run: `cargo test delete_workspace`

Expected: all deletion command, error-propagation, and POSIX integration tests PASS. The Windows-only test is expected to run in the repository's `windows-latest` CI job; do not claim local Windows execution on macOS.

- [ ] **Step 5: Build and verify the actual TaurusDB case**

Run: `openidea-plugin build`

Reload the linked Workspace plugin in OpenIDEA, invoke Delete Workspace for `taurusdb`, and confirm removal. Verify that the workspace no longer appears in the sidebar, its managed links and manifest are gone, and `/Users/youweichen/~/.openidea/workspaces/taurusdb/openidea-py-playground` plus `.openidea/changelists.json` and `.openidea/.gitignore` remain unchanged.

- [ ] **Step 6: Commit only this task's changes**

Use the eval `commit` namespace to draft and selectively commit the design, plan, deletion scripts, tests, and README line without capturing unrelated pre-existing edits.
