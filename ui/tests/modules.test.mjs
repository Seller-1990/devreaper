import assert from 'node:assert/strict';
import test from 'node:test';
import { fileURLToPath } from 'node:url';
import { build } from 'esbuild';

test('the console has no runtime import cycles or views importing event handlers', async () => {
  // Follow the same resolved imports as the web bundle. Type-only imports are safe.
  const { metafile } = await build({
    absWorkingDir: fileURLToPath(new URL('../', import.meta.url)),
    entryPoints: ['src/app.ts'],
    bundle: true,
    format: 'esm',
    write: false,
    metafile: true,
  });
  const completed = new Set();
  function visit(file, ancestors) {
    if (completed.has(file)) return;
    const chain = [...ancestors, file];
    assert.ok(!ancestors.includes(file), chain.join(' -> '));
    for (const { path } of metafile.inputs[file].imports) {
      if (!path.startsWith('src/')) continue;
      if (file.startsWith('src/views/')) {
        assert.doesNotMatch(path, /^src\/(actions|events)\//, file + ' imports ' + path);
      }
      visit(path, chain);
    }
    completed.add(file);
  }
  visit('src/app.ts', []);
});
