// Browser contract checks use an explicit IPC fixture. Real Git outcomes are
// checked separately by the Rust integration tests against disposable repositories.
const { chromium } = require('playwright');
const assert = require('node:assert/strict');
const { spawn } = require('node:child_process');
const path = require('node:path');

async function run() {
  const root = path.resolve(__dirname, '..');
  const server = spawn(process.execPath, [path.join(root, 'node_modules/vite/bin/vite.js'), '--host', '127.0.0.1', '--port', '1421', '--strictPort'], { cwd: root, stdio: ['ignore', 'pipe', 'pipe'] });
  let serverOutput = ''; let exited = false;
  server.stdout.on('data', value => { serverOutput += value; });
  server.stderr.on('data', value => { serverOutput += value; });
  server.once('exit', () => { exited = true; });
  let browser;
  try {
    let ready = false;
    for (let attempt = 0; attempt < 100; attempt++) {
      if (exited) throw new Error(`Vite stopped: ${serverOutput}`);
      if (serverOutput.includes('http://127.0.0.1:1421')) { ready = true; break; }
      await new Promise(resolve => setTimeout(resolve, 100));
    }
    assert(ready, `Vite did not start: ${serverOutput}`);
    browser = await chromium.launch({ headless: true, ...(process.env.GIT_K_BROWSER ? { executablePath: process.env.GIT_K_BROWSER } : {}) });
    const errors = [];
    async function pageFor(kind = 'clean') {
      const page = await browser.newPage({ viewport: { width: 1400, height: 850 } });
      page.setDefaultTimeout(10000);
      page.on('pageerror', error => errors.push(String(error)));
      await page.addInitScript(({ kind }) => {
        const head = 'a'.repeat(40), incoming = 'b'.repeat(40);
        window.mergeFixture = {
          state: { path: '/merge-ui-fixture', branch: kind === 'detached' ? 'Detached HEAD' : 'main', head, merge_head: '', revert_head: '', files: (kind === 'dirty' || kind === 'tools') ? [{ path: 'draft.txt', state: ' M', previous: null }] : [],
            commits: [{ sha: incoming, parents: [head], subject: 'Incoming topic', author: 'Fixture', age: 'now', refs: 'topic&literal' }, { sha: head, parents: [], subject: 'Current history', author: 'Fixture', age: 'now', refs: 'main' }],
            branches: [{ name: 'main', oid: head, kind: 'commit' }, { name: 'topic&literal', oid: incoming, kind: 'commit' }], tags: [] },
          requests: [], rebases: [], steps: [], history: [], behavior: kind, panel: [],
        };
        if (kind.startsWith('cherry-pick') || kind.startsWith('squash-selection')) {
          window.mergeFixture.state.commits.unshift({
            sha: 'e'.repeat(40), parents: [incoming], subject: 'Follow-up topic',
            author: 'Fixture', age: 'now', refs: '',
          });
        }
        if (kind.startsWith('squash-selection')) {
          const tip = 'f'.repeat(40);
          window.mergeFixture.state.head = tip;
          window.mergeFixture.state.branches[0].oid = tip;
          window.mergeFixture.state.commits.unshift({
            sha: tip, parents: ['e'.repeat(40)], subject: 'Keep later commit',
            author: 'Fixture', age: 'now', refs: 'main',
          });
        }
        window.__TAURI_INTERNALS__ = { invoke: async (command, args) => {
          const fixture = window.mergeFixture;
          if (command === 'initial_path') return fixture.state.path;
          if (command === 'journal') {
            if (kind !== 'tools' || args.after) return [];
            return [
              { seq: 1, operation: 1, timestamp: 100, kind: 'command', text: 'git fetch origin' },
              { seq: 2, operation: 1, timestamp: 100, kind: 'context', text: fixture.state.path },
              { seq: 3, operation: 1, timestamp: 100, kind: 'failed', text: 'exit 1' },
              { seq: 4, operation: 2, timestamp: 100, kind: 'command', text: 'git status' },
              { seq: 5, operation: 2, timestamp: 100, kind: 'context', text: '/other-repository' },
              { seq: 6, operation: 2, timestamp: 100, kind: 'completed', text: 'exit 0' },
            ];
          }
          if (command === 'repository_tool_query') {
            switch (args.query.action) {
              case 'remotes': return [{ name: 'origin', detail: '/fixture/remote.git', oid: '/fixture/remote.git' }];
              case 'divergence': return 'Ahead 1 · Behind 2 relative to origin/main';
              case 'branch-history': return [{ name: head, detail: '' }];
              case 'search': return [{ name: 'Current history', detail: head, oid: head }];
              case 'stash-files': return [{ name: 'draft.txt', detail: '' }];
              default: throw Error(`Unexpected repository query: ${args.query.action}`);
            }
          }
          if (command === 'repository_tool_run') {
            (fixture.tools ??= []).push(args);
            return { output: 'Fixture repository tool completed', snapshot: structuredClone(fixture.state), refresh_error: null };
          }
          if (command === 'record_interface') { fixture.panel.push(args.action); return; }
          if (command === 'inspect_commit') return 'Explicit UI fixture commit details';
          if (command === 'open_repository') return structuredClone(fixture.state);
          if (command === 'list_stashes') return [{ selector: 'stash@{0}', oid: incoming, subject: 'On main: Local draft' }];
          if (command === 'inspect_stash') return '+stash patch';
          if (command === 'change_stash') {
            fixture.stash = structuredClone(args);
            return { output: 'Fixture stash result', snapshot: structuredClone(fixture.state), refresh_error: null };
          }
          if (command === 'historical_files') return ['literal [file].txt', 'another.txt'];
          if (command === 'change_history') {
            const request = structuredClone(args.request);
            fixture.history.push(request);
            if (request.action === 'reset') fixture.state.head = request.target.commit;
            if (request.action === 'restore') fixture.state.files = request.files.map(path => ({ path, state: 'M ', previous: null }));
            if (request.action === 'revert') {
              fixture.state.revert_head = request.target.commit;
              fixture.state.files = [{ path: 'file.txt', state: 'UU', previous: null }];
              throw 'Fixture revert conflict';
            }
            return { output: 'Fixture Git result', snapshot: structuredClone(fixture.state), refresh_error: null };
          }
          if (command === 'inspect_conflict') {
            const file = args.file;
            if (file === 'binary.dat') return { file, revision: 'binary-1', current_exists: true, incoming_exists: true, current: null, incoming: null, output: null, marker_size: 7, external_tool: 'fixture', can_take_side: true };
            return { file, revision: 'text-1', current_exists: true, incoming_exists: true, current: 'current', incoming: 'incoming', output: 'header\n<<<<<<< HEAD\ncurrent\n||||||| base\noriginal\n=======\nincoming\n>>>>>>> topic\nfooter\n', marker_size: 7, external_tool: null, can_take_side: true };
          }
          if (command === 'review_pending_merge') return { revision: 'index-1', summary: 'file.txt | 1 +', message: 'Merge fixture' };
          if (command === 'apply_conflict' || command === 'complete_pending_merge') {
            fixture.steps.push(structuredClone(args));
            if (command === 'apply_conflict') {
              if (args.value === 'fail') throw 'Fixture index lock';
              fixture.state.files = fixture.state.files.filter(file => file.path !== args.file);
            } else {
              fixture.state.merge_head = ''; fixture.state.head = 'd'.repeat(40);
            }
            return { output: 'Fixture Git result', snapshot: structuredClone(fixture.state), refresh_error: null };
          }
          if (command === 'preview_rebase_plan') {
            if (fixture.behavior === 'plan-error') throw 'Fixture range is incompatible';
            return [
              { oid: head, subject: 'First change', message: 'First change\n\nOriginal body' },
              { oid: 'd'.repeat(40), subject: 'Second change', message: 'Second change' },
            ];
          }
          if (command === 'preview_cherry_pick' || command === 'preview_squash') {
            if (fixture.behavior === 'squash-selection-invalid') throw 'The oldest selected commit must have a parent.';
            const commits = args.request.commits.map(oid => {
              const commit = fixture.state.commits.find(item => item.sha === oid);
              return { oid, parent: commit.parents[0] ?? null, subject: commit.subject, message: commit.subject };
            });
            return command === 'preview_squash' ? { commits, later_commits: 1 } : commits;
          }
          if (command === 'rebase_branch') {
            const request = structuredClone(args.request);
            fixture.rebases.push(request);
            if (request.action === 'start') {
              fixture.state.rebase = { branch_ref: 'refs/heads/main', original: head, onto: request.onto, stopped: head, managed: true, interactive: !!request.plan };
              fixture.state.head = request.onto;
              fixture.state.branch = 'Detached HEAD';
              fixture.state.files = [{ path: 'file.txt', state: 'UU', previous: null }];
              throw 'Fixture rebase conflict';
            }
            if (request.action === 'cherry-pick' && fixture.behavior === 'cherry-pick-conflict') {
              fixture.state.rebase = { branch_ref: 'refs/heads/main', original: head, onto: head, stopped: incoming, managed: true, interactive: true, cherry_pick: true };
              fixture.state.branch = 'Detached HEAD';
              fixture.state.files = [{ path: 'file.txt', state: 'UU', previous: null }];
              throw 'Fixture cherry-pick conflict';
            }
            fixture.state.rebase = null;
            fixture.state.branch = 'main';
            fixture.state.files = [];
            return { output: 'Fixture rebase result', snapshot: structuredClone(fixture.state), refresh_error: null };
          }
          if (command !== 'merge_branch') throw `Unexpected fixture command: ${command}`;
          const request = args.request; fixture.requests.push(structuredClone(request));
          if (request.abort) { fixture.state.merge_head = ''; fixture.state.files = []; }
          else if (['conflict', 'resolve'].includes(fixture.behavior)) {
            fixture.state.merge_head = request.target; fixture.state.files = [{ path: 'file.txt', state: 'UU', previous: null }];
            if (fixture.behavior === 'resolve') fixture.state.files.push({ path: 'binary.dat', state: 'UU', previous: null });
            throw 'Fixture merge conflict';
          } else if (fixture.behavior === 'stale') { fixture.state.head = 'c'.repeat(40); throw 'Fixture source changed'; }
          else if (request.mode === 'squash') { fixture.state.files = [{ path: 'topic.txt', state: 'A ', previous: null }]; }
          else { fixture.state.head = request.target; }
          return { output: 'Explicit UI fixture result', snapshot: fixture.behavior === 'refresh-failure' ? null : structuredClone(fixture.state), refresh_error: fixture.behavior === 'refresh-failure' ? 'Fixture refresh failed' : null };
        }};
      }, { kind });
      await page.goto('http://127.0.0.1:1421');
      await page.getByRole('button', { name: /Incoming topic/ }).click();
      return page;
    }
    const openGraphMerge = page => page.getByRole('button', { name: 'Merge into main…', exact: true }).click();
    const mergeDialog = page => page.getByRole('dialog', { name: 'Merge into main', exact: true });

    let page = await pageFor();
    await openGraphMerge(page);
    await mergeDialog(page).getByRole('button', { name: 'Cancel', exact: true }).click();
    await openGraphMerge(page); await page.keyboard.press('Escape');
    assert.equal(await page.evaluate(() => window.mergeFixture.requests.length), 0);
    await page.getByRole('button', { name: /Action history/ }).click();
    await openGraphMerge(page);
    await mergeDialog(page).getByLabel('Merge mode').selectOption('merge-commit');
    await mergeDialog(page).getByLabel('Merge commit message').fill('Merge "literal" & $(text) — فارسی');
    await mergeDialog(page).getByRole('button', { name: 'Merge', exact: true }).click();
    await page.getByRole('status').filter({ hasText: 'Git completed the merge into main' }).waitFor();
    const submitted = await page.evaluate(() => window.mergeFixture.requests[0]);
    assert.equal(submitted.target, 'b'.repeat(40)); assert.equal(submitted.expected_head, 'a'.repeat(40)); assert.equal(submitted.expected_branch, 'main');
    assert.equal(submitted.mode, 'merge-commit'); assert.equal(submitted.message, 'Merge "literal" & $(text) — فارسی'); assert.equal(submitted.source_branch, null);
    assert.deepEqual(await page.evaluate(() => window.mergeFixture.panel), ['Activity panel collapsed']);
    await page.close();

    page = await pageFor();
    await page.getByRole('button', { name: /Working changes/ }).click();
    await page.getByRole('textbox', { name: 'Commit summary' }).fill('Keep my commit draft');
    await page.getByRole('button', { name: /Commit history/ }).click();
    await page.getByRole('button', { name: 'Manage branch topic&literal', exact: true }).click();
    await page.getByRole('dialog', { name: 'Manage local branch' }).getByRole('button', { name: 'Merge into main…', exact: true }).click();
    assert.equal(await page.locator('dialog[open]').count(), 1);
    await mergeDialog(page).getByLabel('Merge mode').selectOption('squash');
    assert.equal(await mergeDialog(page).getByLabel('Merge commit message').count(), 0);
    await mergeDialog(page).getByRole('button', { name: 'Squash into staging', exact: true }).click();
    await page.getByRole('region', { name: 'Staged files', exact: true }).getByRole('button', { name: 'Inspect staged topic.txt' }).waitFor();
    assert.equal(await page.getByRole('textbox', { name: 'Commit summary' }).inputValue(), 'Keep my commit draft');
    assert.equal(await page.evaluate(() => window.mergeFixture.requests[0].source_branch), 'topic&literal');
    await page.close();

    page = await pageFor('conflict'); await openGraphMerge(page);
    await mergeDialog(page).getByRole('button', { name: 'Merge', exact: true }).click();
    await page.getByRole('button', { name: 'Abort merge…', exact: true }).waitFor();
    assert.equal(await page.locator('dialog[open]').count(), 0);
    assert.equal(await page.getByRole('button', { name: 'Commit staged', exact: true }).isDisabled(), true);
    await page.getByRole('button', { name: 'Abort merge…', exact: true }).click();
    await page.getByRole('dialog', { name: 'Abort pending merge' }).getByRole('button', { name: 'Cancel', exact: true }).click();
    assert.equal(await page.evaluate(() => window.mergeFixture.requests.length), 1);
    await page.getByRole('button', { name: 'Abort merge…', exact: true }).click();
    await page.getByRole('dialog', { name: 'Abort pending merge' }).getByRole('button', { name: 'Abort merge', exact: true }).click();
    await page.getByRole('button', { name: 'Abort merge…', exact: true }).waitFor({ state: 'hidden' });
    const abort = await page.evaluate(() => window.mergeFixture.requests[1]); assert.equal(abort.abort, true); assert.equal(abort.target, 'b'.repeat(40));
    await page.close();

    page = await pageFor('resolve');
    await page.getByRole('button', { name: /Action history/ }).click();
    await openGraphMerge(page);
    await mergeDialog(page).getByRole('button', { name: 'Merge', exact: true }).click();
    assert.equal(await page.getByRole('button', { name: 'Finish merge…' }).isDisabled(), true);
    await page.getByRole('button', { name: 'file.txt', exact: true }).click();
    let editor = page.getByRole('dialog', { name: 'Resolve file.txt' });
    await editor.getByRole('region', { name: 'Current version' }).getByText('current', { exact: true }).waitFor();
    await editor.getByRole('region', { name: 'Incoming version' }).getByText('incoming', { exact: true }).waitFor();
    await editor.getByRole('button', { name: 'Next file' }).click();
    editor = page.getByRole('dialog', { name: 'Resolve binary.dat' });
    await editor.getByText('Text editing is unavailable', { exact: false }).waitFor();
    await editor.getByRole('button', { name: 'Open external tool…' }).click();
    await editor.getByRole('button', { name: 'Cancel action' }).click();
    await editor.getByRole('button', { name: 'Take incoming file' }).click();
    await editor.getByRole('button', { name: 'Apply resolution' }).click();
    await page.getByRole('button', { name: 'file.txt', exact: true }).click();
    editor = page.getByRole('dialog', { name: 'Resolve file.txt' });
    await editor.getByRole('textbox', { name: 'Search output' }).fill('footer');
    await editor.getByRole('button', { name: 'Find next' }).click();
    await editor.getByText(/Match on line/).waitFor();
    const editorOutput = editor.getByRole('textbox', { name: 'Output', exact: true });
    assert.equal(await editorOutput.evaluate(node => node.value.slice(node.selectionStart, node.selectionEnd)), 'footer');
    await editor.getByRole('button', { name: 'Next block' }).click();
    assert.match(await editorOutput.evaluate(node => node.value.slice(node.selectionStart, node.selectionEnd)), /<<<<<<< HEAD/);
    await editor.getByRole('button', { name: 'Use current block' }).click();
    assert.equal(await editorOutput.inputValue(), 'header\ncurrent\nfooter\n');
    await editorOutput.fill('fail');
    await editor.getByRole('button', { name: 'Save and stage output' }).click();
    await editor.getByRole('alert').filter({ hasText: 'Fixture index lock' }).waitFor();
    assert.equal(await editorOutput.inputValue(), 'fail');
    await editorOutput.fill('header\ncombined\nfooter\n');
    await editor.getByRole('button', { name: 'Save and stage output' }).click();
    await page.getByRole('button', { name: 'Finish merge…' }).click();
    const finish = page.getByRole('dialog', { name: 'Finish merge into main' });
    await finish.getByText('Merge fixture', { exact: true }).waitFor();
    await finish.getByRole('button', { name: 'Cancel' }).click();
    await page.getByRole('button', { name: 'Finish merge…' }).click();
    await finish.getByRole('button', { name: 'Create merge commit' }).click();
    await page.getByRole('status').filter({ hasText: 'Git created the merge commit.' }).waitFor();
    const steps = await page.evaluate(() => window.mergeFixture.steps);
    assert.deepEqual(steps.map(step => [step.file, step.action, step.revision, step.value]), [
      ['binary.dat', 'incoming', 'binary-1', null], ['file.txt', 'edit', 'text-1', 'fail'],
      ['file.txt', 'edit', 'text-1', 'header\ncombined\nfooter\n'], [undefined, undefined, 'index-1', undefined],
    ]);
    assert.deepEqual(await page.evaluate(() => window.mergeFixture.panel), ['Activity panel collapsed']);
    await page.close();

    page = await pageFor('stale'); await openGraphMerge(page);
    await mergeDialog(page).getByRole('button', { name: 'Merge', exact: true }).click();
    await mergeDialog(page).getByRole('alert').filter({ hasText: 'Cancel and review refreshed state' }).waitFor();
    assert.equal(await mergeDialog(page).getByRole('button', { name: 'Merge', exact: true }).isDisabled(), true);
    await page.keyboard.press('Escape'); await page.close();

    page = await pageFor('refresh-failure'); await openGraphMerge(page);
    await mergeDialog(page).getByRole('button', { name: 'Merge', exact: true }).click();
    await page.getByRole('alert').filter({ hasText: 'succeeded, but refreshing failed' }).waitFor();
    assert.equal(await page.locator('dialog[open]').count(), 0);
    assert.equal(await page.getByRole('button', { name: 'New branch', exact: true }).isDisabled(), true);
    await page.close();

    for (const kind of ['dirty', 'detached']) {
      page = await pageFor(kind);
      assert.equal(await page.getByRole('button', { name: /Merge into .*…/ }).isDisabled(), true);
      await page.close();
    }
    page = await pageFor();
    await page.getByRole('button', { name: 'Rebase main onto this commit…' }).click();
    const rebaseDialog = page => page.getByRole('dialog', { name: 'Start rebase' });
    let startRebase = rebaseDialog(page);
    await startRebase.waitFor();
    assert.match(await startRebase.textContent(), /b{40}/);
    await page.keyboard.press('Escape');
    assert.equal(await page.evaluate(() => window.mergeFixture.rebases.length), 0);
    await page.getByRole('button', { name: 'Manage branch topic&literal' }).click();
    await page.getByRole('button', { name: 'Rebase main onto topic&literal…' }).click();
    await startRebase.getByRole('button', { name: 'Start rebase', exact: true }).click();
    await page.getByRole('status').filter({ hasText: 'Rebase in progress on main' }).waitFor();
    assert.equal(await page.getByRole('button', { name: 'Continue rebase…' }).isDisabled(), true);
    await page.getByRole('button', { name: 'Abort rebase…' }).click();
    const abortRebase = page.getByRole('dialog', { name: 'Abort rebase' });
    await abortRebase.getByRole('button', { name: 'Cancel' }).click();
    await page.getByRole('button', { name: 'file.txt', exact: true }).click();
    const rebaseEditor = page.getByRole('dialog', { name: 'Resolve file.txt' });
    await rebaseEditor.getByRole('textbox', { name: 'Output', exact: true }).fill('Resolved rebase\n');
    await rebaseEditor.getByRole('button', { name: 'Save and stage output' }).click();
    await page.getByRole('button', { name: 'Continue rebase…' }).click();
    await page.getByRole('dialog', { name: 'Continue rebase' }).getByRole('button', { name: 'Continue rebase', exact: true }).click();
    await page.getByRole('status').filter({ hasText: 'Git completed the rebase.' }).waitFor();
    const rebases = await page.evaluate(() => window.mergeFixture.rebases);
    assert.deepEqual(rebases.map(request => request.action), ['start', 'continue']);
    assert.equal(rebases[0].source, 'topic&literal');
    assert.equal(rebases[0].pivot, null);
    assert.equal(rebases[1].rebase.stopped, 'a'.repeat(40));
    await page.close();

    page = await pageFor();
    await page.getByRole('button', { name: /Action history/ }).click();
    await page.getByRole('button', { name: 'Rebase main onto this commit…' }).click();
    startRebase = rebaseDialog(page);
    await startRebase.getByRole('button', { name: 'Edit interactive plan…' }).click();
    const first = startRebase.getByRole('combobox', { name: /First change/ });
    const second = startRebase.getByRole('combobox', { name: /Second change/ });
    await first.press('d');
    assert.equal(await first.inputValue(), 'drop');
    assert.equal(await second.getByRole('option', { name: 'Squash' }).isDisabled(), true);
    await startRebase.getByRole('button', { name: 'Reset plan' }).click();
    await first.getByRole('option', { name: 'Pick', selected: true }).waitFor({ state: 'attached' });
    await first.press('r');
    const replacement = startRebase.getByRole('textbox', { name: 'Replacement commit message' });
    assert.equal(await replacement.inputValue(), 'First change\n\nOriginal body');
    await replacement.fill('Reworded change\n\nNew body');
    await second.press('s');
    await startRebase.getByRole('button', { name: 'Run interactive rebase' }).click();
    await page.getByRole('status').filter({ hasText: 'Rebase in progress on main' }).waitFor();
    assert.equal(await page.getByRole('button', { name: 'Skip commit…' }).count(), 0);
    const plan = await page.evaluate(() => window.mergeFixture.rebases[0].plan);
    assert.deepEqual(plan, [
      { oid: 'a'.repeat(40), action: { kind: 'reword', message: 'Reworded change\n\nNew body' } },
      { oid: 'd'.repeat(40), action: { kind: 'squash' } },
    ]);
    assert.deepEqual(await page.evaluate(() => window.mergeFixture.panel), ['Activity panel collapsed']);
    await page.close();

    page = await pageFor('plan-error');
    await page.getByRole('button', { name: 'Rebase main onto this commit…' }).click();
    startRebase = rebaseDialog(page);
    await startRebase.getByRole('button', { name: 'Edit interactive plan…' }).click();
    await startRebase.getByRole('alert').filter({ hasText: 'Fixture range is incompatible' }).waitFor();
    assert.equal(await page.evaluate(() => window.mergeFixture.rebases.length), 0);
    await page.close();

    page = await pageFor('cherry-pick');
    const pickDialog = page => page.getByRole('dialog', { name: 'Cherry-pick commits' });
    await page.getByRole('button', { name: 'Cherry-pick this commit…' }).click();
    await pickDialog(page).getByRole('combobox', { name: /Incoming topic/ }).waitFor();
    await page.keyboard.press('Escape');
    await page.getByRole('button', { name: 'Manage branch topic&literal' }).click();
    await page.getByRole('button', { name: 'Cherry-pick head of topic&literal…' }).click();
    await pickDialog(page).getByRole('button', { name: 'Apply cherry-pick plan' }).click();
    await page.getByRole('status').filter({ hasText: 'Git completed the cherry-pick.' }).waitFor();
    const [branchPick] = await page.evaluate(() => window.mergeFixture.rebases);
    assert.equal(branchPick.source, 'topic&literal');
    assert.deepEqual(branchPick.commits, ['b'.repeat(40)]);
    await page.close();

    page = await pageFor('cherry-pick-conflict');
    await page.getByRole('button', { name: /Action history/ }).click();
    await page.getByRole('checkbox', { name: /Select Incoming topic/ }).check();
    await page.getByRole('checkbox', { name: /Select Follow-up topic/ }).check();
    await page.getByRole('button', { name: 'Cherry-pick selected (2)…' }).click();
    const pick = pickDialog(page);
    const incomingAction = pick.getByRole('combobox', { name: /Incoming topic/ });
    const followUpAction = pick.getByRole('combobox', { name: /Follow-up topic/ });
    const firstPlanAction = pick.getByRole('combobox').first();
    await pick.getByRole('button', { name: 'Move Follow-up topic up' }).click();
    assert.match(await firstPlanAction.getAttribute('id'), /^plan-e/);
    assert.equal(await incomingAction.getByRole('option', { name: 'Squash' }).isDisabled(), true);
    const incomingRow = pick.locator('.rebase-plan-row').filter({ hasText: 'Incoming topic' });
    const followUpRow = pick.locator('.rebase-plan-row').filter({ hasText: 'Follow-up topic' });
    await incomingRow.locator('.plan-drag-handle').dragTo(followUpRow);
    assert.match(await firstPlanAction.getAttribute('id'), /^plan-b/);
    await incomingAction.press('d');
    assert.equal(await followUpAction.getByRole('option', { name: 'Squash' }).isDisabled(), true);
    await pick.getByRole('button', { name: 'Reset plan' }).click();
    await incomingAction.getByRole('option', { name: 'Pick', selected: true }).waitFor({ state: 'attached' });
    await incomingAction.press('r');
    await pick.getByRole('textbox', { name: 'Replacement commit message' }).fill('Cherry-picked title');
    await followUpAction.press('s');
    await pick.getByRole('button', { name: 'Apply cherry-pick plan' }).click();
    await page.getByRole('status').filter({ hasText: 'Cherry-pick in progress on main' }).waitFor();
    assert.equal(await page.getByRole('button', { name: 'Continue cherry-pick…' }).isDisabled(), true);
    await page.getByRole('button', { name: 'Abort cherry-pick…' }).click();
    await page.getByRole('dialog', { name: 'Abort cherry-pick' }).getByRole('button', { name: 'Cancel' }).click();
    await page.getByRole('button', { name: 'file.txt', exact: true }).click();
    const pickEditor = page.getByRole('dialog', { name: 'Resolve file.txt' });
    await pickEditor.getByRole('textbox', { name: 'Output', exact: true }).fill('Resolved cherry-pick\n');
    await pickEditor.getByRole('button', { name: 'Save and stage output' }).click();
    await page.getByRole('button', { name: 'Continue cherry-pick…' }).click();
    await page.getByRole('dialog', { name: 'Continue cherry-pick' }).getByRole('button', { name: 'Continue cherry-pick', exact: true }).click();
    await page.getByRole('status').filter({ hasText: 'Git completed the cherry-pick.' }).waitFor();
    const picks = await page.evaluate(() => window.mergeFixture.rebases);
    assert.deepEqual(picks.map(request => request.action), ['cherry-pick', 'continue']);
    assert.deepEqual(picks[0].plan, [
      { oid: 'b'.repeat(40), action: { kind: 'reword', message: 'Cherry-picked title' } },
      { oid: 'e'.repeat(40), action: { kind: 'squash' } },
    ]);
    assert.equal(picks[1].rebase.cherry_pick, true);
    assert.deepEqual(await page.evaluate(() => window.mergeFixture.panel), ['Activity panel collapsed']);
    await page.close();

    page = await pageFor('squash-selection');
    await page.getByRole('checkbox', { name: /Select Incoming topic/ }).check();
    assert.equal(await page.getByRole('button', { name: 'Squash selected (1)…' }).isDisabled(), true);
    await page.getByRole('checkbox', { name: /Select Follow-up topic/ }).check();
    const openSquash = () => page.getByRole('button', { name: 'Squash selected (2)…' }).click();
    const squash = () => page.getByRole('dialog', { name: 'Squash selected commits' });
    await openSquash();
    await squash().getByRole('textbox', { name: 'Squashed commit message' }).waitFor();
    await page.keyboard.press('Escape');
    assert.equal(await page.evaluate(() => window.mergeFixture.rebases.length), 0);
    await page.getByRole('button', { name: /Action history/ }).click();
    await openSquash();
    const message = squash().getByRole('textbox', { name: 'Squashed commit message' });
    assert.equal(await message.inputValue(), 'Incoming topic\n\nFollow-up topic');
    await squash().getByText(/replay 1 later commit/).waitFor();
    await message.fill(' ');
    assert.equal(await squash().getByRole('button', { name: 'Squash commits', exact: true }).isDisabled(), true);
    await message.fill('Combine topic work\n\n# Keep this line');
    await squash().getByRole('button', { name: 'Squash commits', exact: true }).click();
    await page.getByRole('status').filter({ hasText: 'Git squashed the selected commits.' }).waitFor();
    assert.deepEqual(await page.evaluate(() => window.mergeFixture.rebases), [{
      action: 'squash', path: '/merge-ui-fixture', branch: 'main', head: 'f'.repeat(40),
      commits: ['b'.repeat(40), 'e'.repeat(40)], message: 'Combine topic work\n\n# Keep this line',
    }]);
    assert.deepEqual(await page.evaluate(() => window.mergeFixture.panel), ['Activity panel collapsed']);
    await page.close();

    page = await pageFor('squash-selection-invalid');
    await page.getByRole('checkbox', { name: /Select Incoming topic/ }).check();
    await page.getByRole('checkbox', { name: /Select Current history/ }).check();
    await openSquash();
    await squash().getByRole('alert').filter({ hasText: 'The oldest selected commit must have a parent.' }).waitFor();
    assert.equal(await squash().getByRole('button', { name: 'Squash commits', exact: true }).isDisabled(), true);
    assert.equal(await page.evaluate(() => window.mergeFixture.rebases.length), 0);
    await page.close();

    page = await pageFor('dirty');
    await page.getByRole('button', { name: 'Reset main here…' }).click();
    const reset = page.getByRole('dialog', { name: 'Reset current branch' });
    const resetMode = reset.getByRole('combobox', { name: 'Reset mode' });
    const resetButton = reset.getByRole('button', { name: 'Reset branch' });
    await resetMode.selectOption('hard');
    assert.equal(await resetButton.isDisabled(), true);
    await page.keyboard.press('Escape');
    await reset.waitFor({ state: 'hidden' });
    assert.deepEqual(await page.evaluate(() => window.mergeFixture.history), []);
    await page.getByRole('button', { name: 'Reset main here…' }).click();
    await resetMode.selectOption('mixed');
    await resetButton.click();
    await page.getByRole('status').filter({ hasText: 'Reset main to bbbbbbb' }).waitFor();
    const target = { path: '/merge-ui-fixture', head: 'a'.repeat(40), branch: 'main', commit: 'b'.repeat(40) };
    assert.deepEqual(await page.evaluate(() => window.mergeFixture.history), [{ action: 'reset', mode: 'mixed', target }]);
    await page.close();

    page = await pageFor();
    await page.getByRole('button', { name: /Action history/ }).click();
    await page.getByRole('button', { name: 'Restore files from this commit…' }).click();
    const restore = page.getByRole('dialog', { name: 'Restore historical files' });
    const restoreButton = restore.getByRole('button', { name: 'Restore and stage' });
    assert.equal(await restoreButton.isDisabled(), true);
    await restore.getByRole('checkbox', { name: 'literal [file].txt' }).check();
    await restore.getByRole('checkbox', { name: 'another.txt' }).check();
    await restoreButton.click();
    await page.getByRole('status').filter({ hasText: 'Restored and staged 2 files.' }).waitFor();
    assert.deepEqual(await page.evaluate(() => window.mergeFixture.history), [{ action: 'restore', files: ['literal [file].txt', 'another.txt'], target }]);
    assert.deepEqual(await page.evaluate(() => window.mergeFixture.panel), ['Activity panel collapsed']);
    await page.close();

    page = await pageFor();
    await page.getByRole('button', { name: 'Revert this commit…' }).click();
    await page.getByRole('dialog', { name: 'Revert commit' }).getByRole('button', { name: 'Create revert commit' }).click();
    await page.getByRole('status').filter({ hasText: 'Revert in progress on main' }).waitFor();
    assert.equal(await page.getByRole('form', { name: 'Create commit' }).count(), 0);
    assert.deepEqual(await page.evaluate(() => window.mergeFixture.history), [{ action: 'revert', target }]);
    await page.close();

    page = await pageFor('dirty');
    await page.getByRole('button', { name: 'Stash changes…' }).click();
    const createStash = page.getByRole('dialog', { name: 'Create stash' });
    await createStash.getByLabel('Stash name').fill('Local draft');
    await createStash.getByLabel('Include untracked files').check();
    await createStash.getByRole('button', { name: 'Create stash' }).click();
    await page.getByRole('status').filter({ hasText: 'Fixture stash result' }).waitFor();
    assert.deepEqual(await page.evaluate(() => window.mergeFixture.stash), {
      target: { path: target.path, head: target.head, branch: target.branch },
      action: { action: 'create', message: 'Local draft', untracked: true },
    });
    await page.getByRole('button', { name: 'Stashes…', exact: true }).click();
    const stashes = page.getByRole('dialog', { name: 'Stashes' });
    await stashes.getByLabel('Saved stash').selectOption('stash@{0}');
    await stashes.getByLabel('Stash patch').filter({ hasText: '+stash patch' }).waitFor();
    await stashes.getByRole('button', { name: 'Delete…' }).click();
    await stashes.getByRole('button', { name: 'Keep stash' }).click();
    await stashes.getByRole('button', { name: 'Pop stash' }).click();
    await stashes.waitFor({ state: 'hidden' });
    assert.deepEqual(await page.evaluate(() => window.mergeFixture.stash.action), {
      action: 'pop', entry: { selector: 'stash@{0}', oid: 'b'.repeat(40), subject: 'On main: Local draft' },
    });
    await page.close();

    page = await pageFor('tools');
    const tools = page.getByRole('dialog', { name: 'Repository tools' });
    await page.getByRole('button', { name: 'Repository tools…' }).click();
    await tools.getByRole('button', { name: 'Check ahead and behind' }).click();
    await tools.getByRole('status').filter({ hasText: 'Ahead 1 · Behind 2' }).waitFor();
    await tools.getByRole('button', { name: 'Pull', exact: true }).click();
    await tools.getByRole('button', { name: 'Cancel', exact: true }).click();
    assert.deepEqual(await page.evaluate(() => window.mergeFixture.tools ?? []), []);
    await tools.getByLabel('Pull strategy').selectOption('merge');
    const confirmTool = async name => {
      await tools.getByRole('button', { name, exact: true }).click();
      await tools.getByRole('button', { name: 'Confirm', exact: true }).click();
      await tools.getByRole('status').filter({ hasText: 'Fixture repository tool completed' }).waitFor();
      await tools.getByRole('button', { name: 'Close', exact: true }).click();
    };
    await confirmTool('Pull');
    await page.getByRole('button', { name: 'Stash selected files…' }).click();
    await tools.getByLabel('Stash name').fill('My selected work');
    await tools.getByRole('checkbox', { name: 'draft.txt' }).check();
    await confirmTool('Stash selected');
    await page.getByRole('button', { name: 'Stashes…', exact: true }).click();
    const selectedStash = page.getByRole('dialog', { name: 'Stashes' });
    await selectedStash.getByLabel('Saved stash').selectOption('stash@{0}');
    await selectedStash.getByRole('button', { name: 'Restore selected files…' }).click();
    await selectedStash.getByRole('checkbox', { name: 'draft.txt' }).check();
    await selectedStash.getByRole('button', { name: 'Restore and stage selected' }).click();
    await selectedStash.getByRole('status').filter({ hasText: 'Fixture repository tool completed' }).waitFor();
    await selectedStash.getByRole('button', { name: 'Close', exact: true }).click();
    const toolTarget = { path: target.path, head: target.head, branch: target.branch };
    assert.deepEqual(await page.evaluate(() => window.mergeFixture.tools), [
      { target: toolTarget, action: { action: 'pull', remote: 'origin', branch: 'main', strategy: 'merge' } },
      { target: toolTarget, action: { action: 'stash-files', name: 'My selected work', files: ['draft.txt'] } },
      { target: toolTarget, action: { action: 'restore-stash-files', oid: 'b'.repeat(40), files: ['draft.txt'] } },
    ]);
    await page.getByRole('button', { name: /^Commit history/ }).click();
    await page.getByRole('button', { name: 'Search commits…' }).click();
    const search = page.getByRole('dialog', { name: 'Search commits' });
    await search.getByLabel('Commit message or ID').fill('Current');
    await search.getByRole('button', { name: 'Search', exact: true }).click();
    await search.getByRole('button', { name: 'Inspect match 1' }).click();
    await page.getByRole('button', { name: 'Pin commit', exact: true }).click();
    await page.getByRole('button', { name: 'Pinned · aaaaaaa' }).waitFor();
    await page.getByText('Branch visibility', { exact: true }).click();
    await page.getByLabel('Solo branch').selectOption('main');
    await page.getByRole('button', { name: /^Incoming topic/ }).waitFor({ state: 'hidden' });
    await page.getByRole('button', { name: 'Clear filters' }).click();
    await page.getByRole('button', { name: /^Incoming topic/ }).waitFor();
    const activity = page.locator('.activity');
    await activity.getByLabel('Repository', { exact: true }).selectOption('current');
    await activity.getByLabel('Result', { exact: true }).selectOption('failed');
    await activity.getByLabel('Filter commands and output').fill('fetch');
    assert.equal(await activity.getByRole('button', { name: /git fetch origin/ }).count(), 1);
    assert.equal(await activity.getByRole('button', { name: /git status/ }).count(), 0);
    await page.getByRole('button', { name: 'Preferences…' }).click();
    const preferences = page.getByRole('dialog', { name: 'Preferences' });
    await preferences.getByLabel('Theme', { exact: true }).selectOption('light');
    await preferences.getByLabel('Wrap long lines').check();
    await preferences.getByLabel('Font size').selectOption('large');
    await preferences.getByLabel('Action history height').selectOption('compact');
    await preferences.getByLabel('Show status bar').uncheck();
    await preferences.getByRole('button', { name: 'Close', exact: true }).click();
    await page.reload();
    assert.equal(await page.locator('.app').getAttribute('data-resolved-theme'), 'light');
    assert.equal(await page.locator('.app').getAttribute('data-wrap'), 'true');
    assert.equal(await page.locator('.app').getAttribute('data-output-size'), 'large');
    assert.equal(await page.locator('.app').getAttribute('data-activity-size'), 'compact');
    assert.equal(await page.locator('footer').count(), 0);
    await page.getByRole('button', { name: 'Pinned · aaaaaaa' }).waitFor();
    await page.close();

    assert.deepEqual(errors, []);
    console.log('Chromium IPC fixture checks passed for merge, rebase, cherry-pick, squash, reset, revert, historical restore, stashes, repository tools, graph controls and preferences.');
  } finally {
    if (browser) await browser.close();
    server.kill();
  }
}
run().catch(error => { console.error(error); process.exitCode = 1; });
