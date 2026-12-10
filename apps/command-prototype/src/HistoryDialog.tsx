import { invoke } from '@tauri-apps/api/core';
import { useEffect, useRef, useState } from 'react';

export type HistoryTarget = { path: string; head: string; branch: string; commit: string };
export type ResetMode = 'soft' | 'mixed' | 'hard';
export type HistoryAction = { action: 'reset'; mode: ResetMode } | { action: 'revert' } | { action: 'restore'; files: string[] };
export type HistoryDraft = { action: HistoryAction['action']; target: HistoryTarget; subject: string };

const labels = { reset: 'Reset current branch', revert: 'Revert commit', restore: 'Restore historical files' };
const resetDetail: Record<ResetMode, string> = {
  soft: 'Move the branch and keep the index and working files as they are.',
  mixed: 'Move the branch and replace the index with the selected commit. Working files stay in place.',
  hard: 'Move the branch and update tracked files and the index to match the selected commit.',
};

export function HistoryDialog({ draft, busy, stale, trackedChanges, onCancel, onApply }: {
  draft: HistoryDraft;
  busy: boolean;
  stale: boolean;
  trackedChanges: boolean;
  onCancel: () => void;
  onApply: (action: HistoryAction) => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const [mode, setMode] = useState<ResetMode>('soft');
  const [files, setFiles] = useState<string[] | null>(null);
  const [selected, setSelected] = useState<string[]>([]);
  const [error, setError] = useState('');
  const { action, target, subject } = draft;
  const blockedHardReset = action === 'reset' && mode === 'hard' && trackedChanges;
  const disabled = busy || stale || blockedHardReset || (action === 'restore' && !selected.length);

  useEffect(() => {
    dialog.current?.showModal();
  }, []);

  useEffect(() => {
    if (action !== 'restore') return;
    let active = true;
    void invoke<string[]>('historical_files', { target }).then(result => {
      if (active) setFiles(result);
    }, reason => {
      if (active) setError(String(reason));
    });
    return () => { active = false; };
  }, [action, target]);

  function submit() {
    if (disabled) return;
    switch (action) {
      case 'reset': onApply({ action, mode }); break;
      case 'revert': onApply({ action }); break;
      case 'restore': onApply({ action, files: selected }); break;
    }
  }

  return <dialog ref={dialog} className="branch-dialog" aria-labelledby="history-dialog-title"
    onCancel={event => { event.preventDefault(); if (!busy) onCancel(); }}>
    <form onSubmit={event => { event.preventDefault(); submit(); }}>
      <h2 id="history-dialog-title">{labels[action]}</h2>
      <p>{subject}<br/><code>{target.commit}</code></p>
      {action === 'reset' && <>
        <p>Move <strong>{target.branch}</strong> from <code>{target.head.slice(0, 7)}</code>.</p>
        <label htmlFor="reset-mode">Reset mode</label>
        <select id="reset-mode" value={mode} disabled={busy || stale} onChange={event => setMode(event.target.value as ResetMode)}>
          <option value="soft">Soft</option><option value="mixed">Mixed</option><option value="hard">Hard</option>
        </select>
        <p>{resetDetail[mode]}</p>
        <p className="delete-warning">This moves the branch tip. Git records the previous tip in <code>ORIG_HEAD</code>.</p>
        {blockedHardReset && <p role="alert">Preserve staged and unstaged changes before a hard reset.</p>}
      </>}
      {action === 'revert' && <p>Git will apply the inverse of this commit and create a new commit on <strong>{target.branch}</strong>. Conflicts can leave a revert in progress.</p>}
      {action === 'restore' && <>
        <p>Replace the selected working files with their versions from this commit and stage the result.</p>
        {files?.length ? <div className="historical-files" role="group" aria-label="Historical files">
          {files.map(file => <label key={file}><input type="checkbox" checked={selected.includes(file)} disabled={busy || stale}
            onChange={event => setSelected(event.target.checked ? [...selected, file] : selected.filter(item => item !== file))}/>{file}</label>)}
        </div> : files ? <p>No restorable files differ from HEAD in this commit.</p> : error ? <p role="alert">{error}</p> : <p role="status">Reading historical files…</p>}
      </>}
      {stale && <p role="alert">The repository or branch changed. Open the dialog again from current history.</p>}
      <div className="branch-dialog-actions">
        <button type="button" autoFocus disabled={busy} onClick={onCancel}>Cancel</button>
        <button type="submit" className={action === 'reset' && mode === 'hard' ? 'danger-button' : 'accent-button'} disabled={disabled}>
          {busy ? 'Working…' : action === 'reset' ? 'Reset branch' : action === 'revert' ? 'Create revert commit' : 'Restore and stage'}
        </button>
      </div>
    </form>
  </dialog>;
}
