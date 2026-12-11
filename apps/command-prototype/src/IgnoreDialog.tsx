import { useEffect, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';

export type IgnoreTarget = { path: string; head: string; branch: string; file: string };
type Scope = 'file' | 'extension' | 'directory';
type Review = {
  revision: string;
  rules: { scope: Scope; pattern: string }[];
  tracked: boolean;
  can_stop_tracking: boolean;
};

const labels: Record<Scope, string> = { file: 'This file', extension: 'Files with this extension', directory: 'This parent directory' };

export function IgnoreDialog<Result>({ target, onClose, onDone }: {
  target: IgnoreTarget | null;
  onClose: () => void;
  onDone: (result: Result) => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const [review, setReview] = useState<Review | null>(null);
  const [scope, setScope] = useState<Scope>('file');
  const [stop, setStop] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');

  useEffect(() => {
    if (!target) { dialog.current?.close(); return; }
    let alive = true;
    setReview(null); setScope('file'); setStop(false); setError(''); setBusy(true);
    dialog.current?.showModal();
    invoke<Review>('preview_ignore', { target })
      .then(value => { if (alive) setReview(value); })
      .catch(error => { if (alive) setError(String(error)); })
      .finally(() => { if (alive) setBusy(false); });
    return () => { alive = false; };
  }, [target]);

  async function submit() {
    if (!target || !review || busy) return;
    setError(''); setBusy(true);
    try {
      const result = await invoke<Result>('apply_ignore', { target, scope, stopTracking: stop, revision: review.revision });
      onDone(result);
      onClose();
    } catch (error) { setError(String(error)); }
    finally { setBusy(false); }
  }

  return <dialog ref={dialog} className="branch-dialog" aria-labelledby="ignore-title"
    onCancel={event => { event.preventDefault(); if (!busy) onClose(); }}>
    {target && <form onSubmit={event => { event.preventDefault(); void submit(); }}>
      <h2 id="ignore-title">Ignore a file</h2>
      <p><code>{target.file}</code></p>
      {review && <>
        <label htmlFor="ignore-scope">Ignore scope</label>
        <select id="ignore-scope" disabled={busy} value={scope} onChange={event => setScope(event.target.value as Scope)}>
          {review.rules.map(rule => <option value={rule.scope} key={rule.scope}>{labels[rule.scope]}</option>)}
        </select>
        <p>Rule in the repository’s <code>.gitignore</code><br/><code>{review.rules.find(rule => rule.scope === scope)?.pattern}</code></p>
        {review.tracked && <>
          <label className="checkout-option"><input type="checkbox" checked={stop} disabled={busy || !review.can_stop_tracking}
            onChange={event => setStop(event.target.checked)}/>Stop tracking this file and keep its working copy</label>
          {stop ? <p>Git stages removal of this file from the repository. Stage <code>.gitignore</code> separately to commit the rule.</p>
            : <p>The selected file stays tracked.</p>}
        </>}
      </>}
      {busy && <p role="status">Working…</p>}
      {error && <p role="alert" className="branch-dialog-error">{error}</p>}
      <div className="branch-dialog-actions">
        <button type="button" autoFocus disabled={busy} onClick={onClose}>Cancel</button>
        <button type="submit" className={stop ? 'danger-button' : 'accent-button'} disabled={busy || !review}>
          {stop ? 'Ignore and stop tracking' : 'Add ignore rule'}
        </button>
      </div>
    </form>}
  </dialog>;
}
