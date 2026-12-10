import { invoke } from '@tauri-apps/api/core';
import { useEffect, useRef, useState } from 'react';

export type SquashDraft = {
  action: 'squash';
  path: string;
  head: string;
  branch: string;
  commits: string[];
};

type SquashPreview = {
  commits: { oid: string; subject: string; message: string }[];
  later_commits: number;
};

export function SquashDialog({ draft, busy, stale, onCancel, onApply }: {
  draft: SquashDraft;
  busy: boolean;
  stale: boolean;
  onCancel: () => void;
  onApply: (message: string) => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const [preview, setPreview] = useState<SquashPreview | null>(null);
  const [error, setError] = useState('');
  const [message, setMessage] = useState('');
  const tooLong = new TextEncoder().encode(message.trim()).length > 8192;
  const disabled = busy || stale || !preview || !message.trim() || tooLong || message.includes('\0');

  useEffect(() => {
    dialog.current?.showModal();
    let active = true;
    void invoke<SquashPreview>('preview_squash', { request: draft }).then(result => {
      if (!active) return;
      setPreview(result);
      setMessage(result.commits.map(commit => commit.message).join('\n\n'));
    }, reason => {
      if (active) setError(String(reason));
    });
    return () => { active = false; };
  }, [draft]);

  return <dialog ref={dialog} className="branch-dialog" aria-labelledby="squash-title"
    onCancel={event => { event.preventDefault(); if (!busy) onCancel(); }}>
    <form onSubmit={event => { event.preventDefault(); if (!disabled) onApply(message); }}>
      <h2 id="squash-title">Squash selected commits</h2>
      <p>Current branch <strong>{draft.branch}</strong><br/><code>{draft.head}</code></p>
      {preview ? <>
        <ol className="rebase-plan" aria-label="Commits to squash">
          {preview.commits.map(commit => <li key={commit.oid}><code>{commit.oid.slice(0, 7)}</code> {commit.subject}</li>)}
        </ol>
        <label htmlFor="squash-message">Squashed commit message</label>
        <textarea id="squash-message" rows={6} disabled={busy || stale} value={message}
          onChange={event => setMessage(event.target.value)}/>
        {tooLong && <p role="alert">Keep the message within 8 KiB.</p>}
        <p className="delete-warning">This rewrites {draft.branch}.
          {preview.later_commits > 0 && ` Git will replay ${preview.later_commits} later commit${preview.later_commits === 1 ? '' : 's'}.`}
          {' '}Coordinate with anyone using the branch if you have already shared it.</p>
      </> : error ? <p role="alert">{error}</p> : <p role="status">Checking the selection…</p>}
      {stale && <p role="alert">The repository or branch changed. Cancel and review the current history.</p>}
      <div className="branch-dialog-actions">
        <button type="button" autoFocus disabled={busy} onClick={onCancel}>Cancel</button>
        <button type="submit" className="accent-button" disabled={disabled}>{busy ? 'Working…' : 'Squash commits'}</button>
      </div>
    </form>
  </dialog>;
}
