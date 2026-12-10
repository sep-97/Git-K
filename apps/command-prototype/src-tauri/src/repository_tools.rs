use super::{changes, display_path, operation_target, snapshot, valid_oid, Runtime, Snapshot};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs::OpenOptions,
    io::Write,
    path::{Component, Path, PathBuf},
};

mod transport;

#[derive(Deserialize)]
pub(super) struct Target {
    path: String,
    head: String,
    branch: String,
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "kebab-case")]
pub(super) enum Action {
    Init {
        folder: String,
        branch: String,
        template: InitTemplate,
    },
    Clone {
        folder: String,
        source: String,
    },
    StashFiles {
        files: Vec<String>,
        name: String,
    },
    RestoreStashFiles {
        files: Vec<String>,
        oid: String,
    },
    AddRemote {
        name: String,
        url: String,
    },
    UpdateRemote {
        name: String,
        previous: String,
        url: String,
    },
    RemoveRemote {
        name: String,
        previous: String,
    },
    Fetch {
        remote: String,
    },
    Push {
        remote: String,
        branch: String,
    },
    Pull {
        remote: String,
        branch: String,
        strategy: PullStrategy,
    },
    PushTag {
        remote: String,
        name: String,
        oid: String,
    },
    DeleteRemoteTag {
        remote: String,
        name: String,
        oid: String,
    },
    AddWorktree {
        folder: String,
        branch: String,
        create: bool,
    },
    RemoveWorktree {
        folder: String,
    },
    AddSubmodule {
        source: String,
        file: String,
    },
    UpdateSubmodule {
        file: String,
    },
    ExportPatch {
        file: String,
        base: String,
        tip: String,
    },
    ApplyPatch {
        file: String,
    },
    SetConfig {
        key: ConfigKey,
        value: String,
    },
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(super) enum PullStrategy {
    RepositoryDefault,
    FastForward,
    Merge,
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(super) enum InitTemplate {
    Empty,
    Rust,
    Node,
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(super) enum ConfigKey {
    Name,
    Email,
    Prune,
    FastForward,
}

impl ConfigKey {
    fn name(&self) -> &'static str {
        match self {
            Self::Name => "user.name",
            Self::Email => "user.email",
            Self::Prune => "fetch.prune",
            Self::FastForward => "pull.ff",
        }
    }

    fn accepts(&self, value: &str) -> bool {
        !value.contains(['\n', '\r', '\0'])
            && match self {
                Self::Name | Self::Email => true,
                Self::Prune => matches!(value, "true" | "false"),
                Self::FastForward => matches!(value, "only" | "true" | "false"),
            }
    }
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "kebab-case")]
pub(super) enum Query {
    Remotes,
    Divergence {
        remote: String,
        branch: String,
    },
    RemoteTags {
        remote: String,
    },
    Worktrees,
    Submodules,
    Compare {
        base: String,
        tip: String,
    },
    Files {
        oid: String,
    },
    FileHistory {
        file: String,
        oid: String,
    },
    Blame {
        oid: String,
        file: String,
    },
    CheckPatch {
        file: String,
    },
    Identity,
    Config,
    StashFiles {
        oid: String,
    },
    BranchHistory {
        include: Vec<String>,
        exclude: Vec<String>,
    },
    Search {
        term: String,
    },
}

#[derive(Serialize)]
pub(super) struct Item {
    name: String,
    detail: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    oid: Option<String>,
}

impl Item {
    fn new(name: &str, detail: &str) -> Self {
        Self {
            name: name.into(),
            detail: detail.into(),
            oid: None,
        }
    }

    fn with_oid(mut self, oid: &str) -> Self {
        self.oid = Some(oid.into());
        self
    }
}

#[derive(Serialize)]
#[serde(untagged)]
pub(super) enum View {
    Text(String),
    Items(Vec<Item>),
}

#[derive(Serialize)]
pub(super) struct Outcome {
    output: String,
    snapshot: Option<Snapshot>,
    refresh_error: Option<String>,
}

#[cfg(feature = "desktop")]
fn root(runtime: &Runtime, path: &str) -> Result<PathBuf, String> {
    let path = super::repository(path)?;
    Ok(runtime
        .git(&path, &["rev-parse", "--show-toplevel"])?
        .trim()
        .into())
}

fn name(runtime: &Runtime, root: &Path, prefix: &str, name: &str) -> Result<String, String> {
    if name.is_empty() || name.starts_with('-') || name.trim() != name || name == "HEAD" {
        return Err("Enter a valid reference name.".into());
    }
    let reference = format!("refs/{prefix}/{name}");
    runtime.git(root, &["check-ref-format", &reference])?;
    Ok(reference)
}

fn literal(file: &str) -> Result<String, String> {
    if file.is_empty()
        || file.contains(['\0', '\u{fffd}'])
        || Path::new(file)
            .components()
            .any(|part| !matches!(part, Component::Normal(_)))
    {
        return Err("Select a valid repository-relative file.".into());
    }
    Ok(format!(":(literal){file}"))
}

fn utf8_paths(raw: &[u8]) -> Result<Vec<&str>, String> {
    let paths = std::str::from_utf8(raw).map_err(|_| "Git returned a non-UTF-8 path.")?;
    Ok(paths.split_terminator('\0').collect())
}

fn file_list(runtime: &Runtime, root: &Path, args: &[&str]) -> Result<Vec<String>, String> {
    let result = runtime.git_output_with_capture(root, args, false)?;
    if !result.status.success() {
        return Err(result.error());
    }
    Ok(utf8_paths(&result.stdout_bytes)?
        .into_iter()
        .map(str::to_owned)
        .collect())
}

fn commit(oid: &str) -> Result<&str, String> {
    if !valid_oid(oid) {
        return Err("Select a full commit ID.".into());
    }
    Ok(oid)
}

fn existing_file(file: &str) -> Result<PathBuf, String> {
    let path = Path::new(file);
    if !path.is_absolute() || !path.is_file() {
        return Err("Choose an existing patch file using its absolute path.".into());
    }
    path.canonicalize().map_err(|error| error.to_string())
}

fn target_folder(folder: &str) -> Result<PathBuf, String> {
    let path = Path::new(folder);
    if !path.is_absolute()
        || path
            .components()
            .any(|part| matches!(part, Component::ParentDir))
    {
        return Err("Enter an absolute destination path.".into());
    }
    Ok(path.to_path_buf())
}

fn empty_folder(folder: &Path) -> Result<(), String> {
    if folder.symlink_metadata().is_ok()
        && (!folder.is_dir()
            || folder.is_symlink()
            || folder
                .read_dir()
                .map_err(|error| error.to_string())?
                .next()
                .is_some())
    {
        return Err("Choose a new or empty destination directory.".into());
    }
    Ok(())
}

fn put_new_file(path: &Path, data: &[u8]) -> Result<(), String> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|error| error.to_string())?;
    file.write_all(data).map_err(|error| error.to_string())
}

fn refresh(runtime: &Runtime, folder: &Path, output: String) -> Outcome {
    match snapshot(runtime.clone(), display_path(folder)) {
        Ok(snapshot) => Outcome {
            output,
            snapshot: Some(snapshot),
            refresh_error: None,
        },
        Err(error) => Outcome {
            output,
            snapshot: None,
            refresh_error: Some(error),
        },
    }
}

fn create_repository(runtime: &Runtime, action: Action) -> Result<Outcome, String> {
    match action {
        Action::Init {
            folder,
            branch,
            template,
        } => {
            let folder = target_folder(&folder)?;
            empty_folder(&folder)?;
            let parent = folder
                .parent()
                .ok_or("Choose a directory below the filesystem root.")?;
            name(runtime, parent, "heads", &branch)?;
            let destination = display_path(&folder);
            let mut output = runtime.git(
                parent,
                &[
                    "init",
                    "--template=",
                    "--initial-branch",
                    &branch,
                    "--",
                    &destination,
                ],
            )?;
            let ignore = match template {
                InitTemplate::Empty => None,
                InitTemplate::Rust => Some(b"/target/\n".as_slice()),
                InitTemplate::Node => Some(b"/node_modules/\n/dist/\n".as_slice()),
            };
            if let Some(ignore) = ignore {
                match put_new_file(&folder.join(".gitignore"), ignore) {
                    Ok(()) => output.push_str("Created .gitignore from the selected template."),
                    Err(error) => output.push_str(&format!(
                        "Repository initialized. Could not write .gitignore: {error}"
                    )),
                }
            }
            Ok(refresh(runtime, &folder, output))
        }
        Action::Clone { folder, source } => {
            let folder = target_folder(&folder)?;
            empty_folder(&folder)?;
            let parent = folder
                .parent()
                .ok_or("Choose a directory below the filesystem root.")?;
            transport::clone_url(runtime, parent, &source)?;
            let destination = display_path(&folder);
            let output = transport::network(
                runtime,
                parent,
                &[
                    "clone",
                    "--template=",
                    "--no-local",
                    "--",
                    &source,
                    &destination,
                ],
            )?;
            Ok(refresh(runtime, &folder, output))
        }
        _ => Err("Open a repository before running this action.".into()),
    }
}

fn selected_paths(files: &[String]) -> Result<Vec<String>, String> {
    if files.is_empty()
        || files.len() > 100
        || files.iter().collect::<HashSet<_>>().len() != files.len()
    {
        return Err("Select between one and 100 distinct files.".into());
    }
    files.iter().map(|file| literal(file)).collect()
}

fn stash_paths(runtime: &Runtime, root: &Path, oid: &str) -> Result<Vec<String>, String> {
    commit(oid)?;
    if !super::stash::entries(runtime, root)?
        .iter()
        .any(|entry| entry.oid == oid)
    {
        return Err("This stash is no longer available. Reload the stash list.".into());
    }
    let parent = format!("{oid}^1");
    let index = format!("{oid}^2");
    let mut files = file_list(
        runtime,
        root,
        &[
            "diff",
            "--no-renames",
            "--name-only",
            "-z",
            &parent,
            oid,
            "--",
        ],
    )?;
    files.extend(file_list(
        runtime,
        root,
        &[
            "diff",
            "--no-renames",
            "--name-only",
            "-z",
            &parent,
            &index,
            "--",
        ],
    )?);
    files.sort();
    files.dedup();
    Ok(files)
}

struct StashIndex(PathBuf);

impl StashIndex {
    fn new() -> Result<Self, String> {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let folder = std::env::temp_dir().join(format!(
            "git-k-stash-{}-{}-{}",
            std::process::id(),
            super::now(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        let builder = {
            use std::os::unix::fs::DirBuilderExt;
            let mut private = builder;
            private.mode(0o700);
            private
        };
        builder.create(&folder).map_err(|error| error.to_string())?;
        Ok(Self(folder))
    }

    fn git(&self, runtime: &Runtime, root: &Path, args: &[&str]) -> Result<String, String> {
        let index = display_path(&self.0.join("index"));
        let output = runtime.git_with_env(root, args, true, &[("GIT_INDEX_FILE", &index)])?;
        if output.status.success() {
            Ok(output.stdout)
        } else {
            Err(output.error())
        }
    }
}

impl Drop for StashIndex {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn stash_files(
    runtime: &Runtime,
    root: &Path,
    files: &[String],
    name: &str,
    head: &str,
) -> Result<String, String> {
    if name.trim().is_empty() || name.contains(['\n', '\r', '\0']) {
        return Err("Enter a single-line stash name.".into());
    }
    commit(head)?;
    let paths = selected_paths(files)?;
    let changes = changes(runtime, root)?;
    for file in files {
        if !changes
            .iter()
            .any(|change| &change.path == file && change.state != "??" && change.previous.is_none())
            || changes.iter().any(|change| {
                change.previous.as_ref() == Some(file)
                    || (change.state == "??" && paths_overlap(&change.path, file))
            })
        {
            return Err(format!("{file} must be a modified, added or deleted tracked file without an overlapping untracked path. Refresh the selection."));
        }
    }
    let scoped_git = |args: &[&str]| {
        let mut args = args.to_vec();
        args.push("--");
        args.extend(paths.iter().map(String::as_str));
        runtime.git_output_with_capture(root, &args, false)
    };
    let indexed = scoped_git(&["ls-files", "--stage", "-z"])?;
    if !indexed.status.success() {
        return Err(indexed.error());
    }
    let mut baseline_args = vec!["ls-tree", "-r", "-z", head, "--"];
    baseline_args.extend(files.iter().map(String::as_str));
    let baseline = runtime.git_output_with_capture(root, &baseline_args, false)?;
    if !baseline.status.success() {
        return Err(baseline.error());
    }
    let baseline = utf8_paths(&baseline.stdout_bytes)?;
    if utf8_paths(&indexed.stdout_bytes)?
        .iter()
        .chain(baseline.iter())
        .any(|line| line.starts_with("160000 "))
    {
        return Err("Stash submodule changes from inside the submodule.".into());
    }
    // Native `stash push -- <paths>` copies unrelated staged changes into the stash's index parent.
    // Build both trees from HEAD in a temporary index and publish the stash before restoring files.
    let index = StashIndex::new()?;
    let staged = scoped_git(&[
        "diff",
        "--cached",
        "--no-renames",
        "--binary",
        "--full-index",
        "--no-textconv",
        "--no-ext-diff",
        head,
    ])?;
    if !staged.status.success() {
        return Err(staged.error());
    }
    index.git(runtime, root, &["read-tree", head])?;
    if !staged.stdout_bytes.is_empty() {
        let patch = index.0.join("staged.patch");
        put_new_file(&patch, &staged.stdout_bytes)?;
        index.git(
            runtime,
            root,
            &["apply", "--cached", "--", &display_path(&patch)],
        )?;
    }
    let staged_tree = index.git(runtime, root, &["write-tree"])?;
    index.git(runtime, root, &["read-tree", head])?;
    let mut add = vec!["add", "-A", "--"];
    add.extend(files.iter().zip(&paths).filter_map(|(file, literal)| {
        (root.join(file).symlink_metadata().is_ok()
            || baseline
                .iter()
                .any(|entry| entry.split_once('\t').is_some_and(|(_, path)| path == file)))
        .then_some(literal.as_str())
    }));
    if add.len() > 3 {
        index.git(runtime, root, &add)?;
    }
    let worktree = index.git(runtime, root, &["write-tree"])?;
    let index_commit = runtime.git(
        root,
        &[
            "-c",
            "commit.gpgsign=false",
            "commit-tree",
            staged_tree.trim(),
            "-p",
            head,
            "-m",
            "Selected stash index",
        ],
    )?;
    let stash = runtime.git(
        root,
        &[
            "-c",
            "commit.gpgsign=false",
            "commit-tree",
            worktree.trim(),
            "-p",
            head,
            "-p",
            index_commit.trim(),
            "-m",
            name.trim(),
        ],
    )?;
    runtime.git(
        root,
        &["stash", "store", "--message", name.trim(), stash.trim()],
    )?;
    scoped_git(&[
        "-c",
        "submodule.recurse=false",
        "restore",
        "--source",
        head,
        "--staged",
        "--worktree",
    ])
    .and_then(|output| {
        if output.status.success() {
            Ok(())
        } else {
            Err(output.error())
        }
    })
    .map_err(|error| {
        format!(
            "Stash {} was saved. Git could not finish clearing the selected paths: {error}",
            stash.trim()
        )
    })?;
    Ok(format!("Stashed {} selected file(s).", files.len()))
}

fn paths_overlap(first: &str, second: &str) -> bool {
    let first = Path::new(first);
    let second = Path::new(second);
    first.starts_with(second) || second.starts_with(first)
}

fn restore_stash_files(
    runtime: &Runtime,
    root: &Path,
    files: &[String],
    oid: &str,
) -> Result<String, String> {
    let paths = selected_paths(files)?;
    let available = stash_paths(runtime, root, oid)?;
    if files.iter().any(|file| !available.contains(file)) {
        return Err("Select only tracked changes from the current stash.".into());
    }
    if changes(runtime, root)?.iter().any(|change| {
        files.iter().any(|file| {
            let conflicts = |path: &str| paths_overlap(path, file);
            conflicts(&change.path) || change.previous.as_deref().is_some_and(conflicts)
        })
    }) {
        return Err("Commit or stash local edits that overlap the selected files first.".into());
    }
    let ignored = file_list(
        runtime,
        root,
        &[
            "ls-files",
            "--others",
            "--ignored",
            "--exclude-standard",
            "-z",
        ],
    )?;
    if ignored
        .iter()
        .any(|path| files.iter().any(|file| paths_overlap(path, file)))
    {
        return Err("An ignored file overlaps this selection.".into());
    }
    // Reject directory/file collisions with unchanged tracked files and index gitlinks.
    let index = runtime.git_output_with_capture(root, &["ls-files", "--stage", "-z"], false)?;
    if !index.status.success() {
        return Err(index.error());
    }
    for entry in utf8_paths(&index.stdout_bytes)? {
        let Some((mode, path)) = entry.split_once('\t') else {
            continue;
        };
        if files.iter().any(|file| {
            path.starts_with(&format!("{file}/"))
                || file.starts_with(&format!("{path}/"))
                || (path == file && mode.starts_with("160000 "))
        }) {
            return Err("The selection overlaps a tracked directory or submodule.".into());
        }
    }
    let mut tree_args = vec!["ls-tree", "-r", "-z", oid, "--"];
    tree_args.extend(files.iter().map(String::as_str));
    let tree = runtime.git_output_with_capture(root, &tree_args, false)?;
    if !tree.status.success() {
        return Err(tree.error());
    }
    if utf8_paths(&tree.stdout_bytes)?.iter().any(|entry| {
        entry.starts_with("160000 ")
            || entry
                .split_once('\t')
                .is_some_and(|(_, path)| !files.iter().any(|file| file == path))
    }) {
        return Err("The selection contains a directory or submodule in the stash.".into());
    }
    let mut args = vec![
        "-c",
        "submodule.recurse=false",
        "restore",
        "--source",
        oid,
        "--staged",
        "--worktree",
        "--",
    ];
    args.extend(paths.iter().map(String::as_str));
    runtime.git(root, &args)
}

fn worktrees(runtime: &Runtime, root: &Path) -> Result<Vec<Item>, String> {
    let result =
        runtime.git_output_with_capture(root, &["worktree", "list", "--porcelain", "-z"], false)?;
    if !result.status.success() {
        return Err(result.error());
    }
    let mut items = Vec::new();
    for field in utf8_paths(&result.stdout_bytes)? {
        if let Some(folder) = field.strip_prefix("worktree ") {
            items.push(Item::new(folder, "Detached HEAD"));
        } else if let Some(last) = items.last_mut() {
            if let Some(branch) = field.strip_prefix("branch refs/heads/") {
                last.detail = branch.into();
            }
            if field == "bare" {
                last.detail = "Bare repository".into();
            }
            if let Some(oid) = field.strip_prefix("HEAD ") {
                last.oid = Some(oid.into());
            }
        }
    }
    Ok(items)
}

fn submodules(runtime: &Runtime, root: &Path) -> Result<Vec<Item>, String> {
    let listing = runtime.git_output_with_capture(root, &["ls-files", "--stage", "-z"], false)?;
    if !listing.status.success() {
        return Err(listing.error());
    }
    Ok(utf8_paths(&listing.stdout_bytes)?
        .iter()
        .filter_map(|line| {
            let (meta, file) = line.split_once('\t')?;
            let fields = meta.strip_prefix("160000 ")?;
            let (oid, "0") = fields.split_once(' ')? else {
                return None;
            };
            let detail = if root.join(file).join(".git").exists() {
                "Initialized"
            } else {
                "Not initialized"
            };
            Some(Item::new(file, detail).with_oid(oid))
        })
        .collect())
}

fn config_value(runtime: &Runtime, root: &Path, key: &str, local: bool) -> Result<String, String> {
    let mut args = vec!["config"];
    if local {
        args.push("--local");
    }
    args.extend(["--get", key]);
    let output = runtime.git_output_with_capture(root, &args, false)?;
    match output.status.code() {
        Some(0) => Ok(output.stdout.trim_end_matches(['\n', '\r']).into()),
        Some(1) if output.stderr.trim().is_empty() => Ok(String::new()),
        _ => Err(output.error()),
    }
}

fn details(runtime: &Runtime, root: &Path, query: Query) -> Result<View, String> {
    let text = |args: &[&str]| runtime.git(root, args).map(View::Text);
    let items =
        |paths: Vec<String>| View::Items(paths.iter().map(|path| Item::new(path, "")).collect());
    match query {
        Query::Remotes => transport::remotes(runtime, root).map(View::Items),
        Query::Divergence { remote, branch } => {
            transport::divergence(runtime, root, &remote, &branch).map(View::Text)
        }
        Query::RemoteTags { remote } => transport::tags(runtime, root, &remote).map(View::Items),
        Query::Worktrees => worktrees(runtime, root).map(View::Items),
        Query::Submodules => submodules(runtime, root).map(View::Items),
        Query::Compare { base, tip } => text(&[
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "--stat",
            "--patch",
            commit(&base)?,
            commit(&tip)?,
            "--",
        ]),
        Query::Files { oid } => file_list(
            runtime,
            root,
            &["ls-tree", "-r", "--name-only", "-z", commit(&oid)?, "--"],
        )
        .map(items),
        Query::FileHistory { file, oid } => {
            literal(&file)?;
            text(&[
                "--literal-pathspecs",
                "log",
                "-n",
                "100",
                "--follow",
                "--format=%h %s · %an (%ar)",
                commit(&oid)?,
                "--",
                &file,
            ])
        }
        Query::Blame { oid, file } => {
            literal(&file)?;
            text(&[
                "--literal-pathspecs",
                "blame",
                "--no-progress",
                commit(&oid)?,
                "--",
                &file,
            ])
        }
        Query::CheckPatch { file } => {
            let file = display_path(&existing_file(&file)?);
            runtime.git(root, &["apply", "--check", "--index", "--", &file])?;
            Ok(View::Text(
                "The patch can be applied to the current index and working tree.".into(),
            ))
        }
        Query::Identity => Ok(View::Items(
            [ConfigKey::Name, ConfigKey::Email]
                .iter()
                .map(|key| {
                    let key = key.name();
                    Ok(Item::new(key, &config_value(runtime, root, key, true)?)
                        .with_oid(&config_value(runtime, root, key, false)?))
                })
                .collect::<Result<_, String>>()?,
        )),
        Query::Config => Ok(View::Items(
            [ConfigKey::Prune, ConfigKey::FastForward]
                .iter()
                .map(|key| {
                    let key = key.name();
                    Ok(Item::new(key, &config_value(runtime, root, key, true)?)
                        .with_oid(&config_value(runtime, root, key, false)?))
                })
                .collect::<Result<_, String>>()?,
        )),
        Query::StashFiles { oid } => stash_paths(runtime, root, &oid).map(items),
        Query::BranchHistory { include, exclude } => {
            let refs = |branches: &[String]| -> Result<Vec<String>, String> {
                branches
                    .iter()
                    .map(|branch| name(runtime, root, "heads", branch))
                    .collect()
            };
            let (include, exclude) = (refs(&include)?, refs(&exclude)?);
            let mut args = vec!["log", "--format=%H", "-z", "--date-order", "-n", "5000"];
            let (positive, negative) = if exclude.is_empty() {
                (&include, &exclude)
            } else {
                (&exclude, &include)
            };
            if positive.is_empty() {
                return Ok(View::Items(Vec::new()));
            }
            args.extend(positive.iter().map(String::as_str));
            args.push("--not");
            args.extend(negative.iter().map(String::as_str));
            args.push("--");
            file_list(runtime, root, &args).map(items)
        }
        Query::Search { term } => {
            let term = term.trim();
            if term.is_empty() || term.contains('\0') {
                return Err("Enter a search term.".into());
            }
            let mut matches = file_list(
                runtime,
                root,
                &[
                    "log",
                    "--all",
                    "-n",
                    "100",
                    "--fixed-strings",
                    "--regexp-ignore-case",
                    "--grep",
                    term,
                    "--format=%H%x1f%s",
                    "-z",
                    "--",
                ],
            )?;
            if term.len() >= 4 && term.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                let format = format!("--disambiguate={term}");
                for oid in runtime
                    .git(root, &["rev-parse", &format])?
                    .lines()
                    .take(100)
                {
                    let result = runtime.git_output(
                        root,
                        &[
                            "show",
                            "-s",
                            "--format=%H%x1f%s",
                            &format!("{oid}^{{commit}}"),
                            "--",
                        ],
                    )?;
                    if result.status.success() {
                        matches.push(result.stdout.trim_end().into());
                    }
                }
            }
            let mut seen = HashSet::new();
            Ok(View::Items(
                matches
                    .iter()
                    .filter_map(|entry| {
                        let (oid, subject) = entry.split_once('\x1f')?;
                        if !seen.insert(oid) {
                            return None;
                        }
                        Some(Item::new(subject, oid).with_oid(oid))
                    })
                    .collect(),
            ))
        }
    }
}

fn execute(runtime: &Runtime, target: Option<Target>, action: Action) -> Result<Outcome, String> {
    let _guard = runtime.mutation.lock().map_err(|error| error.to_string())?;
    if matches!(action, Action::Init { .. } | Action::Clone { .. }) {
        return create_repository(runtime, action);
    }
    let target = target.ok_or("Open a repository first.")?;
    let root = operation_target(runtime, &target.path, &target.head, &target.branch, false)?;
    let output = match action {
        Action::Init { .. } | Action::Clone { .. } => unreachable!(),
        Action::StashFiles { files, name } => {
            stash_files(runtime, &root, &files, &name, &target.head)?
        }
        Action::RestoreStashFiles { files, oid } => {
            restore_stash_files(runtime, &root, &files, &oid)?
        }
        Action::AddRemote { name, url } => transport::add(runtime, &root, &name, &url)?,
        Action::UpdateRemote {
            name,
            previous,
            url,
        } => transport::update(runtime, &root, &name, &previous, &url)?,
        Action::RemoveRemote { name, previous } => {
            transport::remove(runtime, &root, &name, &previous)?
        }
        Action::Fetch { remote } => transport::fetch(runtime, &root, &remote)?,
        Action::Push { remote, branch } => {
            transport::push(runtime, &root, &remote, &branch, &target.head)?
        }
        Action::Pull {
            remote,
            branch,
            strategy,
        } => transport::pull(runtime, &root, &remote, &branch, &target, strategy)?,
        Action::PushTag { remote, name, oid } => {
            transport::push_tag(runtime, &root, &remote, &name, &oid)?
        }
        Action::DeleteRemoteTag { remote, name, oid } => {
            transport::delete_tag(runtime, &root, &remote, &name, &oid)?
        }
        Action::AddWorktree {
            folder,
            branch,
            create,
        } => {
            let folder = target_folder(&folder)?;
            empty_folder(&folder)?;
            let branch_ref = name(runtime, &root, "heads", &branch)?;
            let folder = display_path(&folder);
            if create {
                runtime.git(
                    &root,
                    &[
                        "worktree",
                        "add",
                        "-b",
                        &branch,
                        "--",
                        &folder,
                        commit(&target.head)?,
                    ],
                )?
            } else {
                runtime.git(&root, &["show-ref", "--verify", &branch_ref])?;
                runtime.git(&root, &["worktree", "add", "--", &folder, &branch])?
            }
        }
        Action::RemoveWorktree { folder } => {
            let trees = worktrees(runtime, &root)?;
            let path = target_folder(&folder)?;
            if path == root
                || trees.first().is_some_and(|item| item.name == folder)
                || !trees.iter().any(|item| item.name == folder)
            {
                return Err("Select a linked worktree other than the open worktree.".into());
            }
            let status = runtime.git(
                &path,
                &[
                    "status",
                    "--porcelain",
                    "--untracked-files=all",
                    "--ignored",
                    "--ignore-submodules=none",
                ],
            )?;
            if !status.is_empty() {
                return Err("Move or commit all changed, untracked and ignored files before removing the worktree.".into());
            }
            runtime.git(&root, &["worktree", "remove", "--", &folder])?
        }
        Action::AddSubmodule { source, file } => {
            literal(&file)?;
            if root.join(&file).symlink_metadata().is_ok() {
                return Err("Choose a new repository-relative submodule path.".into());
            }
            transport::clone_url(runtime, &root, &source)?;
            transport::network(runtime, &root, &["submodule", "add", "--", &source, &file])?;
            format!("Added and staged submodule {file}.")
        }
        Action::UpdateSubmodule { file } => {
            literal(&file)?;
            if !submodules(runtime, &root)?
                .iter()
                .any(|item| item.name == file)
            {
                return Err("Select a tracked submodule.".into());
            }
            transport::submodule_url(runtime, &root, &file)?;
            transport::network(
                runtime,
                &root,
                &[
                    "--literal-pathspecs",
                    "submodule",
                    "update",
                    "--init",
                    "--checkout",
                    "--",
                    &file,
                ],
            )?
        }
        Action::ExportPatch { file, base, tip } => {
            let path = target_folder(&file)?;
            let patch = runtime.git_output_with_capture(
                &root,
                &[
                    "diff",
                    "--binary",
                    "--full-index",
                    "--no-ext-diff",
                    "--no-textconv",
                    commit(&base)?,
                    commit(&tip)?,
                    "--",
                ],
                false,
            )?;
            if !patch.status.success() {
                return Err(patch.error());
            }
            if patch.stdout_bytes.is_empty() {
                return Err("The two commits have identical trees.".into());
            }
            put_new_file(&path, &patch.stdout_bytes)?;
            format!("Saved patch to {}.", display_path(&path))
        }
        Action::ApplyPatch { file } => {
            let file = display_path(&existing_file(&file)?);
            runtime.git(&root, &["apply", "--index", "--", &file])?;
            "Applied and staged the patch.".into()
        }
        Action::SetConfig { key, value } => {
            let value = value.trim();
            if !value.is_empty() && !key.accepts(value) {
                return Err("Choose a valid configuration value.".into());
            }
            if value.is_empty() {
                let result =
                    runtime.git_output(&root, &["config", "--local", "--unset-all", key.name()])?;
                if !matches!(result.status.code(), Some(0 | 5)) {
                    return Err(result.error());
                }
                "Using inherited Git configuration.".into()
            } else {
                if matches!(key, ConfigKey::Email)
                    && (!value.contains('@') || value.contains([' ', '<', '>']))
                {
                    return Err("Enter an email address such as name@example.com.".into());
                }
                runtime.git(
                    &root,
                    &["config", "--local", "--replace-all", key.name(), value],
                )?;
                "Updated repository configuration.".into()
            }
        }
    };
    Ok(refresh(runtime, &root, output))
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub(super) async fn repository_tool_query(
    runtime: tauri::State<'_, Runtime>,
    path: String,
    query: Query,
) -> Result<View, String> {
    let runtime = runtime.inner().clone();
    tauri::async_runtime::spawn_blocking(move || details(&runtime, &root(&runtime, &path)?, query))
        .await
        .map_err(|error| error.to_string())?
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub(super) async fn repository_tool_run(
    runtime: tauri::State<'_, Runtime>,
    target: Option<Target>,
    action: Action,
) -> Result<Outcome, String> {
    let runtime = runtime.inner().clone();
    tauri::async_runtime::spawn_blocking(move || execute(&runtime, target, action))
        .await
        .map_err(|error| error.to_string())?
}

#[cfg(test)]
mod tests;
