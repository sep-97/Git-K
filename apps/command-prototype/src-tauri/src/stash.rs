use super::{operation_target, repository, snapshot, CommitOutcome, Runtime};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Deserialize)]
pub(super) struct StashTarget {
    pub(super) path: String,
    pub(super) head: String,
    pub(super) branch: String,
}

#[derive(Deserialize, Serialize, PartialEq, Eq)]
pub(super) struct StashEntry {
    pub(super) selector: String,
    pub(super) oid: String,
    pub(super) subject: String,
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "kebab-case")]
pub(super) enum StashAction {
    Create { message: String, untracked: bool },
    Apply { entry: StashEntry },
    Pop { entry: StashEntry },
    Drop { entry: StashEntry },
}

fn root(runtime: &Runtime, path: &str) -> Result<PathBuf, String> {
    let path = repository(path)?;
    Ok(PathBuf::from(
        runtime
            .git(&path, &["rev-parse", "--show-toplevel"])?
            .trim(),
    ))
}

pub(super) fn entries(runtime: &Runtime, root: &Path) -> Result<Vec<StashEntry>, String> {
    let listing = runtime.git(root, &["stash", "list", "--format=%gd%x1f%H%x1f%gs"])?;
    listing
        .lines()
        .map(|line| {
            let mut fields = line.splitn(3, '\x1f');
            let (Some(selector), Some(oid), Some(subject)) =
                (fields.next(), fields.next(), fields.next())
            else {
                return Err("Git returned an unreadable stash entry.".into());
            };
            Ok(StashEntry {
                selector: selector.into(),
                oid: oid.into(),
                subject: subject.into(),
            })
        })
        .collect()
}

fn validate_entry(runtime: &Runtime, root: &Path, entry: &StashEntry) -> Result<(), String> {
    if entries(runtime, root)?.contains(entry) {
        Ok(())
    } else {
        Err("The stash list changed. Reopen Stashes and select the entry again.".into())
    }
}

pub(super) fn execute(
    runtime: Runtime,
    target: StashTarget,
    action: StashAction,
) -> Result<CommitOutcome, String> {
    let _guard = runtime.mutation.lock().map_err(|error| error.to_string())?;
    let root = operation_target(&runtime, &target.path, &target.head, &target.branch, false)?;
    let output = match action {
        StashAction::Create { message, untracked } => {
            if message.trim().is_empty() || message.contains(['\n', '\r', '\0']) {
                return Err("Enter a non-empty, single-line stash name.".into());
            }
            let mut args = vec!["stash", "push", "--message", message.trim()];
            if untracked {
                args.push("--include-untracked");
            }
            runtime.git(&root, &args)?
        }
        StashAction::Apply { entry } => {
            validate_entry(&runtime, &root, &entry)?;
            runtime.git(&root, &["stash", "apply", "--index", &entry.oid])?
        }
        StashAction::Pop { entry } => {
            validate_entry(&runtime, &root, &entry)?;
            runtime.git(&root, &["stash", "pop", "--index", &entry.selector])?
        }
        StashAction::Drop { entry } => {
            validate_entry(&runtime, &root, &entry)?;
            runtime.git(&root, &["stash", "drop", &entry.selector])?
        }
    };
    Ok(match snapshot(runtime.clone(), target.path) {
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
pub(super) async fn list_stashes(
    runtime: tauri::State<'_, Runtime>,
    path: String,
) -> Result<Vec<StashEntry>, String> {
    let runtime = runtime.inner().clone();
    tauri::async_runtime::spawn_blocking(move || entries(&runtime, &root(&runtime, &path)?))
        .await
        .map_err(|error| error.to_string())?
}

pub(super) fn inspect(runtime: &Runtime, path: &str, entry: &StashEntry) -> Result<String, String> {
    let root = root(runtime, path)?;
    validate_entry(runtime, &root, entry)?;
    let output = runtime.git_output_with_capture(
        &root,
        &[
            "stash",
            "show",
            "--include-untracked",
            "--patch",
            "--no-ext-diff",
            "--no-textconv",
            &entry.oid,
        ],
        false,
    )?;
    if output.status.success() {
        Ok(output.stdout)
    } else {
        Err(output.error())
    }
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub(super) async fn inspect_stash(
    runtime: tauri::State<'_, Runtime>,
    path: String,
    entry: StashEntry,
) -> Result<String, String> {
    let runtime = runtime.inner().clone();
    tauri::async_runtime::spawn_blocking(move || inspect(&runtime, &path, &entry))
        .await
        .map_err(|error| error.to_string())?
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub(super) async fn change_stash(
    runtime: tauri::State<'_, Runtime>,
    target: StashTarget,
    action: StashAction,
) -> Result<CommitOutcome, String> {
    let runtime = runtime.inner().clone();
    tauri::async_runtime::spawn_blocking(move || execute(runtime, target, action))
        .await
        .map_err(|error| error.to_string())?
}
