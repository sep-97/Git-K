import { useEffect, useRef, useState } from 'react';

export type RebaseState = {
  branch_ref: string;
  original: string;
  onto: string;
  stopped: string;
  managed: boolean;
};

export type RebaseDraft = { path: string; head: string; branch: string } & (
  | { action: 'start'; onto: string; source: string | null; label: string }
  | { action: 'continue' | 'abort' | 'skip'; rebase: RebaseState }
);

const labels = { start: 'Start rebase', continue: 'Continue rebase', abort: 'Abort rebase', skip: 'Skip commit' };

export function RebaseDialog({ draft, commits, busy, onCancel, onApply }: {
  draft: RebaseDraft;
  commits: { sha: string; subject: string }[];
  busy: boolean;
  onCancel: () => void;
  onApply: (pivot: string | null) => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const [pivot, setPivot] = useState('');
  useEffect(() => { dialog.current?.showModal(); }, []);

  return <dialog ref={dialog} className="branch-dialog" aria-labelledby="rebase-title"
    onCancel={event => { event.preventDefault(); if (!busy) onCancel(); }}>
    <form onSubmit={event => { event.preventDefault(); onApply(pivot || null); }}>
      <h2 id="rebase-title">{labels[draft.action]}</h2>
      {draft.action === 'start' ? <>
        <p>Current branch <strong>{draft.branch}</strong><br/><code>{draft.head}</code></p>
        <p>Onto <strong>{draft.label}</strong><br/><code>{draft.onto}</code></p>
        <label htmlFor="rebase-pivot">Replay commits after</label>
        <select id="rebase-pivot" value={pivot} disabled={busy} onChange={event => setPivot(event.target.value)}>
          <option value="">Common ancestor of the branch and destination</option>
          {commits.filter(commit => commit.sha !== draft.head).map(commit =>
            <option key={commit.sha} value={commit.sha}>{commit.sha.slice(0, 7)} {commit.subject}</option>)}
        </select>
        <p className="delete-warning">Rebase rewrites branch history. Use a linear range and a clean worktree, including untracked and ignored files.</p>
      </> : <>
        <p>Branch <strong>{draft.rebase.branch_ref.replace(/^refs\/heads\//, '')}</strong></p>
        {draft.rebase.stopped && <p>Paused commit <code>{draft.rebase.stopped}</code></p>}
        {draft.action === 'abort' && <p className="delete-warning">Git will restore the pre-rebase tracked state and discard tracked edits made during the rebase.</p>}
        {draft.action === 'continue' && <p>Git will use the staged resolution and replay the remaining commits.</p>}
        {draft.action === 'skip' && <p className="delete-warning">Git will drop the paused commit and replay the remaining commits.</p>}
      </>}
      <div className="branch-dialog-actions">
        <button type="button" autoFocus disabled={busy} onClick={onCancel}>Cancel</button>
        <button type="submit" className={draft.action === 'abort' || draft.action === 'skip' ? 'danger-button' : 'accent-button'} disabled={busy}>
          {busy ? 'Working…' : labels[draft.action]}
        </button>
      </div>
    </form>
  </dialog>;
}
