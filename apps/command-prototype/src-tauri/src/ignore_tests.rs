use super::*;
use ignore::{Scope, Target};

fn target(fixture: &Fixture, file: &str) -> Target {
    Target {
        path: display_path(&fixture.root),
        branch: "main".into(),
        head: fixture
            .git(&["rev-parse", "--revs-only", "HEAD"])
            .trim()
            .into(),
        file: file.into(),
    }
}

fn save(fixture: &Fixture, target: Target, scope: Scope, stop: bool) -> ignore::Outcome {
    let review = ignore::preview(&fixture.runtime, &target).unwrap();
    ignore::apply(
        fixture.runtime.clone(),
        target,
        scope,
        stop,
        review.revision,
    )
    .unwrap()
}

fn ignored(fixture: &Fixture, file: &str) -> bool {
    fixture
        .runtime
        .git_output(
            &fixture.root,
            &["check-ignore", "--no-index", "--quiet", "--", file],
        )
        .unwrap()
        .status
        .success()
}

#[test]
fn literal_file_extension_and_directory_rules_have_reviewed_scope() {
    let f = Fixture::new();
    fs::create_dir(f.root.join("cache files")).unwrap();
    let file = "cache files/!#[ab] report.tmp";
    let neighbor = "cache files/!#a report.tmp";
    for path in [file, neighbor, "other.tmp"] {
        fs::write(f.root.join(path), "retained\n").unwrap();
    }
    fs::write(f.root.join(".gitignore"), b"# local note\r\n*.bak").unwrap();
    let outcome = save(&f, target(&f, file), Scope::File, false);
    assert!(outcome.warning.is_none());
    assert_eq!(
        fs::read(f.root.join(".gitignore")).unwrap(),
        b"# local note\r\n*.bak\r\n/cache\\ files/\\!\\#\\[ab\\]\\ report.tmp\r\n",
    );
    assert!(ignored(&f, file));
    assert!(!ignored(&f, neighbor));
    assert!(!ignored(&f, "other.tmp"));
    assert_eq!(fs::read_to_string(f.root.join(file)).unwrap(), "retained\n");
    assert!(save(&f, target(&f, neighbor), Scope::Extension, false)
        .warning
        .is_none());
    assert!(ignored(&f, "other.tmp"));
    let child = "cache files/extensionless";
    fs::write(f.root.join(child), "child\n").unwrap();
    let review = ignore::preview(&f.runtime, &target(&f, child)).unwrap();
    assert_eq!(review.rules.len(), 2);
    assert!(save(&f, target(&f, child), Scope::Directory, false)
        .warning
        .is_none());
    assert!(ignored(&f, child));
    assert!(!ignored(&f, "outside"));
    assert!(f.git(&["diff", "--cached", "--name-only"]).is_empty());
}

#[test]
fn tracked_files_stay_indexed_until_the_user_explicitly_removes_tracking() {
    let f = Fixture::new();
    fs::write(f.root.join("file.txt"), "preserve local edit\n").unwrap();
    assert!(save(&f, target(&f, "file.txt"), Scope::File, false)
        .warning
        .is_none());
    assert_eq!(f.git(&["show", ":file.txt"]), "baseline\n");
    let outcome = save(&f, target(&f, "file.txt"), Scope::File, true);
    assert!(outcome.warning.is_none());
    assert!(outcome.result.output.contains("Stopped tracking"));
    assert_eq!(
        f.git(&["diff", "--cached", "--name-status"]),
        "D\tfile.txt\n"
    );
    assert_eq!(
        fs::read_to_string(f.root.join("file.txt")).unwrap(),
        "preserve local edit\n"
    );
    assert_eq!(
        fs::read_to_string(f.root.join(".gitignore")).unwrap(),
        "/file.txt\n"
    );
    let log = f.runtime.events.lock().unwrap();
    assert!(log.iter().any(|entry| entry.kind == "command"
        && entry.text.contains("--cached")
        && !entry.text.contains("--dry-run")));
    assert!(log
        .iter()
        .any(|entry| entry.kind == "local" && entry.text.contains("Added ignore rule")));
}

#[test]
fn refuses_stale_rules_and_keeps_staged_content_with_no_other_copy() {
    let f = Fixture::new();
    f.dirty();
    let selected = target(&f, "file.txt");
    let reviewed = ignore::preview(&f.runtime, &selected).unwrap();
    fs::write(f.root.join(".gitignore"), b"# new external rule\n").unwrap();
    let stale = ignore::apply(
        f.runtime.clone(),
        selected.clone(),
        Scope::File,
        false,
        reviewed.revision,
    )
    .err()
    .unwrap();
    assert!(stale.contains("changed"));
    let current = ignore::preview(&f.runtime, &selected).unwrap();
    assert!(ignore::apply(
        f.runtime.clone(),
        selected,
        Scope::File,
        true,
        current.revision
    )
    .is_err());
    f.assert_dirty();
    assert_eq!(
        fs::read(f.root.join(".gitignore")).unwrap(),
        b"# new external rule\n"
    );
}

#[test]
fn nested_exception_keeps_the_file_tracked_and_reports_the_saved_rule() {
    let f = Fixture::new();
    fs::create_dir(f.root.join("child")).unwrap();
    fs::write(f.root.join("child/notes.txt"), "tracked\n").unwrap();
    fs::write(f.root.join("child/.gitignore"), "!notes.txt\n").unwrap();
    f.git(&["add", "child"]);
    f.git(&["commit", "-m", "Establish a nested exception"]);
    fs::write(f.root.join("child/notes.txt"), "modified\n").unwrap();
    let result = save(&f, target(&f, "child/notes.txt"), Scope::File, true);
    assert!(result.warning.unwrap().contains("higher-priority"));
    assert!(result.result.output.contains("Ignore rule added"));
    assert_eq!(f.git(&["show", ":child/notes.txt"]), "tracked\n");
    assert_eq!(
        fs::read_to_string(f.root.join(".gitignore")).unwrap(),
        "/child/notes.txt\n"
    );
}

#[test]
fn a_locked_index_prevents_stop_tracking_before_writing_an_ignore_rule() {
    let f = Fixture::new();
    fs::write(f.root.join("file.txt"), "working file\n").unwrap();
    let selected = target(&f, "file.txt");
    let reviewed = ignore::preview(&f.runtime, &selected).unwrap();
    let lock = f.root.join(".git/index.lock");
    fs::write(&lock, "external lock").unwrap();
    let error = ignore::apply(
        f.runtime.clone(),
        selected,
        Scope::File,
        true,
        reviewed.revision,
    )
    .err()
    .unwrap();
    assert!(error.contains("index.lock"));
    assert!(!f.root.join(".gitignore").exists());
    assert_eq!(fs::read_to_string(lock).unwrap(), "external lock");
    assert_eq!(f.git(&["show", ":file.txt"]), "baseline\n");
    assert_eq!(
        fs::read_to_string(f.root.join("file.txt")).unwrap(),
        "working file\n"
    );
}
