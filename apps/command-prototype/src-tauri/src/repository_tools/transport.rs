use super::{commit, name, Item, PullStrategy, Runtime, Target};
use std::path::Path;

pub(super) fn validate_url(url: &str) -> Result<(), String> {
    if url.is_empty()
        || url.starts_with('-')
        || url.chars().any(|c| c.is_control())
        || url.contains(['?', '#'])
    {
        return Err(
            "Use a repository URL without credentials, query parameters or fragments.".into(),
        );
    }
    let authority = |value: &str| value.split('/').next().unwrap_or_default().to_owned();
    let valid = if let Some(value) = url.strip_prefix("https://") {
        let host = authority(value);
        !host.is_empty() && !host.contains(['@', '%', '\\', ' '])
    } else if let Some(value) = url.strip_prefix("ssh://") {
        let host = authority(value);
        !host.is_empty()
            && !host.contains(['%', '\\', ' '])
            && host.split_once('@').is_none_or(|(user, host)| {
                !user.is_empty() && !user.contains(':') && !host.is_empty() && !host.contains('@')
            })
    } else if let Some(value) = url.strip_prefix("file://") {
        value.starts_with('/') && !value.starts_with("//")
    } else if Path::new(url).is_absolute() && !url.contains("://") {
        true
    } else if let Some((host, path)) = url.split_once(':') {
        !path.is_empty()
            && !path.starts_with(':')
            && !host.is_empty()
            && !host.starts_with('-')
            && host
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"@._-".contains(&c))
    } else {
        false
    };
    if valid {
        Ok(())
    } else {
        Err("Use HTTPS, SSH or an absolute local repository path. Do not embed credentials.".into())
    }
}

pub(super) fn network(runtime: &Runtime, root: &Path, args: &[&str]) -> Result<String, String> {
    let mut command = vec!["-c", "submodule.recurse=false"];
    command.extend_from_slice(args);
    let output = runtime.git_with_env(
        root,
        &command,
        true,
        &[("GIT_ALLOW_PROTOCOL", "file:https:ssh")],
    )?;
    if !output.status.success() {
        return Err(output.error());
    }
    Ok(output.stdout)
}

fn hidden(runtime: &Runtime, root: &Path, args: &[&str]) -> Result<String, String> {
    let output = runtime.git_output_with_capture(root, args, false)?;
    if output.status.success() {
        Ok(output.stdout)
    } else {
        Err(output.error())
    }
}

fn remote_names(runtime: &Runtime, root: &Path) -> Result<Vec<String>, String> {
    Ok(runtime
        .git(root, &["remote"])?
        .lines()
        .map(str::to_owned)
        .collect())
}

fn remote_name(runtime: &Runtime, root: &Path, remote: &str) -> Result<(), String> {
    name(runtime, root, "remotes", remote)?;
    if !remote_names(runtime, root)?
        .iter()
        .any(|existing| existing == remote)
    {
        return Err("The selected remote no longer exists.".into());
    }
    Ok(())
}

pub(super) fn remotes(runtime: &Runtime, root: &Path) -> Result<Vec<Item>, String> {
    remote_names(runtime, root)?
        .iter()
        .map(|remote| {
            let raw = hidden(
                runtime,
                root,
                &["config", "--get-all", &format!("remote.{remote}.url")],
            );
            let show = |push| {
                let mut args = vec!["remote", "get-url", "--all"];
                if push {
                    args.push("--push");
                }
                args.extend(["--", remote]);
                match hidden(runtime, root, &args) {
                    Ok(urls)
                        if !urls.is_empty()
                            && urls.lines().all(|url| validate_url(url).is_ok()) =>
                    {
                        urls.trim_end_matches(['\r', '\n']).into()
                    }
                    _ => "URL unavailable or contains credentials".to_owned(),
                }
            };
            let fetch_url = show(false);
            let push_url = show(true);
            let detail = if fetch_url == push_url {
                fetch_url
            } else {
                format!("Fetch: {fetch_url}\nPush: {push_url}")
            };
            let mut item = Item::new(remote, &detail);
            if let Ok(value) = raw {
                let urls: Vec<_> = value.lines().collect();
                if let [url] = urls.as_slice() {
                    if validate_url(url).is_ok() {
                        item.oid = Some((*url).into());
                    }
                }
            }
            Ok(item)
        })
        .collect()
}

fn effective(runtime: &Runtime, root: &Path, remote: &str, push: bool) -> Result<(), String> {
    remote_name(runtime, root, remote)?;
    let mut args = vec!["remote", "get-url", "--all"];
    if push {
        args.push("--push");
    }
    args.extend(["--", remote]);
    let listing = hidden(runtime, root, &args)?;
    let mut urls = listing.lines();
    let url = urls.next().ok_or("The remote has no URL.")?;
    if urls.next().is_some() {
        return Err("This operation requires a remote with a single destination URL.".into());
    }
    validate_url(url)
}

pub(super) fn submodule_url(runtime: &Runtime, root: &Path, file: &str) -> Result<(), String> {
    let output = hidden(
        runtime,
        root,
        &[
            "config",
            "--file",
            ".gitmodules",
            "-z",
            "--get-regexp",
            r"^submodule\..*\.path$",
        ],
    )?;
    let key = output
        .split_terminator('\0')
        .find_map(|line| {
            let (key, path) = line.split_once('\n')?;
            (path == file).then(|| key.strip_suffix(".path")).flatten()
        })
        .ok_or("The selected path has no .gitmodules entry.")?;
    let key = format!("{key}.url");
    let configured = super::config_value(runtime, root, &key, false)?;
    let url = if configured.is_empty() {
        hidden(
            runtime,
            root,
            &["config", "--file", ".gitmodules", "--get", &key],
        )?
        .trim_end_matches(['\r', '\n'])
        .to_owned()
    } else {
        configured
    };
    if url.starts_with("./") || url.starts_with("../") {
        if url.chars().any(|c| c.is_control()) || url.contains(['?', '#']) {
            return Err("The relative submodule URL contains unsupported characters.".into());
        }
        let branch = runtime.git(root, &["branch", "--show-current"])?;
        let remote = if branch.trim().is_empty() {
            String::new()
        } else {
            super::config_value(
                runtime,
                root,
                &format!("branch.{}.remote", branch.trim()),
                false,
            )?
        };
        if !remote.is_empty() && remote != "." {
            return effective(runtime, root, &remote, false);
        }
        if remote.is_empty()
            && remote_names(runtime, root)?
                .iter()
                .any(|name| name == "origin")
        {
            return effective(runtime, root, "origin", false);
        }
        return Ok(());
    }
    clone_url(runtime, root, &url)
}

pub(super) fn clone_url(runtime: &Runtime, root: &Path, url: &str) -> Result<(), String> {
    validate_url(url)?;
    validate_url(
        hidden(runtime, root, &["ls-remote", "--get-url", "--", url])?
            .trim_end_matches(['\n', '\r']),
    )
}

fn reviewed_url(
    runtime: &Runtime,
    root: &Path,
    remote: &str,
    previous: &str,
) -> Result<(), String> {
    remote_name(runtime, root, remote)?;
    validate_url(previous)?;
    let value = hidden(
        runtime,
        root,
        &["config", "--get-all", &format!("remote.{remote}.url")],
    )?;
    if value.trim_end_matches(['\n', '\r']) != previous {
        return Err("The remote URL changed. Reload the remotes and review it again.".into());
    }
    Ok(())
}

pub(super) fn add(
    runtime: &Runtime,
    root: &Path,
    remote: &str,
    url: &str,
) -> Result<String, String> {
    name(runtime, root, "remotes", remote)?;
    validate_url(url)?;
    runtime.git(root, &["remote", "add", "--", remote, url])?;
    Ok(format!("Added remote {remote}."))
}

pub(super) fn update(
    runtime: &Runtime,
    root: &Path,
    remote: &str,
    previous: &str,
    url: &str,
) -> Result<String, String> {
    reviewed_url(runtime, root, remote, previous)?;
    validate_url(url)?;
    let key = format!("remote.{remote}.url");
    runtime.git(
        root,
        &[
            "config",
            "--local",
            "--fixed-value",
            "--replace-all",
            &key,
            url,
            previous,
        ],
    )?;
    Ok(format!("Updated {remote}'s fetch URL."))
}

pub(super) fn remove(
    runtime: &Runtime,
    root: &Path,
    remote: &str,
    previous: &str,
) -> Result<String, String> {
    reviewed_url(runtime, root, remote, previous)?;
    runtime.git(root, &["remote", "remove", "--", remote])?;
    Ok(format!(
        "Removed local configuration and tracking refs for {remote}."
    ))
}

pub(super) fn fetch(runtime: &Runtime, root: &Path, remote: &str) -> Result<String, String> {
    effective(runtime, root, remote, false)?;
    network(
        runtime,
        root,
        &[
            "fetch",
            "--no-recurse-submodules",
            "--no-tags",
            "--no-prune-tags",
            "--",
            remote,
        ],
    )?;
    Ok(format!("Fetched branch references from {remote}."))
}

pub(super) fn divergence(
    runtime: &Runtime,
    root: &Path,
    remote: &str,
    branch: &str,
) -> Result<String, String> {
    remote_name(runtime, root, remote)?;
    name(runtime, root, "heads", branch)?;
    let remote_ref = format!("refs/remotes/{remote}/{branch}");
    let found = runtime.git_output(root, &["show-ref", "--exists", &remote_ref])?;
    match found.status.code() {
        Some(0) => {}
        Some(2) => {
            return Ok(format!(
                "Fetch {remote} to resolve its {branch} tracking reference."
            ))
        }
        _ => return Err(found.error()),
    }
    let range = format!("HEAD...{remote_ref}");
    let output = runtime.git(root, &["rev-list", "--left-right", "--count", &range, "--"])?;
    let (ahead, behind) = output
        .trim()
        .split_once('\t')
        .ok_or("Git did not return ahead/behind counts.")?;
    Ok(format!(
        "Ahead {ahead} · Behind {behind} relative to {remote}/{branch}"
    ))
}

fn send(
    runtime: &Runtime,
    root: &Path,
    remote: &str,
    option: &str,
    refspec: &str,
) -> Result<String, String> {
    effective(runtime, root, remote, true)?;
    let mirror = format!("remote.{remote}.mirror=false");
    network(
        runtime,
        root,
        &[
            "-c",
            &mirror,
            "push",
            "--no-follow-tags",
            "--recurse-submodules=no",
            option,
            "--",
            remote,
            refspec,
        ],
    )
}

pub(super) fn push(
    runtime: &Runtime,
    root: &Path,
    remote: &str,
    branch: &str,
    head: &str,
) -> Result<String, String> {
    let reference = name(runtime, root, "heads", branch)?;
    let refspec = format!("{}:{reference}", commit(head)?);
    send(runtime, root, remote, "--porcelain", &refspec)
}

pub(super) fn pull(
    runtime: &Runtime,
    root: &Path,
    remote: &str,
    branch: &str,
    target: &Target,
    strategy: PullStrategy,
) -> Result<String, String> {
    if target.branch == "Detached HEAD" {
        return Err("Check out a local branch before pulling.".into());
    }
    commit(&target.head)?;
    let reference = name(runtime, root, "heads", branch)?;
    effective(runtime, root, remote, false)?;
    fn clean(runtime: &Runtime, root: &Path) -> Result<(), String> {
        if !runtime
            .git(
                root,
                &[
                    "status",
                    "--porcelain",
                    "--untracked-files=all",
                    "--ignore-submodules=none",
                ],
            )?
            .is_empty()
        {
            return Err("Commit or stash local changes and untracked files before pulling.".into());
        }
        Ok(())
    }
    clean(runtime, root)?;
    network(
        runtime,
        root,
        &[
            "fetch",
            "--no-recurse-submodules",
            "--no-tags",
            "--no-prune-tags",
            "--",
            remote,
            &reference,
        ],
    )?;
    let incoming = runtime.git(root, &["rev-parse", "--verify", "FETCH_HEAD^{commit}"])?;
    super::operation_target(runtime, &target.path, &target.head, &target.branch, false)?;
    clean(runtime, root)?;
    let merge = match strategy {
        PullStrategy::FastForward => "--ff-only",
        PullStrategy::Merge => "--ff",
        PullStrategy::RepositoryDefault => match super::config_value(runtime, root, "pull.ff", false)?.to_ascii_lowercase().as_str() {
            "false" | "no" | "off" | "0" => "--no-ff",
            "true" | "yes" | "on" | "1" => "--ff",
            "only" | "" => "--ff-only",
            _ => return Err("The repository's pull.ff configuration is invalid. Choose an explicit pull strategy.".into()),
        },
    };
    runtime.git(
        root,
        &[
            "-c",
            "submodule.recurse=false",
            "merge",
            merge,
            "--no-overwrite-ignore",
            "--no-autostash",
            "--no-edit",
            "--",
            incoming.trim(),
        ],
    )
}

pub(super) fn tags(runtime: &Runtime, root: &Path, remote: &str) -> Result<Vec<Item>, String> {
    effective(runtime, root, remote, true)?;
    let url = hidden(
        runtime,
        root,
        &["remote", "get-url", "--push", "--", remote],
    )?;
    let url = url.trim_end_matches(['\n', '\r']);
    let refs = network(runtime, root, &["ls-remote", "--tags", "--refs", "--", url])?;
    Ok(refs
        .lines()
        .filter_map(|line| {
            let (oid, reference) = line.split_once('\t')?;
            let tag = reference.strip_prefix("refs/tags/")?;
            Some(Item::new(tag, oid).with_oid(oid))
        })
        .collect())
}

pub(super) fn push_tag(
    runtime: &Runtime,
    root: &Path,
    remote: &str,
    tag: &str,
    oid: &str,
) -> Result<String, String> {
    let reference = name(runtime, root, "tags", tag)?;
    let current = runtime.git(root, &["rev-parse", "--verify", &reference])?;
    if current.trim() != commit(oid)? {
        return Err("The local tag moved. Refresh and review it again.".into());
    }
    send(
        runtime,
        root,
        remote,
        "--porcelain",
        &format!("{oid}:{reference}"),
    )
}

pub(super) fn delete_tag(
    runtime: &Runtime,
    root: &Path,
    remote: &str,
    tag: &str,
    oid: &str,
) -> Result<String, String> {
    let reference = name(runtime, root, "tags", tag)?;
    let lease = format!("--force-with-lease={reference}:{}", commit(oid)?);
    send(runtime, root, remote, &lease, &format!(":{reference}"))
}
