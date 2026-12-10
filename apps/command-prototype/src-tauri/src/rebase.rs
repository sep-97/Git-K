use super::*;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, serde::Deserialize)]
pub(super) struct RebaseState {
    branch_ref: String,
    original: String,
    onto: String,
    pub stopped: String,
    pub managed: bool,
    pub interactive: bool,
    #[serde(default)]
    pub cherry_pick: bool,
}

#[derive(Default)]
pub(super) struct RebaseSessions(Mutex<HashMap<PathBuf, Session>>);

struct Session {
    branch: String,
    original: String,
    onto: String,
    messages: Option<Vec<(String, String)>>,
    squash_selection: bool,
    cherry_pick: bool,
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
                cherry_pick: false,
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
        cherry_pick: session.is_some_and(|session| session.cherry_pick),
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
    #[serde(rename = "cherry-pick")]
    CherryPick {
        commits: Vec<String>,
        source: Option<String>,
        plan: Vec<PlanEdit>,
    },
    Squash {
        commits: Vec<String>,
        message: String,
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
            "Move or preserve untracked and ignored files before replaying commits.".into(),
        );
    }
    Ok(())
}

fn clean_branch(
    runtime: &Runtime,
    path: &str,
    head: &str,
    branch: &str,
) -> Result<PathBuf, String> {
    let root = operation_target(runtime, path, head, branch, false)?;
    if branch == "Detached HEAD" || !valid_oid(head) {
        return Err("Check out a branch with commits before replaying commits.".into());
    }
    if !changes(runtime, &root)?.is_empty() {
        return Err("Start with a clean index and working tree.".into());
    }
    protect_untracked(runtime, &root)?;
    Ok(root)
}

fn branch_tip(runtime: &Runtime, root: &Path, branch: &str) -> Result<String, String> {
    validate_ref_name(runtime, root, branch, true)?;
    runtime.git(
        root,
        &[
            "show-ref",
            "--hash",
            "--verify",
            &format!("refs/heads/{branch}"),
        ],
    )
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
    let root = clean_branch(runtime, path, head, branch)?;
    if !valid_oid(onto) {
        return Err("Choose a destination commit.".into());
    }
    if let Some(source) = source {
        if branch_tip(runtime, &root, source)?.trim() != onto {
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
    parent: Option<String>,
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
    let range = format!("{upstream}..{head}");
    let commits = read_plan_commits(runtime, root, &["--reverse", &range])?;
    if commits.is_empty() || commits.len() > 100 {
        return Err("Choose a range with 1 to 100 commits after an existing parent.".into());
    }
    Ok(commits)
}

fn read_plan_commits(
    runtime: &Runtime,
    root: &Path,
    selection: &[&str],
) -> Result<Vec<PlanCommit>, String> {
    let mut args = vec![
        "log",
        "--max-count=101",
        "--no-show-signature",
        "--no-notes",
        "--no-color",
        "-z",
        "--format=%H%x00%P%x00%s%x00%B",
    ];
    args.extend_from_slice(selection);
    args.push("--");
    let listing = runtime.git_output_with_capture(root, &args, false)?;
    if !listing.status.success() {
        return Err(listing.error());
    }
    let listing = listing.stdout;
    let fields = listing.strip_suffix('\0').unwrap_or(&listing);
    let fields: Vec<_> = fields.split('\0').collect();
    if listing.is_empty() {
        return Ok(Vec::new());
    }
    if fields.len() % 4 != 0 || fields.chunks_exact(4).any(|row| !valid_oid(row[0])) {
        return Err("Git returned an unsupported commit list.".into());
    }
    if fields.chunks_exact(4).any(|row| row[1].contains(' ')) {
        return Err(
            "Choose commits with at most one parent. Merge commits require a mainline parent."
                .into(),
        );
    }
    Ok(fields
        .chunks_exact(4)
        .map(|row| PlanCommit {
            oid: row[0].to_owned(),
            parent: (!row[1].is_empty()).then(|| row[1].to_owned()),
            subject: row[2].to_owned(),
            message: row[3].trim_end().to_owned(),
        })
        .collect())
}

fn selected_commits(
    runtime: &Runtime,
    root: &Path,
    commits: &[String],
    source: Option<&str>,
) -> Result<Vec<PlanCommit>, String> {
    if commits.is_empty()
        || commits.len() > 100
        || commits.iter().any(|oid| !valid_oid(oid))
        || commits.iter().collect::<HashSet<_>>().len() != commits.len()
    {
        return Err("Choose 1 to 100 distinct commits.".into());
    }
    if let Some(source) = source {
        if commits.len() != 1 || branch_tip(runtime, root, source)?.trim() != commits[0] {
            return Err("The source branch moved. Refresh and review it again.".into());
        }
    }
    let mut args = vec!["--no-walk=unsorted"];
    args.extend(commits.iter().map(String::as_str));
    let selection = read_plan_commits(runtime, root, &args)?;
    if !selection
        .iter()
        .map(|commit| &commit.oid)
        .eq(commits.iter())
    {
        return Err("Git could not load the reviewed commit selection.".into());
    }
    Ok(selection)
}

struct SquashRange {
    upstream: String,
    commits: Vec<PlanCommit>,
    selected: usize,
}

fn squash_range(
    runtime: &Runtime,
    root: &Path,
    head: &str,
    selection: &[String],
) -> Result<SquashRange, String> {
    if selection.len() < 2 {
        return Err("Select at least two consecutive commits.".into());
    }
    let selected = selected_commits(runtime, root, selection, None)?;
    let ids: HashSet<_> = selection.iter().map(String::as_str).collect();
    let oldest = selected
        .iter()
        .find(|commit| {
            !commit
                .parent
                .as_deref()
                .is_some_and(|parent| ids.contains(parent))
        })
        .ok_or("Select a consecutive range of commits on the current branch.")?;
    let upstream = oldest
        .parent
        .clone()
        .ok_or("The oldest selected commit must have a parent.")?;
    let commits = plan_commits(runtime, root, &upstream, head, &upstream)?;
    if commits.len() < selection.len()
        || commits[0].parent.as_deref() != Some(upstream.as_str())
        || commits.last().map(|commit| commit.oid.as_str()) != Some(head)
        || commits
            .windows(2)
            .any(|pair| pair[1].parent.as_deref() != Some(pair[0].oid.as_str()))
        || commits
            .iter()
            .take(selection.len())
            .any(|commit| !ids.contains(commit.oid.as_str()))
    {
        return Err(
            "Select consecutive commits on a linear part of the current branch through HEAD."
                .into(),
        );
    }
    // Git's fixup amend stops if a combined commit becomes empty, even with --empty=keep.
    let mut args = vec![
        "log",
        "--no-walk=unsorted",
        "--no-show-signature",
        "--no-notes",
        "--format=%T",
        upstream.as_str(),
    ];
    args.extend(
        commits[1..selection.len()]
            .iter()
            .map(|commit| commit.oid.as_str()),
    );
    args.push("--");
    let trees = runtime.git(root, &args)?;
    let mut trees = trees.lines();
    let base_tree = trees
        .next()
        .ok_or("Git did not return the squash boundary tree.")?;
    if trees.any(|tree| tree == base_tree) {
        return Err("The selected changes combine to an empty commit at a squash step. Choose a different range.".into());
    }
    Ok(SquashRange {
        upstream,
        commits,
        selected: selection.len(),
    })
}

fn squash_plan(range: &SquashRange, message: &str) -> Result<InteractivePlan, String> {
    let message = message.trim();
    if message.is_empty() || message.contains('\0') || message.len() > 8192 {
        return Err(
            "Enter a nonempty squash message of up to 8 KiB without NUL characters.".into(),
        );
    }
    let first = &range.commits[0].oid;
    let mut todo = format!("reword {first}\n");
    for (index, commit) in range.commits.iter().enumerate().skip(1) {
        let action = if index < range.selected {
            "fixup"
        } else {
            "pick"
        };
        todo.push_str(&format!("{action} {}\n", commit.oid));
    }
    Ok(InteractivePlan {
        todo,
        messages: vec![(format!("GIT_K_REWORD_{first}"), message.to_owned())],
        cherry_pick: false,
        squash_selection: true,
    })
}

fn build_plan(
    commits: &[PlanCommit],
    edits: Vec<PlanEdit>,
    cherry_pick: bool,
) -> Result<InteractivePlan, String> {
    let mut reviewed = commits
        .iter()
        .map(|commit| (commit.oid.as_str(), commit))
        .collect::<HashMap<_, _>>();
    if edits.len() != commits.len()
        || (!cherry_pick
            && !commits
                .iter()
                .zip(&edits)
                .all(|(commit, edit)| commit.oid == edit.oid))
    {
        return Err(if cherry_pick {
            "The reviewed selection changed. Load the plan again.".into()
        } else {
            "The reviewed commit range changed. Load the plan again.".into()
        });
    }
    let mut todo = String::new();
    let mut messages = Vec::new();
    let mut previous = None;
    let mut bytes = 0;
    for edit in edits {
        let commit = reviewed
            .remove(edit.oid.as_str())
            .ok_or("The reviewed selection changed. Load the plan again.")?;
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
            PlanAction::Squash => {
                if previous.is_none() {
                    return Err("Squash needs a preceding commit kept in this plan.".into());
                }
                if cherry_pick && commit.parent.as_deref() != previous {
                    return Err(
                        "A cherry-pick squash must be a direct child of the preceding kept commit."
                            .into(),
                    );
                }
                "squash"
            }
        };
        if command != "drop" {
            previous = Some(commit.oid.as_str());
        }
        todo.push_str(&format!("{command} {}\n", edit.oid));
    }
    Ok(InteractivePlan {
        todo,
        messages,
        cherry_pick,
        squash_selection: false,
    })
}

struct InteractivePlan {
    todo: String,
    messages: Vec<(String, String)>,
    cherry_pick: bool,
    squash_selection: bool,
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

fn protect_squash_anchor(runtime: &Runtime, root: &Path) -> Result<(), String> {
    let dir = git_path(runtime, root, "rebase-merge")?;
    let done = fs::read_to_string(dir.join("done")).map_err(|error| error.to_string())?;
    let todo =
        fs::read_to_string(dir.join("git-rebase-todo")).map_err(|error| error.to_string())?;
    let paused = done
        .lines()
        .rev()
        .find_map(|line| line.split_whitespace().next());
    let next = todo
        .lines()
        .filter_map(|line| line.split_whitespace().next())
        .find(|command| matches!(*command, "pick" | "p" | "reword" | "r" | "squash" | "s"));
    // Git can skip a conflicted step whose resolution leaves the index unchanged.
    // A following squash would then amend the wrong commit, possibly the original branch tip.
    if matches!(paused, Some("pick" | "p" | "reword" | "r")) && matches!(next, Some("squash" | "s"))
    {
        return Err("A squash needs a replayed parent. Stage a resolution with a change, or abort and revise the cherry-pick plan.".into());
    }
    Ok(())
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

#[cfg(feature = "desktop")]
#[derive(serde::Deserialize)]
pub(super) struct CherryPickPreview {
    path: String,
    head: String,
    branch: String,
    commits: Vec<String>,
    source: Option<String>,
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub(super) async fn preview_cherry_pick(
    runtime: tauri::State<'_, Runtime>,
    request: CherryPickPreview,
) -> Result<Vec<PlanCommit>, String> {
    let runtime = runtime.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = runtime
            .mutation
            .try_lock()
            .map_err(|_| "Another repository change is still running.")?;
        let root = clean_branch(&runtime, &request.path, &request.head, &request.branch)?;
        selected_commits(&runtime, &root, &request.commits, request.source.as_deref())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(feature = "desktop")]
#[derive(serde::Deserialize)]
pub(super) struct SquashPreviewRequest {
    path: String,
    head: String,
    branch: String,
    commits: Vec<String>,
}

#[cfg(feature = "desktop")]
#[derive(Serialize)]
pub(super) struct SquashPreview {
    commits: Vec<PlanCommit>,
    later_commits: usize,
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub(super) async fn preview_squash(
    runtime: tauri::State<'_, Runtime>,
    request: SquashPreviewRequest,
) -> Result<SquashPreview, String> {
    let runtime = runtime.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = runtime
            .mutation
            .try_lock()
            .map_err(|_| "Another repository change is still running.")?;
        let root = clean_branch(&runtime, &request.path, &request.head, &request.branch)?;
        let range = squash_range(&runtime, &root, &request.head, &request.commits)?;
        Ok(SquashPreview {
            later_commits: range.commits.len() - range.selected,
            commits: range.commits.into_iter().take(range.selected).collect(),
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

struct Replay<'a> {
    head: &'a str,
    branch: &'a str,
    onto: &'a str,
    upstream: &'a str,
    plan: Option<InteractivePlan>,
}

fn start_replay(runtime: &Runtime, root: &Path, replay: Replay<'_>) -> Result<String, String> {
    let branch_ref = format!("refs/heads/{}", replay.branch);
    let checked_out = format!("branch {branch_ref}");
    let worktrees = runtime.git(root, &["worktree", "list", "--porcelain", "-z"])?;
    if worktrees
        .split('\0')
        .filter(|field| *field == checked_out)
        .count()
        > 1
    {
        return Err("The branch is also checked out in another worktree.".into());
    }
    let cherry_pick = replay.plan.as_ref().is_some_and(|plan| plan.cherry_pick);
    let squash_selection = replay
        .plan
        .as_ref()
        .is_some_and(|plan| plan.squash_selection);
    runtime.rebases.0.lock().unwrap().insert(
        root.to_path_buf(),
        Session {
            branch: branch_ref,
            original: replay.head.to_owned(),
            onto: replay.onto.to_owned(),
            messages: replay.plan.as_ref().map(|plan| plan.messages.clone()),
            cherry_pick,
            squash_selection,
        },
    );
    let mut args = vec!["-c", "submodule.recurse=false"];
    if squash_selection {
        args.extend(["-c", "commit.cleanup=whitespace"]);
    }
    args.extend([
        "rebase",
        "--merge",
        "--no-autostash",
        "--no-update-refs",
        "--no-fork-point",
        "--no-rebase-merges",
        "--no-autosquash",
        "--no-rerere-autoupdate",
        "--reapply-cherry-picks",
        if replay.plan.is_some() {
            "--empty=keep"
        } else {
            "--empty=stop"
        },
        "--onto",
        replay.onto,
        replay.upstream,
    ]);
    if let Some(plan) = replay.plan {
        args.push("--interactive");
        if cherry_pick {
            // Replay only the reviewed todo, using the existing tip as both base and boundary.
            args.push("--force-rebase");
        }
        let mut environment = message_environment(&plan.messages);
        environment.extend([
            (
                "GIT_SEQUENCE_EDITOR",
                r#"f() { printf '%s' "$GIT_K_REBASE_TODO" > "$1"; }; f"#,
            ),
            ("GIT_K_REBASE_TODO", plan.todo.as_str()),
        ]);
        run_git(runtime, root, &args, &environment)
    } else {
        runtime.git(root, &args)
    }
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
                    build_plan(&commits, edits, false)
                })
                .transpose()?;
            let output = start_replay(
                &runtime,
                &root,
                Replay {
                    head: &request.head,
                    branch: &request.branch,
                    onto: &onto,
                    upstream: &upstream,
                    plan: interactive,
                },
            );
            (root, output)
        }
        RebaseAction::CherryPick {
            commits,
            source,
            plan,
        } => {
            let root = clean_branch(&runtime, &request.path, &request.head, &request.branch)?;
            let selection = selected_commits(&runtime, &root, &commits, source.as_deref())?;
            let plan = build_plan(&selection, plan, true)?;
            runtime.event(
                0,
                "local",
                format!(
                    "Reviewed the cherry-pick plan for {} ({} selected).",
                    request.branch,
                    selection.len()
                ),
            );
            let output = start_replay(
                &runtime,
                &root,
                Replay {
                    head: &request.head,
                    branch: &request.branch,
                    onto: &request.head,
                    upstream: &request.head,
                    plan: Some(plan),
                },
            );
            (root, output)
        }
        RebaseAction::Squash { commits, message } => {
            let root = clean_branch(&runtime, &request.path, &request.head, &request.branch)?;
            let range = squash_range(&runtime, &root, &request.head, &commits)?;
            let plan = squash_plan(&range, &message)?;
            runtime.event(
                0,
                "local",
                format!(
                    "Reviewed squash of {} commits on {} at {} in {}.",
                    range.selected,
                    request.branch,
                    request.head,
                    display_path(&root)
                ),
            );
            let output = start_replay(
                &runtime,
                &root,
                Replay {
                    head: &request.head,
                    branch: &request.branch,
                    onto: &range.upstream,
                    upstream: &range.upstream,
                    plan: Some(plan),
                },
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
                let files = changes(&runtime, &root)?;
                if files
                    .iter()
                    .any(|file| conflicted(file) || !file.state.ends_with(' '))
                {
                    return Err(
                        "Resolve conflicts and stage the intended changes before continuing."
                            .into(),
                    );
                }
                if rebase.cherry_pick && files.is_empty() {
                    protect_squash_anchor(&runtime, &root)?;
                }
                let (messages, squash_selection) = runtime
                    .rebases
                    .0
                    .lock()
                    .unwrap()
                    .get(&root)
                    .map(|session| (session.messages.clone(), session.squash_selection))
                    .unwrap_or_default();
                if messages.is_none() && std::env::var_os("GIT_EDITOR").is_some() {
                    return Err("An inherited GIT_EDITOR can prompt for input. Continue in Git or relaunch without it.".into());
                }
                let mut args = vec!["-c", "submodule.recurse=false", "-c", "core.editor=true"];
                if squash_selection {
                    args.extend(["-c", "commit.cleanup=whitespace"]);
                }
                args.extend(["rebase", "--continue"]);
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
