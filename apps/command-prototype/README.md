# Git-K execution prototype

Throwaway Tauri + Rust + React prototype. `prototype/execution-history` captures the original read-only build; `prototype/file-staging` adds index mutations; `prototype/commit-workflow` adds commit creation; `prototype/amend-workflow` adds latest-commit updates; `prototype/branch-workflow` adds local branch creation and checkout. It explores whether the actual Git execution record can remain independent of a visible or collapsed interface. It is not the production application or proof of GitKraken feature parity.

## What you can do

- Open a local repository through a folder picker or path field.
- Inspect actual branches, a graph of up to 60 loaded commits, working changes, commit details and file diffs.
- Inspect Staged and Unstaged files separately, including both sides of partially staged files.
- Stage or unstage one file or all available files. These actions update the actual repository index and preserve working files. Unresolved merge files use the conflict editor.
- Select a file in **Working changes** and choose **Ignore…** in the inspector. Review the exact rule for that path, its extension, or its parent directory before saving to the root `.gitignore`. For tracked files, enable **Stop tracking this file and keep its working copy** to stage its removal. Stage `.gitignore` separately to include the rule in a commit.
- Enter a commit summary and optional description, then commit staged contents with the repository's configured identity, hooks and signing. A failed commit retains the draft and refreshes repository state.
- Choose **Amend latest** to load the latest message. Edit the message with or without staged changes, review the target and rewrite warning, then choose **Update latest commit**. **Cancel amend** (or Escape inside the composer) restores your previous new-commit draft and leaves Git state in place.
- Choose **New branch** to create at current HEAD, or select a history commit and choose **Create branch here** in the inspector. Enter a literal name, optionally switch to it, or cancel without a Git write.
- Use **Checkout** beside a local branch to switch. Compatible changes can follow; Git refuses overwriting tracked/untracked/ignored local files or checking out a branch used by another worktree. Branch changes are disabled during amend.
- Choose **⋯** beside a branch to rename it or review its deletion. Deletion uses Git's normal merged-branch requirement and does not force removal. Switch away from the current branch before deleting it; branches used by another worktree are protected.
- Choose **New tag** at HEAD or **Create tag here** on a selected history commit. Create an unsigned lightweight tag or add an annotation using configured identity/signing. Select a tag to inspect its actual object and annotation. The **×** beside a tag opens an explicit local deletion review dialog; Cancel/Escape leaves it intact.
- Select a history commit and choose **Check out commit…** to review entering detached HEAD. The persistent banner shows its full commit ID and **Create branch at HEAD**. Commit staged changes normally, then create a branch there to preserve them. Existing branch **Checkout** controls return to a branch; the notice retains the departed detached ID for recovery while Git still retains the object.
- Select a graph commit and choose **Merge into current branch…**, or choose **⋯ → Merge into current branch…** on a local branch. Review exact source/destination IDs and choose normal merge, an explicit merge commit, or squash into staged changes. Merging requires a clean tracked index/worktree and Git 2.38+. Squash preserves your commit draft and opens Working changes for review/manual commit.
- A stopped normal merge shows a persistent banner. **Abort merge…** reviews discarding resolution edits and delegates to Git. Conflicting squashes are refused during preview. Open unresolved files in the conflict editor, stage the resolutions, and choose **Finish merge…** to review and commit.
- Use **Rebase onto…** from a local branch's menu or the selected commit's inspector to replay the current branch. Review the destination commit and use the common ancestor or select a commit to exclude along with its ancestors. When Git pauses, review and stage each resolution, then continue, skip a paused commit with a clean index and worktree, or abort after review. In rebase conflicts, **Current** is the history being built and **Incoming** is the commit Git is replaying.
- Expand an action-history entry to inspect its command, working directory, captured output and exit status.
- Run eight real status checks one second apart, collapse the activity panel, then reopen it to inspect the captured operations.
- Stop scheduling remaining checks, or run a deliberately missing-reference lookup to inspect an actual Git failure.
- Create a new disposable demo with a merge history, a modified file and an untracked file. New demos have a local demo identity and unsigned commits. Staging modifies the selected repository's index; committing writes a real commit.

For pending merges, see [conflict resolution and merge continuation](CONFLICTS.md).

## Ignore rules and tracking

Ignore rules preserve existing comments and line endings. Adding a rule for a tracked path keeps it in the index unless you explicitly stop tracking it. Git checks whether the selected path is effectively ignored before removing it from the index. A higher-priority nested rule can keep the path included. The app reports that result and keeps the file tracked. Git also refuses to stop tracking when the index is locked or its staged contents lack another copy in HEAD or the working file.

Real-Git checks cover literal patterns, extension and directory scope, stale reviews, locked indexes, and preservation of staged and working contents. A native Linux walkthrough verified cancellation and stop-tracking with Action history collapsed. Matching reference behavior and native Windows and macOS verification remain open.

## Run from source

With Node, Git, a Rust MSVC toolchain and the native Tauri prerequisites available:

```powershell
npm ci
npm run tauri -- dev
```

To build an executable with embedded frontend assets:

```powershell
npm run tauri -- build --debug --no-bundle
```

The executable needs Git and the WebView2 Runtime. Rust and Node are build prerequisites, not requirements for launching the built executable. Native support and distribution decisions remain open for production.

## Guided walkthrough

1. Choose **Create demo workspace**. Inspect its two local branches, four commits, merge and two working changes.
2. Select a changed file and then a commit. Compare the inspector with the corresponding recorded commands.
3. Choose **Run 8 live checks**, collapse **Action history**, wait until the checks finish and reopen it. All eight real status commands should remain inspectable.
4. Choose **Show a real failure**. The missing-reference command must report its real nonzero exit and error text; it must not appear successful.
5. Open another repository or an empty initialized repository and inspect its real data. Folder-picker cancellation should leave the current view unchanged.
6. In **Working changes**, stage a file and inspect its Staged diff. Unstage it and verify its working contents remain. Try **Stage all** and **Unstage all**, including with the activity panel collapsed.
7. Stage the demo theme, enter a summary and description, then choose **Commit staged**. Inspect the new history entry and recorded commit command. The untracked notes file remains outside the commit. Commit controls perform real writes in whichever repository is open.
8. Choose **Working changes → Amend latest**. Edit the latest summary, then update it with no staged files. The commit is replaced and history refreshes. Stage a file first to include its index contents in the amendment. Cancel restores the new-commit draft; it does not undo staging performed while editing.
9. Choose **New branch**, enter `feature/my-change`, and create it with checkout selected. The sidebar and current branch refresh. Select a different commit and choose **Create branch here**, unchecking **Switch to the new branch** to create a reference without changing the working tree. Existing branches have explicit **Checkout** buttons.
10. Choose **⋯** beside a branch, enter a different name and rename it. For an inactive branch, **Delete branch…** opens a separate review before **Delete local branch**. Git refuses unmerged branches and branches used by another worktree.
11. Choose **New tag**, enter a name and optionally enable **Annotated tag** with a message. Select the created tag to inspect its object. Its **×** opens local deletion review; remote tags are not changed.
12. Select a historical commit, choose **Check out commit…**, and review/confirm **Check out detached HEAD**. Its banner shows the current commit ID. Commit staged work, then choose **Create branch at HEAD** to keep that new history reachable. Return through an existing branch's **Checkout**. Cancel/Escape leaves the checkout dialog without requesting a write.

13. In a disposable repository with a clean tracked tree and an incoming branch, open its **⋯ → Merge into current branch…** dialog. Try normal merge and inspect actual parents. Try **Always create a merge commit** on a fresh fixture. Try **Squash into staged changes**, inspect the staged result, then commit manually. A normal conflict keeps its actual files/index and offers **Abort merge…**; Cancel/Escape leaves the pending state intact.

## Deliberate limits

- History is in memory for the current process. Restart recovery, durable storage, retention, output bounds, comprehensive credential redaction and export policy are not settled here.
- The activity panel displays the latest 150 command entries; the process retains the session event stream. The inspector displays at most 600 lines of a selected output.
- The command display is formatted for PowerShell on Windows and POSIX shells elsewhere; Rust executes the original argument vector directly. Windows displays use `Start-Process` with one CRT-escaped argument string and preserve `LASTEXITCODE`, avoiding Windows PowerShell 5.1 native-argument loss for quotes, empty values and trailing backslashes. Expand an entry to inspect the full recorded command.
- The application command record covers Git commands started by the interface. PTY sessions and provider APIs remain outside this prototype.
- Staging uses system Git, so configured attributes and clean filters apply. App index mutations are serialized, but coordination with external Git processes, sparse checkout and submodule staging remain outside validation. Git's index-lock errors are shown without removing its lock files.
- Stopping the walkthrough stops future scheduled reads; it is not a claim of full child-process-tree cancellation.
- Native filename handling in this prototype uses UTF-8 text conversion; complete non-Unicode round-tripping, repository concurrency, hook/editor/auth interactions and cross-platform behavior remain unvalidated.
- Commit commands use literal argument values. Normal noninteractive hook rejection and signing failure are covered; interactive prompts are not. The history records the parent Git process and its output, not every hook subprocess. Branch/HEAD preflight checks do not prevent external index changes between review and commit.
- Amend rewrites the latest commit and includes all staged contents. It preserves Git's default original-author behavior. Publication state is not detected: the rewrite warning also applies to already-pushed commits. Empty-commit amendments, unusual message whitespace/encoding, interactive prompts and external-process coordination remain outside this validation.
- Branch creation requires an existing commit. Force/bulk deletion, tracking/remote branches and graph context/double-click entry points remain ahead. Checkout never forces or automatically stashes changes and does not recurse into submodules. Git's configured hooks/filters can still change state; post-checkout failure does not imply rollback. External changes between preflight and mutation remain possible. Detached commits can become unreachable after leaving them; retained objects/reflogs allow temporary recovery, not permanent protection.
- Tags are local only. Tag push, remote deletion, move/rename, signing setup, tag filters and full reference interaction parity remain ahead. Annotation signing honors existing configuration and can fail if signing needs unavailable interaction. Branch rename/delete compares the selected object before Git runs; tag deletion also uses an atomic expected-object comparison. These checks do not establish complete external-process coordination.
- Rebase uses Git 2.45+ and requires an attached branch, a linear range, and a clean worktree free of untracked and ignored files. It controls only rebases started during the current app session. For an external rebase or after relaunching the app, use Git to continue or abort. Hooks and signing follow repository configuration. Native desktop validation remains open.
- User review is still required before the production execution contract can be resolved. The first production slice remains gated.

The reference, detached-HEAD and merge extensions include real-Git regressions and two additional Windows PowerShell replay regressions in `src-tauri/src/ref_tests.rs` and its workflow test modules. Run `cargo test --manifest-path src-tauri/Cargo.toml --locked -- --test-threads=1` with the native build prerequisites, or add `--no-default-features` before `--` to test the shared synchronous Git operations without a desktop/webview. The normal desktop features remain enabled by default. Fixtures remain under the temporary `git-k-reference-tests` directory, or `GIT_K_REF_TEST_ROOT` when set. Earlier prototype workflows still rely on frontend/native builds and the UI walkthroughs recorded in their notes; a comprehensive automated suite remains ahead.

See [validation results](VALIDATION.md) for the Windows build and observed workflow evidence.
See [file staging scope and validation](STAGING.md) for the next prototype feature.
See [commit workflow scope and validation](COMMITS.md) for commit creation and failure handling.
See [amend workflow scope and validation](AMEND.md) for latest-message updates, staged amendments and cancellation.
See [branch workflow scope and validation](BRANCHES.md) for creation, checkout and preservation/failure behavior.
See [local reference scope and validation](REFERENCES.md) for branch rename/delete, tags and the real-Git regression checks.
See [detached HEAD scope and validation](DETACHED.md) for historical-commit checkout, commit preservation and recovery context.

See [merge scope and validation](MERGES.md) for reviewed merge modes, conflict/abort, preview protection and the browser check (`npm run check:merge-ui`). Browser checks use an IPC fixture; real Git behavior is checked by the Rust suite. Native merge validation remains pending.


### Interactive rebase

From a branch or commit rebase dialog, choose **Edit interactive plan** to load the replay range in Git order. Pick keeps a commit, Reword replaces its message, Squash combines it with the preceding kept commit, and Drop omits it. With an action selector focused, press **P**, **R**, **S**, or **D**. **Reset plan** reloads the reviewed range with every action set to Pick.

The prototype supports linear ranges of up to 100 commits after an existing parent. The replay boundary must be an ancestor of the destination. Use the existing conflict editor to stage resolutions, then continue or abort in the same app session. Interactive plans omit Skip to preserve the reviewed squash targets. Git applies its normal commit message cleanup when writing reworded or squashed commits.

The headless Rust suite exercises real Git history and conflicted reword continuation. The Chromium UI fixture checks the editor, keyboard actions, reset, and the submitted plan. Native desktop validation is pending.

### Cherry-pick

Select **Cherry-pick this commit…** in the graph inspector or open a local branch's **⋯** menu to pick its tip. To pick several commits, check their boxes in the graph and open **Cherry-pick selected…**. The editor starts in oldest-first graph order. Drag rows or use the move buttons to change that order. With an action focused, use **P**, **R**, **S**, or **D** to pick, reword, squash, or drop. **Reset plan** restores the original order and Pick actions. Squash requires the preceding kept commit to be the selected commit's original parent.

Use Git 2.45+ with an attached branch and a clean index and worktree, including untracked and ignored files. The plan accepts up to 100 distinct commits with at most one parent each. The app checks a branch source's tip again before applying the plan. It uses Git's interactive rebase sequencer to replay the selection onto the existing destination tip and records the actual command in Action history.

If Git stops on a conflict, resolve and stage the file, then choose **Continue cherry-pick…** or **Abort cherry-pick…**. If an empty resolution would leave a following squash without its reviewed parent, stage a resolution with a change or abort and revise the plan. Reword messages are held in the app session. After relaunch, use `git rebase --abort` to restore the tracked state before reopening a plan.

The headless Rust suite covers commit contents, plan ordering, stale sources, file preservation, continuation, abort, and protection of the destination history. The Chromium IPC fixture covers entry points, reset, drag and keyboard actions, submission, and conflict controls. Native desktop and matching reference validation remain pending.

### Squash a history selection

Select at least two consecutive commits in the graph and choose **Squash selected…**. The review shows the selected commits in parent order, the current branch tip, and how many later commits Git will replay. Edit the combined commit message and choose **Squash commits**. Cancel or press Escape to close the review before applying it.

Use an attached branch and a clean index and worktree, including untracked and ignored files. The oldest selected commit needs a parent, and history from that parent to HEAD must be linear and contain at most 100 commits. The prototype refuses a range if a squash step would produce an empty commit. It rechecks the branch tip and range before running Git. If Git pauses, use the existing rebase controls to continue or abort in the same session.

The real-Git regressions cover an interior squash, message editing, preservation of the final tree and other refs, and rejection of root, gapped, nonlinear, stale and net-zero selections. The Chromium IPC fixture covers cancellation, message editing, rejected previews and submission with Action history collapsed. Native desktop and matching reference validation remain pending.

### Reset, revert and restore historical files

Select a commit in the history graph and use the inspector to review the action.

- **Reset here…** moves the current branch to the selected commit. Soft keeps the index and working files. Mixed updates the index and keeps working files. Hard updates both and requires clean tracked files. Git records the previous branch tip in `ORIG_HEAD`.
- **Revert this commit…** creates a commit that reverses the selected commit. Start with a clean index and working tree, including untracked and ignored files. Reverting a merge commit requires a mainline parent in Git. If a revert stops with conflicts, the app shows the pending commit and Git's continuation and abort commands.
- **Restore files from this commit…** lists UTF-8 filenames whose historical versions differ from HEAD. Select one or more files to update the working tree and stage the result. Unrelated staged and unstaged changes stay in place.

The app checks the reviewed HEAD, branch, and pending operations before running Git. Hard reset and restore refuse collisions with untracked or ignored paths. Hard reset, revert, and restore refuse changes that touch submodule paths. Restore also refuses tracked file/directory layout collisions and local edits to selected files. Git subprocesses and their exit results appear in Action history. An external process can still change the repository between a check and a write.

The frontend build, 54 headless Rust tests on real Git repositories, and Chromium IPC fixture checks passed on Linux. Tests cover each reset's ref, index and working-file effects, `ORIG_HEAD`, real revert conflicts, literal multi-file restore, a locked index, stale requests, and preservation of ignored and submodule files. The Chromium fixture covers Escape cancellation, mode selection, multi-file restore with Action history collapsed, and the pending revert display. Native Linux build verification stopped at the missing `glib-2.0` development dependency. Native Windows and matching reference verification remain pending.

## Stash changes

Use **Stash changes…** in the toolbar to save staged and unstaged tracked changes under
a name. Enable **Include untracked files** to save those files as well. Use **Stashes…**
in the sidebar to select a saved entry and inspect its patch.

**Apply and keep** restores the saved index and working changes and retains the entry.
**Pop stash** also removes the entry after Git successfully restores it. If Git
reports conflicts, the app refreshes Working changes and the stash remains available.
Resolve the files in Git and refresh the view. **Delete…** opens a confirmation before
removing the selected entry. Stash actions use the existing Git command history.

Editing a saved stash name remains future work. For selected-file actions, see [repository and interface workflows](#repository-and-interface-workflows). The native desktop and matching-reference workflows still need verification.

## Repository and interface workflows

Open **Repository tools…** to initialize or clone a repository, manage a remote, work with tags, worktrees and submodules, inspect history, exchange patches, or edit Git configuration. **Commit history**, **Working changes**, **Stashes…**, **Action history** and **Preferences…** expose the other controls.

| Item | Prototype support |
| --- | --- |
| [23](../../.scratch/git-k-implementation/issues/023-stash-or-restore-selected-changes.md) | Stash selected tracked files and restore selected saved versions into the working tree and index. Other staged and unstaged files stay in place. |
| [24](../../.scratch/git-k-implementation/issues/024-pin-hide-solo-and-search-visible-history.md) | Pin commit shortcuts, hide commits exclusive to selected local branches, or solo one branch. The choices apply to the currently loaded graph. |
| [25](../../.scratch/git-k-implementation/issues/025-configure-remotes-and-inspect-their-identity.md) | List remotes and destinations, add and remove remote configurations, and edit a single fetch URL. |
| [26](../../.scratch/git-k-implementation/issues/026-fetch-remotes-and-show-ahead-behind-state.md) | Fetch branch references and compare HEAD against the selected local tracking reference. |
| [28](../../.scratch/git-k-implementation/issues/028-push-commits-and-handle-divergence.md) | Review a non-force push of the current commit to a selected branch on a named remote. Git rejects non-fast-forward pushes. |
| [29](../../.scratch/git-k-implementation/issues/029-pull-with-the-selected-integration-strategy.md) | Fetch and integrate a selected branch using fast-forward only, merge, or the repository's `pull.ff` preference. Conflicts use the existing merge continuation controls. |
| [30](../../.scratch/git-k-implementation/issues/030-clone-and-open-repositories.md) | Clone an HTTPS, SSH or local source and open the destination. |
| [32](../../.scratch/git-k-implementation/issues/032-initialize-a-repository-with-templates.md) | Initialize a repository with an initial branch and optional Rust or Node.js ignore template. |
| [34](../../.scratch/git-k-implementation/issues/034-create-and-manage-local-and-remote-tags.md) | List, push and delete remote tags. Remote deletion checks the reviewed tag object with a Git lease. |
| [35](../../.scratch/git-k-implementation/issues/035-create-and-manage-linked-worktrees.md) | List, open, create and remove clean linked worktrees using existing or new branches. |
| [37](../../.scratch/git-k-implementation/issues/037-add-update-and-navigate-submodules.md) | List, add, open and initialize or update a submodule at its recorded commit. |
| [48](../../.scratch/git-k-implementation/issues/048-search-commits-and-navigate-matches.md) | Find commit messages and object IDs, move between matches, and open the inspector. |
| [49](../../.scratch/git-k-implementation/issues/049-compare-selections-and-inspect-file-history-or-blame.md) | Compare two commits and inspect file history or blame at a selected revision. |
| [50](../../.scratch/git-k-implementation/issues/050-create-and-apply-local-patches.md) | Export binary-capable patches, check applicability, and apply and stage patch contents. Export requires a new file. |
| [54](../../.scratch/git-k-implementation/issues/054-select-themes-and-follow-system-appearance.md) | Select light, dark or system appearance. |
| [55](../../.scratch/git-k-implementation/issues/055-inspect-scoped-activity-and-diagnostic-output.md) | Filter recorded commands by repository, result and command or output text. |
| [119](../../.scratch/git-k-implementation/issues/119-display-configured-identities-and-avatars.md) | Inspect configured commit identity and update repository-level author name and email. |
| [120](../../.scratch/git-k-implementation/issues/120-apply-editor-and-wrapping-preferences-across-views.md) | Adjust output font size and line wrapping. |
| [122](../../.scratch/git-k-implementation/issues/122-apply-panel-identity-and-status-bar-presentation-settings.md) | Choose Action history height and startup visibility, and show or hide the status bar. |
| [124](../../.scratch/git-k-implementation/issues/124-apply-repository-specific-git-and-editor-configuration.md) | Inspect and edit repository-local fetch pruning and pull fast-forward settings. |

Remote operations use the existing Git installation and its noninteractive credentials. Pull starts from a clean working tree. Selected stash restoration stages saved tracked working-tree versions. Graph filters are limited to local branches, the graph shows at most 60 loaded commits, and commit message search returns up to 100 matches. The UI stores appearance and graph preferences locally. Git config writes use the open repository's local scope.

The Rust suite exercises the new Git commands with disposable repositories and a bare remote. The Chromium fixture exercises confirmation and cancellation, selected stash and restore, history search and visibility, scoped Action history and persisted preferences. The Windows-target desktop `cargo check` passed. Native execution and reference parity require separate verification.
