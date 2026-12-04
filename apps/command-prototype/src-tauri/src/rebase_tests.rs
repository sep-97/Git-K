use super::*;
use crate::rebase::{execute, RebaseAction, RebaseRequest};

fn commit(f: &Fixture, path: &str, content: &str, message: &str) -> String {
    fs::write(f.root.join(path), content).unwrap();
    f.git(&["add", "--", path]);
    f.git(&["commit", "-m", message]);
    f.git(&["rev-parse", "HEAD"]).trim().into()
}

fn fixture(conflict: bool) -> (Fixture, String, String, String) {
    let f = Fixture::new();
    f.git(&["switch", "-c", "destination"]);
    let onto = commit(&f, "file.txt", "destination\n", "Destination change");
    f.git(&["switch", "-"]);
    let first = if conflict {
        commit(&f, "file.txt", "local\n", "Local change")
    } else {
        commit(&f, "first.txt", "first\n", "First change")
    };
    let tip = commit(&f, "last.txt", "last\n", "Last change");
    (f, onto, first, tip)
}

fn request(f: &Fixture, action: RebaseAction) -> RebaseRequest {
    let snapshot = snapshot(f.runtime.clone(), display_path(&f.root)).unwrap();
    RebaseRequest {
        path: snapshot.path,
        head: snapshot.head,
        branch: snapshot.branch,
        action,
    }
}

fn start(
    f: &Fixture,
    into: &str,
    source: Option<&str>,
    pivot: Option<String>,
) -> Result<CommitOutcome, String> {
    let draft = request(
        f,
        RebaseAction::Start {
            onto: into.into(),
            source: source.map(str::to_owned),
            pivot,
            plan: None,
        },
    );
    execute(f.runtime.clone(), draft)
}

#[test]
fn replays_a_branch_and_protects_other_refs_even_when_update_refs_is_configured() {
    let (f, onto, first, tip) = fixture(false);
    f.git(&["branch", "keep", &first]);
    f.git(&["config", "rebase.updateRefs", "true"]);

    let result = start(&f, &onto, Some("destination"), None)
        .unwrap()
        .snapshot
        .unwrap();
    assert_eq!(result.branch, "main");
    assert_ne!(result.head, tip);
    assert!(result.rebase.is_none());
    assert_eq!(f.git(&["rev-parse", "HEAD^^"]).trim(), onto);
    assert_eq!(f.git(&["rev-parse", "keep"]).trim(), first);
    assert_eq!(f.git(&["show", "HEAD:first.txt"]), "first\n");
    assert_eq!(f.git(&["show", "HEAD:last.txt"]), "last\n");
    assert!(f
        .runtime
        .events
        .lock()
        .unwrap()
        .iter()
        .any(|e| e.kind == "command" && e.text.contains("--onto")));
}

#[test]
fn replays_only_commits_after_the_pivot_onto_a_branchless_commit() {
    let (f, onto, first, _) = fixture(false);
    f.git(&["branch", "-D", "destination"]);
    assert!(start(&f, &onto, None, Some(onto.clone()))
        .err()
        .unwrap()
        .contains("ancestor"));
    let result = start(&f, &onto, None, Some(first))
        .unwrap()
        .snapshot
        .unwrap();
    assert!(result.rebase.is_none());
    assert_eq!(f.git(&["rev-parse", "HEAD^"]).trim(), onto);
    assert!(!f.root.join("first.txt").exists());
    assert!(f.root.join("last.txt").exists());
}

#[test]
fn stages_an_incoming_conflict_resolution_and_continues_the_remaining_commits() {
    let (f, onto, first, _) = fixture(true);
    assert!(start(&f, &onto, None, None).is_err());
    let snapshot = snapshot(f.runtime.clone(), display_path(&f.root)).unwrap();
    let rebase = snapshot.rebase.unwrap();
    assert!(rebase.managed);
    assert_eq!(rebase.stopped, first);
    assert_eq!(snapshot.branch, "Detached HEAD");
    let premature = request(
        &f,
        RebaseAction::Continue {
            rebase: rebase.clone(),
        },
    );
    assert!(execute(f.runtime.clone(), premature)
        .err()
        .unwrap()
        .contains("Resolve conflicts"));
    let identity = MergeIdentity {
        path: snapshot.path,
        head: snapshot.head,
        branch: snapshot.branch,
        merge: String::new(),
        rebase: Some(rebase.clone()),
    };
    let view = read_conflict(&f.runtime, &identity, "file.txt").unwrap();
    assert_eq!(view.current.as_deref(), Some("destination\n"));
    assert_eq!(view.incoming.as_deref(), Some("local\n"));
    resolve_conflict(
        f.runtime.clone(),
        identity,
        "file.txt".into(),
        view.revision,
        "incoming".into(),
        None,
    )
    .unwrap();

    let draft = request(&f, RebaseAction::Continue { rebase });
    let outcome = execute(f.runtime.clone(), draft).unwrap().snapshot.unwrap();
    assert_eq!(outcome.branch, "main");
    assert!(outcome.rebase.is_none());
    assert_eq!(f.git(&["rev-parse", "HEAD^^"]).trim(), onto);
    assert_eq!(f.git(&["show", "HEAD:file.txt"]), "local\n");
    assert_eq!(f.git(&["show", "HEAD:last.txt"]), "last\n");
}

#[test]
fn protects_ignored_files_and_refuses_a_moved_destination_or_stale_abort() {
    let (f, onto, _, tip) = fixture(true);
    fs::write(f.root.join(".git/info/exclude"), "local-only\n").unwrap();
    fs::write(f.root.join("local-only"), "preserve").unwrap();
    assert!(start(&f, &onto, None, None)
        .err()
        .unwrap()
        .contains("ignored"));
    assert_eq!(
        fs::read_to_string(f.root.join("local-only")).unwrap(),
        "preserve"
    );
    fs::remove_file(f.root.join("local-only")).unwrap();

    assert!(start(&f, &tip, Some("destination"), None)
        .err()
        .unwrap()
        .contains("moved"));
    assert!(start(&f, &onto, None, None).is_err());
    let state = crate::rebase::state(&f.runtime, &f.root).unwrap().unwrap();
    let mut stale = state.clone();
    stale.stopped = tip.clone();
    assert!(execute(
        f.runtime.clone(),
        request(&f, RebaseAction::Abort { rebase: stale })
    )
    .is_err());
    let recovered = execute(
        f.runtime.clone(),
        request(&f, RebaseAction::Abort { rebase: state }),
    )
    .unwrap()
    .snapshot
    .unwrap();
    assert_eq!(recovered.head, tip);
    assert_eq!(recovered.branch, "main");
    assert!(recovered.rebase.is_none());
    assert!(recovered.files.is_empty());
}

#[test]
fn skips_a_paused_commit_only_after_the_index_is_clean() {
    let (f, onto, _, _) = fixture(true);
    assert!(start(&f, &onto, None, None).is_err());
    let state = crate::rebase::state(&f.runtime, &f.root).unwrap().unwrap();
    assert!(execute(
        f.runtime.clone(),
        request(
            &f,
            RebaseAction::Skip {
                rebase: state.clone()
            }
        )
    )
    .is_err());
    f.git(&["checkout", "--ours", "--", "file.txt"]);
    f.git(&["add", "--", "file.txt"]);
    let result = execute(
        f.runtime.clone(),
        request(&f, RebaseAction::Skip { rebase: state }),
    )
    .unwrap()
    .snapshot
    .unwrap();
    assert!(result.rebase.is_none());
    assert_eq!(f.git(&["rev-parse", "HEAD^"]).trim(), onto);
    assert_eq!(f.git(&["show", "HEAD:file.txt"]), "destination\n");
}

fn interactive(
    f: &Fixture,
    onto: &str,
    edits: Vec<(&str, crate::rebase::PlanAction)>,
) -> Result<CommitOutcome, String> {
    use crate::rebase::PlanEdit;
    execute(
        f.runtime.clone(),
        request(
            f,
            RebaseAction::Start {
                onto: onto.into(),
                source: None,
                pivot: None,
                plan: Some(
                    edits
                        .into_iter()
                        .map(|(oid, action)| PlanEdit {
                            oid: oid.into(),
                            action,
                        })
                        .collect(),
                ),
            },
        ),
    )
}

#[test]
fn interactive_rebase_rewords_squashes_drops_and_keeps_reviewed_order() {
    use crate::rebase::PlanAction::*;
    let (f, onto, first, second) = fixture(false);
    let third = commit(&f, "drop.txt", "drop\n", "Drop this change");
    let fourth = commit(&f, "keep.txt", "keep\n", "Keep this change");
    let message = "Reviewed author's subject $(literal)\n\nReplacement body.";

    assert!(interactive(&f, &onto, vec![(&second, Pick)])
        .err()
        .unwrap()
        .contains("range changed"));
    assert!(interactive(
        &f,
        &onto,
        vec![
            (&first, Squash),
            (&second, Pick),
            (&third, Drop),
            (&fourth, Pick)
        ]
    )
    .err()
    .unwrap()
    .contains("preceding commit"));
    assert_eq!(f.git(&["rev-parse", "HEAD"]).trim(), fourth);

    let result = interactive(
        &f,
        &onto,
        vec![
            (
                &first,
                Reword {
                    message: message.into(),
                },
            ),
            (&second, Squash),
            (&third, Drop),
            (&fourth, Pick),
        ],
    )
    .unwrap()
    .snapshot
    .unwrap();
    assert!(result.rebase.is_none());
    assert_eq!(f.git(&["rev-parse", "HEAD^^"]).trim(), onto);
    assert_eq!(
        f.git(&["show", "-s", "--format=%s", "HEAD"]).trim(),
        "Keep this change"
    );
    let combined = f.git(&["show", "-s", "--format=%B", "HEAD^"]);
    assert!(combined.contains(message), "{combined}");
    assert!(combined.contains("Last change"), "{combined}");
    assert_eq!(f.git(&["show", "HEAD^:last.txt"]), "last\n");
    assert!(!f.root.join("drop.txt").exists());
    assert!(!f
        .runtime
        .events
        .lock()
        .unwrap()
        .iter()
        .any(|e| e.kind == "command" && e.text.contains(message)));
}

#[test]
fn interactive_rebase_resumes_a_conflicted_reword_without_an_external_editor() {
    use crate::rebase::PlanAction::*;
    let (f, onto, first, tip) = fixture(true);
    assert!(interactive(
        &f,
        &onto,
        vec![
            (
                &first,
                Reword {
                    message: "Resolved and reworded".into()
                }
            ),
            (&tip, Pick),
        ]
    )
    .is_err());
    let state = crate::rebase::state(&f.runtime, &f.root).unwrap().unwrap();
    assert!(state.managed && state.interactive);
    fs::write(f.root.join("file.txt"), "resolved\n").unwrap();
    f.git(&["add", "file.txt"]);
    let result = execute(
        f.runtime.clone(),
        request(&f, RebaseAction::Continue { rebase: state }),
    )
    .unwrap()
    .snapshot
    .unwrap();
    assert!(result.rebase.is_none());
    assert_eq!(
        f.git(&["show", "-s", "--format=%s", "HEAD^"]).trim(),
        "Resolved and reworded"
    );
    assert_eq!(f.git(&["show", "HEAD:file.txt"]), "resolved\n");
}
