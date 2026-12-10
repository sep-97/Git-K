import { invoke } from '@tauri-apps/api/core';
import { RestoreStashFiles, type ToolAction } from './RepositoryTools';
import { useEffect, useRef, useState } from 'react';

type StashEntry = { selector: string; oid: string; subject: string };
export type StashAction =
  | { action: 'create'; message: string; untracked: boolean }
  | { action: 'apply' | 'pop' | 'drop'; entry: StashEntry };

export function StashDialog({ path, creating, busy, blocked, onClose, onAction, onToolAction }: {
  path: string;
  creating: boolean;
  busy: boolean;
  blocked: boolean;
  onClose: () => void;
  onAction: (action: StashAction) => void;
  onToolAction: (action: ToolAction) => Promise<string>;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const [entries, setEntries] = useState<StashEntry[] | null>(null);
  const [entry, setEntry] = useState<StashEntry | null>(null);
  const [preview, setPreview] = useState<string | null>(null);
  const [error, setError] = useState('');
  const [message, setMessage] = useState('');
  const [untracked, setUntracked] = useState(false);
  const [confirmDrop, setConfirmDrop] = useState(false);

  useEffect(() => { dialog.current?.showModal(); }, []);

  useEffect(() => {
    if (creating) return;
    let active = true;
    void invoke<StashEntry[]>('list_stashes', { path }).then(
      result => { if (active) setEntries(result); },
      reason => { if (active) setError(String(reason)); },
    );
    return () => { active = false; };
  }, [path, creating]);

  useEffect(() => {
    if (!entry) return;
    let active = true;
    void invoke<string>('inspect_stash', { path, entry }).then(
      result => { if (active) setPreview(result); },
      reason => { if (active) setError(String(reason)); },
    );
    return () => { active = false; };
  }, [path, entry]);

  return <dialog ref={dialog} className="branch-dialog conflict-dialog" aria-labelledby="stash-title"
    onCancel={event => { event.preventDefault(); if (!busy) onClose(); }}>
    <form onSubmit={event => {
      event.preventDefault();
      if (creating && !busy && !blocked && message.trim()) onAction({ action: 'create', message, untracked });
    }}>
      <h2 id="stash-title">{creating ? 'Create stash' : 'Stashes'}</h2>
      {creating ? <>
        <label htmlFor="stash-name">Stash name</label>
        <input id="stash-name" autoFocus required value={message} disabled={busy} onChange={event => setMessage(event.target.value)} />
        <label><input type="checkbox" checked={untracked} disabled={busy}
          onChange={event => setUntracked(event.target.checked)} /> Include untracked files</label>
      </> : <>
        <label htmlFor="stash-entry">Saved stash</label>
        <select id="stash-entry" value={entry?.selector ?? ''} disabled={busy || !entries?.length}
          onChange={event => {
            setEntry(entries?.find(item => item.selector === event.target.value) ?? null);
            setPreview(null); setConfirmDrop(false); setError('');
          }}>
          <option value="">{error && !entries ? 'Stashes unavailable' : !entries ? 'Loading stashes…' : entries.length ? 'Select a stash' : 'No stashes'}</option>
          {entries?.map(item => <option key={item.selector} value={item.selector}>{item.selector} · {item.subject}</option>)}
        </select>
        {entry && <pre className="stash-preview" aria-label="Stash patch">{preview === null ? (error ? 'Preview unavailable' : 'Loading patch…') : preview || 'Empty patch'}</pre>}
        {entry && !confirmDrop && <RestoreStashFiles key={entry.oid} path={path} oid={entry.oid} disabled={blocked || busy} onRun={onToolAction}/>}
        {confirmDrop && <p className="branch-explanation">Delete {entry?.selector} from the stash list?</p>}
      </>}
      {error && <p className="branch-dialog-error" role="alert">{error}</p>}
      <div className="branch-dialog-actions">
        <button type="button" disabled={busy} onClick={onClose}>Close</button>
        {creating && <button type="submit" className="accent-button" disabled={busy || blocked || !message.trim()}>Create stash</button>}
        {!creating && entry && (confirmDrop ? <>
          <button type="button" disabled={busy} onClick={() => setConfirmDrop(false)}>Keep stash</button>
          <button type="button" className="danger-button" disabled={busy || blocked} onClick={() => onAction({ action: 'drop', entry })}>Delete stash</button>
        </> : <>
          <button type="button" disabled={busy || blocked || preview === null} onClick={() => setConfirmDrop(true)}>Delete…</button>
          <button type="button" disabled={busy || blocked || preview === null} onClick={() => onAction({ action: 'apply', entry })}>Apply and keep</button>
          <button type="button" className="accent-button" disabled={busy || blocked || preview === null} onClick={() => onAction({ action: 'pop', entry })}>Pop stash</button>
        </>)}
      </div>
    </form>
  </dialog>;
}
