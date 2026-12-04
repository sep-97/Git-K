use super::*;
use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, serde::Deserialize)]
pub(super) struct RebaseState {
    branch_ref: String,
    original: String,
    onto: String,
    pub stopped: String,
    pub managed: bool,
}

#[derive(Default)]
pub(super) struct RebaseSessions(Mutex<HashMap<PathBuf, (String, String, String)>>);

fn git_path(runtime: &Runtime, root: &Path, name: &str) -> Result<PathBuf, String> {
    let path = runtime.git(root, &["rev-parse", "--git-path", name])?;
    Ok(root.join(path.trim_end_matches(['\r', '\n'])))
}

pub(super) fn state(runtime: &Runtime, root: &Path) -> Result<Option<RebaseState>, String> {
    let dir = git_path(runtime, root, "rebase-merge")?;
    if !dir.is_dir() {
        return Ok(git_path(runtime, root, "rebase-apply")?
            .is_dir()
            .then(|| RebaseState {
                branch_ref: String::new(),
                original: String::new(),
                onto: String::new(),
                stopped: String::new(),
                managed: false,
            }));
    }

    let read = |file| {
        fs::read_to_string(dir.join(file))
            .unwrap_or_default()
            .trim()
            .to_owned()
    };
    let (branch_ref, original, onto) = (read("head-name"), read("orig-head"), read("onto"));
    let managed = runtime
        .rebases
        .0
        .lock()
        .unwrap()
        .get(root)
        .is_some_and(|session| {
            session.0 == branch_ref && session.1 == original && session.2 == onto
        });
    Ok(Some(RebaseState {
        branch_ref,
        original,
        onto,
        stopped: read("stopped-sha"),
        managed,
    }))
}

#[derive(serde::Deserialize)]
#[serde(tag = "action", rename_all = "lowercase")]
pub(super) enum RebaseAction {
    Start {
        onto: String,
        source: Option<String>,
        pivot: Option<String>,
    },
    Continue {
        rebase: RebaseState,
    },
    Abort {
        rebase: RebaseState,
    },
    Skip {
        rebase: RebaseState,
    },
}

#[derive(serde::Deserialize)]
pub(super) struct RebaseRequest {
    pub path: String,
    pub head: String,
    pub branch: String,
    #[serde(flatten)]
    pub action: RebaseAction,
}

pub(super) fn pending_target(
    runtime: &Runtime,
    path: &str,
    head: &str,
    branch: &str,
    expected: &RebaseState,
) -> Result<PathBuf, String> {
    let root = operation_target_allowing(runtime, path, head, branch, Some("rebase-merge"))?;
    if !expected.managed || state(runtime, &root)?.as_ref() != Some(expected) {
        return Err("The pending rebase changed or was started outside this session. Refresh before continuing.".into());
    }
    let branch_tip = runtime.git(
        &root,
        &["show-ref", "--hash", "--verify", &expected.branch_ref],
    )?;
    if branch_tip.trim() != expected.original {
        return Err(
            "The rebasing branch moved. Review it in Git before continuing or aborting.".into(),
        );
    }
    Ok(root)
}

fn protect_untracked(runtime: &Runtime, root: &Path) -> Result<(), String> {
    if !runtime
        .git(root, &["ls-files", "--others", "-z", "--"])?
        .is_empty()
    {
        return Err(
            "Move or preserve untracked and ignored files before this rebase action.".into(),
        );
    }
    Ok(())
}

pub(super) fn execute(runtime: Runtime, request: RebaseRequest) -> Result<CommitOutcome, String> {
    let _guard = runtime
        .mutation
        .try_lock()
        .map_err(|_| "Another repository change is still running.")?;
    let (root, output) = match request.action {
        RebaseAction::Start {
            onto,
            source,
            pivot,
        } => {
            let root = operation_target(
                &runtime,
                &request.path,
                &request.head,
                &request.branch,
                false,
            )?;
            if request.branch == "Detached HEAD" || !valid_oid(&request.head) || !valid_oid(&onto) {
                return Err(
                    "Check out a branch with commits and choose a destination commit.".into(),
                );
            }
            if !changes(&runtime, &root)?.is_empty() {
                return Err("Start the rebase with a clean index and working tree.".into());
            }
            protect_untracked(&runtime, &root)?;
            if let Some(source) = source {
                validate_ref_name(&runtime, &root, &source, true)?;
                let oid = runtime.git(
                    &root,
                    &[
                        "show-ref",
                        "--hash",
                        "--verify",
                        &format!("refs/heads/{source}"),
                    ],
                )?;
                if oid.trim() != onto {
                    return Err("The destination branch moved. Refresh and review it again.".into());
                }
            }
            if runtime.git(&root, &["cat-file", "-t", &onto])?.trim() != "commit" {
                return Err("Choose a destination commit.".into());
            }
            let upstream = if let Some(pivot) = pivot {
                if !valid_oid(&pivot) || pivot == request.head {
                    return Err(
                        "Choose an ancestor before the branch tip as the range boundary.".into(),
                    );
                }
                let ancestor = runtime.git_output(
                    &root,
                    &["merge-base", "--is-ancestor", &pivot, &request.head],
                )?;
                if !ancestor.status.success() {
                    return Err(
                        "The range boundary must be an ancestor of the current branch tip.".into(),
                    );
                }
                pivot
            } else {
                runtime
                    .git(&root, &["merge-base", &request.head, &onto])?
                    .trim()
                    .to_owned()
            };
            let range = format!("{upstream}..{}", request.head);
            if !runtime
                .git(&root, &["rev-list", "--merges", "--max-count=1", &range])?
                .is_empty()
            {
                return Err(
                    "Choose a linear range. Rebasing merge commits is outside this prototype."
                        .into(),
                );
            }
            let branch_ref = format!("refs/heads/{}", request.branch);
            let checked_out = format!("branch {branch_ref}");
            let worktrees = runtime.git(&root, &["worktree", "list", "--porcelain", "-z"])?;
            if worktrees
                .split('\0')
                .filter(|field| *field == checked_out)
                .count()
                > 1
            {
                return Err("The branch is also checked out in another worktree.".into());
            }
            runtime
                .rebases
                .0
                .lock()
                .unwrap()
                .insert(root.clone(), (branch_ref, request.head, onto.clone()));
            let output = runtime.git(
                &root,
                &[
                    "-c",
                    "submodule.recurse=false",
                    "rebase",
                    "--merge",
                    "--no-autostash",
                    "--no-update-refs",
                    "--no-fork-point",
                    "--no-rebase-merges",
                    "--no-autosquash",
                    "--no-rerere-autoupdate",
                    "--reapply-cherry-picks",
                    "--empty=stop",
                    "--onto",
                    &onto,
                    &upstream,
                ],
            );
            (root, output)
        }
        RebaseAction::Abort { ref rebase }
        | RebaseAction::Continue { ref rebase }
        | RebaseAction::Skip { ref rebase } => {
            let root = pending_target(
                &runtime,
                &request.path,
                &request.head,
                &request.branch,
                rebase,
            )?;
            protect_untracked(&runtime, &root)?;
            let output = if matches!(request.action, RebaseAction::Abort { .. }) {
                runtime.git(
                    &root,
                    &["-c", "submodule.recurse=false", "rebase", "--abort"],
                )
            } else if matches!(request.action, RebaseAction::Skip { .. }) {
                if !valid_oid(&rebase.stopped) || !changes(&runtime, &root)?.is_empty() {
                    return Err(
                        "Skipping requires a paused commit and a clean index and working tree."
                            .into(),
                    );
                }
                runtime.git(
                    &root,
                    &["-c", "submodule.recurse=false", "rebase", "--skip"],
                )
            } else {
                if changes(&runtime, &root)?
                    .iter()
                    .any(|file| conflicted(file) || !file.state.ends_with(' '))
                {
                    return Err(
                        "Resolve conflicts and stage the intended changes before continuing."
                            .into(),
                    );
                }
                if std::env::var_os("GIT_EDITOR").is_some() {
                    return Err("An inherited GIT_EDITOR can prompt for input. Continue in Git or relaunch without it.".into());
                }
                runtime.git(
                    &root,
                    &[
                        "-c",
                        "submodule.recurse=false",
                        "-c",
                        "core.editor=true",
                        "rebase",
                        "--continue",
                    ],
                )
            };
            (root, output)
        }
    };
    if state(&runtime, &root)?.is_none() {
        runtime.rebases.0.lock().unwrap().remove(&root);
    }
    let output = output?;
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
pub(super) async fn rebase_branch(
    runtime: tauri::State<'_, Runtime>,
    request: RebaseRequest,
) -> Result<CommitOutcome, String> {
    let runtime = runtime.inner().clone();
    tauri::async_runtime::spawn_blocking(move || execute(runtime, request))
        .await
        .map_err(|e| e.to_string())?
}
