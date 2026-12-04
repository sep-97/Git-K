use super::*;
use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, serde::Deserialize)]
pub(super) struct RebaseState {
    branch_ref: String,
    original: String,
    onto: String,
    pub stopped: String,
    pub managed: bool,
    pub interactive: bool,
}

#[derive(Default)]
pub(super) struct RebaseSessions(Mutex<HashMap<PathBuf, Session>>);

struct Session {
    branch: String,
    original: String,
    onto: String,
    messages: Option<Vec<(String, String)>>,
}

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
                interactive: false,
            }));
    }

    let read = |file| {
        fs::read_to_string(dir.join(file))
            .unwrap_or_default()
            .trim()
            .to_owned()
    };
    let (branch_ref, original, onto) = (read("head-name"), read("orig-head"), read("onto"));
    let sessions = runtime.rebases.0.lock().unwrap();
    let session = sessions.get(root).filter(|session| {
        session.branch == branch_ref && session.original == original && session.onto == onto
    });
    Ok(Some(RebaseState {
        branch_ref,
        original,
        onto,
        stopped: read("stopped-sha"),
        managed: session.is_some(),
        interactive: session.is_some_and(|session| session.messages.is_some()),
    }))
}

#[derive(serde::Deserialize)]
#[serde(tag = "action", rename_all = "lowercase")]
pub(super) enum RebaseAction {
    Start {
        onto: String,
        source: Option<String>,
        pivot: Option<String>,
        plan: Option<Vec<PlanEdit>>,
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

fn target(
    runtime: &Runtime,
    path: &str,
    head: &str,
    branch: &str,
    onto: &str,
    source: Option<&str>,
    pivot: Option<&str>,
) -> Result<(PathBuf, String), String> {
    let root = operation_target(runtime, path, head, branch, false)?;
    if branch == "Detached HEAD" || !valid_oid(head) || !valid_oid(onto) {
        return Err("Check out a branch with commits and choose a destination commit.".into());
    }
    if !changes(runtime, &root)?.is_empty() {
        return Err("Start the rebase with a clean index and working tree.".into());
    }
    protect_untracked(runtime, &root)?;
    if let Some(source) = source {
        validate_ref_name(runtime, &root, source, true)?;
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
    if runtime.git(&root, &["cat-file", "-t", onto])?.trim() != "commit" {
        return Err("Choose a destination commit.".into());
    }
    let upstream = if let Some(pivot) = pivot {
        if !valid_oid(pivot) || pivot == head {
            return Err("Choose an ancestor before the branch tip as the range boundary.".into());
        }
        let ancestor = runtime.git_output(&root, &["merge-base", "--is-ancestor", pivot, head])?;
        if !ancestor.status.success() {
            return Err("The range boundary must be an ancestor of the current branch tip.".into());
        }
        pivot.to_owned()
    } else {
        runtime
            .git(&root, &["merge-base", head, onto])?
            .trim()
            .to_owned()
    };
    let range = format!("{upstream}..{}", head);
    if !runtime
        .git(&root, &["rev-list", "--merges", "--max-count=1", &range])?
        .is_empty()
    {
        return Err(
            "Choose a linear range. Rebasing merge commits is outside this prototype.".into(),
        );
    }
    Ok((root, upstream))
}

#[derive(Serialize)]
pub(super) struct PlanCommit {
    oid: String,
    subject: String,
    message: String,
}

#[derive(serde::Deserialize)]
pub(super) struct PlanEdit {
    pub oid: String,
    pub action: PlanAction,
}

#[derive(serde::Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub(super) enum PlanAction {
    Pick,
    Reword { message: String },
    Squash,
    Drop,
}

fn plan_commits(
    runtime: &Runtime,
    root: &Path,
    upstream: &str,
    head: &str,
    onto: &str,
) -> Result<Vec<PlanCommit>, String> {
    let ancestor = runtime.git_output(root, &["merge-base", "--is-ancestor", upstream, onto])?;
    if !ancestor.status.success() {
        return Err(
            "The range boundary must be an ancestor of the destination for an interactive rebase."
                .into(),
        );
    }
    let listing = runtime.git_output_with_capture(
        root,
        &[
            "log",
            "--max-count=101",
            "--reverse",
            "--no-show-signature",
            "--no-notes",
            "--no-color",
            "-z",
            "--format=%H%x00%s%x00%B",
            &format!("{upstream}..{head}"),
            "--",
        ],
        false,
    )?;
    if !listing.status.success() {
        return Err(listing.error());
    }
    let listing = listing.stdout;
    let fields = listing.strip_suffix('\0').unwrap_or(&listing);
    let fields: Vec<_> = fields.split('\0').collect();
    if !listing.is_empty()
        && (fields.len() % 3 != 0 || fields.chunks_exact(3).any(|row| !valid_oid(row[0])))
    {
        return Err("Git returned an unsupported commit range.".into());
    }
    let commits: Vec<_> = fields
        .chunks_exact(3)
        .map(|pair| PlanCommit {
            oid: pair[0].to_owned(),
            subject: pair[1].to_owned(),
            message: pair[2].trim_end().to_owned(),
        })
        .collect();
    if commits.is_empty() || commits.len() > 100 {
        return Err("Choose a range with 1 to 100 commits after an existing parent.".into());
    }
    Ok(commits)
}

fn build_plan(commits: &[PlanCommit], edits: Vec<PlanEdit>) -> Result<InteractivePlan, String> {
    if commits.len() != edits.len()
        || commits
            .iter()
            .zip(&edits)
            .any(|(commit, edit)| commit.oid != edit.oid)
    {
        return Err("The reviewed commit range changed. Load the plan again.".into());
    }
    let mut todo = String::new();
    let mut messages = Vec::new();
    let mut kept = false;
    let mut bytes = 0;
    for edit in edits {
        let command = match edit.action {
            PlanAction::Reword { message } => {
                let message = message.trim();
                bytes += message.len();
                if message.is_empty() || message.contains('\0') || bytes > 8192 {
                    return Err("Enter a nonempty replacement message. The plan supports up to 8 KiB of replacement text.".into());
                }
                messages.push((format!("GIT_K_REWORD_{}", edit.oid), message.to_owned()));
                "reword"
            }
            PlanAction::Pick => "pick",
            PlanAction::Drop => "drop",
            PlanAction::Squash if kept => "squash",
            PlanAction::Squash => {
                return Err("Squash needs a preceding commit kept in this plan.".into())
            }
        };
        kept |= command != "drop";
        todo.push_str(&format!("{command} {}\n", edit.oid));
    }
    Ok(InteractivePlan { todo, messages })
}

struct InteractivePlan {
    todo: String,
    messages: Vec<(String, String)>,
}

// Git records the current step in done before opening the commit message,
// including when rebase --continue resumes a conflicted reword.
const MESSAGE_EDITOR: &str = r#"f() {
    step=$(tail -n 1 "${1%/*}/rebase-merge/done") || return 1
    case "$step" in
        "reword "*) oid=${step#reword }; oid=${oid%% *}
            printenv "GIT_K_REWORD_$oid" > "$1" ;;
        *) return 0 ;;
    esac
}; f"#;

fn message_environment(messages: &[(String, String)]) -> Vec<(&str, &str)> {
    let mut environment = vec![("GIT_EDITOR", MESSAGE_EDITOR)];
    environment.extend(
        messages
            .iter()
            .map(|(key, value)| (key.as_str(), value.as_str())),
    );
    environment
}

fn run_git(
    runtime: &Runtime,
    root: &Path,
    args: &[&str],
    environment: &[(&str, &str)],
) -> Result<String, String> {
    let output = runtime.git_with_env(root, args, true, environment)?;
    if output.status.success() {
        Ok(output.stdout)
    } else {
        Err(output.error())
    }
}

#[cfg(feature = "desktop")]
#[derive(serde::Deserialize)]
pub(super) struct PlanRequest {
    path: String,
    head: String,
    branch: String,
    onto: String,
    source: Option<String>,
    pivot: Option<String>,
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub(super) async fn preview_rebase_plan(
    runtime: tauri::State<'_, Runtime>,
    request: PlanRequest,
) -> Result<Vec<PlanCommit>, String> {
    let runtime = runtime.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = runtime
            .mutation
            .try_lock()
            .map_err(|_| "Another repository change is still running.")?;
        let (root, upstream) = target(
            &runtime,
            &request.path,
            &request.head,
            &request.branch,
            &request.onto,
            request.source.as_deref(),
            request.pivot.as_deref(),
        )?;
        plan_commits(&runtime, &root, &upstream, &request.head, &request.onto)
    })
    .await
    .map_err(|e| e.to_string())?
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
            plan,
        } => {
            let (root, upstream) = target(
                &runtime,
                &request.path,
                &request.head,
                &request.branch,
                &onto,
                source.as_deref(),
                pivot.as_deref(),
            )?;
            let interactive = plan
                .map(|edits| {
                    let commits = plan_commits(&runtime, &root, &upstream, &request.head, &onto)?;
                    build_plan(&commits, edits)
                })
                .transpose()?;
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
            runtime.rebases.0.lock().unwrap().insert(
                root.clone(),
                Session {
                    branch: branch_ref,
                    original: request.head,
                    onto: onto.clone(),
                    messages: interactive.as_ref().map(|plan| plan.messages.clone()),
                },
            );
            let mut args = vec![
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
                if interactive.is_some() {
                    "--empty=keep"
                } else {
                    "--empty=stop"
                },
                "--onto",
                &onto,
                &upstream,
            ];
            let output = if let Some(plan) = interactive.as_ref() {
                args.push("--interactive");
                let mut environment = message_environment(&plan.messages);
                environment.extend([
                    (
                        "GIT_SEQUENCE_EDITOR",
                        r#"f() { printf '%s' "$GIT_K_REBASE_TODO" > "$1"; }; f"#,
                    ),
                    ("GIT_K_REBASE_TODO", plan.todo.as_str()),
                ]);
                run_git(&runtime, &root, &args, &environment)
            } else {
                runtime.git(&root, &args)
            };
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
                if rebase.interactive
                    || !valid_oid(&rebase.stopped)
                    || !changes(&runtime, &root)?.is_empty()
                {
                    return Err(
                        "Skipping requires a standard rebase paused at a commit and a clean index and working tree."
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
                let messages = runtime
                    .rebases
                    .0
                    .lock()
                    .unwrap()
                    .get(&root)
                    .and_then(|session| session.messages.clone());
                if messages.is_none() && std::env::var_os("GIT_EDITOR").is_some() {
                    return Err("An inherited GIT_EDITOR can prompt for input. Continue in Git or relaunch without it.".into());
                }
                let args = [
                    "-c",
                    "submodule.recurse=false",
                    "-c",
                    "core.editor=true",
                    "rebase",
                    "--continue",
                ];
                if let Some(messages) = messages {
                    run_git(&runtime, &root, &args, &message_environment(&messages))
                } else {
                    runtime.git(&root, &args)
                }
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
