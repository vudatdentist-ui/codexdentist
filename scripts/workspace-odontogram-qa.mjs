import assert from 'node:assert/strict';
import { mkdir, writeFile } from 'node:fs/promises';
import { chromium } from 'playwright';
import { loginForBrowserAudit } from './browser-login.mjs';

const baseUrl = process.env.BROWSER_QA_BASE_URL ?? 'http://127.0.0.1:3000';
const output = 'output/workspace-qa/odontogram';
await mkdir(output, { recursive: true });
// Scrollbars are shown as Windows shows them: hidden ones once let a page pass that was cut off and barred on both sides.
const browser = await chromium.launch({ ignoreDefaultArgs: ['--hide-scrollbars'] });
const context = await browser.newContext({ viewport: { width: 1440, height: 1000 }, reducedMotion: 'reduce' });
const page = await context.newPage();
page.setDefaultTimeout(15000);
const results = [], errors = [];
page.on('pageerror', error => errors.push(error.message));
const editor = page.locator('.patient-odontogram-editor');
const chart = editor.locator('[class*="_chartPanel_"]');
const inspector = editor.locator('aside');
try {
  await loginForBrowserAudit(page, { baseUrl,
    email: process.env.BROWSER_QA_EMAIL ?? 'owner@nhavista.vn',
    password: process.env.BROWSER_QA_PASSWORD ?? 'CodexSmoke2026!',
    evidencePath: `${output}/login-failure` });
  await page.goto(`${baseUrl}/patients`, { waitUntil: 'networkidle' });
  await page.locator('.patient-layout .table-row').first().click();
  await page.waitForURL(url => Boolean(url.searchParams.get('patientId')));
  const patientId = new URL(page.url()).searchParams.get('patientId');
  await page.goto(`${baseUrl}/journey?patientId=${encodeURIComponent(patientId)}#chart-odontogram`, { waitUntil: 'networkidle' });
  await editor.waitFor({ state: 'visible' });
  for (const width of [2560, 1920, 1887, 1536, 1440, 1366, 1100, 820, 390, 320]) {
    try {
      await page.setViewportSize({ width, height: width < 700 ? 844 : 1000 });
      await page.evaluate(() => document.fonts.ready);
      await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))));
      const layout = await editor.evaluate(root => {
        const chart = root.querySelector('[class*="_chartPanel_"]');
        const inspector = root.querySelector('aside');
        return { chart: chart.getBoundingClientRect().toJSON(), inspector: inspector.getBoundingClientRect().toJSON(),
          planner: [...root.querySelectorAll('.odontogram-planner :is(input:not([type=hidden]), select, button)')].map(node => node.getBoundingClientRect().toJSON()),
          chartScrollWidth: chart.scrollWidth, chartClientWidth: chart.clientWidth,
          chartOverflow: getComputedStyle(chart).overflowX,
          viewport: innerWidth, documentWidth: document.documentElement.scrollWidth, cut: cutOff(root),
          bars: [chart.offsetHeight - chart.clientHeight, chart.offsetWidth - chart.clientWidth] };
        // Everything a person presses must lie inside whatever trims it; what scrolls sideways may be scrolled to.
        function cutOff(root) {
          return [...root.querySelectorAll('button, input, select, aside, h3')].flatMap(node => {
            const box = node.getBoundingClientRect();
            if (!box.width || !node.checkVisibility()) return [];
            for (let outer = node.parentElement; outer && outer !== document.body; outer = outer.parentElement) {
              const flow = getComputedStyle(outer).overflowX, edge = outer.getBoundingClientRect();
              if (flow === 'auto' || flow === 'scroll') return [];
              if ((flow === 'clip' || flow === 'hidden') && (box.left < edge.left - 1 || box.right > edge.right + 1)) return [`${node.tagName} ${node.textContent.trim().slice(0, 30)}`];
            }
            return [];
          });
        }
      });
      assert.deepEqual(layout.cut, [], 'No control of the chart may be cut off');
      assert.equal(layout.bars[1], 0, 'The chart must never scroll up and down inside the page');
      if (width >= 1000) assert.deepEqual(layout.bars, [0, 0], 'A wide page needs no scrollbar on the chart');
      assert.ok(layout.chart.right <= layout.inspector.left + 2 || layout.chart.bottom <= layout.inspector.top + 2,
        `The tooth chart must never overlap its inspector: ${JSON.stringify(layout)}`);
      assert.ok(layout.planner.length, 'The services form must stand below the chart');
      for (const box of layout.planner) assert.ok(box.right <= layout.inspector.left + 2 || box.bottom <= layout.inspector.top + 2 || box.top >= layout.inspector.bottom - 2,
        `The services form must never run under the inspector: ${JSON.stringify(box)}`);
      assert.ok(layout.documentWidth <= width + 2, 'Only the chart may scroll horizontally, never the whole page');
      assert.equal(await chart.locator('button[aria-label^="Ch\u1ecdn r\u0103ng "]:is([data-fdi^="1"], [data-fdi^="2"], [data-fdi^="3"], [data-fdi^="4"])').count(), 32,
        'The CSS integration must retain every permanent FDI tooth');
      if (layout.chartScrollWidth > layout.chartClientWidth + 2) {
        assert.equal(layout.chartOverflow, 'auto', 'Narrow charts must expose their off-screen teeth');
      }
      const tooth = chart.getByRole('button', { name: 'Ch\u1ecdn r\u0103ng 28', exact: true });
      await chart.locator('button[aria-label^="Ch\u1ecdn r\u0103ng "]').first().focus();
      await tooth.focus();
      assert.ok(await tooth.evaluate(node => {
        const tooth = node.getBoundingClientRect();
        const chart = node.closest('[class*="_chartPanel_"]').getBoundingClientRect();
        return tooth.left >= chart.left - 2 && tooth.right <= chart.right + 2;
      }), 'Keyboard focus must reveal an off-screen FDI tooth');
      if (await tooth.getAttribute('aria-pressed') !== 'true') await tooth.press('Enter');
      await chart.locator('button[aria-label="Ch\u1ecdn r\u0103ng 28"][aria-pressed=true]').waitFor();
      assert.ok((await inspector.innerText()).includes('28'), 'Selection must reach the clinical inspector');
      await editor.screenshot({ path: `${output}/chart-${width}.png` });
      await page.locator('#chart-odontogram').evaluate(node => node.scrollIntoView({ block: 'start', behavior: 'instant' }));
      await page.screenshot({ path: `${output}/chart-viewport-${width}.png` });
      results.push({ width, status: 'passed', layout });
    } catch (error) {
      results.push({ width, status: 'failed', error: String(error) });
      await page.screenshot({ path: `${output}/failure-${width}.png`, fullPage: true });
    }
  }
  try {
    // What the chart can say must survive the server: a graded mark, planned work, and more readings than a mark has.
    await page.setViewportSize({ width: 1440, height: 1000 });
    const none = editor.getByRole('button', { name: 'B\u1ecf ch\u1ecdn t\u1ea5t c\u1ea3', exact: true });
    if (await none.count()) await none.click();
    const symbol = async (group, id) => { await editor.locator(`[data-group=${group}]`).click(); const button = editor.locator(`[data-marker=${id}]`); if (await button.getAttribute('aria-pressed') !== 'true') await button.click(); };
    // A step that fails before its answer comes must still reach the report.
    const saved = () => { const answer = page.waitForResponse(response => response.url().endsWith('/savePatientOdontogramAction') && response.ok()); answer.catch(() => {}); return answer; };
    await editor.locator('[data-fdi="26"]').click();
    let stored = saved();
    await symbol('gum', 'furcation');
    await inspector.locator('[data-finding=furcation] select[name=grade]').selectOption('1');
    await inspector.locator('[data-finding=furcation] select[name=grade]').selectOption('3');
    await symbol('prosthetic', 'crown');
    await inspector.locator('[data-finding=crown] select[name=status]').selectOption('existing');
    await inspector.locator('[data-finding=crown] select[name=status]').selectOption('planned');
    await editor.locator('[data-fdi="26"]').click();
    await editor.locator('[data-fdi="16"]').click();
    await symbol('prosthetic', 'onlay');
    await inspector.locator('[data-finding=onlay] select[name=cusps]').selectOption('lingual');
    await editor.locator('[data-fdi="16"]').click();
    await editor.locator('[data-fdi="26"]').click();
    await stored;
    stored = saved();
    await editor.getByRole('button', { name: 'Nha chu', exact: true }).click();
    for (const site of ['MB', 'B', 'DB', 'ML', 'L', 'DL']) for (const key of ['pd', 'gm']) await editor.locator(`[data-metric="${site}.${key}"]`).selectOption('3');
    // The first run of a chart and any later one must both have something to save.
    for (const site of ['MB', 'B']) await editor.locator(`[data-metric="${site}.bop"]`).click();
    await stored;
    await editor.locator('.patient-odontogram-save-state').getByText('\u0110\u00e3 l\u01b0u', { exact: true }).waitFor();
    await page.goto('about:blank');
    await page.goto(`${baseUrl}/journey?patientId=${encodeURIComponent(patientId)}#chart-odontogram`, { waitUntil: 'networkidle' });
    await editor.locator('[data-fdi="26"]').click();
    assert.equal(await inspector.locator('[data-finding=furcation] select[name=grade]').inputValue(), '3');
    assert.equal(await inspector.locator('[data-finding=crown] select[name=status]').inputValue(), 'planned');
    await editor.locator('[data-fdi="26"]').click();
    await editor.locator('[data-fdi="16"]').click();
    assert.equal(await inspector.locator('[data-finding=onlay] select[name=cusps]').inputValue(), 'lingual');
    await editor.locator('[data-fdi="16"]').click();
    await editor.locator('[data-fdi="26"]').click();
    await inspector.getByRole('button', { name: 'M\u1edf', exact: true }).click();
    assert.equal(await editor.locator('[data-metric="DL.cal"]').innerText(), '6');
    await editor.screenshot({ path: `${output}/periodontal.png` });
    results.push({ name: 'findings-survive-the-server', status: 'passed' });
  } catch (error) { results.push({ name: 'findings-survive-the-server', status: 'failed', error: String(error) }); await page.screenshot({ path: `${output}/failure-findings.png` }); }
  try {
    // The first visit may complete a record that was written by hand; after that, looking changes nothing.
    await page.setViewportSize({ width: 1440, height: 1000 });
    await editor.locator('.patient-odontogram-save-state').getByText('\u0110\u00e3 l\u01b0u', { exact: true }).waitFor();
    const saves = [];
    const count = request => { if (request.url().endsWith('/savePatientOdontogramAction')) saves.push(request.url()); };
    const other = await context.newPage();
    for (const view of [page, other]) view.on('request', count);
    for (const view of [page, other]) {
      await view.goto('about:blank');
      await view.goto(`${baseUrl}/journey?patientId=${encodeURIComponent(patientId)}#chart-odontogram`, { waitUntil: 'networkidle' });
      await view.locator('.patient-odontogram-editor').waitFor({ state: 'visible' });
    }
    for (const stage of ['current', 'initial']) await page.locator(`.odontogram-stage-switcher [data-stage=${stage}]`).click();
    await page.waitForTimeout(1500); // Longer than the pause before an edit is saved.
    assert.deepEqual(saves, [], 'Opening a tooth chart must not save it');
    assert.equal(await other.locator('.patient-odontogram-save-state').getByText('Ch\u01b0a l\u01b0u \u0111\u01b0\u1ee3c').count(), 0);
    await other.close();
    results.push({ name: 'looking-is-not-editing', status: 'passed' });
  } catch (error) { results.push({ name: 'looking-is-not-editing', status: 'failed', error: String(error) }); }
  assert.deepEqual(errors, []);
} catch (error) {
  results.push({ status: 'failed', error: String(error) });
} finally {
  await writeFile(`${output}/report.json`, JSON.stringify({ commit: process.env.GITHUB_SHA, results, errors }, null, 2));
  await browser.close();
  console.log(JSON.stringify({ output, results }, null, 2));
  if (results.some(result => result.status === 'failed')) process.exitCode = 1;
}
