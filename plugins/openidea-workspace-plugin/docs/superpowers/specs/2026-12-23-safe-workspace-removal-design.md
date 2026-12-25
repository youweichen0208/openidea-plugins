# Safe Workspace Removal With Preserved Content

## Intent

Allow **Delete Workspace** to remove a managed workspace even when its directory contains real projects or additional OpenIDEA metadata. The operation must not delete or relocate user content.

## Goals

- Remove top-level managed project links and `.openidea/workspace.json`.
- Remove `.openidea` and the workspace root only when they are empty.
- Preserve real files, real directories, and metadata other than `workspace.json` in place.
- Apply the same behavior to POSIX shells and Windows PowerShell.
- Keep clean-workspace deletion behavior unchanged.

## Non-goals

- Do not move or delete `openidea-py-playground` or any other real project.
- Do not delete `changelists.json`, `.gitignore`, or other IDE state.
- Do not change project membership or link synchronization behavior.

## Approaches

- **Preserve content (selected):** delete only workspace-owned links and manifest, then clean up empty directories. The workspace disappears from the plugin because its manifest is gone; a non-empty directory may remain.
- **Relocate then delete:** moves real projects and deletes IDE state, changing project paths and risking user data. Rejected.
- **Keep refusing:** preserves the current inability to remove workspaces containing real content. Rejected.

## Implementation

Simplify both deletion scripts by removing the real-content and extra-metadata refusal checks. Delete managed links and the manifest as before, then perform best-effort empty-directory cleanup. Update the deletion documentation to state that preserved content remains in place.

Add a POSIX integration regression test containing a managed symlink, a real project, and extra `.openidea` metadata. It must verify successful workspace removal, disappearance of managed links and the manifest, and byte-for-byte preservation of real content and metadata. Retain coverage proving that a clean workspace directory is fully removed.
