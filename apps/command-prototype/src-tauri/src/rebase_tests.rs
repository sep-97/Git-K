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

fn cherry_pick(
    f: &Fixture,
    commits: &[&str],
    source: Option<&str>,
    edits: Vec<(&str, crate::rebase::PlanAction)>,
) -> Result<CommitOutcome, String> {
    let plan = edits
        .into_iter()
        .map(|(oid, action)| crate::rebase::PlanEdit {
            oid: oid.into(),
            action,
        })
        .collect();
    let draft = request(
        f,
        RebaseAction::CherryPick {
            commits: commits.iter().map(|oid| (*oid).to_owned()).collect(),
            source: source.map(str::to_owned),
            plan,
        },
    );
    execute(f.runtime.clone(), draft)
}

#[test]
fn cherry_picks_branch_head_without_replaying_its_ancestors() {
    use crate::rebase::PlanAction::Pick;
    let (f, destination, first, tip) = fixture(false);
    f.git(&["branch", "topic"]);
    f.git(&["switch", "destination"]);

    let moved = cherry_pick(&f, &[&first], Some("topic"), vec![(&first, Pick)]);
    assert!(moved.err().unwrap().contains("source branch moved"));
    let result = cherry_pick(&f, &[&tip], Some("topic"), vec![(&tip, Pick)])
        .unwrap()
        .snapshot
        .unwrap();
    assert_eq!(result.branch, "destination");
    assert!(result.rebase.is_none());
    assert_eq!(f.git(&["rev-parse", "HEAD^"]).trim(), destination);
    assert_eq!(f.git(&["rev-parse", "topic"]).trim(), tip);
    assert_eq!(f.git(&["show", "HEAD:last.txt"]), "last\n");
    assert!(!f.root.join("first.txt").exists());
    let events = f.runtime.events.lock().unwrap();
    let commands = events
        .iter()
        .filter(|event| event.kind == "command" && event.text.contains("--force-rebase"))
        .collect::<Vec<_>>();
    assert_eq!(commands.len(), 1);
    let operation = commands[0].operation;
    assert!(events.iter().any(|e| e.operation == operation
        && e.kind == "context"
        && e.text == display_path(&f.root)));
    assert!(events
        .iter()
        .any(|e| e.operation == operation && e.kind == "completed"));
}

#[test]
fn cherry_pick_reorders_rewords_squashes_and_drops_only_reviewed_commits() {
    use crate::rebase::PlanAction::*;
    let (f, destination, first, second) = fixture(false);
    let dropped = commit(&f, "drop.txt", "drop\n", "Omit this change");
    let last = commit(&f, "move.txt", "move\n", "Move this change first");
    f.git(&["switch", "destination"]);
    let commits = [&*first, &second, &dropped, &last];

    let invalid = cherry_pick(
        &f,
        &commits,
        None,
        vec![
            (&first, Pick),
            (&last, Squash),
            (&second, Pick),
            (&dropped, Drop),
        ],
    );
    assert!(invalid.err().unwrap().contains("direct child"));
    let changed = cherry_pick(
        &f,
        &commits,
        None,
        vec![
            (&first, Pick),
            (&first, Pick),
            (&second, Pick),
            (&dropped, Drop),
        ],
    );
    assert!(changed.err().unwrap().contains("reviewed selection"));
    assert_eq!(f.git(&["rev-parse", "HEAD"]).trim(), destination);

    let result = cherry_pick(
        &f,
        &commits,
        None,
        vec![
            (&last, Pick),
            (
                &first,
                Reword {
                    message: "Reviewed title\n\nReplacement body.".into(),
                },
            ),
            (&second, Squash),
            (&dropped, Drop),
        ],
    )
    .unwrap()
    .snapshot
    .unwrap();
    assert!(result.rebase.is_none());
    assert_eq!(f.git(&["rev-parse", "HEAD^^"]).trim(), destination);
    assert_eq!(
        f.git(&["show", "-s", "--format=%s", "HEAD^"]).trim(),
        "Move this change first"
    );
    let combined = f.git(&["show", "-s", "--format=%B", "HEAD"]);
    assert!(combined.contains("Reviewed title\n\nReplacement body."));
    assert!(combined.contains("Last change"));
    assert!(!f.root.join("drop.txt").exists());
    assert!(f.root.join("first.txt").exists() && f.root.join("last.txt").exists());
}

#[test]
fn cherry_pick_preserves_ignored_files_and_recovers_from_a_conflict() {
    use crate::rebase::PlanAction::{Pick, Reword};
    let (f, destination, first, tip) = fixture(true);
    f.git(&["switch", "destination"]);
    fs::write(f.root.join(".git/info/exclude"), "ignored.txt\n").unwrap();
    fs::write(f.root.join("ignored.txt"), "preserve").unwrap();

    let picks = || {
        vec![
            (
                &*first,
                Reword {
                    message: "Resolved cherry-pick".into(),
                },
            ),
            (&*tip, Pick),
        ]
    };
    let failure = cherry_pick(&f, &[&first, &tip], None, picks())
        .err()
        .unwrap();
    assert!(failure.contains("ignored"));
    assert_eq!(
        fs::read_to_string(f.root.join("ignored.txt")).unwrap(),
        "preserve"
    );
    fs::remove_file(f.root.join("ignored.txt")).unwrap();

    assert!(cherry_pick(&f, &[&first, &tip], None, picks()).is_err());
    let pending = crate::rebase::state(&f.runtime, &f.root).unwrap().unwrap();
    assert!(pending.managed && pending.cherry_pick);
    let abort = request(&f, RebaseAction::Abort { rebase: pending });
    let result = execute(f.runtime.clone(), abort).unwrap().snapshot.unwrap();
    assert_eq!(result.head, destination);
    assert!(result.rebase.is_none() && result.files.is_empty());

    assert!(cherry_pick(&f, &[&first, &tip], None, picks()).is_err());
    let pending = crate::rebase::state(&f.runtime, &f.root).unwrap().unwrap();
    let apply = request(&f, RebaseAction::Continue { rebase: pending });
    fs::write(f.root.join("file.txt"), "resolved\n").unwrap();
    f.git(&["add", "--", "file.txt"]);
    let result = execute(f.runtime.clone(), apply).unwrap().snapshot.unwrap();
    assert!(result.rebase.is_none());
    assert_eq!(f.git(&["rev-parse", "HEAD^^"]).trim(), destination);
    assert_eq!(
        f.git(&["show", "-s", "--format=%s", "HEAD^"]).trim(),
        "Resolved cherry-pick"
    );
    assert_eq!(f.git(&["show", "HEAD:file.txt"]), "resolved\n");
}

#[test]
fn cherry_pick_all_dropped_keeps_the_destination_tip_and_tree() {
    use crate::rebase::PlanAction::Drop;
    let (f, destination, first, tip) = fixture(false);
    f.git(&["switch", "destination"]);
    let result = cherry_pick(
        &f,
        &[&first, &tip],
        None,
        vec![(&tip, Drop), (&first, Drop)],
    )
    .unwrap()
    .snapshot
    .unwrap();
    assert_eq!(result.head, destination);
    assert!(result.rebase.is_none() && result.files.is_empty());
}

#[test]
fn empty_conflict_resolution_cannot_squash_into_existing_history() {
    use crate::rebase::PlanAction::{Pick, Squash};
    let (f, destination, first, tip) = fixture(true);
    f.git(&["switch", "destination"]);
    assert!(cherry_pick(
        &f,
        &[&first, &tip],
        None,
        vec![(&first, Pick), (&tip, Squash)]
    )
    .is_err());
    f.git(&["checkout", "--ours", "--", "file.txt"]);
    f.git(&["add", "--", "file.txt"]);
    let pending = crate::rebase::state(&f.runtime, &f.root).unwrap().unwrap();
    let resume = || {
        request(
            &f,
            RebaseAction::Continue {
                rebase: pending.clone(),
            },
        )
    };
    let error = execute(f.runtime.clone(), resume()).err().unwrap();
    assert!(error.contains("squash needs a replayed parent"));
    assert_eq!(f.git(&["rev-parse", "HEAD"]).trim(), destination);
    assert_eq!(f.git(&["rev-parse", "destination"]).trim(), destination);

    fs::write(f.root.join("file.txt"), "resolved\n").unwrap();
    f.git(&["add", "--", "file.txt"]);
    let result = execute(f.runtime.clone(), resume())
        .unwrap()
        .snapshot
        .unwrap();
    assert!(result.rebase.is_none());
    assert_eq!(f.git(&["rev-parse", "HEAD^"]).trim(), destination);
    assert_eq!(f.git(&["show", "HEAD:last.txt"]), "last\n");
}

#[test]
fn squashes_an_interior_selection_and_preserves_the_tip_tree_and_other_refs() {
    let (f, _, first, second) = fixture(false);
    let last = commit(&f, "after.txt", "after\n", "Keep this change");
    let base = f.git(&["rev-parse", &format!("{first}^")]);
    let tree = f.git(&["rev-parse", "HEAD^{tree}"]);
    f.git(&["branch", "keep", &second]);
    f.git(&["config", "rebase.updateRefs", "true"]);

    let result = execute(
        f.runtime.clone(),
        request(
            &f,
            RebaseAction::Squash {
                commits: vec![second.clone(), first],
                message: "Combined work\n\n# Reviewed together".into(),
            },
        ),
    )
    .unwrap()
    .snapshot
    .unwrap();
    assert!(result.rebase.is_none());
    assert_ne!(result.head, last);
    assert_eq!(f.git(&["rev-parse", "HEAD^^"]), base);
    assert_eq!(f.git(&["rev-parse", "HEAD^{tree}"]), tree);
    assert_eq!(f.git(&["rev-parse", "keep"]).trim(), second);
    assert_eq!(
        f.git(&["show", "-s", "--format=%B", "HEAD^"]).trim(),
        "Combined work\n\n# Reviewed together"
    );
    assert_eq!(
        f.git(&["show", "-s", "--format=%s", "HEAD"]).trim(),
        "Keep this change"
    );
}

#[test]
fn rejects_root_gaps_side_branches_merges_and_stale_squash_drafts() {
    let (f, side, first, second) = fixture(false);
    let third = commit(&f, "third.txt", "third\n", "Third change");
    let root = f
        .git(&["rev-parse", &format!("{first}^")])
        .trim()
        .to_owned();
    for commits in [
        vec![root, first.clone()],
        vec![first.clone(), third.clone()],
        vec![first.clone(), side],
        vec![first.clone(), first.clone()],
    ] {
        let draft = request(
            &f,
            RebaseAction::Squash {
                commits,
                message: "Combined".into(),
            },
        );
        assert!(execute(f.runtime.clone(), draft).is_err());
        assert_eq!(f.git(&["rev-parse", "HEAD"]).trim(), third);
    }
    let stale = request(
        &f,
        RebaseAction::Squash {
            commits: vec![first.clone(), second.clone()],
            message: "Combined".into(),
        },
    );
    f.git(&["merge", "--no-ff", "destination", "-m", "Merge side"]);
    let merge = f.git(&["rev-parse", "HEAD"]).trim().to_owned();
    assert!(execute(f.runtime.clone(), stale).is_err());
    for commits in [vec![first, second], vec![third, merge.clone()]] {
        let draft = request(
            &f,
            RebaseAction::Squash {
                commits,
                message: "Combined".into(),
            },
        );
        assert!(execute(f.runtime.clone(), draft).is_err());
        assert_eq!(f.git(&["rev-parse", "HEAD"]).trim(), merge);
    }
    assert!(f.git(&["status", "--porcelain"]).is_empty());
}

#[test]
fn refuses_untracked_files_and_net_zero_selections_before_starting_a_squash() {
    let (f, _, first, second) = fixture(false);
    f.git(&["revert", "--no-edit", &second, &first]);
    let tip = f.git(&["rev-parse", "HEAD"]).trim().to_owned();
    let previous = f.git(&["rev-parse", "HEAD^"]).trim().to_owned();
    let action = || RebaseAction::Squash {
        commits: vec![first.clone(), second.clone(), previous.clone(), tip.clone()],
        message: "Intentional net-zero change".into(),
    };
    fs::write(f.root.join("untracked.txt"), "keep me").unwrap();
    assert!(execute(f.runtime.clone(), request(&f, action())).is_err());
    assert_eq!(
        fs::read_to_string(f.root.join("untracked.txt")).unwrap(),
        "keep me"
    );
    assert_eq!(f.git(&["rev-parse", "HEAD"]).trim(), tip);
    fs::remove_file(f.root.join("untracked.txt")).unwrap();

    let error = execute(f.runtime.clone(), request(&f, action()))
        .err()
        .unwrap();
    assert!(error.contains("empty commit"));
    assert_eq!(f.git(&["rev-parse", "HEAD"]).trim(), tip);
    assert!(f.git(&["status", "--porcelain"]).is_empty());
    assert!(snapshot(f.runtime.clone(), display_path(&f.root))
        .unwrap()
        .rebase
        .is_none());
}
