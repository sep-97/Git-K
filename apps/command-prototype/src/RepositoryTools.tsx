import { invoke } from '@tauri-apps/api/core';
import { useEffect, useRef, useState, type ReactNode } from 'react';

export type ToolTarget = { path: string; head: string; branch: string };
type Item = { name: string; detail: string; oid?: string };
export type ToolRepository = ToolTarget & {
  branches: { name: string }[];
  tags: { name: string; oid: string }[];
  files: { path: string; state: string; previous: string | null }[];
};

type Query = { action: string; [field: string]: string | string[] };
export type ToolAction = { action: string; [field: string]: string | boolean | string[] };
type Run = (action: ToolAction) => Promise<string>;

export function toolQuery<T = string>(path: string, query: Query): Promise<T> {
  return invoke<T>('repository_tool_query', { path, query });
}

export function ToolDialog({ title, busy, onClose, children }: {
  title: string; busy?: boolean; onClose: () => void; children: ReactNode;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  useEffect(() => { dialog.current?.showModal(); }, []);
  return <dialog ref={dialog} className="branch-dialog tool-dialog" aria-labelledby="tool-title"
    onCancel={event => { event.preventDefault(); if (!busy) onClose(); }}>
    <div className="tool-dialog-heading"><h2 id="tool-title">{title}</h2><button disabled={busy} onClick={onClose}>Close</button></div>
    {children}
  </dialog>;
}

function Field({ label, value, onChange, children, placeholder }: {
  label: string; value: string; onChange: (value: string) => void; children?: ReactNode; placeholder?: string;
}) {
  return <label className="tool-field">{label}{children ?
    <select value={value} onChange={event => onChange(event.target.value)}>{children}</select> :
    <input value={value} placeholder={placeholder} onChange={event => onChange(event.target.value)} />}
  </label>;
}

function Choose({ label, items, value, onChange }: { label: string; items: Item[]; value: string; onChange: (value: string) => void }) {
  return <Field label={label} value={value} onChange={onChange}>
    <option value="">Select {label.toLowerCase()}</option>
    {items.map(item => <option value={item.name} key={item.name}>{item.name}</option>)}
  </Field>;
}

function Checks({ items, selected, onChange }: { items: Item[]; selected: string[]; onChange: (files: string[]) => void }) {
  return <div className="historical-files">{items.map(item => <label key={item.name}>
    <input type="checkbox" checked={selected.includes(item.name)} onChange={event => onChange(event.target.checked ? [...selected, item.name] : selected.filter(file => file !== item.name))}/>{item.name}
  </label>)}</div>;
}

const tools = [
  ['init', 'Initialize repository'], ['clone', 'Clone repository'], ['stash-files', 'Stash selected files'],
  ['remotes', 'Remotes and synchronization'], ['tags', 'Remote tags'], ['worktrees', 'Linked worktrees'],
  ['submodules', 'Submodules'], ['inspect', 'Compare commits and inspect files'], ['patches', 'Patch files'],
  ['identity', 'Commit identity'], ['config', 'Repository Git settings'],
] as const;
export type Tool = typeof tools[number][0];

export function RepositoryTools({ repo, initial, selected, onClose, onRun, onOpen, isBusy }: {
  repo: ToolRepository | null; initial: Tool; selected: string[]; onClose: () => void;
  onRun: Run; onOpen: (path: string) => void; isBusy: boolean;
}) {
  const [tool, setTool] = useState(initial);
  return <ToolDialog title="Repository tools" busy={isBusy} onClose={onClose}>
    <Field label="Workflow" value={tool} onChange={value => { if (!isBusy) setTool(value as Tool); }}>
      {tools.map(([key, title]) => <option key={key} value={key} disabled={!repo && key !== 'clone' && key !== 'init'}>{title}</option>)}
    </Field>
    <ToolForm key={`${repo?.path ?? ''}:${tool}`} tool={tool} repo={repo} selected={selected} onRun={onRun} onOpen={onOpen}/>
  </ToolDialog>;
}

function ToolForm({ tool, repo, selected, onRun, onOpen }: {
  tool: Tool; repo: ToolRepository | null; selected: string[]; onRun: Run; onOpen: (path: string) => void;
}) {
  const [items, setItems] = useState<Item[]>([]);
  const [extra, setExtra] = useState<Item[]>([]);
  const [files, setFiles] = useState<string[]>([]);
  const [folder, setFolder] = useState('');
  const [branch, setBranch] = useState(tool === 'init' ? 'main' : repo?.branch === 'Detached HEAD' ? '' : repo?.branch ?? '');
  const [createBranch, setCreateBranch] = useState(true);
  const [entry, setEntry] = useState('');
  const [remoteTag, setRemoteTag] = useState('');
  const [localTag, setLocalTag] = useState('');
  const [value, setValue] = useState('');
  const [source, setSource] = useState('');
  const [template, setTemplate] = useState('empty');
  const [strategy, setStrategy] = useState('repository-default');
  const [base, setBase] = useState(selected.length === 2 ? selected[0] : '');
  const [tip, setTip] = useState(selected.at(-1) || repo?.head || '');
  const [output, setOutput] = useState('');
  const [error, setError] = useState('');
  const [pending, setPending] = useState(false);
  const [review, setReview] = useState<{ label: string; action: ToolAction } | null>(null);
  const readEpoch = useRef(0);
  const path = repo?.path;
  const group = tool === 'tags' ? 'remotes' : ['remotes', 'worktrees', 'submodules', 'identity', 'config'].includes(tool) ? tool : '';
  const current = items.find(item => item.name === entry);

  async function loadItems() {
    if (!path || !group) return;
    const epoch = ++readEpoch.current;
    try {
      const next = await toolQuery<Item[]>(path, { action: group });
      if (epoch !== readEpoch.current) return;
      setItems(next);
      if (tool === 'remotes' || tool === 'tags') setEntry(previous => next.some(item => item.name === previous) ? previous : next.find(item => item.name === 'origin')?.name ?? next[0]?.name ?? '');
    } catch (reason) { if (epoch === readEpoch.current) setError(String(reason)); }
  }
  useEffect(() => { void loadItems(); return () => { readEpoch.current++; }; }, [path, group]);

  async function query<T>(query: Query, accept: (result: T) => void) {
    if (!path) return;
    setError(''); setOutput(''); setPending(true);
    try { accept(await toolQuery<T>(path, query)); }
    catch (reason) { setError(String(reason)); }
    finally { setPending(false); }
  }

  async function apply() {
    if (!review) return;
    const { action } = review;
    setPending(true); setReview(null); setError(''); setOutput('');
    try {
      const result = await onRun(action);
      setOutput(result);
      if (action.action === 'stash-files') setFiles([]);
      if (action.action === 'delete-remote-tag' || action.action === 'push-tag') { setExtra([]); setRemoteTag(''); }
      await loadItems();
    } catch (reason) { setError(String(reason)); }
    finally { setPending(false); }
  }

  const write = (label: string, action: ToolAction, disabled = false, confirmation = label) =>
    <button type="button" disabled={disabled || pending} onClick={() => setReview({ label: confirmation, action })}>{label}</button>;
  const read = (label: string, data: Query, disabled = false) =>
    <button type="button" disabled={disabled || pending} onClick={() => void query<string>(data, setOutput)}>{label}</button>;
  const changeEntry = (next: string) => { setEntry(next); setExtra([]); setOutput(''); setRemoteTag(''); };
  const destination = <Field label="Destination folder" value={folder} onChange={setFolder} placeholder="Absolute path"/>;
  const remoteChoice = <Choose label="Remote" value={entry} onChange={changeEntry} items={items}/>;
  const remoteUrl = <Field label="Repository URL or absolute local path" value={source} onChange={setSource}/>;
  const compareFields = <div className="tool-fields">
    <Field label="Base commit ID" value={base} onChange={setBase}/><Field label="Target commit ID" value={tip} onChange={setTip}/>
  </div>;
  const branchField = <Field label="Branch name" value={branch} onChange={setBranch}/>;
  const chosenRemoteTag = extra.find(item => item.name === remoteTag);
  const chosenLocalTag = repo?.tags.find(item => item.name === localTag);
  const gitSettings = tool === 'identity'
    ? [['user.name', 'name', 'Author name'], ['user.email', 'email', 'Author email']]
    : [['fetch.prune', 'prune', 'Prune on fetch'], ['pull.ff', 'fast-forward', 'Pull fast-forward preference']];

  return <>
    <fieldset className="tool-form" disabled={pending || !!review}>
      {tool === 'init' && <>{destination}{branchField}
        <Field label="Ignore template" value={template} onChange={setTemplate}>
          <option value="empty">Empty</option><option value="rust">Rust</option><option value="node">Node.js</option>
        </Field>
        {write('Initialize and open', { action: 'init', folder, branch, template }, !folder || !branch, `Initialize a Git repository at ${folder}?`)}
      </>}
      {tool === 'clone' && <>{remoteUrl}{destination}
        {write('Clone and open', { action: 'clone', folder, source }, !folder || !source, `Clone ${source} into ${folder}?`)}
      </>}
      {tool === 'stash-files' && <>
        <Field label="Stash name" value={value} onChange={setValue}/>
        <p>Choose tracked files to stash. Unselected edits stay in place.</p>
        <Checks items={(repo?.files ?? []).filter(file => file.state !== '??' && !file.previous).map(file => ({ name: file.path, detail: file.state }))} selected={files} onChange={setFiles}/>
        {write('Stash selected', { action: 'stash-files', name: value, files }, !files.length || !value.trim(), `Stash changes in ${files.length} selected file${files.length === 1 ? '' : 's'}?`)}
      </>}
      {tool === 'remotes' && <>
        {remoteChoice}{current && <dl className="tool-metadata"><dt>Remote URL</dt><dd>{current.detail}</dd></dl>}
        <div className="tool-actions">
          {write('Fetch', { action: 'fetch', remote: entry }, !entry, `Fetch branch references from ${entry}?`)}
          {read('Check ahead and behind', { action: 'divergence', remote: entry, branch }, !entry || !branch || !repo?.head)}
          {write('Push', { action: 'push', remote: entry, branch }, !entry || !branch || !repo?.head, `Push the current commit to ${entry}/${branch}?`)}
          {write('Pull', { action: 'pull', remote: entry, branch, strategy }, !entry || !branch || !repo?.head, `Fetch ${entry}/${branch} and integrate it into ${repo?.branch}?`)}
        </div>
        <div className="tool-fields">{branchField}
          <Field label="Pull strategy" value={strategy} onChange={setStrategy}>
            <option value="repository-default">Repository preference</option><option value="fast-forward">Fast-forward only</option><option value="merge">Merge if needed</option>
          </Field>
        </div>
        <details><summary>Manage remote configuration</summary>
          <Field label="New remote name" value={value} onChange={setValue}/>{remoteUrl}
          <div className="tool-actions">
            {write('Add remote', { action: 'add-remote', name: value, url: source }, !value || !source, `Add ${value} as a remote?`)}
            {write('Update selected URL', { action: 'update-remote', name: entry, previous: current?.oid ?? '', url: source }, !current?.oid || !source, `Change the fetch URL for ${entry}?`)}
            {write('Remove selected remote', { action: 'remove-remote', name: entry, previous: current?.oid ?? '' }, !current?.oid, `Remove ${entry} and its local tracking references?`)}
          </div>
        </details>
      </>}
      {tool === 'tags' && <>
        {remoteChoice}
        <div className="tool-actions"><button disabled={!entry} onClick={() => void query<Item[]>({ action: 'remote-tags', remote: entry }, list => {
          setExtra(list); setRemoteTag(''); if (!list.length) setOutput('This remote has no tags.');
        })}>Load remote tags</button></div>
        <Choose label="Local tag" items={(repo?.tags ?? []).map(tag => ({ ...tag, detail: tag.oid }))} onChange={setLocalTag} value={localTag}/>
        {write('Push tag', { action: 'push-tag', remote: entry, name: localTag, oid: chosenLocalTag?.oid ?? '' }, !entry || !chosenLocalTag, `Push ${localTag} to ${entry}?`)}
        <Choose label="Remote tag" items={extra} onChange={setRemoteTag} value={remoteTag}/>
        {chosenRemoteTag && <p><code>{chosenRemoteTag.oid}</code></p>}
        {write('Delete remote tag', { action: 'delete-remote-tag', remote: entry, name: remoteTag, oid: chosenRemoteTag?.oid ?? '' }, !entry || !chosenRemoteTag, `Delete tag ${remoteTag} from ${entry}?`)}
      </>}
      {tool === 'worktrees' && <>
        <Choose label="Worktree" items={items} value={entry} onChange={setEntry}/>
        {current && <p>{current.detail} <code>{current.oid?.slice(0, 12)}</code></p>}
        <div className="tool-actions"><button disabled={!current} onClick={() => onOpen(entry)}>Open worktree</button>
          {write('Remove worktree', { action: 'remove-worktree', folder: entry }, !current || current === items[0] || entry === repo?.path, `Remove clean linked worktree ${entry}?`)}
        </div>
        {destination}
        <label className="tool-checkbox"><input type="checkbox" checked={createBranch} onChange={event => { setCreateBranch(event.target.checked); setBranch(''); }}/> Create a branch at the current commit</label>
        {createBranch ? branchField : <Choose label="Existing branch" items={(repo?.branches ?? []).filter(item => item.name !== repo?.branch).map(item => ({ name: item.name, detail: '' }))} value={branch} onChange={setBranch}/>}
        {write('Add worktree', { action: 'add-worktree', folder, branch, create: createBranch }, !folder || !branch || !repo?.head, `Create a linked worktree for ${branch} at ${folder}?`)}
      </>}
      {tool === 'submodules' && <>
        <Choose label="Submodule" items={items} value={entry} onChange={setEntry}/>
        {current && <p>{current.detail} · Recorded commit <code>{current.oid}</code></p>}
        <div className="tool-actions">
          {write('Initialize or update', { action: 'update-submodule', file: entry }, !current, `Check out the repository's recorded commit for ${entry}?`)}
          <button disabled={current?.detail !== 'Initialized'} onClick={() => onOpen(`${path}/${entry}`)}>Open submodule</button>
        </div>
        <details><summary>Add a submodule</summary>{remoteUrl}
          <Field label="Submodule path" value={folder} onChange={setFolder} placeholder="Relative to this repository"/>
          {write('Add and stage submodule', { action: 'add-submodule', source, file: folder }, !source || !folder, `Add the submodule at ${folder} and stage its reference?`)}
        </details>
      </>}
      {tool === 'inspect' && <>{compareFields}
        <div className="tool-actions">
          {read('Compare commits', { action: 'compare', base, tip }, !base || !tip)}
          <button disabled={!tip} onClick={() => { setExtra([]); setEntry(''); void query<Item[]>({ action: 'files', oid: tip }, setExtra); }}>Load files at target</button>
        </div>
        <Choose label="Historical file" items={extra} value={entry} onChange={setEntry}/>
        <div className="tool-actions">
          {read('Show file history', { action: 'file-history', file: entry, oid: tip }, !entry || !tip)}
          {read('Show blame at target', { action: 'blame', oid: tip, file: entry }, !entry || !tip)}
        </div>
      </>}
      {tool === 'patches' && <>{compareFields}
        <Field label="Patch file" value={folder} onChange={setFolder} placeholder="Absolute path to a .patch file"/>
        <div className="tool-actions">
          {write('Export patch', { action: 'export-patch', file: folder, base, tip }, !folder || !base || !tip, `Save the changes between the two commits to ${folder}?`)}
          {read('Check patch', { action: 'check-patch', file: folder }, !folder)}
          {write('Apply and stage patch', { action: 'apply-patch', file: folder }, !folder, `Apply and stage the changes in ${folder}?`)}
        </div>
      </>}
      {(tool === 'identity' || tool === 'config') && <>
        {gitSettings.map(([name, key, label]) => <ConfigRow key={key} label={label} setting={items.find(item => item.name === name)} configKey={key} write={write}/>)}
      </>}
    </fieldset>
    {review && <section className="tool-review" aria-label="Review Git action">
      <p>{review.label}</p><div className="tool-actions"><button onClick={() => setReview(null)}>Cancel</button><button className="accent-button" onClick={() => void apply()}>Confirm</button></div>
    </section>}
    {pending && <p role="status">Running Git…</p>}
    {error && <p role="alert" className="branch-dialog-error">{error}</p>}
    {output && <pre className="tool-output" role="status">{output}</pre>}
  </>;
}

function ConfigRow({ label, setting, configKey, write }: {
  label: string; setting?: Item; configKey: string;
  write: (label: string, action: ToolAction, disabled?: boolean, confirmation?: string) => ReactNode;
}) {
  const [value, setValue] = useState('');
  useEffect(() => setValue(setting?.detail ?? ''), [setting?.detail]);
  const key = configKey;
  return <section className="tool-config">
    <Field label={label} value={value} onChange={setValue}>
      {key === 'prune' || key === 'fast-forward' ? <>
        <option value="">Use inherited setting</option>
        {key === 'fast-forward' && <option value="only">Fast-forward only</option>}
        <option value="true">{key === 'prune' ? 'Prune stale tracking refs' : 'Fast-forward when possible'}</option>
        <option value="false">{key === 'prune' ? 'Keep stale tracking refs' : 'Always create a merge commit'}</option>
      </> : undefined}
    </Field>
    <p>Effective value: {setting?.oid || 'Git default'}</p>
    {write(`Save ${label.toLowerCase()}`, { action: 'set-config', key, value }, !setting || value === setting.detail)}
  </section>;
}

export function RestoreStashFiles({ path, oid, disabled, onRun }: { path: string; oid: string; disabled: boolean; onRun: Run }) {
  const [items, setItems] = useState<Item[]>([]);
  const [selected, setSelected] = useState<string[]>([]);
  const [open, setOpen] = useState(false);
  const [pending, setPending] = useState(false);
  const [message, setMessage] = useState('');
  const [failed, setFailed] = useState(false);
  async function load() {
    setFailed(false); setMessage(''); setPending(true);
    try { setItems(await toolQuery<Item[]>(path, { action: 'stash-files', oid })); setOpen(true); }
    catch (error) { setFailed(true); setMessage(String(error)); }
    finally { setPending(false); }
  }
  async function restore() {
    setFailed(false); setMessage(''); setPending(true);
    try { setMessage(await onRun({ action: 'restore-stash-files', oid, files: selected })); setSelected([]); }
    catch (error) { setFailed(true); setMessage(String(error)); }
    finally { setPending(false); }
  }
  return <div className="tool-stash-files">
    {!open ? <button type="button" disabled={disabled || pending} onClick={() => void load()}>Restore selected files…</button> : <>
      <p>Restore the saved versions of selected files and stage them. The stash stays available.</p>
      <Checks items={items} selected={selected} onChange={setSelected}/>
      {items.length ? <button type="button" disabled={!selected.length || disabled || pending} onClick={() => void restore()}>Restore and stage selected</button> : <p>No tracked files are available to restore.</p>}
    </>}
    {message && <p role={failed ? 'alert' : 'status'}>{message}</p>}
  </div>;
}
