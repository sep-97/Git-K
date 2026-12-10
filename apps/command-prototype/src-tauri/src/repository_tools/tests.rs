use super::*;
use std::{
    fs,
    sync::atomic::{AtomicU64, Ordering},
};

static NEXT: AtomicU64 = AtomicU64::new(0);
struct Fixture {
    runtime: Runtime,
    parent: PathBuf,
    root: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let parent = std::env::temp_dir().join(format!(
            "git-k-tools-{}-{}-{}",
            std::process::id(),
            super::super::now(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&parent).unwrap();
        let root = parent.join("working repo");
        fs::create_dir(&root).unwrap();
        let fixture = Self {
            runtime: Runtime::default(),
            parent,
            root,
        };
        fixture.git(&["init", "--template=", "-b", "main"]);
        for (key, value) in [
            ("user.name", "Git Tools Fixture"),
            ("user.email", "tools@git-k.local"),
            ("commit.gpgsign", "false"),
            ("tag.gpgsign", "false"),
            ("core.autocrlf", "false"),
        ] {
            fixture.git(&["config", "--local", key, value]);
        }
        fixture.write("draft[1].txt", "baseline\n");
        fixture.write("keep.txt", "keep\n");
        fixture.write(".gitignore", "ignored.txt\n");
        fixture.git(&["add", "--all"]);
        fixture.git(&["commit", "-m", "Baseline"]);
        fixture
    }
    fn git(&self, args: &[&str]) -> String {
        self.runtime.git(&self.root, args).unwrap()
    }
    fn write(&self, file: &str, content: &str) {
        fs::write(self.root.join(file), content).unwrap();
    }
    fn head(&self) -> String {
        self.git(&["rev-parse", "HEAD"]).trim().to_owned()
    }
    fn action(&self, action: Action) -> Result<Outcome, String> {
        let target = Target {
            path: display_path(&self.root),
            branch: self.git(&["branch", "--show-current"]).trim().into(),
            head: self.head(),
        };
        execute(&self.runtime, Some(target), action)
    }
    fn items(&self, query: Query) -> Vec<Item> {
        let View::Items(items) = details(&self.runtime, &self.root, query).unwrap() else {
            panic!("expected a list");
        };
        items
    }
    fn text(&self, query: Query) -> String {
        let View::Text(text) = details(&self.runtime, &self.root, query).unwrap() else {
            panic!("expected text");
        };
        text
    }
    fn remote(&self) -> String {
        let url = display_path(&self.parent.join("remote.git"));
        self.git(&["init", "--bare", "-b", "main", "--", &url]);
        self.action(Action::AddRemote {
            name: "origin".into(),
            url: url.clone(),
        })
        .unwrap();
        url
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.parent);
    }
}

#[test]
fn initializes_template_and_clones_local_repository() {
    let fixture = Fixture::new();
    let new = fixture.parent.join("init rust");
    let outcome = execute(
        &fixture.runtime,
        None,
        Action::Init {
            folder: display_path(&new),
            branch: "develop".into(),
            template: InitTemplate::Rust,
        },
    )
    .unwrap();
    assert_eq!(outcome.snapshot.unwrap().branch, "develop");
    assert_eq!(
        fs::read_to_string(new.join(".gitignore")).unwrap(),
        "/target/\n"
    );
    let outcome = execute(
        &fixture.runtime,
        None,
        Action::Clone {
            folder: display_path(&new),
            source: display_path(&fixture.root),
        },
    );
    assert!(outcome.err().unwrap().contains("empty"));
    let clone = fixture.parent.join("cloned folder");
    let outcome = execute(
        &fixture.runtime,
        None,
        Action::Clone {
            folder: display_path(&clone),
            source: display_path(&fixture.root),
        },
    )
    .unwrap();
    assert_eq!(outcome.snapshot.unwrap().head, fixture.head());
}

#[test]
fn remote_edit_fetch_push_and_pull_preserve_history() {
    let fixture = Fixture::new();
    let origin = fixture.remote();
    let branch = "main".to_owned();
    let remote = "origin".to_owned();
    assert_eq!(fixture.items(Query::Remotes)[0].detail, origin);
    assert!(fixture
        .action(Action::UpdateRemote {
            name: remote.clone(),
            previous: "/stale".into(),
            url: origin.clone()
        })
        .is_err());
    fixture
        .action(Action::UpdateRemote {
            name: remote.clone(),
            previous: origin.clone(),
            url: origin.clone(),
        })
        .unwrap();
    fixture
        .action(Action::Push {
            remote: remote.clone(),
            branch: branch.clone(),
        })
        .unwrap();
    fixture
        .action(Action::Fetch {
            remote: remote.clone(),
        })
        .unwrap();
    assert!(fixture
        .text(Query::Divergence {
            remote: remote.clone(),
            branch: branch.clone()
        })
        .contains("Ahead 0 · Behind 0"));
    let other = fixture.parent.join("other");
    execute(
        &fixture.runtime,
        None,
        Action::Clone {
            folder: display_path(&other),
            source: origin.clone(),
        },
    )
    .unwrap();
    let git = |args: &[&str]| fixture.runtime.git(&other, args).unwrap();
    fs::write(other.join("incoming.txt"), "from another clone\n").unwrap();
    git(&["add", "--", "incoming.txt"]);
    git(&[
        "-c",
        "user.name=Other",
        "-c",
        "user.email=other@fixture.test",
        "-c",
        "commit.gpgsign=false",
        "commit",
        "-m",
        "Remote commit",
    ]);
    git(&["push", "origin", "main"]);
    fixture
        .action(Action::Fetch {
            remote: remote.clone(),
        })
        .unwrap();
    assert!(fixture
        .text(Query::Divergence {
            remote: remote.clone(),
            branch: branch.clone()
        })
        .contains("Ahead 0 · Behind 1"));
    fixture
        .action(Action::Pull {
            remote: remote.clone(),
            branch: branch.clone(),
            strategy: PullStrategy::FastForward,
        })
        .unwrap();
    assert_eq!(fixture.head(), git(&["rev-parse", "HEAD"]).trim());
    assert!(fixture.root.join("incoming.txt").is_file());
    fixture.write("local.txt", "local change\n");
    fixture.git(&["add", "local.txt"]);
    fixture.git(&["commit", "-m", "Local branch diverges"]);
    fs::write(other.join("remote.txt"), "second remote change\n").unwrap();
    git(&["add", "remote.txt"]);
    git(&[
        "-c",
        "user.name=Other",
        "-c",
        "user.email=other@fixture.test",
        "-c",
        "commit.gpgsign=false",
        "commit",
        "-m",
        "Remote diverges",
    ]);
    git(&["push", "origin", "main"]);
    let before = fixture.head();
    assert!(fixture
        .action(Action::Push {
            remote: remote.clone(),
            branch: branch.clone()
        })
        .is_err());
    assert!(fixture
        .action(Action::Pull {
            remote: remote.clone(),
            branch: branch.clone(),
            strategy: PullStrategy::FastForward
        })
        .is_err());
    assert_eq!(fixture.head(), before);
    fixture
        .action(Action::Pull {
            remote: remote.clone(),
            branch,
            strategy: PullStrategy::Merge,
        })
        .unwrap();
    assert_eq!(
        fixture
            .git(&["show", "-s", "--format=%P"])
            .split_whitespace()
            .count(),
        2
    );
    fixture
        .action(Action::RemoveRemote {
            name: remote,
            previous: origin,
        })
        .unwrap();
    assert!(fixture.items(Query::Remotes).is_empty());
}

#[test]
fn remote_tags_use_object_identity_and_keep_local_tags() {
    let fixture = Fixture::new();
    fixture.remote();
    fixture.git(&["tag", "--annotate", "v1", "-m", "Release"]);
    let oid = fixture
        .git(&["rev-parse", "refs/tags/v1"])
        .trim()
        .to_owned();
    fixture
        .action(Action::PushTag {
            remote: "origin".into(),
            name: "v1".into(),
            oid: oid.clone(),
        })
        .unwrap();
    assert_eq!(
        fixture.items(Query::RemoteTags {
            remote: "origin".into()
        })[0]
            .oid
            .as_deref(),
        Some(oid.as_str())
    );
    assert!(fixture
        .action(Action::DeleteRemoteTag {
            remote: "origin".into(),
            name: "v1".into(),
            oid: "a".repeat(oid.len())
        })
        .is_err());
    fixture
        .action(Action::DeleteRemoteTag {
            remote: "origin".into(),
            name: "v1".into(),
            oid: oid.clone(),
        })
        .unwrap();
    assert!(fixture
        .items(Query::RemoteTags {
            remote: "origin".into()
        })
        .is_empty());
    assert_eq!(fixture.git(&["rev-parse", "refs/tags/v1"]).trim(), oid);
}

#[test]
fn selected_stash_keeps_unselected_files_and_restores_only_requested_versions() {
    let fixture = Fixture::new();
    fixture.write("draft[1].txt", "save the staged version\n");
    fixture.git(&["--literal-pathspecs", "add", "--", "draft[1].txt"]);
    fixture.write("draft[1].txt", "save me\n");
    fixture.write("keep.txt", "staged separately\n");
    fixture.git(&["add", "--", "keep.txt"]);
    fixture.write("keep.txt", "unstaged separately\n");
    let names = vec!["draft[1].txt".into()];
    fixture
        .action(Action::StashFiles {
            files: names.clone(),
            name: "Selected".into(),
        })
        .unwrap();
    assert_eq!(fixture.git(&["show", ":keep.txt"]), "staged separately\n");
    assert_eq!(
        fs::read_to_string(fixture.root.join("keep.txt")).unwrap(),
        "unstaged separately\n"
    );
    assert_eq!(
        fs::read_to_string(fixture.root.join("draft[1].txt")).unwrap(),
        "baseline\n"
    );
    let oid = fixture.git(&["rev-parse", "refs/stash"]).trim().to_owned();
    assert_eq!(
        fixture.git(&["show", &format!("{oid}^2:draft[1].txt")]),
        "save the staged version\n"
    );
    assert_eq!(
        fixture.git(&["show", &format!("{oid}^2:keep.txt")]),
        "keep\n"
    );
    let paths = fixture.items(Query::StashFiles { oid: oid.clone() });
    assert_eq!(
        paths
            .iter()
            .map(|item| item.name.as_str())
            .collect::<Vec<_>>(),
        ["draft[1].txt"]
    );
    fixture.write("draft[1].txt", "protect a local edit\n");
    assert!(fixture
        .action(Action::RestoreStashFiles {
            files: names.clone(),
            oid: oid.clone()
        })
        .is_err());
    fixture.git(&["restore", "--", "draft[1].txt"]);
    fixture
        .action(Action::RestoreStashFiles {
            files: names,
            oid: oid.clone(),
        })
        .unwrap();
    assert_eq!(fixture.git(&["show", ":draft[1].txt"]), "save me\n");
    assert_eq!(fixture.git(&["show", ":keep.txt"]), "staged separately\n");
    assert_eq!(fixture.git(&["rev-parse", "refs/stash"]).trim(), oid);
}

#[test]
fn linked_worktrees_protect_ignored_files_and_track_an_existing_branch() {
    let fixture = Fixture::new();
    fixture.git(&["branch", "existing"]);
    let path = fixture.parent.join("linked folder");
    let folder = display_path(&path);
    fixture
        .action(Action::AddWorktree {
            folder: folder.clone(),
            branch: "existing".into(),
            create: false,
        })
        .unwrap();
    assert_eq!(fixture.items(Query::Worktrees)[1].detail, "existing");
    fs::write(path.join("ignored.txt"), "valuable\n").unwrap();
    assert!(fixture
        .action(Action::RemoveWorktree {
            folder: folder.clone()
        })
        .is_err());
    assert!(path.join("ignored.txt").exists());
    fs::remove_file(path.join("ignored.txt")).unwrap();
    fixture.action(Action::RemoveWorktree { folder }).unwrap();
    assert_eq!(fixture.items(Query::Worktrees).len(), 1);
}

#[test]
fn submodules_initialize_at_the_recorded_commit() {
    let submodule = Fixture::new();
    let fixture = Fixture::new();
    fixture
        .action(Action::AddSubmodule {
            file: "lib/module".into(),
            source: display_path(&submodule.root),
        })
        .unwrap();
    fixture.git(&["commit", "-m", "Add submodule"]);
    fixture.git(&["submodule", "deinit", "--", "lib/module"]);
    assert_eq!(
        fixture.items(Query::Submodules)[0].detail,
        "Not initialized"
    );
    fixture
        .action(Action::UpdateSubmodule {
            file: "lib/module".into(),
        })
        .unwrap();
    let items = fixture.items(Query::Submodules);
    assert_eq!(items[0].detail, "Initialized");
    assert_eq!(items[0].oid.as_deref(), Some(submodule.head().as_str()));
}

#[test]
fn comparison_blame_search_and_patch_use_real_objects() {
    let fixture = Fixture::new();
    let base = fixture.head();
    fixture.write("draft[1].txt", "revised text\n");
    fixture.git(&["add", "--", "draft[1].txt"]);
    fixture.git(&["commit", "-m", "Search for [literal]"]);
    fixture.git(&["branch", "reviewed"]);
    let tip = fixture.head();
    assert!(fixture
        .text(Query::Compare {
            base: base.clone(),
            tip: tip.clone()
        })
        .contains("+revised text"));
    assert!(fixture
        .items(Query::Files { oid: tip.clone() })
        .iter()
        .any(|item| item.name == "draft[1].txt"));
    assert!(fixture
        .text(Query::Blame {
            oid: tip.clone(),
            file: "draft[1].txt".into()
        })
        .contains("revised text"));
    assert!(fixture
        .text(Query::FileHistory {
            oid: tip.clone(),
            file: "draft[1].txt".into()
        })
        .contains("Search for [literal]"));
    assert_eq!(
        fixture.items(Query::Search {
            term: "[literal]".into()
        })[0]
            .oid
            .as_deref(),
        Some(tip.as_str())
    );
    assert_eq!(
        fixture.items(Query::Search {
            term: tip[..9].into()
        })[0]
            .oid
            .as_deref(),
        Some(tip.as_str())
    );
    assert_eq!(
        fixture
            .items(Query::BranchHistory {
                include: vec!["reviewed".into()],
                exclude: vec![]
            })
            .len(),
        2
    );
    let file = display_path(&fixture.parent.join("review.patch"));
    fixture
        .action(Action::ExportPatch {
            file: file.clone(),
            base: base.clone(),
            tip: tip.clone(),
        })
        .unwrap();
    assert!(fixture
        .action(Action::ExportPatch {
            file: file.clone(),
            base: base.clone(),
            tip
        })
        .is_err());
    fixture.git(&["reset", "--hard", &base]);
    assert!(fixture
        .text(Query::CheckPatch { file: file.clone() })
        .contains("current index"));
    fixture.action(Action::ApplyPatch { file }).unwrap();
    assert_eq!(fixture.git(&["show", ":draft[1].txt"]), "revised text\n");
}

#[test]
fn identity_and_repository_config_use_local_scope() {
    let fixture = Fixture::new();
    fixture
        .action(Action::SetConfig {
            key: ConfigKey::Email,
            value: "new@fixture.test".into(),
        })
        .unwrap();
    assert_eq!(fixture.items(Query::Identity)[1].detail, "new@fixture.test");
    fixture
        .action(Action::SetConfig {
            key: ConfigKey::Prune,
            value: "true".into(),
        })
        .unwrap();
    assert_eq!(fixture.items(Query::Config)[0].detail, "true");
    fixture
        .action(Action::SetConfig {
            key: ConfigKey::Prune,
            value: String::new(),
        })
        .unwrap();
    assert_eq!(fixture.items(Query::Config)[0].detail, "");
    assert!(fixture
        .action(Action::SetConfig {
            key: ConfigKey::FastForward,
            value: "bad".into()
        })
        .is_err());
}

#[test]
fn refuses_embedded_credentials_and_unreviewed_protocols() {
    for url in [
        "https://name:secret@example.test/project",
        "https://example.test/project?token=secret",
        "ext::anything",
        "ssh://user:secret@example.test/project",
    ] {
        assert!(transport::validate_url(url).is_err());
    }
    for url in [
        "https://example.test/project",
        "ssh://git@example.test:2222/project",
        "git@example.test:project",
        "/tmp/repository",
    ] {
        assert!(transport::validate_url(url).is_ok(), "valid URL: {url}");
    }
}
