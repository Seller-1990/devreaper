import { test } from 'node:test';
import assert from 'node:assert/strict';
import { cleanupCandidates, cleanupPreview, projectCandidates, projectFileStates, quarantineGroups,
  cleanupOrder, tempTier, envTier, cacheTier } from '../src/cleanup.ts';
import { summarizeSessions } from '../src/sessions.ts';

const tmp = { path: '/tmp/old', disposition: 'reclaimable', deletable: true, size_bytes: 5 };

test('only confirmed build paths share a process check, with a maximum of 32 in each group', () => {
  const builds = Array.from({length:70}, (_, i) => ({path:'/p'+i,kind:'py-cache',status:'rebuildable',has_manifest:true}));
  const paths = [...builds.slice(0,65).map(e=>e.path), '/venv', '/p66', '/p67'];
  const batches = quarantineGroups(paths,builds);
  assert.deepEqual(batches.map(items=>items.length),[32,32,1,1,2]);
  assert.deepEqual(batches.flat(),paths);
  assert.deepEqual(quarantineGroups(['/tmp/a','/tmp/b'],[]),[['/tmp/a'],['/tmp/b']]);
});
const scan = {
  tmp_entries: [tmp, ...[{busy:true}, {protected:true}, {deletable:false}, {disposition:'keep_latest'}, {disposition:'cooling_down'}].map(extra=>({...tmp, ...extra}))],
  envs: [{path:'/stale', status:'stale', size_bytes: 12}, {path:'/active',status:'active',size_bytes:120}],
  caches: [
    {id:'go', category:'development', cleanable:true, size_bytes:30,cleanable_bytes:20},
    {id:'uv', category:'development', cleanable:true, size_bytes:100,cleanable_bytes:0},
    {id:'maven', category:'shared', cleanable:false, size_bytes:500,cleanable_bytes:500},
  ],
};

test('cleanup filters split items by what the host allows, regardless of size', () => {
  assert.deepEqual(scan.tmp_entries.map(tempTier), ['cleanable', 'keep', 'keep', 'keep', 'review', 'review']);
  assert.deepEqual(scan.envs.map(envTier), ['cleanable', 'review']);
  assert.deepEqual(scan.caches.map(cacheTier), ['cleanable', 'review', 'keep']);
  const build = {status:'rebuildable', has_manifest:true, kind:'rust'};
  assert.equal(envTier(build), 'cleanable');
  for (const flags of [{protected:true}, {locked:true}, {status:'running'}, {status:'read_only'}]) {
    assert.equal(envTier({...build, ...flags}), 'keep');
  }
  assert.equal(envTier({...build, has_manifest:false}), 'review');
  assert.equal(cacheTier({...scan.caches[2], cleanable:true}), 'keep');
});

test('the recommended order prioritizes eligible rows, then manual review, then retained rows', () => {
  const more = {...scan.caches[0],id:'npm', size_bytes:42};
  const rows = [...scan.caches, more];
  const order = ascending => rows.slice().sort((a,b) => cleanupOrder(a,b,cacheTier,ascending)).map(c=>c.id);
  assert.deepEqual(order(true), ['npm', 'go', 'uv', 'maven']);
  assert.deepEqual(order(false), ['maven', 'uv', 'npm', 'go']);
  assert.equal(rows[0].size_bytes, 30);
  assert.equal(cleanupCandidates({...scan, caches:rows}).caches[0].size_bytes, 20);
});

test('preview includes only suggested files and counts cache estimates separately', () => {
  const list = cleanupCandidates(scan);
  assert.equal(list.total, 37);
  assert.deepEqual(list.tmp,[tmp]);
  const preview = cleanupPreview(list,'all');
  assert.deepEqual([...preview.selectedEnvs],['/stale']);
  assert.equal(preview.selectedCaches.size,0);
  assert.deepEqual(preview.candidates.caches.map(c=>c.id),['go']);
});

test('a category preview never includes other categories and remains stable across rescans', () => {
  for(const scope of ['tmp','envs','caches']) {
    const preview = cleanupPreview(cleanupCandidates(scan),scope);
    cleanupCandidates(null);
    for (const [kind,items] of Object.entries(preview.candidates)) {
      assert.equal(items.length,kind === scope ? 1 : 0);
    }
    assert.equal(preview.selectedCaches.size,scope === 'caches' ? 1 : 0);
  }
});

test('project cleanup follows exact visible paths and excludes other projects, shared paths and caches', () => {
  const output = {path:'/demo/target', kind:'rust', size_bytes:26, has_manifest:true,
    status:'rebuildable', exists:true, source:'active_in_cmd'};
  const cross = {...output,path:'/common/target',size_bytes:22};
  const other = {...output,path:'/demo/sub/target',size_bytes:57};
  const photo = {...tmp,path:'/tmp/photo-proof',size_bytes:4,exists:true,confidence:'exact'};
  const host = {...scan, envs:[output,cross,other], tmp_entries:[photo,tmp]};
  const suggestions = cleanupCandidates(host);
  const linked = [
    {agent:'codex',workspace_paths:['/demo'],envs:[output,cross],temps:[photo]},
    {agent:'antigravity',workspace_paths:['/demo'],envs:[output],temps:[]},
    {agent:'codex',workspace_paths:['/demo/sub'],envs:[cross,other],temps:[]},
  ];
  const filtered = summarizeSessions(linked,{projects:new Set(['/demo']),agent:'codex'},
    new Set([...host.envs,...host.tmp_entries].map(x=>x.path)));
  const project = filtered.rows.find(row=>row.project==='/demo');
  const shared = filtered.rows.find(row=>row.key==='shared');
  assert.equal(project.current,52);
  assert.equal(project.clean,30);
  const selection = projectCandidates(suggestions,project);
  assert.deepEqual(selection,{envs:[output],tmp:[photo],caches:[],total:30});
  assert.equal(projectCandidates(suggestions,shared).total,0);
  assert.equal(projectCandidates(suggestions,project,new Set()).total,0);
  assert.equal(projectCandidates(suggestions,project,new Set([photo.path])).total,4);
  const preview = cleanupPreview(selection,'all');
  assert.deepEqual([...preview.selectedTmp],[photo.path]);
  assert.deepEqual([...preview.selectedEnvs],[output.path]);
  assert.equal(preview.selectedCaches.size,0);
  assert.equal(projectFileStates(host)(project,cross.path),'shared');
  assert.equal(projectFileStates(host)(project,photo.path),'eligible');
  const busy = cleanupCandidates({...host,envs:[{...output,locked:true}],tmp_entries:[{...photo,protected:true}]});
  assert.equal(projectCandidates(busy,project).total,0);
});

test('project status distinguishes a pending scan, protected items, active files and unknown paths', () => {
  const row = {key:'project:/demo', cleanPaths:new Set(), sharedPaths:new Set()};
  assert.equal(projectFileStates(null)(row,'/file'),'checking');
  const reason = projectFileStates({
    envs:[{path:'/a',status:'active'},{path:'/p',status:'active',protected:true},{path:'/r',status:'read_only',locked:true}],
    tmp_entries:[{...tmp,path:'/t',busy:true},{...tmp,path:'/c',disposition:'cooling_down'},{...tmp,path:'/l',disposition:'keep_latest'}],
  });
  assert.deepEqual(['/a','/p','/r','/t','/c','/l','/unknown'].map(path=>reason(row,path)),
    ['active','protected','read_only','running','cooling','latest','unverified']);
});
