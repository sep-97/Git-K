import { invoke } from '@tauri-apps/api/core';
import { useEffect, useRef, useState } from 'react';

export type RebaseState = {
  branch_ref: string;
  original: string;
  onto: string;
  stopped: string;
  managed: boolean;
  interactive: boolean;
  cherry_pick?: boolean;
};

export type RebaseDraft = { path: string; head: string; branch: string } & (
  | { action: 'start'; onto: string; source: string | null; label: string }
  | { action: 'cherry-pick'; commits: string[]; source: string | null }
  | { action: 'continue' | 'abort' | 'skip'; rebase: RebaseState }
);

type PlanKind = 'pick' | 'reword' | 'squash' | 'drop';
type PlanRow = { oid: string; parent: string | null; subject: string; message: string; kind: PlanKind };
export type RebasePlanEdit = { oid: string; action: { kind: PlanKind; message?: string } };

const planActions: { kind: PlanKind; label: string; key: string }[] = [
  { kind: 'pick', label: 'Pick', key: 'p' },
  { kind: 'reword', label: 'Reword', key: 'r' },
  { kind: 'squash', label: 'Squash', key: 's' },
  { kind: 'drop', label: 'Drop', key: 'd' },
];

const labels = { start: 'Start rebase', continue: 'Continue rebase', abort: 'Abort rebase', skip: 'Skip commit' };

export function RebaseDialog({ draft, commits, busy, onCancel, onApply }: {
  draft: RebaseDraft;
  commits: { sha: string; subject: string }[];
  busy: boolean;
  onCancel: () => void;
  onApply: (pivot: string | null, plan: RebasePlanEdit[] | null) => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const [pivot, setPivot] = useState('');
  const [rows, setRows] = useState<PlanRow[] | null>(null);
  const [loading, setLoading] = useState(false);
  const [planError, setPlanError] = useState('');
  const [dragged, setDragged] = useState<string | null>(null);
  const picking = draft.action === 'cherry-pick';
  const pickStep = 'rebase' in draft && draft.rebase.cherry_pick;
  const label = picking ? 'Cherry-pick commits' : pickStep
    ? draft.action === 'abort' ? 'Abort cherry-pick' : 'Continue cherry-pick'
    : labels[draft.action];
  const pending = busy || loading;
  const replacementBytes = rows?.reduce((bytes, row) =>
    bytes + (row.kind === 'reword' ? new TextEncoder().encode(row.message.trim()).length : 0), 0) ?? 0;
  const messageLimit = replacementBytes > 8192;
  function canSquash(plan: PlanRow[], index: number) {
    const previous = plan.slice(0, index).reverse().find(row => row.kind !== 'drop');
    return !!previous && (!picking || plan[index].parent === previous.oid);
  }
  const invalid = rows?.some((row, index) =>
    (row.kind === 'reword' && !row.message.trim()) ||
    (row.kind === 'squash' && !canSquash(rows, index)));
  const submitDisabled = pending || invalid || messageLimit || (picking && !rows);
  useEffect(() => {
    dialog.current?.showModal();
    if (picking) void loadPlan();
  }, []);
  useEffect(() => {
    if (rows) dialog.current?.querySelector<HTMLSelectElement>('[data-plan-action]')?.focus();
  }, [rows !== null]);

  async function loadPlan() {
    if (pending || (draft.action !== 'start' && draft.action !== 'cherry-pick')) return;
    setLoading(true);
    setPlanError('');
    try {
      const commits = draft.action === 'cherry-pick'
        ? await invoke<Omit<PlanRow, 'kind'>[]>('preview_cherry_pick', { request: draft })
        : await invoke<Omit<PlanRow, 'kind'>[]>('preview_rebase_plan', { request: { ...draft, pivot: pivot || null } });
      setRows(commits.map(commit => ({ ...commit, kind: 'pick' })));
    } catch (error) {
      if (picking) setRows(null);
      setPlanError(String(error));
    } finally { setLoading(false); }
  }

  function editRow(oid: string, change: Partial<Pick<PlanRow, 'kind' | 'message'>>) {
    setRows(current => current?.map(row => row.oid === oid ? { ...row, ...change } : row) ?? null);
  }

  function moveRow(oid: string, target: number) {
    setRows(current => {
      if (!current) return current;
      const from = current.findIndex(row => row.oid === oid);
      if (from < 0 || target < 0 || target >= current.length || from === target) return current;
      const ordered = [...current];
      ordered.splice(from, 1);
      ordered.splice(target, 0, current[from]);
      return ordered;
    });
  }

  return <dialog ref={dialog} className="branch-dialog" aria-labelledby="rebase-title"
    onCancel={event => { event.preventDefault(); if (!pending) onCancel(); }}>
    <form onSubmit={event => { event.preventDefault(); if (submitDisabled) return;
      onApply(pivot || null, rows?.map(row => ({
        oid: row.oid,
        action: row.kind === 'reword' ? { kind: row.kind, message: row.message } : { kind: row.kind },
      })) ?? null); }}>
      <h2 id="rebase-title">{label}</h2>
      {draft.action === 'start' || draft.action === 'cherry-pick' ? <>
        <p>Current branch <strong>{draft.branch}</strong><br/><code>{draft.head}</code></p>
        {draft.action === 'start' ? <>
          <p>Onto <strong>{draft.label}</strong><br/><code>{draft.onto}</code></p>
          <label htmlFor="rebase-pivot">Replay commits after</label>
          <select id="rebase-pivot" value={pivot} disabled={pending || !!rows} onChange={event => { setPivot(event.target.value); setPlanError(''); }}>
            <option value="">Common ancestor of the branch and destination</option>
            {commits.filter(commit => commit.sha !== draft.head).map(commit =>
              <option key={commit.sha} value={commit.sha}>{commit.sha.slice(0, 7)} {commit.subject}</option>)}
          </select>
        </> : draft.source && <p>Source branch <strong>{draft.source}</strong></p>}
        {rows ? <>
          <div className="rebase-plan" aria-label={picking ? 'Cherry-pick plan' : 'Interactive rebase plan'}>
            {rows.map((row, index) => {
              const cannotSquash = !canSquash(rows, index);
              return <div key={row.oid} className="rebase-plan-row"
                onDragOver={event => { if (dragged && !pending) event.preventDefault(); }}
                onDrop={event => {
                  if (!dragged || pending) return;
                  event.preventDefault();
                  moveRow(dragged, index);
                  setDragged(null);
                }}>
                <label htmlFor={`plan-${row.oid}`}><code>{row.oid.slice(0, 7)}</code> {row.subject}</label>
                <select id={`plan-${row.oid}`} data-plan-action value={row.kind} disabled={pending}
                  onChange={event => editRow(row.oid, { kind: event.target.value as PlanKind })}
                  onKeyDown={event => {
                    if (event.altKey || event.ctrlKey || event.metaKey) return;
                    const action = planActions.find(item => item.key === event.key.toLowerCase());
                    if (action) {
                      event.preventDefault();
                      if (action.kind !== 'squash' || !cannotSquash) editRow(row.oid, { kind: action.kind });
                    }
                  }}>
                  {planActions.map(action => <option key={action.kind} value={action.kind}
                    disabled={action.kind === 'squash' && cannotSquash}>{action.label}</option>)}
                </select>
                {picking && rows.length > 1 && <div className="plan-order-controls">
                  <span draggable={!pending} className="plan-drag-handle" title="Drag to reorder" aria-hidden="true"
                    onDragStart={event => {
                      event.dataTransfer.effectAllowed = 'move';
                      event.dataTransfer.setData('text/plain', row.oid);
                      setDragged(row.oid);
                    }} onDragEnd={() => setDragged(null)}>⠿</span>
                  <button type="button" disabled={pending || index === 0} aria-label={`Move ${row.subject} up`}
                    onClick={() => moveRow(row.oid, index - 1)}>↑</button>
                  <button type="button" disabled={pending || index === rows.length - 1} aria-label={`Move ${row.subject} down`}
                    onClick={() => moveRow(row.oid, index + 1)}>↓</button>
                </div>}
                {row.kind === 'reword' && <label>Replacement commit message
                  <textarea rows={3} value={row.message} disabled={pending}
                    onChange={event => editRow(row.oid, { message: event.target.value })}/>
                </label>}
              </div>;
            })}
          </div>
          <p>With a commit action focused, use P to pick, R to reword, S to squash, or D to drop.</p>
          {messageLimit && <p role="alert">Keep replacement messages under 8 KiB in total.</p>}
          {invalid && <p role="alert">{picking
            ? 'Enter a message for each reword. Squash requires the preceding kept commit to be its original parent.'
            : 'Enter a message for each reword and keep a preceding commit for each squash.'}</p>}
          <button type="button" disabled={pending} onClick={() => void loadPlan()}>Reset plan</button>
          {!picking && <button type="button" disabled={pending} onClick={() => { setRows(null); setPlanError(''); }}>Change range</button>}
        </> : <button type="button" disabled={pending} onClick={() => void loadPlan()}>
          {loading ? 'Loading plan…' : picking ? 'Reload selection' : 'Edit interactive plan…'}
        </button>}
        {planError && <p role="alert">{planError}</p>}
        <p className="delete-warning">{picking
          ? 'Cherry-pick adds commits to the current branch. Start with a clean worktree, including untracked and ignored files.'
          : 'Rebase rewrites branch history. Use a linear range and a clean worktree, including untracked and ignored files.'}</p>
      </> : <>
        <p>Branch <strong>{draft.rebase.branch_ref.replace(/^refs\/heads\//, '')}</strong></p>
        {draft.rebase.stopped && <p>Paused commit <code>{draft.rebase.stopped}</code></p>}
        {draft.action === 'abort' && <p className="delete-warning">Git will restore the tracked state from before the operation and discard tracked edits made during it.</p>}
        {draft.action === 'continue' && <p>Git will use the staged resolution and replay the remaining commits.</p>}
        {draft.action === 'skip' && <p className="delete-warning">Git will drop the paused commit and replay the remaining commits.</p>}
      </>}
      <div className="branch-dialog-actions">
        <button type="button" autoFocus disabled={pending} onClick={onCancel}>Cancel</button>
        <button type="submit" className={draft.action === 'abort' || draft.action === 'skip' ? 'danger-button' : 'accent-button'} disabled={submitDisabled}>
          {busy ? 'Working…' : picking ? 'Apply cherry-pick plan' : rows ? 'Run interactive rebase' : label}
        </button>
      </div>
    </form>
  </dialog>;
}
