use super::*;
use crate::history::{execute, HistoryAction, HistoryRequest, HistoryTarget, ResetMode};

fn head(f: &Fixture) -> String {
    f.git(&["rev-parse", "HEAD"]).trim().into()
}

fn write(f: &Fixture, path: &str, content: &str) {
    fs::write(f.root.join(path), content).unwrap();
}

fn commit(f: &Fixture, message: &str) -> String {
    f.git(&["add", "--all"]);
    f.git(&["commit", "-m", message]);
    head(f)
}

fn request(f: &Fixture, commit: &str, action: HistoryAction) -> HistoryRequest {
    HistoryRequest {
        target: HistoryTarget {
            path: display_path(&f.root),
            head: head(f),
            branch: "main".into(),
            commit: commit.into(),
        },
        action,
    }
}

fn reset(f: &Fixture, commit: &str, mode: ResetMode) -> Result<CommitOutcome, String> {
    execute(
        f.runtime.clone(),
        request(f, commit, HistoryAction::Reset { mode }),
    )
}

fn restore(f: &Fixture, commit: &str, files: &[&str]) -> Result<CommitOutcome, String> {
    execute(
        f.runtime.clone(),
        request(
            f,
            commit,
            HistoryAction::Restore {
                files: files.iter().map(|file| String::from(*file)).collect(),
            },
        ),
    )
}

#[test]
fn resets_ref_index_and_worktree_according_to_the_reviewed_mode() {
    for (mode, index, working) in [
        (ResetMode::Soft, "staged\n", "working\n"),
        (ResetMode::Mixed, "baseline\n", "working\n"),
        (ResetMode::Hard, "baseline\n", "baseline\n"),
    ] {
        let f = Fixture::new();
        let original = head(&f);
        write(&f, "file.txt", "committed\n");
        let tip = commit(&f, "New tip");
        f.git(&["branch", "preserve-tip"]);
        if matches!(mode, ResetMode::Hard) {
            write(&f, "unrelated.txt", "keep\n");
        } else {
            f.dirty();
        }

        let state = reset(&f, &original, mode).unwrap().snapshot.unwrap();
        assert_eq!(state.branch, "main");
        assert_eq!(state.head, original);
        assert_eq!(f.git(&["rev-parse", "ORIG_HEAD"]).trim(), tip);
        assert_eq!(f.git(&["rev-parse", "preserve-tip"]).trim(), tip);
        assert_eq!(f.git(&["show", ":file.txt"]), index);
        assert_eq!(
            fs::read_to_string(f.root.join("file.txt")).unwrap(),
            working
        );
        assert!(f
            .root
            .join(if working == "baseline\n" {
                "unrelated.txt"
            } else {
                "untracked.txt"
            })
            .exists());
    }
}

#[test]
fn hard_reset_refuses_unreviewed_content_and_preserves_ignored_collision() {
    let f = Fixture::new();
    write(&f, "ignored.txt", "historical\n");
    let target = commit(&f, "Historical file");
    fs::remove_file(f.root.join("ignored.txt")).unwrap();
    write(&f, ".gitignore", "ignored.txt\n");
    let tip = commit(&f, "Ignore local file");
    write(&f, "ignored.txt", "local-only\n");
    write(&f, "file.txt", "edited after review\n");
    assert!(reset(&f, &target, ResetMode::Hard)
        .err()
        .unwrap()
        .contains("staged and unstaged"));
    f.git(&["restore", "--", "file.txt"]);
    assert!(reset(&f, &target, ResetMode::Hard)
        .err()
        .unwrap()
        .contains("collides"));
    assert_eq!(head(&f), tip);
    assert_eq!(
        fs::read_to_string(f.root.join("ignored.txt")).unwrap(),
        "local-only\n"
    );
    assert!(f.git(&["status", "--porcelain"]).is_empty());
}

#[test]
fn revert_adds_a_reversing_commit_and_records_the_real_git_command() {
    let f = Fixture::new();
    write(&f, "file.txt", "change to revert\n");
    let change = commit(&f, "A change");
    write(&f, "later.txt", "keep\n");
    let tip = commit(&f, "Later change");
    let result = execute(
        f.runtime.clone(),
        request(&f, &change, HistoryAction::Revert),
    )
    .unwrap();
    let state = result.snapshot.unwrap();
    assert_ne!(state.head, tip);
    assert_eq!(f.git(&["rev-parse", "HEAD^"]).trim(), tip);
    assert_eq!(f.git(&["show", "HEAD:file.txt"]), "baseline\n");
    assert_eq!(f.git(&["show", "HEAD:later.txt"]), "keep\n");
    assert!(state.revert_head.is_empty());
    assert!(state.files.is_empty());
    let events = f.runtime.events.lock().unwrap();
    let revert = events
        .iter()
        .find(|event| event.kind == "command" && event.text.contains("revert --no-edit"))
        .unwrap()
        .operation;
    assert!(events
        .iter()
        .any(|event| event.operation == revert && event.kind == "completed"));
}

#[test]
fn a_conflicting_revert_keeps_git_recovery_state_and_refuses_a_second_action() {
    let f = Fixture::new();
    write(&f, "file.txt", "change to revert\n");
    let change = commit(&f, "A change");
    write(&f, "file.txt", "conflicting change\n");
    let tip = commit(&f, "Conflicting change");
    assert!(execute(
        f.runtime.clone(),
        request(&f, &change, HistoryAction::Revert)
    )
    .is_err());
    let state = snapshot(f.runtime.clone(), display_path(&f.root)).unwrap();
    assert_eq!(state.revert_head, change);
    assert_eq!(state.head, tip);
    assert!(state.files.iter().any(conflicted));
    assert!(reset(&f, &change, ResetMode::Soft)
        .err()
        .unwrap()
        .contains("unfinished"));
    f.git(&["revert", "--abort"]);
    assert_eq!(head(&f), tip);
    assert!(f.git(&["status", "--porcelain"]).is_empty());
}

#[test]
fn restore_stages_only_selected_literal_files_and_preserves_unrelated_changes() {
    let f = Fixture::new();
    write(&f, "[literal].txt", "old literal\n");
    write(&f, "deleted.txt", "old deleted file\n");
    write(&f, "other.txt", "old other\n");
    write(&f, "l.txt", "unselected glob match\n");
    let original = commit(&f, "Historical files");
    write(&f, "[literal].txt", "new literal\n");
    fs::remove_file(f.root.join("deleted.txt")).unwrap();
    write(&f, "other.txt", "new other\n");
    write(&f, "l.txt", "new glob match\n");
    let tip = commit(&f, "New files");
    f.dirty();

    let state = restore(&f, &original, &["[literal].txt", "deleted.txt"])
        .unwrap()
        .snapshot
        .unwrap();
    assert_eq!(state.head, tip);
    for (file, content) in [
        ("[literal].txt", "old literal\n"),
        ("deleted.txt", "old deleted file\n"),
    ] {
        assert_eq!(f.git(&["show", &format!(":{file}")]), content);
        assert_eq!(fs::read_to_string(f.root.join(file)).unwrap(), content);
    }
    assert_eq!(f.git(&["show", ":l.txt"]), "new glob match\n");
    assert_eq!(f.git(&["show", ":other.txt"]), "new other\n");
    f.assert_dirty();
}

#[test]
fn restore_refuses_dirty_stale_invalid_and_layout_changes_before_writing() {
    let f = Fixture::new();
    write(&f, "layout", "old regular file\n");
    let original = commit(&f, "Historical file at layout");
    fs::remove_file(f.root.join("layout")).unwrap();
    fs::create_dir(f.root.join("layout")).unwrap();
    write(&f, "layout/child", "tracked child\n");
    write(&f, "file.txt", "new file\n");
    let tip = commit(&f, "New layout");
    assert!(restore(&f, &original, &["layout"])
        .err()
        .unwrap()
        .contains("tracked file or directory"));
    assert!(restore(&f, &original, &["file.txt", "../outside"]).is_err());
    write(&f, "file.txt", "modified after review\n");
    assert!(restore(&f, &original, &["file.txt"])
        .err()
        .unwrap()
        .contains("staged and unstaged"));
    assert_eq!(f.git(&["show", ":file.txt"]), "new file\n");
    let stale = request(
        &f,
        &original,
        HistoryAction::Restore {
            files: vec!["file.txt".into()],
        },
    );
    let new_tip = commit(&f, "External commit");
    assert!(execute(f.runtime.clone(), stale)
        .err()
        .unwrap()
        .contains("branch or HEAD changed"));
    assert_ne!(tip, new_tip);
    assert_eq!(head(&f), new_tip);
    assert_eq!(
        fs::read_to_string(f.root.join("layout/child")).unwrap(),
        "tracked child\n"
    );
    assert_eq!(
        fs::read_to_string(f.root.join("file.txt")).unwrap(),
        "modified after review\n"
    );
}

#[test]
fn restore_with_an_index_lock_keeps_both_the_index_and_worktree() {
    let f = Fixture::new();
    let original = head(&f);
    write(&f, "file.txt", "current\n");
    let tip = commit(&f, "Current file");
    write(&f, ".git/index.lock", "other Git process\n");
    assert!(restore(&f, &original, &["file.txt"]).is_err());
    assert_eq!(head(&f), tip);
    assert_eq!(f.git(&["show", ":file.txt"]), "current\n");
    assert_eq!(
        fs::read_to_string(f.root.join("file.txt")).unwrap(),
        "current\n"
    );
    assert_eq!(
        fs::read_to_string(f.root.join(".git/index.lock")).unwrap(),
        "other Git process\n"
    );
}

#[test]
fn history_actions_preserve_a_populated_submodule_at_a_historical_file_path() {
    let f = Fixture::new();
    let module = Fixture::new();
    write(&module, ".gitignore", "local.txt\n");
    commit(&module, "Ignore submodule-local data");
    write(&f, "layout", "old regular file\n");
    let original = commit(&f, "Historical file at layout");
    f.git(&["rm", "layout"]);
    f.git(&[
        "-c",
        "protocol.file.allow=always",
        "submodule",
        "add",
        &display_path(&module.root),
        "layout",
    ]);
    let tip = commit(&f, "Replace file with submodule");
    write(&f, "layout/local.txt", "keep submodule-local data\n");
    assert!(restore(&f, &original, &["layout"])
        .err()
        .unwrap()
        .contains("submodule path"));
    assert!(reset(&f, &original, ResetMode::Hard)
        .err()
        .unwrap()
        .contains("submodule path"));
    assert!(
        execute(f.runtime.clone(), request(&f, &tip, HistoryAction::Revert))
            .err()
            .unwrap()
            .contains("submodule path")
    );
    assert_eq!(head(&f), tip);
    assert_eq!(
        fs::read_to_string(f.root.join("layout/local.txt")).unwrap(),
        "keep submodule-local data\n"
    );
    assert!(f.git(&["status", "--porcelain"]).is_empty());
}
