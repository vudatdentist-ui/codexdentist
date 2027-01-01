import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';
import { nextTabIndex } from '../src/shared/ui/tab-navigation.ts';
import { formatVnd } from '../src/lib/data.ts';

const root = new URL('../', import.meta.url);
const text = path => readFileSync(new URL(path, root), 'utf8');
function sources(directory, pattern = /\.tsx$/) {
  return readdirSync(new URL(directory, root), { withFileTypes: true }).flatMap(entry => {
    const path = `${directory}/${entry.name}`;
    return entry.isDirectory() ? sources(path, pattern) : pattern.test(path) ? [path] : [];
  });
}
test('tab arrows wrap; Home and End reach boundaries; other keys keep native behavior', () => {
  assert.equal(nextTabIndex('ArrowRight', 2, 3), 0);
  assert.equal(nextTabIndex('ArrowLeft', 0, 3), 2);
  assert.equal(nextTabIndex('Home', 2, 3), 0);
  assert.equal(nextTabIndex('End', 0, 3), 2);
  assert.equal(nextTabIndex('Tab', 0, 3), null);
  assert.equal(nextTabIndex('ArrowRight', 0, 0), null);
  assert.equal(nextTabIndex('ArrowLeft', 0, 1), 0);
});
test('operational modals cannot regress to unfocused div backdrops', () => {
  let native = 0;
  for (const path of sources('src/modules')) {
    const source = text(path);
    assert.ok(!source.includes('className="progress-modal-backdrop'), path);
    assert.ok(!source.includes('<SourceBadge'), `${path}: internal data-source labels are not product copy`);
    native += [...source.matchAll(/<OperationalDialog\b/g)].length;
  }
  assert.equal(native, 37);
  assert.match(text('src/modules/schedule/AppointmentControls.tsx'), /<OperationalDialog label=\{title\}[^>]*[\s\S]*?action=\{rescheduleAppointmentAction\}/);
});
test('screens never speak about the machinery behind them, nor show broken Vietnamese', () => {
  const machinery = /PostgreSQL|Prisma|Database is connected|Database live|Demo mode|server console|Workspace error|Dữ liệu thật|"Ch\?|\?\?\?|\uFFFD/i;
  // The installation guide is written for the person who runs the server.
  for (const path of sources('src', /\.tsx?$/).filter(path => !path.startsWith('src/spa/public/'))) {
    assert.deepEqual(text(path).split('\n').filter(line => machinery.test(line)), [], path);
  }
});
test('font families use checksum-pinned complete self-hosted Vietnamese faces', () => {
  const assets = text('scripts/fetch-font-assets.mjs');
  const manifest = text('src/styles/legacy/index.css');
  const globals = [...manifest.matchAll(/@import "([^"]+)";/g)].map(([, file]) => readFileSync(new URL(file, new URL('src/styles/legacy/index.css', root)), 'utf8')).join('\n');
  const packageJson = JSON.parse(text('package.json'));
  assert.equal([...assets.matchAll(/sha256: "[0-9a-f]{64}"/g)].length, 5);
  assert.equal([...globals.matchAll(/@font-face/g)].length, 5);
  assert.match(globals, /--font-body: "Manrope"/);
  assert.doesNotMatch(globals, /--font-editorial/, "Hierarchy comes from place, size and weight, not from a second typeface");
  assert.match(packageJson.scripts['build:spa'], /npm run fonts:assets/);
  assert.match(text('src/styles/workspace.css'), /font-synthesis: none/);
});
test('navigation has no stale second grouping or icon registry in the application composer', () => {
  assert.doesNotMatch(text('src/components/DentalSuite.tsx'), /const navGroups/);
  assert.doesNotMatch(text('src/components/AppShell.tsx'), /AppShellNavGroup/);
});
test('the workspace has one component set: no parallel library and no hand-rolled styled buttons', () => {
  const files = sources('src').filter(path => !path.startsWith('src/shared/ui/') && !path.startsWith('src/spa/public/landing/'));
  assert.ok(files.length > 50);
  for (const path of files) {
    const source = text(path);
    assert.doesNotMatch(source, /@\/components\/(ui|suite-primitives)\b/, `${path}: import shared components from @/shared/ui`);
    assert.doesNotMatch(source, /@\/shared\/ui\/[\w-]/, `${path}: use the public @/shared/ui entry`);
    for (const [tag] of source.matchAll(/<button\b[^>]*?className="[^"]*"/g)) {
      assert.doesNotMatch(tag, /className="(?:[^"]* )?(?:primary|secondary|icon|danger)-button\b/, `${path}: use Button or IconButton`);
    }
  }
  const exported = [...text('src/shared/ui/index.ts').matchAll(/from "\.\/([\w-]+)"/g)].map(match => match[1]).sort();
  const present = readdirSync(new URL('src/shared/ui', root)).filter(name => !/^(index|tab-navigation)\./.test(name)).map(name => name.replace(/\.tsx?$/, '')).sort();
  assert.deepEqual(exported, present, 'Every shared component is reachable from the entry point');
});
test('money never shows a negative zero', () => {
  assert.equal(formatVnd(-0), formatVnd(0));
  assert.match(formatVnd(-1500), /-/);
});
