use super::*;
use std::io::{Read, Write};
use std::path::Component;

const RULE_FILE: &str = ".gitignore";
const MAX_RULE_BYTES: usize = 1024 * 1024;

#[derive(Clone, serde::Deserialize)]
pub(super) struct Target {
    pub path: String,
    pub head: String,
    pub branch: String,
    pub file: String,
}

#[derive(Clone, Copy, PartialEq, serde::Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(super) enum Scope {
    File,
    Extension,
    Directory,
}

#[derive(Serialize)]
pub(super) struct Rule {
    pub scope: Scope,
    pub pattern: String,
}

#[derive(Serialize)]
pub(super) struct Review {
    pub revision: String,
    pub rules: Vec<Rule>,
    pub tracked: bool,
    pub can_stop_tracking: bool,
}

#[derive(Serialize)]
pub(super) struct Outcome {
    pub result: CommitOutcome,
    pub warning: Option<String>,
}

struct RuleFile {
    content: Vec<u8>,
    permissions: fs::Permissions,
}

struct Reviewed {
    review: Review,
    file: Option<RuleFile>,
}

fn read_rules(path: &Path) -> Result<Option<RuleFile>, String> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("Could not inspect .gitignore: {error}")),
    };
    if !metadata.is_file() || metadata.len() > MAX_RULE_BYTES as u64 {
        return Err(
            "The repository's .gitignore must be a regular file no larger than 1 MiB.".into(),
        );
    }
    let mut content = Vec::new();
    fs::File::open(path)
        .and_then(|file| {
            file.take((MAX_RULE_BYTES + 1) as u64)
                .read_to_end(&mut content)
        })
        .map_err(|error| format!("Could not read .gitignore: {error}"))?;
    if content.len() > MAX_RULE_BYTES || content.contains(&0) {
        return Err("The repository's .gitignore must be a text file no larger than 1 MiB.".into());
    }
    Ok(Some(RuleFile {
        content,
        permissions: metadata.permissions(),
    }))
}

fn escaped(value: &str) -> String {
    let mut result = String::new();
    for ch in value.chars() {
        if matches!(ch, '\\' | '[' | ']' | '*' | '?' | '!' | '#' | ' ') {
            result.push('\\');
        }
        result.push(ch);
    }
    result
}

fn rules(path: &str) -> Vec<Rule> {
    let mut options = vec![Rule {
        scope: Scope::File,
        pattern: format!("/{}", escaped(path)),
    }];
    let (parent, name) = path.rsplit_once('/').unwrap_or(("", path));
    if let Some((stem, extension)) = name.rsplit_once('.') {
        // A broad *.gitignore rule would also hide the root rule file itself.
        if !stem.is_empty() && !extension.is_empty() && !extension.eq_ignore_ascii_case("gitignore")
        {
            options.push(Rule {
                scope: Scope::Extension,
                pattern: format!("*.{}", escaped(extension)),
            });
        }
    }
    if !parent.is_empty() {
        options.push(Rule {
            scope: Scope::Directory,
            pattern: format!("/{}/", escaped(parent)),
        });
    }
    options
}

fn review_at(runtime: &Runtime, root: &Path, target: &Target) -> Result<Reviewed, String> {
    let file = &target.file;
    if file.is_empty() || file.ends_with('/') || file.eq_ignore_ascii_case(RULE_FILE)
        || file.contains(['\n', '\r', '\0', '\u{fffd}'])
        || Path::new(file).components().any(|part| {
            !matches!(part, Component::Normal(name) if !name.to_string_lossy().eq_ignore_ascii_case(".git"))
        })
    {
        return Err("Select a repository file other than the root .gitignore.".into());
    }
    let entry = changes(runtime, root)?
        .into_iter()
        .find(|entry| entry.path == *file)
        .ok_or("The selected file is no longer in Working changes. Refresh and select it again.")?;
    let index = runtime.git(
        root,
        &[
            "--literal-pathspecs",
            "ls-files",
            "--stage",
            "-z",
            "--",
            file,
        ],
    )?;
    if !index.is_empty()
        && (index.split_terminator('\0').count() != 1
            || !["100644 ", "100755 ", "120000 "]
                .iter()
                .any(|mode| index.starts_with(mode)))
    {
        return Err(
            "Choose a regular file or symlink. Submodule entries use separate controls.".into(),
        );
    }
    let tracked = !index.is_empty();
    let exists = fs::symlink_metadata(root.join(file))
        .is_ok_and(|metadata| metadata.is_file() || metadata.file_type().is_symlink());
    let config = read_rules(&root.join(RULE_FILE))?;
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hash = DefaultHasher::new();
    (
        file,
        &entry.state,
        &index,
        exists,
        config.as_ref().map(|file| &file.content),
    )
        .hash(&mut hash);
    let review = Review {
        revision: format!("{:016x}", hash.finish()),
        rules: rules(file),
        tracked,
        can_stop_tracking: tracked && exists && entry.previous.is_none(),
    };
    Ok(Reviewed {
        review,
        file: config,
    })
}

pub(super) fn preview(runtime: &Runtime, target: &Target) -> Result<Review, String> {
    let _guard = runtime
        .mutation
        .try_lock()
        .map_err(|_| "Another repository change is still running.")?;
    let root = commit_target(runtime, &target.path, &target.head, &target.branch)?;
    Ok(review_at(runtime, &root, target)?.review)
}

fn is_ignored(runtime: &Runtime, root: &Path, file: &str) -> Result<bool, String> {
    // check-ignore treats a leading colon as pathspec syntax and does not
    // support the global --literal-pathspecs option.
    let path = format!("./{file}");
    let output = runtime.git_output(
        root,
        &["check-ignore", "--no-index", "--quiet", "--", &path],
    )?;
    match output.status.code() {
        Some(0) => Ok(true),
        Some(1) => Ok(false),
        _ => Err(output.error()),
    }
}

fn write_rule(
    root: &Path,
    existing: Option<&RuleFile>,
    pattern: &str,
    already_ignored: bool,
) -> Result<bool, String> {
    let previous = existing.map(|file| file.content.as_slice());
    let mut content = previous.unwrap_or_default().to_vec();
    let lines = content
        .split(|byte| *byte == b'\n')
        .map(|line| line.strip_suffix(b"\r").unwrap_or(line))
        .filter(|line| !line.is_empty());
    if (already_ignored && lines.clone().any(|line| line == pattern.as_bytes()))
        || lines.last().is_some_and(|line| line == pattern.as_bytes())
    {
        return Ok(false);
    }
    let eol = if content.windows(2).any(|pair| pair == b"\r\n") {
        b"\r\n".as_slice()
    } else {
        b"\n"
    };
    if !content.is_empty() && !content.ends_with(b"\n") {
        content.extend_from_slice(eol);
    }
    content.extend_from_slice(pattern.as_bytes());
    content.extend_from_slice(eol);
    if content.len() > MAX_RULE_BYTES {
        return Err("Appending the rule would make .gitignore larger than 1 MiB.".into());
    }

    let target = root.join(RULE_FILE);
    let temporary = root.join(format!(".git-k-ignore-{}-{}", std::process::id(), now()));
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)
        .map_err(|error| format!("Could not create an ignore-rule temporary file: {error}"))?;
    let written = file.write_all(&content).and_then(|_| {
        if let Some(previous) = existing {
            file.set_permissions(previous.permissions.clone())?;
        }
        file.sync_all()
    });
    drop(file);
    let result = (|| {
        written.map_err(|error| error.to_string())?;
        let current = read_rules(&target)?;
        if current.as_ref().map(|file| file.content.as_slice()) != previous {
            return Err(
                ".gitignore changed while the rule was being saved. Review it and try again."
                    .into(),
            );
        }
        fs::rename(&temporary, &target)
            .map_err(|error| format!("Could not replace .gitignore: {error}"))?;
        Ok(true)
    })();
    if result.is_err() {
        let _ = fs::remove_file(temporary);
    }
    result
}

pub(super) fn apply(
    runtime: Runtime,
    target: Target,
    scope: Scope,
    stop_tracking: bool,
    revision: String,
) -> Result<Outcome, String> {
    let _guard = runtime
        .mutation
        .try_lock()
        .map_err(|_| "Another repository change is still running.")?;
    let root = commit_target(&runtime, &target.path, &target.head, &target.branch)?;
    let reviewed = review_at(&runtime, &root, &target)?;
    if reviewed.review.revision != revision {
        return Err("The selected file or .gitignore changed. Open a new ignore review.".into());
    }
    let pattern = reviewed
        .review
        .rules
        .iter()
        .find(|rule| rule.scope == scope)
        .ok_or("The selected ignore scope is unavailable for this path.")?;
    if stop_tracking {
        if !reviewed.review.can_stop_tracking {
            return Err("Select a tracked file with a working copy to stop tracking it.".into());
        }
        runtime.git(
            &root,
            &[
                "--literal-pathspecs",
                "rm",
                "--cached",
                "--dry-run",
                "--",
                &target.file,
            ],
        )?;
    }
    let already_ignored = is_ignored(&runtime, &root, &target.file)?;
    let written = write_rule(
        &root,
        reviewed.file.as_ref(),
        &pattern.pattern,
        already_ignored,
    )?;
    let output = if written {
        runtime.event(
            0,
            "local",
            format!(
                "Added ignore rule {:?} to {}.",
                pattern.pattern,
                display_path(&root.join(RULE_FILE))
            ),
        );
        "Ignore rule added to .gitignore."
    } else {
        "The ignore rule is already in .gitignore."
    };
    // Report the saved rule independently if Git refuses a later index write.
    let (output, warning) = match is_ignored(&runtime, &root, &target.file) {
        Ok(false) => (output, Some("A higher-priority ignore rule still includes this path. Review its ignore files before stopping tracking.".into())),
        Err(error) => (output, Some(format!("Could not verify the effective ignore rule: {error}"))),
        Ok(true) if stop_tracking => match runtime.git(&root, &["--literal-pathspecs", "rm", "--cached", "--", &target.file]) {
            Ok(_) => ("Stopped tracking the selected file. Its working copy is still on disk.", None),
            Err(error) => (output, Some(format!("Git could not remove the file from the index. The working copy remains on disk. {error}"))),
        },
        Ok(true) => (output, None),
    };
    let (state, refresh_error) = match snapshot(runtime.clone(), display_path(&root)) {
        Ok(state) => (Some(state), None),
        Err(error) => (None, Some(error)),
    };
    Ok(Outcome {
        result: CommitOutcome {
            output: output.into(),
            snapshot: state,
            refresh_error,
        },
        warning,
    })
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub(super) async fn preview_ignore(
    runtime: tauri::State<'_, Runtime>,
    target: Target,
) -> Result<Review, String> {
    let runtime = runtime.inner().clone();
    tauri::async_runtime::spawn_blocking(move || preview(&runtime, &target))
        .await
        .map_err(|error| error.to_string())?
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub(super) async fn apply_ignore(
    runtime: tauri::State<'_, Runtime>,
    target: Target,
    scope: Scope,
    stop_tracking: bool,
    revision: String,
) -> Result<Outcome, String> {
    let runtime = runtime.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        apply(runtime, target, scope, stop_tracking, revision)
    })
    .await
    .map_err(|error| error.to_string())?
}
