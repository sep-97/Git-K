import { useEffect, useState } from 'react';
import { ToolDialog, toolQuery } from './RepositoryTools';

type Commit = { sha: string; subject: string };
type Result = { name: string; detail: string; oid?: string };
type Visibility = { pinned: Commit[]; hidden: string[]; solo: string };
const initialVisibility: Visibility = { pinned: [], hidden: [], solo: '' };

function readVisibility(path: string): Visibility {
  try { return { ...initialVisibility, ...JSON.parse(localStorage.getItem(`git-k.graph.${path}`) ?? '{}') }; }
  catch { return initialVisibility; }
}

export function useGraphVisibility(path: string, branches: { name: string; oid: string }[]) {
  const [stored, setStored] = useState<{ path: string; value: Visibility }>({ path: '', value: initialVisibility });
  const [reachable, setReachable] = useState<{ key: string; show: Set<string> | null; hide: Set<string> } | null>(null);
  const [error, setError] = useState('');
  const visibility = stored.path === path ? stored.value : readVisibility(path);
  const hidden = visibility.hidden.filter(name => branches.some(branch => branch.name === name));
  const solo = branches.some(branch => branch.name === visibility.solo) ? visibility.solo : '';
  const key = JSON.stringify([path, branches.map(branch => [branch.name, branch.oid]), hidden, solo]);
  const current = reachable?.key === key ? reachable : null;

  function update(value: Visibility) {
    setStored({ path, value });
    try { localStorage.setItem(`git-k.graph.${path}`, JSON.stringify(value)); }
    catch { /* The preference still applies for this session. */ }
  }
  useEffect(() => {
    setError('');
    if (!path || (!hidden.length && !solo)) return;
    let active = true;
    const names = solo ? [solo] : branches.map(branch => branch.name);
    void toolQuery<Result[]>(path, { action: 'branch-history', include: names.filter(name => !hidden.includes(name) || !!solo), exclude: solo ? [] : hidden })
      .then(items => {
        if (!active) return;
        setReachable({ key, show: solo ? new Set(items.map(item => item.name)) : null, hide: new Set(solo ? [] : items.map(item => item.name)) });
      }, reason => { if (active) setError(String(reason)); });
    return () => { active = false; };
  }, [key]);

  return {
    pinned: visibility.pinned,
    hidden,
    solo,
    error,
    loading: !!path && (!!hidden.length || !!solo) && !current && !error,
    visible: (sha: string) => !current || (current.show ? current.show.has(sha) : !current.hide.has(sha)),
    pin(commit: Commit) {
      const pinned = visibility.pinned.some(item => item.sha === commit.sha)
        ? visibility.pinned.filter(item => item.sha !== commit.sha) : [...visibility.pinned, commit];
      update({ ...visibility, pinned });
    },
    setSolo(branch: string) { update({ ...visibility, solo: branch }); },
    setHidden(branch: string, hide: boolean) {
      update({ ...visibility, hidden: hide ? [...hidden, branch] : hidden.filter(name => name !== branch) });
    },
    reset() { update({ ...visibility, hidden: [], solo: '' }); },
  };
}

export function CommitSearch({ path, onClose, onSelect }: { path: string; onClose: () => void; onSelect: (commit: Commit) => void }) {
  const [term, setTerm] = useState('');
  const [results, setResults] = useState<Result[]>([]);
  const [matched, setMatched] = useState('');
  const [cursor, setCursor] = useState(0);
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  async function search() {
    if (!term.trim() || busy) return;
    setBusy(true); setError(''); setResults([]); setMatched(''); setCursor(0);
    try { setResults(await toolQuery<Result[]>(path, { action: 'search', term })); setMatched(term); }
    catch (error) { setError(String(error)); }
    finally { setBusy(false); }
  }
  function select(index: number) {
    const result = results[index];
    if (result?.oid) onSelect({ sha: result.oid, subject: result.name });
  }
  return <ToolDialog title="Search commits" onClose={onClose}>
    <form onSubmit={event => { event.preventDefault(); void search(); }}>
      <label htmlFor="commit-search">Commit message or ID</label>
      <div className="tool-fields search-fields"><input id="commit-search" autoFocus value={term} disabled={busy}
        onChange={event => { setTerm(event.target.value); setMatched(''); setResults([]); }} /><button disabled={!term.trim() || busy}>{busy ? 'Searching…' : 'Search'}</button></div>
    </form>
    {error && <p role="alert">{error}</p>}
    {matched && <p role="status">{results.length ? `${results.length}${results.length >= 100 ? '+' : ''} results for ${matched}` : `No results for ${matched}`}</p>}
    {!!results.length && <>
      <div className="tool-actions"><button onClick={() => setCursor(index => (index + results.length - 1) % results.length)}>Previous match</button>
        <button onClick={() => setCursor(index => (index + 1) % results.length)}>Next match</button>
        <button onClick={() => select(cursor)}>Inspect match {cursor + 1}</button></div>
      <ol className="search-results">{results.map((result, index) => <li key={result.oid}>
        <button aria-current={index === cursor ? 'true' : undefined} onFocus={() => setCursor(index)} onClick={() => select(index)}>
          <code>{result.oid?.slice(0, 10)}</code> {result.name || '(No subject)'}
        </button>
      </li>)}</ol>
    </>}
  </ToolDialog>;
}
