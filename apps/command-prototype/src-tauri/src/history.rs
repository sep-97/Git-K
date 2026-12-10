use super::{commit_target, display_path, snapshot, valid_oid, CommitOutcome, Runtime};
use serde::Deserialize;
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

#[derive(Deserialize)]
pub(super) struct HistoryTarget {
    pub(super) path: String,
    pub(super) head: String,
    pub(super) branch: String,
    pub(super) commit: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(super) enum ResetMode {
    Soft,
    Mixed,
    Hard,
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "kebab-case")]
pub(super) enum HistoryAction {
    Reset { mode: ResetMode },
    Revert,
    Restore { files: Vec<String> },
}

#[derive(Deserialize)]
pub(super) struct HistoryRequest {
    pub(super) target: HistoryTarget,
    #[serde(flatten)]
    pub(super) action: HistoryAction,
}

fn history_target(runtime: &Runtime, target: &HistoryTarget) -> Result<PathBuf, String> {
    let root = commit_target(runtime, &target.path, &target.head, &target.branch)?;
    if !valid_oid(&target.head) || !valid_oid(&target.commit) {
        return Err("Select a commit in a repository with an existing HEAD.".into());
    }
    let resolved = runtime.git(
        &root,
        &[
            "rev-parse",
            "--verify",
            &format!("{}^{{commit}}", target.commit),
        ],
    )?;
    if resolved.trim() != target.commit {
        return Err("Select a full commit object ID.".into());
    }
    Ok(root)
}

fn read_paths<'a>(bytes: &'a [u8]) -> impl Iterator<Item = &'a [u8]> {
    bytes
        .split(|byte| *byte == 0)
        .filter(|path| !path.is_empty())
}

fn path_key(path: &[u8], ignore_case: bool) -> Vec<u8> {
    if ignore_case {
        match std::str::from_utf8(path) {
            Ok(path) => path.to_lowercase().into_bytes(),
            Err(_) => path.to_ascii_lowercase(),
        }
    } else {
        path.to_vec()
    }
}

fn overlapping(paths: &BTreeSet<Vec<u8>>, path: &[u8], exact: bool) -> bool {
    if exact && paths.contains(path) {
        return true;
    }
    let mut prefix = path.to_vec();
    prefix.push(b'/');
    if paths
        .range(prefix.clone()..)
        .next()
        .is_some_and(|entry| entry.starts_with(&prefix))
    {
        return true;
    }
    path.iter()
        .enumerate()
        .any(|(index, byte)| *byte == b'/' && paths.contains(&path[..index]))
}

fn protect_local_paths(
    runtime: &Runtime,
    root: &Path,
    destinations: &BTreeSet<Vec<u8>>,
    ignore_case: bool,
) -> Result<(), String> {
    // Omitting exclude rules includes ignored paths and embedded repositories.
    let local = runtime.git_output(root, &["ls-files", "--others", "-z", "--"])?;
    if !local.status.success() {
        return Err(local.error());
    }
    for path in read_paths(&local.stdout_bytes) {
        let key = path_key(path.strip_suffix(b"/").unwrap_or(path), ignore_case);
        if overlapping(destinations, &key, true) {
            return Err(format!("Move or preserve the untracked or ignored path {} first. It collides with this change.", String::from_utf8_lossy(path)));
        }
    }
    Ok(())
}

fn ignore_case(runtime: &Runtime, root: &Path) -> Result<bool, String> {
    Ok(runtime
        .git(
            root,
            &[
                "config",
                "--type=bool",
                "--default=false",
                "--get",
                "core.ignorecase",
            ],
        )?
        .trim()
        == "true")
}

fn checked_index(runtime: &Runtime, root: &Path) -> Result<Vec<u8>, String> {
    let index = runtime.git_output(root, &["ls-files", "-v", "--stage", "-z", "--"])?;
    if !index.status.success() {
        return Err(index.error());
    }
    if read_paths(&index.stdout_bytes)
        .any(|entry| entry[0] == b'S' || entry[0].is_ascii_lowercase())
    {
        return Err("This workflow needs an index without skip-worktree or assume-unchanged entries. Review those entries in Git first.".into());
    }
    Ok(index.stdout_bytes)
}

fn indexed_paths(index: &[u8]) -> impl Iterator<Item = (&[u8], &[u8])> {
    read_paths(index).filter_map(|entry| {
        let separator = entry.iter().position(|byte| *byte == b'\t')?;
        let mode = entry[..separator].split(|byte| *byte == b' ').nth(1)?;
        Some((mode, &entry[separator + 1..]))
    })
}

fn submodule_paths(index: &[u8], ignore_case: bool) -> BTreeSet<Vec<u8>> {
    indexed_paths(index)
        .filter(|(mode, _)| *mode == b"160000")
        .map(|(_, path)| path_key(path, ignore_case))
        .collect()
}

fn protect_submodules(
    runtime: &Runtime,
    root: &Path,
    args: &[&str],
    index: &[u8],
    ignore_case: bool,
) -> Result<(), String> {
    let active = submodule_paths(index, ignore_case);
    let diff = runtime.git_output(root, args)?;
    if !diff.status.success() {
        return Err(diff.error());
    }
    // With --no-renames each raw record has one path. A clean submodule can
    // still contain ignored files that mutation in the parent could remove.
    let mut records = read_paths(&diff.stdout_bytes);
    while let Some(header) = records.next() {
        let path = records
            .next()
            .ok_or("Git returned an incomplete raw diff.")?;
        let modes = header
            .strip_prefix(b":")
            .ok_or("Git returned an invalid raw diff.")?;
        if modes
            .split(|byte| *byte == b' ')
            .take(2)
            .any(|mode| mode == b"160000")
            || overlapping(&active, &path_key(path, ignore_case), true)
        {
            return Err(
                "This change touches a submodule path. Review it in Git before continuing.".into(),
            );
        }
    }
    Ok(())
}

fn require_clean_tracked(runtime: &Runtime, root: &Path, paths: &[&str]) -> Result<(), String> {
    let mut args = vec![
        "--literal-pathspecs",
        "status",
        "--porcelain=v1",
        "--untracked-files=no",
        "--ignore-submodules=none",
        "-z",
        "--",
    ];
    args.extend_from_slice(paths);
    if !runtime.git(root, &args)?.is_empty() {
        return Err(
            "Preserve staged and unstaged changes in the affected files before continuing.".into(),
        );
    }
    Ok(())
}

fn require_single_checkout(runtime: &Runtime, root: &Path, branch: &str) -> Result<(), String> {
    let checked_out = format!("branch refs/heads/{branch}");
    let worktrees = runtime.git(root, &["worktree", "list", "--porcelain", "-z"])?;
    if worktrees
        .split('\0')
        .filter(|field| *field == checked_out)
        .count()
        > 1
    {
        return Err("This branch is checked out in another worktree.".into());
    }
    Ok(())
}

fn restore_candidates(
    runtime: &Runtime,
    root: &Path,
    target: &HistoryTarget,
) -> Result<Vec<String>, String> {
    let diff = runtime.git_output(
        root,
        &[
            "diff",
            "--no-ext-diff",
            "--no-renames",
            "--ignore-submodules=none",
            "--name-only",
            "--diff-filter=AMT",
            "-z",
            &target.head,
            &target.commit,
            "--",
        ],
    )?;
    if !diff.status.success() {
        return Err(diff.error());
    }
    let changed: BTreeSet<_> = read_paths(&diff.stdout_bytes).collect();
    if changed.is_empty() {
        return Ok(Vec::new());
    }
    let tree = runtime.git_output(root, &["ls-tree", "-r", "-z", &target.commit])?;
    if !tree.status.success() {
        return Err(tree.error());
    }
    Ok(read_paths(&tree.stdout_bytes)
        .filter_map(|entry| {
            let end = entry.iter().position(|byte| *byte == b'\t')?;
            let (header, path) = (&entry[..end], &entry[end + 1..]);
            let is_blob = header.split(|byte| *byte == b' ').nth(1) == Some(b"blob");
            if !is_blob || !changed.contains(path) {
                return None;
            }
            std::str::from_utf8(path).ok().map(String::from)
        })
        .collect())
}

pub(super) fn execute(runtime: Runtime, request: HistoryRequest) -> Result<CommitOutcome, String> {
    let _guard = runtime
        .mutation
        .try_lock()
        .map_err(|_| "Another repository change is still running.")?;
    let target = &request.target;
    let root = history_target(&runtime, target)?;
    if !matches!(&request.action, HistoryAction::Restore { .. }) {
        if target.branch == "Detached HEAD" {
            return Err("Check out a branch before resetting or reverting.".into());
        }
        require_single_checkout(&runtime, &root, &target.branch)?;
    }
    let output = match request.action {
        HistoryAction::Reset { mode } => {
            if target.head == target.commit {
                return Err("Select a commit other than HEAD for this reset.".into());
            }
            let flag = match mode {
                ResetMode::Soft => "--soft",
                ResetMode::Mixed => "--mixed",
                ResetMode::Hard => {
                    let index = checked_index(&runtime, &root)?;
                    let ignore_case = ignore_case(&runtime, &root)?;
                    protect_submodules(
                        &runtime,
                        &root,
                        &[
                            "diff",
                            "--raw",
                            "--no-ext-diff",
                            "--no-renames",
                            "--ignore-submodules=none",
                            "-z",
                            &target.head,
                            &target.commit,
                            "--",
                        ],
                        &index,
                        ignore_case,
                    )?;
                    require_clean_tracked(&runtime, &root, &[])?;
                    let tree = runtime.git_output(
                        &root,
                        &["ls-tree", "-r", "--name-only", "-z", &target.commit],
                    )?;
                    if !tree.status.success() {
                        return Err(tree.error());
                    }
                    let paths = read_paths(&tree.stdout_bytes)
                        .map(|p| path_key(p, ignore_case))
                        .collect();
                    protect_local_paths(&runtime, &root, &paths, ignore_case)?;
                    "--hard"
                }
            };
            runtime.event(
                0,
                "local",
                format!(
                    "Reviewed {flag} reset of {} from {} to {} in {}.",
                    target.branch,
                    target.head,
                    target.commit,
                    display_path(&root)
                ),
            );
            runtime.git(
                &root,
                &[
                    "-c",
                    "submodule.recurse=false",
                    "reset",
                    flag,
                    &target.commit,
                    "--",
                ],
            )?
        }
        HistoryAction::Revert => {
            let index = checked_index(&runtime, &root)?;
            require_clean_tracked(&runtime, &root, &[])?;
            if !runtime
                .git(&root, &["ls-files", "--others", "-z", "--"])?
                .is_empty()
            {
                return Err(
                    "Move or preserve untracked and ignored files before reverting.".into(),
                );
            }
            let parents = runtime.git(
                &root,
                &["rev-list", "--parents", "-n", "1", &target.commit, "--"],
            )?;
            if parents.split_whitespace().count() > 2 {
                return Err(
                    "Reverting a merge commit requires a mainline parent. Use Git to select it."
                        .into(),
                );
            }
            let ignore_case = ignore_case(&runtime, &root)?;
            protect_submodules(
                &runtime,
                &root,
                &[
                    "diff-tree",
                    "--raw",
                    "--root",
                    "--no-commit-id",
                    "--no-renames",
                    "--ignore-submodules=none",
                    "-r",
                    "-z",
                    &target.commit,
                    "--",
                ],
                &index,
                ignore_case,
            )?;
            runtime.event(
                0,
                "local",
                format!(
                    "Reviewed revert of {} on {} in {}.",
                    target.commit,
                    target.branch,
                    display_path(&root)
                ),
            );
            runtime.git(
                &root,
                &[
                    "-c",
                    "submodule.recurse=false",
                    "revert",
                    "--no-edit",
                    "--no-rerere-autoupdate",
                    &target.commit,
                ],
            )?
        }
        HistoryAction::Restore { files } => {
            let candidates: BTreeSet<_> = restore_candidates(&runtime, &root, target)?
                .into_iter()
                .collect();
            let selected: BTreeSet<_> = files.iter().map(String::as_str).collect();
            if selected.is_empty()
                || selected.len() != files.len()
                || selected.iter().any(|file| !candidates.contains(*file))
            {
                return Err(
                    "Select distinct files available in the reviewed historical version.".into(),
                );
            }
            let ignore_case = ignore_case(&runtime, &root)?;
            let index = checked_index(&runtime, &root)?;
            let tracked: BTreeSet<_> = indexed_paths(&index)
                .map(|(_, path)| path_key(path, ignore_case))
                .collect();
            let tracked_exact: BTreeSet<_> = indexed_paths(&index).map(|(_, path)| path).collect();
            let destinations: BTreeSet<_> = selected
                .iter()
                .map(|file| path_key(file.as_bytes(), ignore_case))
                .collect();
            let submodules = submodule_paths(&index, ignore_case);
            if destinations
                .iter()
                .any(|path| overlapping(&submodules, path, true))
            {
                return Err(
                    "This restore touches a submodule path. Review it in Git before continuing."
                        .into(),
                );
            }
            if destinations.len() != selected.len()
                || selected.iter().any(|file| {
                    let key = path_key(file.as_bytes(), ignore_case);
                    overlapping(&tracked, &key, false)
                        || (tracked.contains(&key) && !tracked_exact.contains(file.as_bytes()))
                })
            {
                return Err("A selected path would replace a tracked file or directory with a different name. Restore this layout change in Git.".into());
            }
            protect_local_paths(&runtime, &root, &destinations, ignore_case)?;
            let files: Vec<_> = selected.into_iter().collect();
            require_clean_tracked(&runtime, &root, &files)?;
            runtime.event(
                0,
                "local",
                format!(
                    "Reviewed restore of {} files from {} in {}.",
                    files.len(),
                    target.commit,
                    display_path(&root)
                ),
            );
            let mut args = vec![
                "--literal-pathspecs",
                "restore",
                "--staged",
                "--worktree",
                "--no-recurse-submodules",
                "--source",
                &target.commit,
                "--",
            ];
            args.extend(files);
            runtime.git(&root, &args)?
        }
    };
    runtime.event(
        0,
        "local",
        "Git completed the history action. Refreshing repository state.",
    );
    Ok(match snapshot(runtime.clone(), display_path(&root)) {
        Ok(snapshot) => CommitOutcome {
            output,
            snapshot: Some(snapshot),
            refresh_error: None,
        },
        Err(error) => CommitOutcome {
            output,
            snapshot: None,
            refresh_error: Some(error),
        },
    })
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub(super) async fn historical_files(
    runtime: tauri::State<'_, Runtime>,
    target: HistoryTarget,
) -> Result<Vec<String>, String> {
    let runtime = runtime.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = runtime
            .mutation
            .try_lock()
            .map_err(|_| "Another repository change is still running.")?;
        let root = history_target(&runtime, &target)?;
        restore_candidates(&runtime, &root, &target)
    })
    .await
    .map_err(|error| error.to_string())?
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub(super) async fn change_history(
    runtime: tauri::State<'_, Runtime>,
    request: HistoryRequest,
) -> Result<CommitOutcome, String> {
    let runtime = runtime.inner().clone();
    tauri::async_runtime::spawn_blocking(move || execute(runtime, request))
        .await
        .map_err(|error| error.to_string())?
}
