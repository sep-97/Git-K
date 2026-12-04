# 18: Edit an interactive rebase plan

Status: blocked
Label: ready-for-agent
Assignee: unassigned
Approved: 2026-10-30 — breakdown and dependency structure; open contracts remain gated.

Kind: vertical-slice

**Phase:** C — History editing and conflicts

**What to build:** Pick, reword, squash or drop supported commits through the application, reset the plan and complete the operation without an external editor.

Blocked by: [17: Rebase a branch or selected range](017-rebase-a-branch-or-selected-range.md); [8: Use commit templates and co-authors](008-use-commit-templates-and-co-authors.md)

Decision gates: [G5: Execution and repository coordination contract](../../gitkraken-parity/issues/05-execution-contract.md); [G8: Git distribution and native platform support](../../gitkraken-parity/issues/08-native-support.md)

Verification gates: [G7: Matching reference build and feature access](../../gitkraken-parity/issues/07-reference-access.md); [G4: Complete parity acceptance](../../gitkraken-parity/issues/04-parity-acceptance.md). These gate final parity verification; unresolved behavior also holds implementation where it cannot be specified honestly.

Spec: [Full-parity implementation specification](../spec.md). Confirmed requirements and unresolved decision gates take precedence over proposed details.

## Acceptance criteria

- [ ] Verify ancestry/merge/initial-commit exclusions and continuation after conflicts.
- [ ] **CORE-102:** Interactive rebase from branch or parent commit
- [ ] **CORE-103:** Reject incompatible ancestry/source merges/initial-commit cases
- [ ] **CORE-104:** Interactive rebase pick action
- [ ] **CORE-105:** Interactive rebase reword dialog
- [ ] **CORE-106:** Interactive rebase squash into parent
- [ ] **CORE-107:** Interactive rebase drop action
- [ ] **CORE-108:** P/S/R/D action shortcuts and Reset
- [ ] **CORE-109:** App-started interactive rebase completion stays in app
- [ ] Exercise a successful workflow and a material failure or unavailable state through the approved public workflow seam; compare against independently known results.
- [ ] Show real Git execution or provider activity once, with correct origin, repository/account context, result and redacted secrets; collapse the panel while the action runs and retain recording.
- [ ] Match the observed reference entry points, focus/keyboard behavior, disabled/loading/error states and preference scope for this workflow. Record unresolved reference evidence separately from implementation progress.
- [ ] Register the action in the applicable menus/palette/settings, update the coverage evidence and run the checks relevant to the changed behavior.

## Test and review approach

Use the user-approved complete-workflow seam. Drive one failing behavior check, implement its narrow path, then repeat. Use real disposable Git repositories for Git state, deterministic provider adapters for failure cases, and live account checks when required. Test public outcomes rather than private implementation structure. Run appropriate type/build/workflow checks, then separate Standards and Spec reviews before committing. An unchecked acceptance criterion does not mean a test has run.

## Coverage and sizing

Primary requirement IDs: CORE-102, CORE-103, CORE-104, CORE-105, CORE-106, CORE-107, CORE-108, CORE-109.

Approved size target: one fresh implementation context. If reference observation or integration complexity reveals a larger task, split it into independently demoable child slices, preserve the listed coverage and update blocking edges before starting.

A source checkpoint can contain multiple subcases. The primary owner keeps complete coverage accounting, but an initial delivery must not be used to mark future platform/provider subcases verified. Dependent workflow tickets supply those subcases; the final acceptance gate checks every record independently.

## Evidence inputs

[Core audit](../../../docs/research/core-parity.md), [connected audit](../../../docs/research/connected-parity.md), [runtime investigation](../../../docs/research/runtime-architecture.md), [coverage](../coverage.md), and [specification](../spec.md).

## Publication

Published from the user-approved breakdown on October 30, 2026. The reviewed planning snapshot is commit 54a029b8beaad7203adcca2c44631c96b1c6b798. This file now owns the work state and acceptance criteria.


## Prototype evidence — December 4, 2026

The [command prototype](../../../apps/command-prototype/README.md#interactive-rebase) supports reviewing a linear plan from a branch or graph commit, keyboard actions, reset, and in-app conflict continuation. Real-Git tests cover the resulting history and worktree, stale plans, invalid squash placement, and resuming a conflicted reword. The Chromium IPC fixture covers plan editing, submission, and load errors. Native desktop and reference validation remain pending.
