import { useEffect, useMemo, useRef, useState } from 'react';
import { createRoot } from 'react-dom/client';
import { invoke } from '@tauri-apps/api/core';
import { open } from '@tauri-apps/plugin-dialog';
import './style.css';
import { CommitSearch, useGraphVisibility } from './GraphTools';
import { PreferencesDialog, readPreferences, type Preferences } from './Preferences';
import { RepositoryTools, type Tool, type ToolAction } from './RepositoryTools';
import { RebaseDialog, type RebaseDraft, type RebasePlanEdit, type RebaseState } from './RebaseDialog';
import { SquashDialog, type SquashDraft } from './SquashDialog';
import { StashDialog, type StashAction } from './StashDialog';
import { IgnoreDialog, type IgnoreTarget } from './IgnoreDialog';
import { HistoryDialog, type HistoryAction, type HistoryDraft } from './HistoryDialog';
import { ConflictEditor, type ConflictView, type MergeIdentity, type MergeReview, type Resolution } from './ConflictEditor';

type Commit = { sha: string; parents: string[]; subject: string; author: string; age: string; refs: string };
type FileChange = { path: string; state: string; previous: string | null };
type Side = 'staged' | 'unstaged';
type LocalRef = { name: string; oid: string; kind: string };
type Snapshot = { path: string; branch: string; head: string; merge_head: string; revert_head: string; rebase: RebaseState | null; files: FileChange[]; commits: Commit[]; branches: LocalRef[]; tags: LocalRef[] };
type RefAction = 'rename-branch' | 'delete-branch' | 'create-tag' | 'delete-tag' | 'checkout-commit';
type RefDraft = { action: RefAction; name: string; original: string; oid: string; label: string; annotated: boolean; message: string; head: string; branch: string };
type CommitOutcome = { output: string; snapshot: Snapshot | null; refresh_error: string | null };
type IgnoreOutcome = { result: CommitOutcome; warning: string | null };
type MergeMode = 'normal' | 'merge-commit' | 'squash';
type MergeDraft = { path: string; head: string; branch: string; target: string; source: string | null; label: string; mode: MergeMode; message: string; abort: boolean };
type Event = { seq: number; operation: number; timestamp: number; kind: string; text: string };
type Operation = { id: number; command: string; cwd: string; output: string; status: string; end: string; timestamp: number };

function Icon({ name, size = 18 }: { name: string; size?: number }) {
  const paths: Record<string, React.ReactNode> = {
    branch: <><circle cx="6" cy="5" r="2"/><circle cx="6" cy="19" r="2"/><circle cx="18" cy="7" r="2"/><path d="M6 7v10m12-8c0 5-12 3-12 8"/></>,
    folder: <path d="M3 7V5h6l2 2h10v12H3V7z"/>,
    refresh: <><path d="M20 7v5h-5M4 17v-5h5"/><path d="M6 7a7 7 0 0 1 12-1l2 3M4 15l2 3a7 7 0 0 0 12-1"/></>,
    terminal: <><path d="m5 6 5 5-5 5m8 1h6"/></>,
    file: <><path d="M6 3h8l4 4v14H6zM14 3v5h4M9 12h6m-6 4h6"/></>,
    history: <><circle cx="12" cy="12" r="8"/><path d="M12 7v5l3 2"/></>,
    arrow: <path d="m8 5 7 7-7 7"/>,
    check: <path d="m5 12 4 4 10-10"/>,
    close: <path d="m6 6 12 12M18 6 6 18"/>,
    play: <path d="m8 5 11 7-11 7z"/>,
    stop: <rect x="6" y="6" width="12" height="12" rx="2"/>,
  };
  return <svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">{paths[name] || paths.file}</svg>;
}
function Graph({ commits, selected, onSelect, picked, canPick, onPick }: {
  commits: Commit[];
  selected: string;
  onSelect: (commit: Commit) => void;
  picked: string[];
  canPick: boolean;
  onPick: (sha: string) => void;
}) {
  const positions = new Map(commits.map((commit, i) => [commit.sha, i]));
  const lanes: string[] = [];
  const layout = commits.map(commit => {
    let lane = lanes.indexOf(commit.sha);
    if (lane < 0) { lane = lanes.findIndex(x => !x); if (lane < 0) lane = lanes.length; lanes[lane] = commit.sha; }
    lanes[lane] = commit.parents[0] || '';
    if (commit.parents[1] && !lanes.includes(commit.parents[1])) { const free = lanes.findIndex((x, i) => !x && i !== lane); lanes[free < 0 ? lanes.length : free] = commit.parents[1]; }
    return lane;
  });
  const colors = ['#aa96ff', '#69cbb9', '#e7b46e', '#75aaf5'];
  return <div className="graph-list">
    <svg className="graph-lines" width="90" height={commits.length * 65}>
      {commits.flatMap((commit, i) => commit.parents.map(parent => {
        const j = positions.get(parent);
        if (j === undefined) return null;
        const x1 = 21 + layout[i] * 19, x2 = 21 + layout[j] * 19, y1 = i * 65 + 32, y2 = j * 65 + 32;
        return <path key={commit.sha + parent} d={`M${x1},${y1} C${x1},${y1 + 28} ${x2},${y2 - 28} ${x2},${y2}`} stroke={colors[layout[i] % 4]} fill="none" strokeWidth="2" opacity=".55"/>;
      }))}
      {commits.map((commit, i) => <circle key={commit.sha} cx={21 + layout[i] * 19} cy={i * 65 + 32} r={commit.parents.length > 1 ? 6 : 4.5} fill="#141923" stroke={colors[layout[i] % 4]} strokeWidth="2.5"/>)}
    </svg>
    {commits.map(commit => <div className="commit-row-wrap" key={commit.sha}>
      <button className={`commit-row ${selected === commit.sha ? 'selected' : ''}`} onClick={() => onSelect(commit)}>
        <div className="commit-content"><div className="commit-title">{commit.subject}</div><div className="commit-meta"><span className="avatar">{commit.author.slice(0, 1)}</span>{commit.author}<span>·</span>{commit.age}{commit.refs && <span className="ref-label">{commit.refs}</span>}</div></div>
        <code className="sha">{commit.sha.slice(0, 7)}</code>
      </button>
      <input type="checkbox" className="commit-pick" aria-label={`Select ${commit.subject} (${commit.sha.slice(0, 7)})`}
        title="Select commit" checked={picked.includes(commit.sha)} disabled={!canPick || commit.parents.length > 1}
        onChange={() => onPick(commit.sha)}/>
    </div>)}
    {!commits.length && <div className="empty small">No commits yet. This repository has an unborn branch.</div>}
  </div>;
}
function Diff({ text }: { text: string }) {
  const lines = text.split('\n');
  return <div className="diff-code">{lines.slice(0, 600).map((line, index) => <div className={`code-line ${line.startsWith('+') && !line.startsWith('+++') ? 'addition' : line.startsWith('-') && !line.startsWith('---') ? 'deletion' : line.startsWith('@@') ? 'hunk' : ''}`} key={index}><span className="line-number">{index + 1}</span><span>{line || ' '}</span></div>)}{lines.length > 600 && <div className="preview-limit">Preview shows the first 600 lines. Captured command output remains in this session's action history.</div>}</div>;
}
function isConflict(file: FileChange) { return ['DD', 'AU', 'UD', 'UA', 'DU', 'AA', 'UU'].includes(file.state); }
function Changes({ files, selected, busy, onSelect, onChange, onConflict }: { files: FileChange[]; onConflict?: (file: string) => void; selected: string; busy: boolean; onSelect: (file: FileChange, side: Side) => void; onChange: (file: FileChange | null, stage: boolean) => void }) {
  const conflicts = files.filter(isConflict);
  const staged = files.filter(file => !isConflict(file) && file.state !== '??' && file.state[0] !== ' ');
  const unstaged = files.filter(file => !isConflict(file) && (file.state === '??' || file.state[1] !== ' '));
  const group = (side: Side, entries: FileChange[]) => <section className="change-group" aria-label={`${side === 'staged' ? 'Staged' : 'Unstaged'} files`}>
    <div className="change-group-heading"><h2>{side === 'staged' ? 'Staged' : 'Unstaged'} <span>{entries.length}</span></h2><button disabled={busy || !entries.length || !!conflicts.length} onClick={() => onChange(null, side === 'unstaged')}>{side === 'staged' ? 'Unstage all' : 'Stage all'}</button></div>
    {!entries.length && <p className="group-empty">{side === 'staged' ? 'No staged changes.' : 'No unstaged changes.'}</p>}
    {entries.map(file => <div className={`file-row ${selected === `${side}:${file.path}` ? 'selected' : ''}`} key={file.path}>
      <button className="file-select" onClick={() => onSelect(file, side)} disabled={busy} aria-label={`Inspect ${side} ${file.path}`}><Icon name="file" size={17}/><span><strong>{file.path}</strong>{file.previous && <small>from {file.previous}</small>}</span><code className={`file-state ${file.state === '??' ? 'untracked' : ''}`}>{file.state === '??' ? 'U' : file.state[side === 'staged' ? 0 : 1]}</code></button>
      <button className="file-action" disabled={busy || !!conflicts.length} onClick={() => onChange(file, side === 'unstaged')} aria-label={`${side === 'staged' ? 'Unstage' : 'Stage'} ${file.path}`}>{side === 'staged' ? 'Unstage' : 'Stage'}</button>
    </div>)}
  </section>;
  return <div className="changes-list"><div className="changes-summary">Staging updates Git's index. Your working files stay in place.</div>{!!conflicts.length && <div className="conflict-notice">{conflicts.length} unresolved conflict(s). {onConflict ? 'Select a file to resolve it.' : 'Use Git to resolve this operation, then refresh.'}{conflicts.map(file => <button key={file.path} disabled={busy} onClick={() => onConflict ? onConflict(file.path) : onSelect(file, 'unstaged')}>{file.path}</button>)}</div>}{group('unstaged', unstaged)}{group('staged', staged)}</div>;
}
function App() {
  const [stashDialog, setStashDialog] = useState<'create' | 'manage' | null>(null);
  const [repo, setRepo] = useState<Snapshot | null>(null);
  const [ignoreTarget, setIgnoreTarget] = useState<IgnoreTarget | null>(null);
  const [path, setPath] = useState('');
  const [events, setEvents] = useState<Event[]>([]);
  const [preferences, setPreferences] = useState(readPreferences);
  const [panel, setPanel] = useState(preferences.startExpanded);
  const [systemLight, setSystemLight] = useState(() => matchMedia('(prefers-color-scheme: light)').matches);
  useEffect(() => {
    const light = matchMedia('(prefers-color-scheme: light)');
    const update = () => setSystemLight(light.matches);
    light.addEventListener('change', update);
    update();
    return () => light.removeEventListener('change', update);
  }, []);
  const [showPreferences, setShowPreferences] = useState(false);
  const [showSearch, setShowSearch] = useState(false);
  const [tool, setTool] = useState<Tool | null>(null);
  const [activityScope, setActivityScope] = useState('all');
  const [activityStatus, setActivityStatus] = useState('all');
  const [activityText, setActivityText] = useState('');
  const graph = useGraphVisibility(repo?.path ?? '', repo?.branches ?? []);
  function updatePreferences(value: Preferences) {
    setPreferences(value);
    try { localStorage.setItem('git-k.preferences', JSON.stringify(value)); }
    catch { /* Changes still apply for the current session. */ }
  }
  const [busy, setBusy] = useState('');
  const [error, setError] = useState('');
  const [notice, setNotice] = useState('');
  const [selected, setSelected] = useState('');
  const [picked, setPicked] = useState<string[]>([]);
  const [title, setTitle] = useState('Inspect a change');
  const [detail, setDetail] = useState('Select a commit or changed file to inspect real Git output.');
  const [scope, setScope] = useState('Real output from the selected repository');
  const [watching, setWatching] = useState(false);
  const [expanded, setExpanded] = useState<number | null>(null);
  const [tab, setTab] = useState<'history' | 'changes'>('history');
  const [summary, setSummary] = useState('');
  const [description, setDescription] = useState('');
  const [amend, setAmend] = useState<{ head: string; branch: string; summary: string; description: string } | null>(null);
  const summaryInput = useRef<HTMLInputElement>(null);
  const [branchDraft, setBranchDraft] = useState<{ name: string; start: string; label: string; checkout: boolean; head: string; branch: string } | null>(null);
  const [branchError, setBranchError] = useState('');
  const branchDialog = useRef<HTMLDialogElement>(null);
  const branchInput = useRef<HTMLInputElement>(null);
  const [refDraft, setRefDraft] = useState<RefDraft | null>(null);
  const [refError, setRefError] = useState('');
  const refDialog = useRef<HTMLDialogElement>(null);
  const refInput = useRef<HTMLInputElement>(null);
  const [rebaseDraft, setRebaseDraft] = useState<RebaseDraft | SquashDraft | null>(null);
  const [historyDraft, setHistoryDraft] = useState<HistoryDraft | null>(null);
  const [mergeDraft, setMergeDraft] = useState<MergeDraft | null>(null);
  const [mergeError, setMergeError] = useState('');
  const mergeDialog = useRef<HTMLDialogElement>(null);
  const [resolution, setResolution] = useState<{ identity: MergeIdentity; file: string; view: ConflictView | null } | null>(null);
  const [finish, setFinish] = useState<{ identity: MergeIdentity; review: MergeReview | null } | null>(null);
  const [conflictError, setConflictError] = useState('');
  const resolutionDialog = useRef<HTMLDialogElement>(null);
  const finishDialog = useRef<HTMLDialogElement>(null);
  useEffect(() => {
    if (resolution) resolutionDialog.current?.showModal();
    else resolutionDialog.current?.close();
  }, [!!resolution]);
  useEffect(() => {
    if (finish) finishDialog.current?.showModal();
    else finishDialog.current?.close();
  }, [!!finish]);
  const draftPath = useRef('');
  const cursor = useRef(0);
  const selectionEpoch = useRef(0);
  useEffect(() => {
    if (branchDraft) { branchDialog.current?.showModal(); branchInput.current?.focus(); }
    else branchDialog.current?.close();
  }, [!!branchDraft]);
  useEffect(() => {
    if (refDraft) { refDialog.current?.showModal(); refInput.current?.focus(); }
    else refDialog.current?.close();
  }, [!!refDraft]);
  useEffect(() => {
    if (mergeDraft) mergeDialog.current?.showModal();
    else mergeDialog.current?.close();
  }, [!!mergeDraft]);
  useEffect(() => {
    let alive = true, polling = false;
    const poll = async () => {
      if (polling) return; polling = true;
      try { const next = await invoke<Event[]>('journal', { after: cursor.current }); if (alive && next.length) { cursor.current = next[next.length - 1].seq; setEvents(old => [...old, ...next]); } }
      catch (e) { if (alive) setError(String(e)); }
      finally { polling = false; }
    };
    const timer = setInterval(poll, 250);
    invoke<string>('initial_path').then(value => { if (alive) { setPath(value); void load(value); } }).catch(e => setError(String(e)));
    return () => { alive = false; clearInterval(timer); };
  }, []);
  async function load(value: string) {
    if (!value.trim()) return;
    setBusy('Reading repository…'); setError(''); setNotice(''); selectionEpoch.current++;
    try {
      const data = await invoke<Snapshot>('open_repository', { path: value });
      if (draftPath.current !== data.path) { setSummary(''); setDescription(''); setAmend(null); setPicked([]); draftPath.current = data.path; }
      setRepo(data); setPath(data.path); if (data.merge_head || data.rebase || data.revert_head) setTab('changes'); setSelected(''); setScope('Real output from the selected repository'); setTitle('Repository opened'); setDetail('Select a commit or a changed file. Every Git command is recorded in the activity panel below.');
    }
    catch (e) { setError(String(e)); }
    finally { setBusy(''); }
  }
  async function browse() {
    try { const value = await open({ directory: true, multiple: false, title: 'Open a Git repository' }); if (typeof value === 'string') await load(value); }
    catch (e) { setError(String(e)); }
  }
  async function demo() {
    setBusy('Preparing disposable repository…'); setError('');
    try { const value = await invoke<string>('create_demo'); await load(value); setTab('changes'); }
    catch (e) { setError(String(e)); }
    finally { setBusy(''); }
  }
  async function inspectCommit(commit: Pick<Commit, 'sha' | 'subject'>) {
    if (!repo || busy) return;
    const epoch = ++selectionEpoch.current;
    setSelected(commit.sha); setScope(commit.sha); setTitle(commit.subject); setDetail('Reading commit…');
    try { const value = await invoke<string>('inspect_commit', { path: repo.path, sha: commit.sha }); if (epoch === selectionEpoch.current) setDetail(value); }
    catch (e) { if (epoch === selectionEpoch.current) setDetail(String(e)); }
  }
  async function inspectFile(file: FileChange, side: Side) {
    if (!repo || busy) return;
    const epoch = ++selectionEpoch.current;
    setSelected(`${side}:${file.path}`); setScope(file.state === '??' ? 'Untracked file · local content read' : side === 'staged' ? 'Staged · HEAD → index' : 'Unstaged · index → working tree'); setTitle(file.path); setDetail('Reading file…');
    try { const value = await invoke<string>('inspect_file', { path: repo.path, file: file.path, side: file.state === '??' && side === 'unstaged' ? 'untracked' : side }); if (epoch === selectionEpoch.current) setDetail(value || 'No textual diff for this selection.'); }
    catch (e) { if (epoch === selectionEpoch.current) setDetail(String(e)); }
  }
  function ignoreDone({ result, warning }: IgnoreOutcome) {
    selectionEpoch.current++;
    setRepo(result.snapshot); setSelected('');
    setTitle('Ignore rule'); setScope('Working tree / index'); setDetail(result.output); setNotice(result.output);
    setError([warning, result.refresh_error && `Could not refresh the repository. ${result.refresh_error}`].filter(Boolean).join(' '));
  }
  async function changeIndex(file: FileChange | null, stage: boolean) {
    if (!repo || busy) return;
    setBusy(stage ? 'Staging changes…' : 'Unstaging changes…'); setError(''); setNotice(''); selectionEpoch.current++;
    setSelected(''); setTitle('Index update'); setScope('Working tree / index'); setDetail('Waiting for Git…');
    try {
      const data = await invoke<Snapshot>('change_index', { path: repo.path, file: file?.path ?? null, stage });
      setRepo(data); setNotice(`${stage ? 'Staged' : 'Unstaged'} ${file?.path ?? 'all available files'}. Working files preserved.`); setDetail('Git finished. Select a staged or unstaged file to inspect its current diff.');
    } catch (e) {
      setError(String(e)); setDetail('The action did not finish successfully. Inspect its recorded command and error below.');
      try { setRepo(await invoke<Snapshot>('open_repository', { path: repo.path })); }
      catch (refreshError) { setRepo(null); setError(`${String(e)} · Could not refresh repository: ${String(refreshError)}`); }
    } finally { setBusy(''); }
  }
  function beginBranch(commit?: Commit) {
    if (!repo || busy || amend || !repo.head) return;
    setBranchError('');
    setBranchDraft({ name: '', start: commit?.sha ?? repo.head, label: commit?.subject ?? 'Current HEAD', checkout: true, head: repo.head, branch: repo.branch });
  }
  async function changeBranch(name: string, startPoint: string | null, checkout: boolean) {
    if (!repo || busy || amend) return;
    setBusy(startPoint ? 'Creating branch…' : 'Checking out branch…'); setError(''); setBranchError(''); setNotice(''); selectionEpoch.current++;
    setSelected(''); setTitle('Branch action in progress'); setScope(repo.path); setDetail('Waiting for Git. Local changes are carried only when Git can preserve them.');
    try {
      const outcome = await invoke<CommitOutcome>('change_branch', { path: repo.path, expectedHead: branchDraft?.head ?? repo.head, expectedBranch: branchDraft?.branch ?? repo.branch, name, startPoint, checkout });
      setBranchDraft(null); setRepo(outcome.snapshot); setTitle('Branch action completed'); setScope('Actual output from Git'); setDetail(outcome.output || 'Git completed the branch action. Inspect its recorded command in Action history.');
      setNotice((startPoint ? `Created ${name}${checkout ? ' and checked it out' : ''}.` : `Checked out ${name}.`) + (repo.branch === 'Detached HEAD' && checkout ? ` Previous detached HEAD: ${repo.head}. Recover with git switch --detach ${repo.head} while the object is retained.` : ''));
      if (outcome.refresh_error) setError(`The branch action succeeded, but refreshing failed: ${outcome.refresh_error}. Reopen the repository before taking another action.`);
    } catch (e) {
      setError(String(e)); setBranchError(String(e)); setTitle('Branch action reported an error'); setDetail('Git or preflight reported an error. A checkout hook can fail after switching branches. Review the refreshed branch and working changes before retrying.');
      try { setRepo(await invoke<Snapshot>('open_repository', { path: repo.path })); }
      catch (refreshError) { setRepo(null); setError(`${String(e)} · Could not refresh repository: ${String(refreshError)}`); setBranchError(`${String(e)} · Could not refresh repository. Cancel and reopen the repository before trying again.`); }
    } finally { setBusy(''); }
  }
  function beginRef(action: RefAction, reference?: LocalRef, commit?: Commit) {
    if (!repo || busy || amend || hasConflicts || ((action === 'create-tag' || action === 'checkout-commit') && !repo.head)) return;
    setRefError('');
    setRefDraft({ action, name: action === 'rename-branch' ? reference!.name : '', original: reference?.name ?? '', oid: reference?.oid ?? commit?.sha ?? repo.head, label: reference?.name ?? commit?.subject ?? 'Current HEAD', annotated: false, message: '', head: repo.head, branch: repo.branch });
  }
  async function editReference() {
    if (!repo || !refDraft || busy || amend || staleRef) return;
    const draft = refDraft;
    setBusy(draft.action === 'checkout-commit' ? 'Checking out commit…' : 'Updating local references…'); setError(''); setRefError(''); setNotice(''); selectionEpoch.current++;
    setSelected(''); setTitle(draft.action === 'checkout-commit' ? 'Commit checkout in progress' : 'Reference action in progress'); setScope(repo.path); setDetail('Waiting for Git…');
    try {
      const outcome = await invoke<CommitOutcome>('edit_reference', { request: { path: repo.path, expected_head: draft.head, expected_branch: draft.branch, action: draft.action, name: draft.name, original: draft.original || null, expected_oid: draft.original ? draft.oid : null, start_point: draft.action === 'create-tag' || draft.action === 'checkout-commit' ? draft.oid : null, annotated: draft.annotated, message: draft.message } });
      setRefDraft(null); setRepo(outcome.snapshot); setTitle(draft.action === 'checkout-commit' ? 'Commit checked out' : 'Reference action completed'); setScope('Actual Git result'); setDetail(outcome.output || (draft.action === 'checkout-commit' ? 'Git checked out the selected commit in detached HEAD. Create a branch at HEAD to preserve any new commits.' : 'Git completed the reference action. Inspect its recorded command in Action history.'));
      setNotice(draft.action === 'checkout-commit' ? `Checked out ${draft.oid.slice(0, 7)} in detached HEAD. Previous tip: ${draft.head}. Create a branch here to preserve new commits.` : draft.action === 'rename-branch' ? `Renamed ${draft.original} to ${draft.name}.` : draft.action === 'create-tag' ? `Created local tag ${draft.name}.` : `Deleted local ${draft.action === 'delete-tag' ? 'tag' : 'branch'} ${draft.original}.`);
      if (outcome.refresh_error) setError(`The ${draft.action === 'checkout-commit' ? 'checkout' : 'reference action'} succeeded, but refreshing failed: ${outcome.refresh_error}. Reopen the repository before taking another action.`);
    } catch (e) {
      setError(String(e)); setRefError(String(e)); setTitle(draft.action === 'checkout-commit' ? 'Commit checkout reported an error' : 'Reference action reported an error'); setDetail('Review the recorded error and refreshed repository before retrying. No rollback is promised if hooks changed state.');
      try { setRepo(await invoke<Snapshot>('open_repository', { path: repo.path })); }
      catch (refreshError) { setRepo(null); setRefError(`${String(e)} · Could not refresh repository: ${String(refreshError)}. Cancel and reopen it.`); }
    } finally { setBusy(''); }
  }
  async function inspectTag(tag: LocalRef) {
    if (!repo || busy) return;
    const epoch = ++selectionEpoch.current;
    setSelected(`tag:${tag.name}`); setTitle(tag.name); setScope(`${tag.kind === 'tag' ? 'Annotated tag' : 'Lightweight tag'} · ${tag.oid}`); setDetail('Reading tag…');
    try { const output = await invoke<string>('inspect_tag', { path: repo.path, oid: tag.oid }); if (epoch === selectionEpoch.current) setDetail(output); }
    catch (e) { if (epoch === selectionEpoch.current) setDetail(String(e)); }
  }
  function beginMerge(source?: LocalRef, commit?: Commit, abort = false) {
    if (!repo || busy || amend || (abort ? !repo.merge_head : cannotMerge)) return;
    setRefDraft(null); setMergeError('');
    const label = source?.name ?? commit?.subject ?? 'Pending merge';
    setMergeDraft({ path: repo.path, head: repo.head, branch: repo.branch, target: abort ? repo.merge_head : source?.oid ?? commit!.sha, source: source?.name ?? null, label, mode: 'normal', message: `Merge ${source?.name ?? commit?.sha.slice(0, 7) ?? ''} into ${repo.branch}`, abort });
  }
  function beginRebase(destination: LocalRef | Commit) {
    if (!repo || cannotRebase) return;
    const source = 'oid' in destination ? destination : null;
    const commit = 'sha' in destination ? destination : null;
    setRefDraft(null);
    setRebaseDraft({
      action: 'start', path: repo.path, head: repo.head, branch: repo.branch,
      onto: source?.oid ?? commit!.sha, source: source?.name ?? null,
      label: source?.name ?? commit!.subject,
    });
  }
  function beginCherryPick(commits: string[], source: string | null = null) {
    if (!repo || cannotRebase || !commits.length) return;
    setRefDraft(null);
    setRebaseDraft({ action: 'cherry-pick', path: repo.path, head: repo.head, branch: repo.branch, commits, source });
  }
  function beginSquash(commits: string[]) {
    if (!repo || cannotRebase || commits.length < 2) return;
    setRebaseDraft({ action: 'squash', path: repo.path, head: repo.head, branch: repo.branch, commits });
  }
  function beginHistory(action: HistoryAction['action'], commit: Commit) {
    if (!repo || historyUnavailable) return;
    setHistoryDraft({ action, target: { path: repo.path, head: repo.head, branch: repo.branch, commit: commit.sha }, subject: commit.subject });
  }
  async function runRepositoryTool(action: ToolAction): Promise<string> {
    if (busy) throw new Error('Another repository operation is in progress.');
    const creating = action.action === 'init' || action.action === 'clone';
    if (!creating && (!repo || amend)) throw new Error('Open a repository and finish any amend before running this action.');
    const target = creating || !repo ? null : { path: repo.path, branch: repo.branch, head: repo.head };
    setBusy('Running Git…'); setError(''); setNotice(''); selectionEpoch.current++;
    try {
      const result = await invoke<CommitOutcome>('repository_tool_run', { target, action });
      if (result.snapshot) {
        setRepo(result.snapshot); setPath(result.snapshot.path);
        if (creating) {
          draftPath.current = result.snapshot.path;
          setPicked([]); setSelected(''); setSummary(''); setDescription(''); setAmend(null); setTab('history'); setTool(null);
          setTitle('Repository opened'); setScope(result.snapshot.path); setDetail('Select a commit or a changed file.');
        } else if (['pull', 'apply-patch', 'stash-files', 'restore-stash-files'].includes(action.action)) {
          setSelected(''); setPicked([]); setTab('changes'); setDetail('Select a commit or a changed file to see the refreshed state.');
        }
      }
      const output = result.output.trim() || 'Git completed the action.';
      if (result.refresh_error) setError(`Git completed the action, but refresh failed. ${result.refresh_error}`);
      if (creating) setNotice(output);
      return output;
    } catch (reason) {
      if (target) {
        try {
          const refreshed = await invoke<Snapshot>('open_repository', { path: target.path });
          setRepo(refreshed);
          if (refreshed.merge_head || refreshed.rebase || refreshed.revert_head) setTab('changes');
        } catch { setError('Refresh the repository to check its current state.'); }
      }
      throw reason;
    } finally { setBusy(''); }
  }
  async function changeStash(action: StashAction) {
    if (!repo || historyUnavailable) return;
    const { path, head, branch } = repo;
    setBusy('Running stash action…'); setError(''); setNotice('');
    selectionEpoch.current++;
    try {
      const outcome = await invoke<CommitOutcome>('change_stash', { target: { path, head, branch }, action });
      setRepo(outcome.snapshot);
      if (outcome.refresh_error) setError(`Git completed the stash action. Refresh failed: ${outcome.refresh_error}`);
      else setNotice(outcome.output.trim() || 'Git completed the stash action.');
    } catch (reason) {
      setError(String(reason));
      try {
        setRepo(await invoke<Snapshot>('open_repository', { path }));
      } catch (refreshError) {
        setRepo(null);
        setError(`${String(reason)} · Refresh failed: ${String(refreshError)}`);
      }
    } finally {
      setStashDialog(null); setBusy(''); setTab('changes');
      setSelected(''); setTitle('Stash action'); setScope(path);
      setDetail('See Action history for the Git command and output.');
    }
  }
  async function applyHistory(action: HistoryAction) {
    if (!historyDraft || busy) return;
    const target = historyDraft.target;
    setBusy('Running Git history action…'); setError(''); setNotice('');
    selectionEpoch.current++;
    setSelected(''); setTitle('History action result'); setScope('Actual Git result');
    try {
      const outcome = await invoke<CommitOutcome>('change_history', { request: { target, ...action } });
      setRepo(outcome.snapshot);
      setDetail(outcome.output || 'Git completed the action. Inspect the refreshed repository and Action history.');
      if (action.action !== 'restore') setPicked([]);
      if (action.action === 'restore' || (action.action === 'reset' && action.mode !== 'hard')) setTab('changes');
      if (outcome.refresh_error) setError(`Git completed the action, but refreshing failed: ${outcome.refresh_error}. Reopen the repository.`);
      else if (action.action === 'reset') setNotice(`Reset ${target.branch} to ${target.commit.slice(0, 7)}. Previous tip: ${target.head.slice(0, 7)} (ORIG_HEAD).`);
      else if (action.action === 'revert') setNotice('Git created the revert commit.');
      else setNotice(`Restored and staged ${action.files.length} file${action.files.length === 1 ? '' : 's'}.`);
    } catch (reason) {
      setError(String(reason));
      setDetail('Git or preflight reported an error. Review the refreshed state before trying again.');
      try {
        const state = await invoke<Snapshot>('open_repository', { path: target.path });
        setRepo(state);
        if (state.revert_head) setTab('changes');
      } catch (refresh) {
        setRepo(null);
        setError(`${String(reason)}. Refresh failed: ${String(refresh)}. Reopen the repository.`);
      }
    } finally { setHistoryDraft(null); setBusy(''); }
  }
  function reviewRebaseStep(action: 'continue' | 'abort' | 'skip') {
    if (!repo?.rebase?.managed || busy) return;
    setRebaseDraft({ action, path: repo.path, head: repo.head, branch: repo.branch, rebase: repo.rebase });
  }
  async function applyRebase(pivot: string | null, plan: RebasePlanEdit[] | null, message?: string) {
    if (!rebaseDraft || busy) return;
    const draft = rebaseDraft;
    const cherryPick = draft.action === 'cherry-pick' || ('rebase' in draft && draft.rebase.cherry_pick);
    const squashing = draft.action === 'squash';
    setBusy(squashing ? 'Squashing commits…' : cherryPick ? 'Running cherry-pick…' : 'Running rebase…'); setError(''); setNotice('');
    selectionEpoch.current++;
    setSelected('');
    try {
      const request = squashing ? { ...draft, message } : { ...draft, pivot, plan };
      const outcome = await invoke<CommitOutcome>('rebase_branch', { request });
      if (cherryPick || squashing) setPicked([]);
      setRepo(outcome.snapshot);
      setTitle(squashing ? 'Squash result' : cherryPick
        ? draft.action === 'abort' ? 'Cherry-pick aborted' : 'Cherry-pick result'
        : draft.action === 'abort' ? 'Rebase aborted' : 'Rebase result');
      setScope('Actual Git result');
      setDetail(outcome.output || 'Inspect the recorded Git commands in Action history.');
      if (outcome.refresh_error) setError(`Git completed the action, but refreshing failed: ${outcome.refresh_error}. Reopen the repository.`);
      else if (outcome.snapshot?.rebase) setTab('changes');
      else if (draft.action === 'abort') setNotice(cherryPick ? 'Git restored the state before the cherry-pick.' : 'Git restored the pre-rebase state.');
      else setNotice(squashing ? 'Git squashed the selected commits.' : cherryPick ? 'Git completed the cherry-pick.' : 'Git completed the rebase.');
    } catch (e) {
      setError(String(e));
      try {
        const state = await invoke<Snapshot>('open_repository', { path: draft.path });
        setRepo(state);
        if (state.rebase) {
          setTab('changes');
          if (state.rebase.cherry_pick || squashing) setPicked([]);
        }
      } catch (refresh) {
        setRepo(null);
        setError(`${String(e)}. Refresh failed: ${String(refresh)}. Reopen the repository.`);
      }
    } finally { setRebaseDraft(null); setBusy(''); }
  }
  function pendingIdentity(): MergeIdentity | null {
    if (!repo || (!repo.merge_head && !repo.rebase?.managed)) return null;
    return { path: repo.path, head: repo.head, branch: repo.branch, merge: repo.merge_head, rebase: repo.rebase ?? null };
  }
  async function openConflict(file: string) {
    const identity = pendingIdentity();
    if (!identity || busy) return;
    setConflictError(''); setError(''); setBusy('Reading conflict…');
    setResolution({ identity, file, view: null });
    try {
      const view = await invoke<ConflictView>('inspect_conflict', { identity, file });
      setResolution({ identity, file, view });
    } catch (e) { setConflictError(String(e)); }
    finally { setBusy(''); }
  }
  async function openFinish() {
    const identity = pendingIdentity();
    if (!identity?.merge || busy || hasConflicts) return;
    setConflictError(''); setError(''); setBusy('Reviewing staged merge…');
    setFinish({ identity, review: null });
    try {
      const review = await invoke<MergeReview>('review_pending_merge', { identity });
      setFinish({ identity, review });
    } catch (e) { setConflictError(String(e)); }
    finally { setBusy(''); }
  }
  async function applyMergeStep(action?: Resolution, value?: string) {
    const identity = action ? resolution?.identity : finish?.identity;
    const revision = action ? resolution?.view?.revision : finish?.review?.revision;
    if (!identity || !revision || busy) return;
    setBusy(action ? 'Resolving conflict…' : 'Creating merge commit…'); setConflictError(''); setError(''); setNotice('');
    selectionEpoch.current++;
    try {
      const outcome = await invoke<CommitOutcome>(action ? 'apply_conflict' : 'complete_pending_merge', action
        ? { identity, file: resolution!.file, revision, action, value: value ?? null }
        : { identity, revision });
      const unresolved = outcome.snapshot?.files.some(file => isConflict(file) && file.path === resolution?.file);
      setResolution(null); setFinish(null); setRepo(outcome.snapshot); setSelected('');
      setTitle(action ? 'Conflict resolution' : 'Merge completed'); setScope('Actual Git result');
      setDetail(outcome.output || 'Inspect the recorded Git commands in Action history.');
      if (outcome.refresh_error) setError(`Git completed the action, but refreshing failed: ${outcome.refresh_error}. Reopen the repository before trying another action.`);
      else if (unresolved) setError('Git left this file unresolved. Review the working file and Git output before trying again.');
      else setNotice(action ? 'Resolution staged. Review the remaining changes.' : 'Git created the merge commit.');
    } catch (e) {
      setConflictError(String(e));
      try {
        const state = await invoke<Snapshot>('open_repository', { path: identity.path });
        setRepo(state);
        if (JSON.stringify(state.rebase ?? null) !== JSON.stringify(identity.rebase) || state.merge_head !== identity.merge || state.head !== identity.head || state.branch !== identity.branch) {
          setResolution(null); setFinish(null); setError(String(e));
        }
      } catch (refresh) { setConflictError(`${String(e)}. Refresh failed: ${String(refresh)}`); }
    } finally { setBusy(''); }
  }
  async function mergeBranch() {
    if (!repo || !mergeDraft || busy || amend || staleMerge) return;
    const draft = mergeDraft;
    setBusy(draft.abort ? 'Aborting merge…' : 'Merging…'); setError(''); setMergeError(''); setNotice(''); selectionEpoch.current++;
    setSelected(''); setTitle(draft.abort ? 'Merge abort in progress' : 'Merge in progress'); setScope(repo.path); setDetail('Waiting for Git…');
    try {
      const outcome = await invoke<CommitOutcome>('merge_branch', { request: { path: draft.path, expected_head: draft.head, expected_branch: draft.branch, target: draft.target, source_branch: draft.source, mode: draft.mode, message: draft.message, abort: draft.abort } });
      setMergeDraft(null); setRepo(outcome.snapshot); setTitle(draft.abort ? 'Merge aborted' : 'Merge action completed'); setScope('Actual Git result'); setDetail(outcome.output || 'Git completed the merge action. Inspect its recorded commands in Action history.');
      setNotice(draft.abort ? 'Git aborted the pending merge. Review your working changes.' : draft.mode === 'squash' ? 'Git finished squash. Review staged changes and commit when ready.' : `Git completed the merge into ${draft.branch}.`);
      setTab(draft.abort || draft.mode === 'squash' ? 'changes' : 'history');
      if (outcome.refresh_error) setError(`The merge action succeeded, but refreshing failed: ${outcome.refresh_error}. Reopen the repository before taking another action.`);
    } catch (e) {
      setError(String(e)); setMergeError(String(e)); setTitle('Merge action reported an error'); setDetail('Review the actual Git output and refreshed repository state. A merge may have stopped with conflicts or staged contents; no automatic rollback was performed.');
      try {
        const state = await invoke<Snapshot>('open_repository', { path: draft.path }); setRepo(state);
        if (state.merge_head || state.files.some(isConflict)) { setMergeDraft(null); setTab('changes'); }
      } catch (refreshError) { setRepo(null); setMergeError(`${String(e)} · Could not refresh repository: ${String(refreshError)}. Cancel and reopen it.`); }
    } finally { setBusy(''); }
  }
  async function beginAmend() {
    if (!repo || busy || amend || !repo.head) return;
    setBusy('Loading latest commit message…'); setError(''); setNotice('');
    try {
      const message = await invoke<string>('latest_message', { path: repo.path, expectedHead: repo.head, expectedBranch: repo.branch });
      const lines = message.replace(/\n$/, '').split('\n');
      setAmend({ head: repo.head, branch: repo.branch, summary, description });
      setSummary(lines.shift() || '');
      if (lines[0] === '') lines.shift();
      setDescription(lines.join('\n')); setTab('changes');
      requestAnimationFrame(() => summaryInput.current?.focus());
    } catch (e) {
      setError(String(e));
      try { setRepo(await invoke<Snapshot>('open_repository', { path: repo.path })); }
      catch (refreshError) { setRepo(null); setError(`${String(e)} · Could not refresh repository: ${String(refreshError)}`); }
    } finally { setBusy(''); }
  }
  function cancelAmend() {
    if (!amend || busy) return;
    setSummary(amend.summary); setDescription(amend.description); setAmend(null);
    setError(''); setNotice('Amend cancelled. Your new-commit draft is restored; Git state is unchanged.');
    summaryInput.current?.focus();
  }
  async function commitStaged() {
    if (!repo || busy || !summary.trim()) return;
    setBusy(amend ? 'Updating latest commit…' : 'Committing staged changes…'); setError(''); setNotice(''); selectionEpoch.current++;
    setSelected(''); setTitle(amend ? 'Amend in progress' : 'Commit in progress'); setScope(amend ? `Replacing ${amend.head}` : 'Staged changes → new commit'); setDetail('Waiting for Git. Configured hooks and signing may run.');
    try {
      const outcome = await invoke<CommitOutcome>('create_commit', { path: repo.path, expectedHead: amend?.head ?? repo.head, expectedBranch: amend?.branch ?? repo.branch, summary, description, amend: !!amend });
      setSummary(''); setDescription(''); setAmend(null); setRepo(outcome.snapshot); setTitle(amend ? 'Latest commit updated' : 'Commit created'); setScope('Actual output from git commit'); setDetail(outcome.output || 'Git completed the commit.');
      setNotice(amend ? 'Latest commit updated with your message and any staged changes.' : 'Commit created from staged changes.');
      if (outcome.refresh_error) setError(`The ${amend ? 'amend' : 'commit'} succeeded, but refreshing failed: ${outcome.refresh_error}. Reopen the repository to inspect it.`);
      else setTab('history');
    } catch (e) {
      setError(String(e)); setTitle(amend ? 'Amend did not complete' : 'Commit did not complete'); setDetail('Review the recorded Git output. Your commit message is retained.');
      try { setRepo(await invoke<Snapshot>('open_repository', { path: repo.path })); }
      catch (refreshError) { setRepo(null); setError(`${String(e)} · Could not refresh repository: ${String(refreshError)}`); }
    } finally { setBusy(''); }
  }
  async function watch() {
    if (!repo) return;
    if (watching) { await invoke('stop_watch'); return; }
    setWatching(true); setError('');
    try { await invoke('watch_repository', { path: repo.path }); }
    catch (e) { setError(String(e)); }
    finally { setWatching(false); }
  }
  async function fail() {
    if (!repo) return;
    setError('');
    try { await invoke('demonstrate_failure', { path: repo.path }); }
    catch (e) { setError(`Expected walkthrough failure: ${String(e).trim()}`); }
  }
  function togglePanel() {
    const next = !panel; setPanel(next);
    void invoke('record_interface', { action: next ? 'Activity panel opened' : 'Activity panel collapsed' });
  }
  const operations = useMemo(() => {
    const map = new Map<number, Operation>();
    for (const event of events) {
      if (event.kind === 'command') map.set(event.operation, { id: event.operation, command: event.text, cwd: '', output: '', status: 'running', end: '', timestamp: event.timestamp });
      const operation = map.get(event.operation); if (!operation) continue;
      if (event.kind === 'context') operation.cwd = event.text;
      if (['stdout', 'stderr'].includes(event.kind)) operation.output += event.text + (event.text.endsWith('\n') ? '' : '\n');
      if (['completed', 'failed'].includes(event.kind)) { operation.status = event.kind; operation.end = event.text; }
    }
    return [...map.values()].reverse();
  }, [events]);
  const normalizedPath = (value: string) => value.replace(/^\\\\\?\\/, '').replace(/\\/g, '/');
  const visibleOperations = operations.filter(operation =>
    (activityScope === 'all' || (!!repo && normalizedPath(operation.cwd) === normalizedPath(repo.path))) &&
    (activityStatus === 'all' || operation.status === activityStatus) &&
    (!activityText.trim() || [operation.command, operation.cwd, operation.output].some(value => value.toLowerCase().includes(activityText.trim().toLowerCase()))));
  const local = events.filter(event => event.kind === 'local').slice(-4).reverse();
  const repoName = repo?.path.split(/[\\/]/).filter(Boolean).at(-1) || 'No repository';
  const failed = operations.filter(op => op.status === 'failed').length;
  const active = operations.filter(op => op.status === 'running').length;
  const stagedCount = repo?.files.filter(file => !isConflict(file) && file.state !== '??' && file.state[0] !== ' ').length || 0;
  const hasConflicts = repo?.files.some(isConflict) || false;
  const trackedChanges = repo?.files.some(file => file.state !== '??') ?? false;
  const historyUnavailable = !!busy || !!amend || hasConflicts || !!repo?.merge_head || !!repo?.rebase || !!repo?.revert_head || !repo?.head;
  const cannotMerge = historyUnavailable || repo?.branch === 'Detached HEAD' || trackedChanges;
  const cannotRebase = cannotMerge || !!repo?.files.length;
  const hasUnstaged = repo?.files.some(file => file.state[1] !== ' ') ?? false;
  const staleMerge = !!mergeDraft && (mergeDraft.path !== repo?.path || mergeDraft.head !== repo?.head || mergeDraft.branch !== repo?.branch || (mergeDraft.abort ? mergeDraft.target !== repo?.merge_head : !!repo?.merge_head || (!!mergeDraft.source && repo?.branches.find(branch => branch.name === mergeDraft.source)?.oid !== mergeDraft.target)));
  const staleAmend = !!amend && (amend.head !== repo?.head || amend.branch !== repo?.branch);
  const selectedCommit = repo?.commits.find(commit => commit.sha === selected);
  const selectedFile = tab === 'changes' ? repo?.files.find(file => selected === `staged:${file.path}` || selected === `unstaged:${file.path}`) : undefined;
  const commitSelection = repo?.commits.filter(commit => picked.includes(commit.sha)).reverse().map(commit => commit.sha) ?? [];
  const replayLabel = repo?.rebase?.cherry_pick ? 'cherry-pick' : 'rebase';
  const staleBranch = !!branchDraft && (branchDraft.head !== repo?.head || branchDraft.branch !== repo?.branch);
  const staleRef = !!refDraft && (refDraft.head !== repo?.head || refDraft.branch !== repo?.branch || (!!refDraft.original && (refDraft.action === 'delete-tag' ? repo?.tags : repo?.branches)?.find(ref => ref.name === refDraft.original)?.oid !== refDraft.oid));
  const refDeleting = refDraft?.action === 'delete-branch' || refDraft?.action === 'delete-tag';
  const refNeedsName = refDraft?.action === 'rename-branch' || refDraft?.action === 'create-tag';
  const visibleCommits = repo?.commits.filter(commit => graph.visible(commit.sha)) ?? [];
  return <div className="app" data-theme={preferences.theme} data-resolved-theme={preferences.theme === 'system' ? systemLight ? 'light' : 'dark' : preferences.theme} data-output-size={preferences.font}
    data-wrap={preferences.wrap} data-activity-size={preferences.activity}>
    <header className="titlebar"><div className="brand"><span className="brand-icon"><Icon name="branch" size={23}/></span>Git-K<span className="prototype-badge">EXECUTION PROTOTYPE</span></div><div className="window-note">Tauri <span>·</span> Rust <span>·</span> React</div></header>
    <div className="repo-tab"><Icon name="folder" size={16}/><span>{repoName}</span><span className="tab-dot"/><span className="tab-caption">Local repository</span></div>
    <div className="toolbar"><div className="path-control"><Icon name="folder"/><input aria-label="Repository folder" value={path} disabled={!!busy} onChange={e => setPath(e.target.value)} onKeyDown={e => { if (e.key === 'Enter' && !busy) void load(path); }}/><button onClick={() => void load(path)} disabled={!!busy} className="path-open">Open</button></div><button onClick={() => void browse()} disabled={!!busy}><Icon name="folder"/>Browse</button><div className="toolbar-divider"/><button onClick={() => repo && void load(repo.path)} disabled={!repo || !!busy}><Icon name="refresh"/>Refresh</button><button disabled={historyUnavailable || !repo?.files.length} onClick={() => setStashDialog('create')}>Stash changes…</button><button onClick={() => setTool(repo ? 'remotes' : 'init')} disabled={!!busy}>Repository tools…</button><button onClick={() => setShowPreferences(true)} disabled={!!busy}>Preferences…</button><button onClick={() => void demo()} disabled={!!busy}>Create demo workspace</button></div>
    <div className="question"><span className="question-dot"/><span><strong>From changes to commits.</strong> Stage files, write a message and see the actual Git commands and results.</span><span className="read-only-tag">Commits include staged changes only</span></div>
    {error && <div className="error-banner" role="alert"><span>{error}</span><button onClick={() => setError('')} aria-label="Dismiss message"><Icon name="close" size={14}/></button></div>}
    {notice && <div className="notice-banner" role="status"><Icon name="check" size={15}/><span>{notice}</span></div>}
    {repo?.branch === 'Detached HEAD' && !repo.rebase && <div className="detached-banner" role="note"><div><strong>Detached HEAD · <code>{repo.head}</code></strong><span>New commits are not attached to a branch. Create a branch at this HEAD to keep them reachable. Save this commit ID before leaving; reflog recovery is temporary.</span></div><button disabled={!!busy || !!amend || hasConflicts} onClick={() => beginBranch()}>Create branch at HEAD</button></div>}
    {repo?.merge_head && <div className="detached-banner" role="status"><div><strong>Merge in progress on {repo.branch}</strong><span>{hasConflicts ? 'Open an unresolved file to review and stage its resolution.' : 'Review the staged result and finish the merge.'}</span><code>{repo.merge_head}</code></div><div className="merge-banner-actions"><button disabled={!!busy || !!amend || hasConflicts} onClick={() => void openFinish()}>Finish merge…</button><button disabled={!!busy || !!amend} onClick={() => beginMerge(undefined, undefined, true)}>Abort merge…</button></div></div>}
    {repo?.revert_head && <div className="detached-banner" role="status"><div><strong>Revert in progress on {repo.branch}</strong><code>{repo.revert_head}</code><span>Resolve and stage conflicted files in Git, then run <code>git revert --continue</code>. Use <code>git revert --abort</code> to cancel, then refresh.</span></div></div>}
    {repo?.rebase && <div className="detached-banner" role="status">
      <div>
        <strong>{repo.rebase.cherry_pick ? 'Cherry-pick' : 'Rebase'} in progress {repo.rebase.branch_ref && `on ${repo.rebase.branch_ref.replace(/^refs\/heads\//, '')}`}</strong>
        <span>{!repo.rebase.managed ? 'Continue or abort this operation in Git.' : hasConflicts ? 'Resolve and stage each conflicted file. Current is the destination history so far. Incoming is the commit being replayed.' : 'Review staged changes before continuing.'}</span>
        {repo.rebase.stopped && <code>{repo.rebase.stopped}</code>}
      </div>
      {repo.rebase.managed && <div className="merge-banner-actions">
        <button disabled={!!busy || hasConflicts || hasUnstaged} onClick={() => reviewRebaseStep('continue')}>Continue {replayLabel}…</button>
        {!repo.rebase.interactive && <button disabled={!!busy || !repo.rebase.stopped || !!repo.files.length} onClick={() => reviewRebaseStep('skip')}>Skip commit…</button>}
        <button disabled={!!busy} onClick={() => reviewRebaseStep('abort')}>Abort {replayLabel}…</button>
      </div>}
    </div>}
    <div className="workspace">
      <aside className="sidebar"><div className="sidebar-repo"><div className="repo-avatar">{repoName.slice(0, 1).toUpperCase()}</div><div><strong>{repoName}</strong><small>{repo ? 'Repository connected' : 'Open a folder to begin'}</small></div></div><div className="section-label">WORKSPACE</div><button className={`side-action ${tab === 'history' ? 'active' : ''}`} onClick={() => setTab('history')}><Icon name="history"/>Commit history<span>{repo?.commits.length || 0}</span></button><button className={`side-action ${tab === 'changes' ? 'active' : ''}`} onClick={() => setTab('changes')}><Icon name="file"/>Working changes<span>{repo?.files.length || 0}</span></button><button className="side-action" disabled={!repo || !!busy} onClick={() => setStashDialog('manage')}><Icon name="history"/>Stashes…</button><div className="section-label">LOCAL BRANCHES <span>{repo?.branches.length || 0}</span></div>
        <button className="new-branch" disabled={!repo?.head || !!busy || !!amend || hasConflicts || !!repo?.rebase} onClick={() => beginBranch()}><Icon name="branch" size={14}/>New branch</button>
        {amend && <p className="branch-hint">Cancel amend before changing branches.</p>}
        {repo?.branches.map(branch => <div className={`branch-item ${branch.name === repo.branch ? 'current' : ''}`} key={branch.name}><Icon name="branch" size={15}/><span title={`${branch.name} · ${branch.oid}`}>{branch.name}</span>{branch.name === repo.branch ? <span className="current-dot"/> : <button aria-label={`Checkout ${branch.name}`} disabled={!!busy || !!amend || hasConflicts || !!repo.rebase} onClick={() => void changeBranch(branch.name, null, true)}>Checkout</button>}<button aria-label={`Manage branch ${branch.name}`} disabled={!!busy || !!amend || hasConflicts || !!repo?.rebase} onClick={() => beginRef('rename-branch', branch)}>⋯</button></div>)}
        <div className="section-label">LOCAL TAGS <span>{repo?.tags.length || 0}</span></div>
        <button className="new-branch" disabled={!repo?.head || !!busy || !!amend || hasConflicts || !!repo?.rebase} onClick={() => beginRef('create-tag')}>New tag</button>
        {repo?.tags.map(tag => <div className="tag-item" key={tag.name}><button className="tag-select" aria-label={`Inspect tag ${tag.name}`} disabled={!!busy} onClick={() => void inspectTag(tag)} title={`${tag.name} · ${tag.oid}`}><span>{tag.name}</span><small>{tag.kind === 'tag' ? 'annotated' : tag.kind}</small></button><button aria-label={`Delete local tag ${tag.name}`} disabled={!!busy || !!amend || hasConflicts || !!repo?.rebase} onClick={() => beginRef('delete-tag', tag)}>×</button></div>)}<div className="sidebar-bottom"><div className="section-label">THIS BUILD</div><p>Real repository data.<br/>Stage, unstage and commit.<br/>In-memory action history.</p><small>Action history is retained for this session.</small></div></aside>
      <main className={`main-panel ${repo && tab === 'changes' ? 'changes-mode' : ''}`}><div className="panel-heading"><div><h1>{tab === 'history' ? 'Commit history' : 'Working changes'}</h1><span>{repo?.branch ? <><Icon name="branch" size={13}/>{repo.branch}</> : 'Choose a repository'}</span></div><div className="count-pill">{tab === 'history' ? `${repo?.commits.length || 0} loaded` : `${repo?.files.length || 0} changes`}</div></div>{busy && <div className="loading-line">{busy}</div>}{repo ? tab === 'history' ? <>
          {!!commitSelection.length && <div className="graph-selection" aria-label="Commit selection">
            <button disabled={cannotRebase} onClick={() => beginCherryPick(commitSelection)}>
              Cherry-pick selected ({commitSelection.length})…
            </button>
            <button disabled={cannotRebase || commitSelection.length < 2} onClick={() => beginSquash(commitSelection)}>
              Squash selected ({commitSelection.length})…
            </button>
            <button disabled={!!busy} onClick={() => setPicked([])}>Clear selection</button>
          </div>}
          <div className="graph-selection graph-tools">
            <button disabled={!!busy} onClick={() => setShowSearch(true)}>Search commits…</button>
            <button disabled={!!busy} onClick={() => setTool('inspect')}>Compare or inspect…</button>
            <details><summary>Branch visibility</summary><div className="graph-filters">
              <label>Solo branch<select value={graph.solo} onChange={event => graph.setSolo(event.target.value)}>
                <option value="">All visible branches</option>{repo.branches.map(branch => <option key={branch.name}>{branch.name}</option>)}
              </select></label>
              <fieldset disabled={!!graph.solo}><legend>Hide branches</legend>{repo.branches.map(branch =>
                <label key={branch.name}><input type="checkbox" checked={graph.hidden.includes(branch.name)}
                  onChange={event => graph.setHidden(branch.name, event.target.checked)}/>{branch.name}</label>)}</fieldset>
              <button onClick={graph.reset}>Clear filters</button>
            </div></details>
          </div>
          {!!graph.pinned.length && <div className="graph-selection" aria-label="Pinned commits">
            {graph.pinned.map(commit => <button key={commit.sha} disabled={!!busy} onClick={() => void inspectCommit(commit)} title={commit.subject}>Pinned · {commit.sha.slice(0, 7)}</button>)}
          </div>}
          {graph.error && <p className="activity-empty" role="alert">{graph.error}</p>}
          {graph.loading && <p className="activity-empty" role="status">Checking branch visibility…</p>}
          {!visibleCommits.length && !graph.loading && <p className="activity-empty">No commits to show.</p>}
          <Graph commits={visibleCommits} selected={selected} onSelect={commit => void inspectCommit(commit)}
            picked={picked} canPick={!cannotRebase} onPick={sha => setPicked(current =>
              current.includes(sha) ? current.filter(oid => oid !== sha) : [...current, sha])}/>
        </> : <><div className="graph-selection"><button disabled={historyUnavailable || !trackedChanges}
          onClick={() => setTool('stash-files')}>Stash selected files…</button></div><Changes files={repo.files} selected={selected} busy={!!busy} onSelect={(file, side) => void inspectFile(file, side)} onChange={(file, stage) => void changeIndex(file, stage)} onConflict={repo.merge_head || repo.rebase?.managed ? file => void openConflict(file) : undefined}/>{!repo.rebase && !repo.revert_head && <form className={`commit-composer ${amend ? 'amending' : ''}`} onSubmit={event => { event.preventDefault(); void commitStaged(); }} onKeyDown={event => { if (event.key === 'Escape' && amend) { event.preventDefault(); cancelAmend(); } }} aria-label={amend ? 'Amend latest commit' : 'Create commit'}>
          <div className="composer-heading"><strong>{amend ? 'Amend latest commit' : 'New commit'}</strong><span>{stagedCount} staged file{stagedCount === 1 ? '' : 's'}</span>{!amend && <button type="button" disabled={!!busy || !repo.head || hasConflicts || !!repo.merge_head} onClick={() => void beginAmend()}>Amend latest</button>}</div>
          {amend && <div className="amend-warning" role="note"><strong>Replacing {amend.head.slice(0, 7)} on {amend.branch}.</strong> This rewrites history, including if already pushed. Coordinate shared history before updating. Includes any staged changes; unstaged files stay in place.{staleAmend && <strong className="stale-amend">Branch or HEAD changed. Cancel amend and review the repository before starting again.</strong>}</div>}
          <input ref={summaryInput} aria-label="Commit summary" placeholder="Commit summary (required)" value={summary} disabled={!!busy} onChange={event => setSummary(event.target.value)}/>
          <textarea aria-label="Commit description" placeholder="Description (optional)" rows={2} value={description} disabled={!!busy} onChange={event => setDescription(event.target.value)}/>
          <div className="composer-actions"><small>{repo.merge_head ? 'Use Finish merge to commit the staged resolution.' : hasConflicts ? 'Resolve conflicts before committing.' : amend ? 'Keeps the original author. Uses configured hooks and signing.' : stagedCount ? 'Uses configured identity, hooks and signing.' : 'Stage a file to create a commit.'}</small><div className="composer-buttons">{amend && <button type="button" disabled={!!busy} onClick={cancelAmend}>Cancel amend</button>}<button className="accent-button" type="submit" disabled={!!busy || (!amend && !stagedCount) || hasConflicts || !!repo.merge_head || staleAmend || !summary.trim()}><Icon name="check" size={14}/>{amend ? 'Update latest commit' : 'Commit staged'}</button></div></div>
        </form>}</> : <div className="empty"><div className="empty-icon"><Icon name="branch" size={34}/></div><h2>A clear view of your Git work</h2><p>Open an existing repository, or create a disposable demo to explore branches, changes and recorded commands.</p><button className="accent-button" onClick={() => void demo()} disabled={!!busy}>Create demo workspace</button></div>}</main>
      <section className="detail-panel"><div className="detail-heading"><span className="eyebrow">INSPECTOR</span><h2 title={title}>{title}</h2><small>{scope}</small>{tab === 'history' && /^[a-f0-9]{40,64}$/.test(selected) &&
        <button className="branch-from-commit" type="button" aria-pressed={graph.pinned.some(commit => commit.sha === selected)}
          onClick={() => graph.pin({ sha: selected, subject: title })}>{graph.pinned.some(commit => commit.sha === selected) ? 'Unpin commit' : 'Pin commit'}</button>}
        {selectedCommit && <div className="reference-shortcuts"><button className="branch-from-commit" disabled={cannotMerge || selectedCommit.sha === repo?.head} title={cannotMerge ? 'Check out a branch and clear tracked changes or pending operations before merging.' : 'Merge this commit into the current branch'} onClick={() => beginMerge(undefined, selectedCommit)}>Merge into {repo?.branch}…</button><button className="branch-from-commit" disabled={cannotRebase || selectedCommit.sha === repo?.head} onClick={() => beginRebase(selectedCommit)}>Rebase {repo?.branch} onto this commit…</button>
        <button className="branch-from-commit" disabled={cannotRebase || selectedCommit.parents.length > 1}
          onClick={() => beginCherryPick([selectedCommit.sha])}>Cherry-pick this commit…</button>
        <button className="branch-from-commit" disabled={historyUnavailable || repo?.branch === 'Detached HEAD' || selectedCommit.sha === repo?.head} onClick={() => beginHistory('reset', selectedCommit)}>Reset {repo?.branch} here…</button>
        <button className="branch-from-commit" disabled={cannotRebase || selectedCommit.parents.length > 1} onClick={() => beginHistory('revert', selectedCommit)}>Revert this commit…</button>
        <button className="branch-from-commit" disabled={historyUnavailable || selectedCommit.sha === repo?.head} onClick={() => beginHistory('restore', selectedCommit)}>Restore files from this commit…</button>
        <button className="branch-from-commit" disabled={!!busy || !!amend || hasConflicts || !!repo?.rebase || (repo?.branch === 'Detached HEAD' && selectedCommit.sha === repo.head)} onClick={() => beginRef('checkout-commit', undefined, selectedCommit)}>Check out commit…</button><button className="branch-from-commit" disabled={!!busy || !!amend || hasConflicts || !!repo?.rebase} onClick={() => beginBranch(selectedCommit)}><Icon name="branch" size={13}/>Create branch here</button><button className="branch-from-commit" disabled={!!busy || !!amend || hasConflicts || !!repo?.rebase} onClick={() => beginRef('create-tag', undefined, selectedCommit)}>Create tag here</button></div>}{repo && selectedFile && !isConflict(selectedFile) && selectedFile.path.toLowerCase() !== '.gitignore' && <div className="reference-shortcuts">
        <button className="branch-from-commit" disabled={!!busy || !!repo.merge_head || !!repo.rebase || !!repo.revert_head}
          onClick={() => setIgnoreTarget({ path: repo.path, head: repo.head, branch: repo.branch, file: selectedFile.path })}>Ignore…</button>
      </div>}</div><Diff text={detail}/></section>
    </div>
    <section className={`activity ${panel ? 'expanded' : 'collapsed'}`}><div className="activity-heading"><button className="activity-toggle" onClick={togglePanel} aria-expanded={panel}><Icon name="terminal" size={17}/><strong>Action history</strong><span className="recording-dot"/><span>{operations.length} Git commands recorded</span><span className="collapse-glyph">{panel ? '⌄' : '⌃'}</span></button><div className="activity-tools"><button onClick={() => void watch()} disabled={!repo || !!busy} className={watching ? 'watching' : ''}><Icon name={watching ? 'stop' : 'play'} size={13}/>{watching ? 'Stop remaining checks' : 'Run 8 live checks'}</button><button onClick={() => void fail()} disabled={!repo || !!busy}>Show a real failure</button></div></div>{panel && <><div className="activity-filters">
      <label>Repository<select aria-label="Repository" value={activityScope} onChange={event => setActivityScope(event.target.value)}>
        <option value="all">All repositories</option><option value="current" disabled={!repo}>Current repository</option>
      </select></label>
      <label>Result<select aria-label="Result" value={activityStatus} onChange={event => setActivityStatus(event.target.value)}>
        <option value="all">All results</option><option value="failed">Failed</option><option value="completed">Completed</option><option value="running">Running</option>
      </select></label>
      <label>Filter commands and output<input value={activityText} onChange={event => setActivityText(event.target.value)}/></label>
    </div><div className="activity-body"><div className="operation-list">{visibleOperations.slice(0, 150).map(operation => <div className={`operation ${operation.status}`} key={operation.id}><button className="operation-heading" onClick={() => setExpanded(expanded === operation.id ? null : operation.id)}><span className="operation-symbol">{operation.status === 'completed' ? '✓' : operation.status === 'failed' ? '×' : '◌'}</span><time>{new Date(operation.timestamp).toLocaleTimeString([], { hour12: false })}</time><code title={operation.command}>{operation.command}</code><span className="operation-result">{operation.end || 'running'}</span><Icon name="arrow" size={12}/></button>{expanded === operation.id && <div className="operation-output"><div className="recorded-command"><code>{operation.command}</code></div><div className="cwd">{operation.cwd}</div><pre>{operation.output || '(No output)'}</pre></div>}</div>)}{!visibleOperations.length && <div className="activity-empty">{operations.length ? 'No commands match the filters.' : 'Commands will appear here when you open a repository.'}</div>}{visibleOperations.length > 150 && <div className="preview-limit">Showing the latest 150 commands in the panel. This session retains all recorded events in memory.</div>}</div><div className="activity-context"><span className="eyebrow">LOCAL ACTIVITY</span>{local.map(event => <p key={event.seq}>{event.text}</p>)}<div className="session-stats"><span>{active} running</span><span>{failed} failed</span><span>{events.length} events</span></div></div></div></>}</section>
    <IgnoreDialog<IgnoreOutcome> target={ignoreTarget} onClose={() => setIgnoreTarget(null)} onDone={ignoreDone}/>
    <dialog ref={branchDialog} className="branch-dialog" onCancel={event => { event.preventDefault(); if (!busy) setBranchDraft(null); }} aria-labelledby="branch-dialog-title">
      {branchDraft && <form onSubmit={event => { event.preventDefault(); if (!staleBranch && branchDraft.name.trim()) void changeBranch(branchDraft.name, branchDraft.start, branchDraft.checkout); }}>
        <h2 id="branch-dialog-title">Create a local branch</h2>
        <p>Starting at <code>{branchDraft.start.slice(0, 7)}</code> · {branchDraft.label}</p>
        <label htmlFor="branch-name">Branch name</label>
        <input ref={branchInput} id="branch-name" value={branchDraft.name} disabled={!!busy} placeholder="feature/my-change" autoComplete="off" onChange={event => setBranchDraft({ ...branchDraft, name: event.target.value })}/>
        <label className="checkout-option"><input type="checkbox" checked={branchDraft.checkout} disabled={!!busy} onChange={event => setBranchDraft({ ...branchDraft, checkout: event.target.checked })}/>Switch to the new branch</label>
        <p className="branch-explanation">Checkout carries compatible local changes. Git refuses overwriting local or ignored files. No automatic stash or force checkout.</p>
        {branchError && <p className="branch-dialog-error" role="alert">{branchError}</p>}
        {staleBranch && <p className="branch-dialog-error" role="alert">The source branch or HEAD changed. Cancel and review the repository before creating a branch.</p>}
        <div className="branch-dialog-actions"><button type="button" disabled={!!busy} onClick={() => setBranchDraft(null)}>Cancel</button><button type="submit" className="accent-button" disabled={!!busy || staleBranch || !branchDraft.name.trim()}>{busy ? 'Working…' : branchDraft.checkout ? 'Create and checkout' : 'Create branch'}</button></div>
      </form>}
    </dialog>
    <dialog ref={refDialog} className="branch-dialog" onCancel={event => { event.preventDefault(); if (!busy) setRefDraft(null); }} aria-labelledby="ref-dialog-title">
      {refDraft && <form onSubmit={event => { event.preventDefault(); void editReference(); }}>
        <h2 id="ref-dialog-title">{refDraft.action === 'checkout-commit' ? 'Check out a commit' : refDraft.action === 'rename-branch' ? 'Manage local branch' : refDraft.action === 'create-tag' ? 'Create a local tag' : refDraft.action === 'delete-tag' ? 'Delete local tag' : 'Delete local branch'}</h2>
        <p><strong>{refDraft.label}</strong><br/><code>{refDraft.oid}</code></p>
        {refNeedsName && <><label htmlFor="ref-name">{refDraft.action === 'rename-branch' ? 'New branch name' : 'Tag name'}</label><input ref={refInput} id="ref-name" autoComplete="off" disabled={!!busy} value={refDraft.name} onChange={event => setRefDraft({ ...refDraft, name: event.target.value })}/></>}
        {refDraft.action === 'checkout-commit' && <><p className="delete-warning">This enters detached HEAD. New commits will not belong to a branch until you create one. Existing branches stay at their current commits.</p><p className="branch-explanation">Git carries compatible local changes and refuses overwriting tracked, untracked or ignored files. No automatic stash or force checkout. Create a branch at the current HEAD before leaving any detached work you want to keep.</p></>}
        {refDraft.action === 'rename-branch' && refDraft.original === repo?.branch && <p className="branch-explanation">This is the current branch. Switch to another branch before deleting it.</p>}
        {refDraft.action === 'create-tag' && <><label className="checkout-option"><input type="checkbox" checked={refDraft.annotated} disabled={!!busy} onChange={event => setRefDraft({ ...refDraft, annotated: event.target.checked })}/>Annotated tag</label>{refDraft.annotated ? <><label htmlFor="tag-message">Annotation message</label><textarea id="tag-message" rows={4} disabled={!!busy} value={refDraft.message} onChange={event => setRefDraft({ ...refDraft, message: event.target.value })}/><p className="branch-explanation">Uses configured identity and tag signing. Interactive signing prompts are unavailable.</p></> : <p className="branch-explanation">Creates an unsigned lightweight tag at the displayed commit.</p>}</>}
        {refDraft.action === 'delete-branch' && <p className="delete-warning">Delete the local branch <strong>{refDraft.original}</strong>? Git requires it merged into its configured upstream or HEAD. The current branch and branches used by another worktree cannot be deleted here. Working files stay in place.</p>}
        {refDraft.action === 'delete-tag' && <p className="delete-warning">Delete the local tag <strong>{refDraft.original}</strong>? Its annotation/signature reference will be removed locally. Remote tags stay unchanged.</p>}
        {refError && <p className="branch-dialog-error" role="alert">{refError}</p>}
        {staleRef && <p className="branch-dialog-error" role="alert">The source branch, HEAD or selected reference changed. Cancel and review the refreshed repository.</p>}
        {refDraft.action === 'rename-branch' && refDraft.original !== repo?.branch && <button type="button" disabled={cannotRebase || staleRef} onClick={() => beginRebase({ name: refDraft.original, oid: refDraft.oid, kind: 'commit' })}>Rebase {repo?.branch} onto {refDraft.original}…</button>}
        {refDraft.action === 'rename-branch' && refDraft.original !== repo?.branch && <button type="button" disabled={cannotMerge || staleRef} onClick={() => beginMerge({ name: refDraft.original, oid: refDraft.oid, kind: 'commit' })}>Merge into {repo?.branch}…</button>}
        {refDraft.action === 'rename-branch' && refDraft.original !== repo?.branch && <button type="button"
          disabled={cannotRebase || staleRef} onClick={() => beginCherryPick([refDraft.oid], refDraft.original)}>
          Cherry-pick head of {refDraft.original}…
        </button>}
        <div className="branch-dialog-actions">{refDraft.action === 'rename-branch' && <button type="button" className="delete-link" disabled={!!busy || refDraft.original === repo?.branch || staleRef} onClick={() => { setRefError(''); setRefDraft({ ...refDraft, action: 'delete-branch' }); }}>Delete branch…</button>}<button type="button" disabled={!!busy} onClick={() => setRefDraft(null)}>Cancel</button><button type="submit" className={refDeleting ? 'danger-button' : 'accent-button'} disabled={!!busy || staleRef || (refNeedsName && !refDraft.name.trim()) || (refDraft.action === 'rename-branch' && refDraft.name === refDraft.original) || (refDraft.action === 'create-tag' && refDraft.annotated && !refDraft.message.trim())}>{busy ? 'Working…' : refDraft.action === 'checkout-commit' ? 'Check out detached HEAD' : refDraft.action === 'rename-branch' ? 'Rename branch' : refDraft.action === 'create-tag' ? 'Create tag' : refDraft.action === 'delete-tag' ? 'Delete local tag' : 'Delete local branch'}</button></div>
      </form>}
    </dialog>
    <dialog ref={resolutionDialog} className="branch-dialog conflict-dialog" onCancel={event => { event.preventDefault(); if (!busy) setResolution(null); }} aria-labelledby="conflict-title">
      {resolution && <><div className="conflict-tools conflict-heading"><h2 id="conflict-title">Resolve {resolution.file}</h2><button autoFocus disabled={!!busy} onClick={() => setResolution(null)}>Close editor</button></div>
        {busy && <p role="status">{busy}</p>}
        {conflictError && <div className="branch-dialog-error" role="alert">{conflictError} <button disabled={!!busy} onClick={() => void openConflict(resolution.file)}>Reload conflict</button></div>}
        {resolution.view && <ConflictEditor key={`${resolution.file}:${resolution.view.revision}`} view={resolution.view} paths={repo?.files.filter(isConflict).map(file => file.path) ?? []} busy={!!busy} onOpen={file => void openConflict(file)} onResolve={(action, value) => void applyMergeStep(action, value)}/>}
      </>}
    </dialog>
    <dialog ref={finishDialog} className="branch-dialog" onCancel={event => { event.preventDefault(); if (!busy) setFinish(null); }} aria-labelledby="finish-title">
      {finish && <><h2 id="finish-title">Finish merge into {finish.identity.branch}</h2>
        <p>Incoming commit <code>{finish.identity.merge}</code></p>
        {busy && <p role="status">{busy}</p>}
        {finish.review && <><h3>Staged changes</h3><pre className="merge-review-text">{finish.review.summary || 'No file changes relative to current HEAD.'}</pre><h3>Pending merge message</h3><pre className="merge-review-text">{finish.review.message}</pre><p>Git uses the configured hooks and signing. Unstaged changes stay outside the commit.</p></>}
        {conflictError && <p className="branch-dialog-error" role="alert">{conflictError}</p>}
        <div className="branch-dialog-actions"><button autoFocus disabled={!!busy} onClick={() => setFinish(null)}>Cancel</button><button className="accent-button" disabled={!!busy || !finish.review || hasConflicts} onClick={() => void applyMergeStep()}>Create merge commit</button></div>
      </>}
    </dialog>
    <dialog ref={mergeDialog} className="branch-dialog" onCancel={event => { event.preventDefault(); if (!busy) setMergeDraft(null); }} aria-labelledby="merge-dialog-title">
      {mergeDraft && <form onSubmit={event => { event.preventDefault(); void mergeBranch(); }}>
        <h2 id="merge-dialog-title">{mergeDraft.abort ? 'Abort pending merge' : `Merge into ${mergeDraft.branch}`}</h2>
        <p>{mergeDraft.abort ? 'Pending incoming commit' : mergeDraft.label}<br/><code>{mergeDraft.target}</code></p>
        <p>Current branch: <strong>{mergeDraft.branch}</strong><br/><code>{mergeDraft.head}</code></p>
        {mergeDraft.abort ? <p className="delete-warning">Abort this merge? Git will try to restore the pre-merge tracked state. This discards edits made to resolve this merge. Review any work you need to save before continuing.</p> : <>
          <label htmlFor="merge-mode">Merge mode</label>
          <select id="merge-mode" disabled={!!busy} value={mergeDraft.mode} onChange={event => setMergeDraft({ ...mergeDraft, mode: event.target.value as MergeMode })}>
            <option value="normal">Merge (fast-forward when possible)</option>
            <option value="merge-commit">Always create a merge commit</option>
            <option value="squash">Squash into staged changes</option>
          </select>
          {mergeDraft.mode === 'squash' ? <p className="branch-explanation">Stages the combined result without a commit. Review Working changes and commit when ready. Conflicting squashes are refused before changing your index or working files.</p> : <><label htmlFor="merge-message">Merge commit message</label><textarea id="merge-message" rows={3} disabled={!!busy} value={mergeDraft.message} onChange={event => setMergeDraft({ ...mergeDraft, message: event.target.value })}/><p className="branch-explanation">Fast-forward merges do not create a commit or use this message. Other merges use configured identity, hooks and signing. Conflicts leave a pending merge you can inspect or abort.</p></>}
          <p className="branch-explanation">Requires a clean tracked index and working tree. No automatic stash. Git protects untracked and ignored files from overwrite.</p>
        </>}
        {mergeError && <p className="branch-dialog-error" role="alert">{mergeError}</p>}
        {staleMerge && <p className="branch-dialog-error" role="alert">The repository, branch, HEAD or pending merge changed. Cancel and review refreshed state.</p>}
        <div className="branch-dialog-actions"><button type="button" autoFocus disabled={!!busy} onClick={() => setMergeDraft(null)}>Cancel</button><button type="submit" className={mergeDraft.abort ? 'danger-button' : 'accent-button'} disabled={!!busy || staleMerge || (!mergeDraft.abort && mergeDraft.mode !== 'squash' && !mergeDraft.message.trim())}>{busy ? 'Working…' : mergeDraft.abort ? 'Abort merge' : mergeDraft.mode === 'squash' ? 'Squash into staging' : 'Merge'}</button></div>
      </form>}
    </dialog>
    {rebaseDraft?.action === 'squash' && <SquashDialog draft={rebaseDraft} busy={!!busy}
      stale={rebaseDraft.path !== repo?.path || rebaseDraft.head !== repo?.head || rebaseDraft.branch !== repo?.branch || !!repo?.rebase}
      onCancel={() => setRebaseDraft(null)} onApply={message => void applyRebase(null, null, message)}/>}
    {rebaseDraft && rebaseDraft.action !== 'squash' && <RebaseDialog draft={rebaseDraft} commits={repo?.commits ?? []} busy={!!busy} onCancel={() => setRebaseDraft(null)} onApply={(pivot, plan) => void applyRebase(pivot, plan)}/>}
    {repo && stashDialog && <StashDialog path={repo.path} creating={stashDialog === 'create'}
      busy={!!busy} blocked={historyUnavailable} onClose={() => setStashDialog(null)} onAction={action => void changeStash(action)} onToolAction={runRepositoryTool}/>}
    {historyDraft && <HistoryDialog draft={historyDraft} busy={!!busy} trackedChanges={trackedChanges}
      stale={historyDraft.target.path !== repo?.path || historyDraft.target.head !== repo?.head || historyDraft.target.branch !== repo?.branch || !!repo?.merge_head || !!repo?.rebase || !!repo?.revert_head}
      onCancel={() => setHistoryDraft(null)} onApply={action => void applyHistory(action)}/>}
    {preferences.statusBar && <footer><div><span className="footer-dot"/>{busy || (watching ? 'Live repository checks are running' : 'Ready')}<span className="footer-separator">/</span><Icon name="branch" size={12}/>{repo?.branch || 'No repository'}</div><div>{repo?.files.length ?? 0} changed files</div></footer>}
    {tool && <RepositoryTools repo={repo} initial={tool} selected={commitSelection.length ? commitSelection : selectedCommit ? [selectedCommit.sha] : []}
      isBusy={!!busy} onClose={() => setTool(null)} onRun={runRepositoryTool} onOpen={value => { setTool(null); void load(value); }}/>}
    {showSearch && repo && <CommitSearch path={repo.path} onClose={() => setShowSearch(false)}
      onSelect={commit => { setShowSearch(false); setTab('history'); void inspectCommit(commit); }}/>}
    {showPreferences && <PreferencesDialog preferences={preferences} onChange={updatePreferences} onClose={() => setShowPreferences(false)}/>}
  </div>;
}
createRoot(document.getElementById('root')!).render(<App/>);
