import { loginForBrowserAudit } from './browser-login.mjs';
import assert from 'node:assert/strict';
import { mkdir, writeFile } from 'node:fs/promises';
import { randomUUID } from 'node:crypto';
import { chromium } from 'playwright';
import { PrismaClient } from '@prisma/client';
import { PrismaPg } from '@prisma/adapter-pg';

const base = process.env.BROWSER_QA_BASE_URL ?? 'http://127.0.0.1:3000';
if (process.env.NODE_ENV !== 'test' || !['127.0.0.1', 'localhost', '[::1]'].includes(new URL(base).hostname)) {
  throw new Error('Narrative QA requires a disposable loopback test installation.');
}
const output = 'output/workspace-qa';
const browser = await chromium.launch();
const results = [];
await mkdir(output, {recursive:true});
const context = await browser.newContext({viewport:{width:1440,height:900},reducedMotion:'reduce'});
const page = await context.newPage();
page.setDefaultTimeout(15000);
const errors = [];
page.on('pageerror', error => errors.push(error.message));
async function settled() { await page.waitForLoadState('networkidle'); }
/** Every place there is, behind the last entry of the rail. */
async function openDirectory() { await page.locator('.workspace-nav-more').click(); await page.locator('.workspace-directory').waitFor(); }
async function shot(name) {
  await settled();
  await page.evaluate(() => { window.scrollTo(0, 0); });
  await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))));
  const width = await page.evaluate(() => ({viewport:innerWidth,document:document.documentElement.scrollWidth}));
  assert.ok(width.document <= width.viewport + 2, `${name}: horizontal overflow ${JSON.stringify(width)}`);
  await page.screenshot({path:`${output}/${name}.png`, fullPage:true});
}
async function test(name, run) {
  try { await run(); results.push({name,status:'passed'}); }
  catch(error) { await page.screenshot({path:`${output}/failure-${results.length}.png`,fullPage:true}); results.push({name,status:'failed',message:String(error)}); throw error; }
}
async function closeWithEscape(dialog, trigger) {
  await dialog.waitFor({state:'visible'});
  for (let index=0;index<20;index++) {
    await page.keyboard.press(index < 10 ? 'Tab' : 'Shift+Tab');
    assert.equal(await dialog.evaluate(node => node.contains(document.activeElement)), true, 'Modal must contain keyboard focus');
  }
  await page.keyboard.press('Escape');
  await dialog.waitFor({state:'hidden'});
  assert.equal(await trigger.evaluate(node => node === document.activeElement), true, 'Focus must return to the opener');
  assert.notEqual(await page.evaluate(() => document.body.style.overflow), 'hidden', 'Body scroll must be restored');
}
try {
  await test('Login presentation and real authentication', async () => {
    await page.goto(`${base}/login`); await shot('desktop-login');
    await page.setViewportSize({width:390,height:844}); await shot('mobile-login');
    await page.setViewportSize({width:1440,height:900});
    await loginForBrowserAudit(page, { baseUrl: base,
      email: process.env.BROWSER_QA_EMAIL ?? 'owner@nhavista.vn',
      password: process.env.BROWSER_QA_PASSWORD ?? 'CodexSmoke2026!',
      evidencePath: `${output}/login-failure` });
    await page.goto(`${base}/dashboard`); await settled();
    assert.equal(await page.locator('.desk .day-board').count(),1);
  });
  await test('Vietnamese search, current destination and empty navigation state', async () => {
    await openDirectory();
    assert.deepEqual(await page.locator('.workspace-directory .story-nav-chapter h2').allTextContents(),
      ['Ngày làm việc', 'Hành trình chăm sóc', 'Vận hành phòng khám', 'Cùng đội ngũ']);
    await page.keyboard.press('Escape');
    await openDirectory();
    const search=page.locator('.workspace-directory input[type=search]'), links=page.locator('.workspace-directory .story-nav-link');
    await search.fill('ho so');
    assert.equal(await links.count(),1);
    assert.equal(await links.getAttribute('href'),'/patients');
    await search.fill('no-such-destination');
    assert.equal(await links.count(),0);
    await search.fill('');
    assert.equal(await page.locator('.workspace-directory [aria-current=page]').getAttribute('href'),'/dashboard');
    await page.keyboard.press('Escape');
    assert.equal(await page.locator('.workspace-directory').count(),0);
    assert.ok(await page.locator('.workspace-nav-more').evaluate(node => node === document.activeElement), 'Closing the directory returns the focus');
    assert.equal(await page.locator('.workspace-desktop-navigation [aria-current=page]').getAttribute('href'),'/dashboard');
    await shot('desktop-dashboard-vi');
  });
  await test('Dashboard global panels keep explicit scope when a chain is selected', async () => {
    const url = process.env.DATABASE_URL && new URL(process.env.DATABASE_URL);
    if (!url || !['postgres:', 'postgresql:'].includes(url.protocol) ||
        !['127.0.0.1', 'localhost', '[::1]'].includes(url.hostname) ||
        [...url.searchParams.keys()].some(key => /^(host|hostaddr|database|dbname|port|service)$/i.test(key))) {
      throw new Error('Dashboard chain fixture requires an explicit disposable loopback database.');
    }
    const prisma = new PrismaClient({ adapter: new PrismaPg({ connectionString: url.toString() }) });
    const token = randomUUID();
    const chainIds = [`narrative-chain-${token}-a`, `narrative-chain-${token}-b`];
    let fixtureClinics = [];
    const headings = [
      ['tasks', 'Việc cần làm ở mọi phòng khám'],
      ['figures', 'Lưu ý ở mọi phòng khám'],
      ['figures', 'Lịch hẹn của đội ngũ ở mọi phòng khám'],
    ];
    const tab = id => page.locator(`#desk-tab-${id}`).click();
    const seesHeadings = async () => { for (const [id, name] of headings) { await tab(id); await page.getByRole('heading', {name, exact:true}).waitFor(); } };
    const chain = page.locator('.topbar-chain-field select');
    try {
      fixtureClinics = await prisma.$transaction(async tx => {
        const owner = await tx.user.findFirstOrThrow({
          where: { email: process.env.BROWSER_QA_EMAIL ?? 'owner@nhavista.vn', active: true, role: 'OWNER' },
          select: { organizationId: true, roleAssignments: { where: { active: true }, select: { role: true, clinicId: true, organizationId: true } } },
        });
        assert.ok(!owner.roleAssignments.length || owner.roleAssignments.some(assignment =>
          assignment.role === 'OWNER' && assignment.clinicId === null && assignment.organizationId === owner.organizationId),
        'The fixture requires an owner with organization-wide clinic access');
        const clinics = await tx.clinic.findMany({
          where: { id: { in: ['hcm-q1', 'hn-tayho'] }, organizationId: owner.organizationId, active: true },
          select: { id: true, name: true, organizationId: true, chainId: true }, orderBy: { id: 'asc' },
        });
        assert.equal(clinics.length, 2, 'The fixture requires two existing owner-accessible seeded clinics');
        await tx.chain.createMany({ data: chainIds.map((id, index) => ({
          id, organizationId: owner.organizationId, name: `Narrative QA ${token} ${index + 1}`, active: true,
        })) });
        for (const [index, clinic] of clinics.entries()) {
          const assigned = await tx.clinic.updateMany({
            where: { id: clinic.id, organizationId: clinic.organizationId, chainId: clinic.chainId },
            data: { chainId: chainIds[index] },
          });
          assert.equal(assigned.count, 1, 'The original clinic assignment must still match');
        }
        return clinics;
      });
      await page.reload();
      await settled();
      await seesHeadings();
      await chain.waitFor({state:'visible'});
      await chain.selectOption('all');
      await settled();
      for (const id of chainIds) assert.equal(await chain.locator('option').evaluateAll((options, value) =>
        options.filter(option => option.value === value).length, id), 1);
      const details = page.locator('.day-review-details');
      const openDetails = async () => { if (await details.getAttribute('open') === null) await details.locator('summary').click(); };
      await tab('figures'); await openDetails();
      const clinicNames = details.locator('.day-clinic-list article strong');
      const allClinicNames = await clinicNames.allTextContents();
      for (const clinic of fixtureClinics) assert.ok(allClinicNames.includes(clinic.name));
      const globalPanels = { allTextContents: async () => {
        const texts = [];
        for (const [id, panel] of [['tasks', '.day-task-list'], ['figures', '.day-risk-list'], ['figures', '.dashboard-provider-list']]) { await tab(id); texts.push(...await page.locator(panel).allTextContents()); }
        return texts;
      } };
      const before = await globalPanels.allTextContents();
      await openDetails();
      assert.equal(before.length, 3);
      const allPulse = await page.locator('.day-pulse dd').allTextContents();
      const allCollected = await page.locator('.day-financial-summary dd').first().innerText();
      for (const [index, clinic] of fixtureClinics.entries()) {
        await chain.selectOption('all');
        await settled();
        await openDetails();
        const clinicCard = details.locator('article').filter({has: page.getByText(clinic.name, {exact:true})});
        const [visits, inChair, collected] = await clinicCard.locator('dd').allTextContents();
        assert.ok(visits !== undefined && inChair !== undefined && collected !== undefined);
        await chain.selectOption(chainIds[index]);
        await settled();
        assert.equal(await chain.inputValue(), chainIds[index]);
        assert.deepEqual(await clinicNames.allTextContents(), [clinic.name], 'Selected chain must narrow clinic details');
        assert.equal(await page.locator('.day-pulse dd').nth(0).innerText(), visits);
        assert.equal(await page.locator('.day-pulse dd').nth(1).innerText(), inChair);
        assert.equal(await page.locator('.day-financial-summary dd').first().innerText(), collected);
        await seesHeadings();
        assert.equal(await page.locator('.day-review-lists .panel-header-action').innerText(), 'Đang xử lý / tổng');
        assert.deepEqual(await globalPanels.allTextContents(), before);
        await shot(`desktop-dashboard-selected-chain-${index + 1}`);
        await page.setViewportSize({width:320,height:844});
        const selectorBounds = await chain.evaluate(node => {
          const rect = node.getBoundingClientRect();
          return {left:rect.left,right:rect.right,width:rect.width,height:rect.height,viewport:innerWidth};
        });
        assert.ok(selectorBounds.left >= 0 && selectorBounds.right <= selectorBounds.viewport + 1);
        assert.ok(selectorBounds.width >= 100 && selectorBounds.height >= 40, JSON.stringify(selectorBounds));
        await shot(`mobile-dashboard-selected-chain-${index + 1}`);
        await page.setViewportSize({width:1440,height:900});
      }
      await chain.selectOption('all');
      await settled(); await openDetails();
      assert.deepEqual(await clinicNames.allTextContents(), allClinicNames);
      assert.deepEqual(await page.locator('.day-pulse dd').allTextContents(), allPulse);
      assert.equal(await page.locator('.day-financial-summary dd').first().innerText(), allCollected);
    } finally {
      try {
        if (await chain.count()) await chain.selectOption('all');
      } finally {
        try {
          if (fixtureClinics.length) await prisma.$transaction(async tx => {
            for (const [index, clinic] of fixtureClinics.entries()) {
              const restored = await tx.clinic.updateMany({
                where: { id: clinic.id, organizationId: clinic.organizationId, chainId: chainIds[index] },
                data: { chainId: clinic.chainId },
              });
              assert.equal(restored.count, 1, 'Refusing to overwrite a concurrently changed clinic assignment');
            }
            const removed = await tx.chain.deleteMany({ where: {
              id: { in: chainIds }, organizationId: fixtureClinics[0].organizationId,
            } });
            assert.equal(removed.count, 2, 'Only the two fixture-owned chains must be removed');
          });
        } finally {
          await prisma.$disconnect();
        }
      }
      await page.reload();
      await settled();
    }
  });
  await test('English language, document language and persisted preference', async () => {
    await page.locator('.workspace-account > summary').click();
    await page.locator('.language-switch').getByRole('button',{name:'EN',exact:true}).click();
    await page.waitForFunction(() => document.documentElement.lang === 'en');
    await openDirectory();
    assert.deepEqual(await page.locator('.workspace-directory .story-nav-chapter h2').allTextContents(),
      ['The working day', 'Continuity of care', 'The practice', 'The team']);
    await page.keyboard.press('Escape');
    assert.equal(await page.locator('h1').innerText(),'Today');
    await shot('desktop-dashboard-en');
    await page.reload(); await settled();
    assert.equal(await page.locator('h1').innerText(),'Today');
  });
  await test('Notification modal, read-state, filters and compose fields', async () => {
    const trigger=page.getByRole('button',{name:'Notifications and tasks',exact:true});
    await trigger.click(); const dialog=page.locator('.workspace-notifications-dialog');
    await dialog.waitFor({state:'visible'});
    if (await dialog.getByRole('button',{name:'Mark all read',exact:true}).count()) {
      await dialog.getByRole('button',{name:'Mark all read',exact:true}).click();
      await dialog.getByRole('button',{name:'Unread',exact:true}).click();
      assert.equal(await dialog.locator('.notification-row').count(),0);
    }
    await dialog.getByRole('button',{name:'Compose',exact:true}).click();
    assert.equal(await dialog.locator('input[name=subject]').count(),1);
    assert.equal(await dialog.locator('textarea[name=body]').count(),1);
    await shot('desktop-notification-compose');
    await closeWithEscape(dialog,trigger);
  });
  await test('Responsive menu, keyboard containment and breakpoint recovery', async () => {
    for (const width of [320,390,768,1100]) {
      await page.setViewportSize({width,height:844});
      await shot(`dashboard-${width}`);
      const controls = await page.locator('.workspace-utility-bar').evaluate(bar => {
        const selectors = ['h1', '.ai-native-assistant > summary', '.topbar-actions > button', '.workspace-account > summary'];
        return selectors.map(selector => {
          const node = bar.querySelector(selector);
          const rect = node.getBoundingClientRect();
          return {left:rect.left, right:rect.right, width:rect.width, height:rect.height,
            hit:selector === 'h1' || node.contains(document.elementFromPoint(rect.left + rect.width / 2, rect.top + rect.height / 2))};
        });
      });
      for (let index = 1; index < controls.length; index++) {
        assert.ok(controls[index - 1].right <= controls[index].left + 1, `Overlapping utility controls at ${width}px`);
        assert.ok(controls[index].hit, `Obscured utility control at ${width}px`);
        assert.ok(controls[index].width >= 32 && controls[index].height >= 32, 'Utility controls must retain usable hit areas');
      }
      // The clinic and the language stand in the account menu, whole and in reach at every width.
      const account = page.locator('.workspace-account');
      await account.locator('summary').click();
      assert.ok((await account.locator('.workspace-organization').innerText()).length > 0);
      for (const name of ['VI', 'EN']) {
        const box = await account.getByRole('button', {name, exact:true}).boundingBox();
        assert.ok(box.x >= 0 && box.x + box.width <= width && box.width >= 32 && box.height >= 32, `The language switch must be in reach at ${width}px`);
      }
      await account.locator('summary').click();
      const trigger=page.getByRole('button',{name:'Open workspace menu',exact:true});
      await trigger.click();
      const dialog=page.locator('.workspace-menu-dialog');
      await shot(`navigation-${width}`);
      await closeWithEscape(dialog,trigger);
    }
    await page.getByRole('button',{name:'Open workspace menu',exact:true}).click();
    await page.setViewportSize({width:1101,height:900});
    await page.locator('.workspace-menu-dialog').waitFor({state:'hidden'});
    assert.equal(await page.locator('.workspace-desktop-navigation').isVisible(),true);
    await shot('dashboard-1101');
  });
  await test('Selected patient continuity through real journey and billing links', async () => {
    await page.setViewportSize({width:1440,height:900});
    await page.goto(`${base}/patients`); await settled();
    const row=page.locator('.patient-layout .row-link').first();
    await row.click();
    await page.waitForURL(url => Boolean(url.searchParams.get('patientId')));
    await settled();
    const id=new URL(page.url()).searchParams.get('patientId'); assert.ok(id,'Patient selection must update URL');
    await shot('desktop-patient-selected');
    for (const route of ['journey','billing','schedule']) {
      const href=await page.locator(`.patient-quick-actions a[href^="/${route}?"]`).getAttribute('href');
      assert.equal(new URL(href,base).searchParams.get('patientId'),id);
    }
    await page.locator('.patient-quick-actions a[href^="/journey?"]').click();
    await page.waitForURL(url => url.pathname === '/journey' && url.searchParams.get('patientId') === id);
    await page.locator('.patient-chart').waitFor({state:'visible'});
    await settled();
    assert.equal(await page.locator('h1').innerText(),'Patients');
    assert.equal(await page.locator('.workspace-desktop-navigation [aria-current=page]').getAttribute('href'),'/patients');
    assert.equal(new URL(page.url()).searchParams.get('patientId'),id);
    await shot('desktop-journey-selected');
    await writeFile(`${output}/odontogram-dom.html`, await page.locator('.patient-odontogram-editor').evaluate(node => node.outerHTML));
    await page.goto(`${base}/billing?patientId=${encodeURIComponent(id)}`);
    for (const width of [1440,390]) {
      await page.setViewportSize({width,height:900});
      await shot(width === 1440 ? 'desktop-billing-selected' : 'mobile-billing-selected');
      const fields = await page.locator('.billing-balance-form input:not([type=hidden]), .billing-balance-form select').evaluateAll(nodes => nodes.map(node => {
        const rect = node.getBoundingClientRect();
        return {width:rect.width,height:rect.height};
      }));
      assert.equal(fields.length,3,'The receipt form must retain amount, method and reference fields');
      for (const field of fields) assert.ok(field.height >= 44 && field.width >= 100, `Receipt field is too small at ${width}px`);
    }
    await page.goto(`${base}/patients?patientId=${encodeURIComponent(id)}`); await shot('mobile-patient-selected');
    await page.goto(`${base}/journey?patientId=${encodeURIComponent(id)}`); await shot('mobile-journey-selected');
  });
  await test('One record: the header, alerts and tabs follow the patient through every section', async () => {
    const id = 'patient-minh-anh';
    for (const width of [1440, 390]) {
      await page.setViewportSize({width,height:900});
      const headers = [];
      for (const route of ['patients','journey','pharmacy','forms','billing']) {
        await page.goto(`${base}/${route}?patientId=${id}`); await settled();
        const header = page.locator('.patient-record-header');
        assert.equal(await header.count(), 1);
        assert.equal(await header.locator('[aria-current=page]').count(), 1);
        assert.equal(await page.locator('.workspace-desktop-navigation [aria-current=page]').getAttribute('href'), '/patients', `${route} belongs to the patient entry`);
        headers.push([await header.locator('h2').innerText(), await header.locator('.patient-record-alerts').innerText(), await header.locator('.patient-record-due strong').innerText()]);
        assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth + 2), `${route} must not scroll sideways at ${width}px`);
        const box = await header.boundingBox();
        // With room for it the patient stays in a pane as tall as the window and the work starts beside it at the top; on a phone it is a short head.
        if (width > 1100) {
          assert.ok(box.width <= 320 && box.y === 0 && Math.abs(box.height - 900) <= 1, `${route}: the pane stands beside the work, ${JSON.stringify(box)}`);
          const work = await header.evaluate(node => { const next = [...node.parentElement.children].find(item => item !== node && item.getBoundingClientRect().height > 0).getBoundingClientRect(); return { left: next.left, top: next.top }; });
          assert.ok(work.left >= box.x + box.width && work.top < 120, `${route} must start beside the pane: ${JSON.stringify(work)}`);
          await page.evaluate(() => scrollTo(0, 600));
          assert.equal((await header.boundingBox()).y, 0, 'The pane stays while the work scrolls');
          assert.deepEqual(await page.locator('.workspace-context-controls .search-field').evaluateAll(fields => fields.filter(field => [...field.children].some(part => part.getBoundingClientRect().right > field.getBoundingClientRect().right + 1 || !part.getBoundingClientRect().width)).length), 0, 'The name in the search box stays inside it');
          await page.evaluate(() => scrollTo(0, 0));
        } else assert.ok(box.width <= width && box.height < 200, `The record header must stay compact at ${width}px: ${JSON.stringify(box)}`);
      }
      for (const header of headers) assert.deepEqual(header, headers[0]);
      assert.match(headers[0][1], /allergy/i);
    }
    await page.setViewportSize({width:1440,height:900});
    await page.goto(`${base}/journey?patientId=${id}#chart-services`); await settled();
    const sections = ['chart-admin','chart-note','chart-odontogram','chart-services','chart-timeline'];
    const shown = async () => { const open = []; for (const section of sections) if (await page.locator(`#${section}`).isVisible()) open.push(section); return open; };
    const together = ['chart-odontogram','chart-services'];
    assert.deepEqual(await shown(), together, 'A saved section link opens the tab that holds it');
    // A short list cannot be scrolled to the top, but then all of it is in view.
    const landed = await page.locator('#chart-services').evaluate(node => { const box = node.getBoundingClientRect(); return { top: box.top, bottom: box.bottom, height: innerHeight }; });
    assert.ok(landed.top > 40 && (landed.top < 200 || landed.bottom <= landed.height), `The link must land on the services: ${JSON.stringify(landed)}`);
    for (const width of [1440, 1280, 1024, 390]) {
      await page.setViewportSize({width,height:900});
      const clipped = await page.locator('#chart-services .data-table').evaluate(table => {
        const panel = table.closest('.panel').getBoundingClientRect();
        return [...table.querySelectorAll('tbody :is(th, td, select, input:not([type=hidden]), button)')].filter(node => {
          const box = node.getBoundingClientRect();
          return box.width && (box.right > panel.right + 1 || box.left < panel.left - 1);
        }).length;
      });
      assert.equal(clipped, 0, `Every service column must be visible at ${width}px`);
    }
    await page.setViewportSize({width:1440,height:900});
    const tab = anchor => page.locator(`.record-section-nav a[href="#${anchor}"]`);
    await tab('chart-note').click();
    assert.deepEqual(await shown(), ['chart-note']);
    const note = page.locator('#chart-note textarea[name=medicalHistory]');
    await note.fill('Synthetic unsaved exam note');
    await tab('chart-odontogram').click();
    assert.deepEqual(await shown(), together, 'The tooth chart and the services share one tab');
    await page.goBack();
    assert.deepEqual(await shown(), ['chart-note'], 'Back returns to the previous section');
    assert.equal(await note.inputValue(), 'Synthetic unsaved exam note');
    await tab('chart-odontogram').click();
    await page.goto(`${base}/journey?patientId=${id}&notice=journey-comment-created`); await settled();
    assert.deepEqual(await shown(), together, 'A save returns to the section it was made from');
    await page.goto(`${base}/journey?patientId=patient-gia-han&notice=journey-comment-created`); await settled();
    assert.deepEqual(await shown(), ['chart-note'], 'Another patient starts at the first section');
    await page.goto(`${base}/journey?patientId=${id}#chart-note`); await settled();
    await note.fill('Synthetic unsaved exam note');
    const billingTab = page.locator('.record-section-nav a[href^="/billing?"]');
    page.once('dialog', dialog => dialog.dismiss());
    await billingTab.click();
    assert.equal(new URL(page.url()).pathname, '/journey', 'Declining keeps the unsaved exam open');
    assert.equal(await note.inputValue(), 'Synthetic unsaved exam note');
    page.once('dialog', dialog => dialog.accept());
    await billingTab.click();
    await page.waitForURL(url => url.pathname === '/billing' && url.searchParams.get('patientId') === id);
  });
  await test('Patient list, payments list, prescriptions and forms are reachable without separate menu entries', async () => {
    const id = 'patient-minh-anh';
    await page.setViewportSize({width:1440,height:900});
    await page.goto(`${base}/patients`); await settled();
    const menu = page.locator('.workspace-desktop-navigation');
    for (const href of ['/journey','/billing']) assert.equal(await menu.locator(`a[href="${href}"]`).count(), 0);
    await page.locator('.patient-directory-tabs a[href="/billing"]').click();
    await page.waitForURL(url => url.pathname === '/billing');
    await page.locator('.billing-patient-worklist').waitFor();
    assert.equal(await page.locator('.patient-directory-tabs [aria-current=page]').getAttribute('href'), '/billing');
    const records = new PrismaClient({ adapter: new PrismaPg({ connectionString: process.env.DATABASE_URL }) });
    const code = `QA-FORM-${randomUUID()}`;
    try {
    const { organizationId } = await records.patient.findUniqueOrThrow({ where: { id }, select: { organizationId: true } });
    await records.formTemplate.create({ data: { organizationId, code, name: 'Synthetic consent', type: 'CONSENT', version: '1.0', body: 'Synthetic', schema: {} } });
    for (const [route, open] of [['pharmacy','.service-action-row .primary-button'], ['forms','.toolbar-actions .primary-button']]) {
      await page.goto(`${base}/${route}?patientId=${id}`); await settled();
      await page.locator(open).click();
      assert.equal(await page.locator('dialog[open] input[name=patientId]').inputValue(), id, `${route} starts with the open patient`);
      await page.keyboard.press('Escape');
      assert.equal(await page.locator('.metric-grid').count(), 0, 'Clinic-wide figures stay on the clinic-wide page');
      await page.goto(`${base}/${route}?patientId=unknown-patient`); await settled();
      assert.equal(await page.locator('.patient-record-header').count(), 0);
      assert.equal(await page.locator(open).count(), 0, 'An unknown patient opens nothing');
      await page.goto(`${base}/${route}`); await settled();
      assert.equal(await page.locator('.metric-grid').count(), 1);
      assert.equal(await menu.locator('[aria-current=page]').getAttribute('href'), `/${route}`);
    }
    await page.goto(`${base}/forms?patientId=${id}`); await settled();
    await page.locator('.toolbar-actions .primary-button').click();
    const send = page.locator('dialog[open] form');
    const template = await records.formTemplate.findFirstOrThrow({ where: { code }, select: { id: true } });
    await send.locator('select[name=templateId]').selectOption(template.id);
    await send.locator('button[type=submit]').click();
    await page.locator('.invoice-list', { hasText: 'Synthetic consent' }).waitFor();
    assert.equal(new URL(page.url()).searchParams.get('patientId'), id, 'Saving keeps the record open');
    assert.equal(await page.locator('.patient-record-header').count(), 1);
    await page.goto(`${base}/forms?patientId=patient-gia-han`); await settled();
    assert.ok(!(await page.locator('.invoice-list').innerText()).includes('Synthetic consent'), 'A record lists only its own forms');
    } finally {
      await records.patientForm.deleteMany({ where: { template: { code } } });
      await records.formTemplate.deleteMany({ where: { code } });
      await records.$disconnect();
    }
  });
  await test('Management lists are searchable tables and no management tab spills off a phone', async () => {
    const stock = new PrismaClient({ adapter: new PrismaPg({ connectionString: process.env.DATABASE_URL }) });
    const prefix = `QA-LIST-${randomUUID()}`;
    try {
    const clinic = await stock.clinic.findFirstOrThrow({ where: { active: true, organization: { users: { some: { email: 'owner@nhavista.vn' } } } } });
    await stock.inventoryItem.createMany({ data: Array.from({ length: 30 }, (_, index) => ({
      organizationId: clinic.organizationId, clinicId: clinic.id, code: `${prefix}-${index}`, name: `Synthetic stock ${index}`,
      category: 'Synthetic', unit: 'unit', minimumStock: index % 3 ? 0 : 5, onHandQuantity: 2,
    })) });
    await page.setViewportSize({width:1440,height:900});
    await page.goto(`${base}/inventory`); await settled();
    const rows = page.locator('.data-table tbody tr');
    const total = Number(await page.locator('.panel:has(.data-table) .panel-header-action').innerText());
    assert.ok(total > 25 && await rows.count() === 25, 'Stock opens 25 rows without expanding anything');
    await page.locator('.data-table-more').click();
    assert.equal(await rows.count(), Math.min(total, 50));
    const name = await rows.first().locator('strong').innerText();
    await page.locator('.filter-bar input[type=search]').fill(name);
    assert.ok((await rows.locator('strong').allInnerTexts()).includes(name));
    await rows.first().getByRole('button').click();
    await page.locator('dialog[open]').waitFor();
    assert.equal(await page.locator('dialog[open] input[name=name]').inputValue(), name, 'Edit opens the chosen item');
    await page.goto(`${base}/settings`); await settled();
    await page.locator('.settings-staff-panel input[type=search]').fill('frontdesk@');
    assert.equal(await rows.count(), 1);
    await rows.first().getByRole('button').click();
    assert.match(await page.locator('dialog[open]').innerText(), /frontdesk@/);
    await page.setViewportSize({width:390,height:844});
    for (const route of ['staff','inventory','pharmacy','services','reports','settings','forms','accounting']) {
      await page.goto(`${base}/${route}`); await settled();
      const tabs = page.locator('main [role=tab]');
      for (let index = 0, count = Math.max(1, await tabs.count()); index < count; index += 1) {
        if (await tabs.count()) await tabs.nth(index).click();
        const spilled = await page.evaluate(() => [...document.querySelectorAll('main *')].filter(element => {
          const box = element.getBoundingClientRect();
          if (!box.width || !box.height || box.right <= innerWidth + 1) return false;
          for (let parent = element.parentElement; parent && parent !== document.body; parent = parent.parentElement) if (/auto|scroll/.test(getComputedStyle(parent).overflowX)) return false;
          return true;
        }).map(element => element.className).slice(0, 5));
        assert.deepEqual(spilled, [], `${route} tab ${index + 1} must fit a phone`);
      }
    }
    } finally {
      await stock.inventoryItem.deleteMany({ where: { code: { startsWith: prefix } } });
      await stock.$disconnect();
    }
  });
  await test('Remaining route surfaces remain usable with the new shell', async () => {
    for (const width of [1440,390]) {
      await page.setViewportSize({width,height:900});
      for (const route of ['community','patient-app','clinical','treatment']) {
        const response=await page.goto(`${base}/${route}`); assert.equal(response.status(),200);
        await shot(`${width}-${route}`);
        assert.equal(await page.locator('.story-topbar').count(),1);
      }
    }
  });
  await test('The board of chairs is the first screen of the day and moves a visit from the waiting room to the chair and out', async () => {
    const records = new PrismaClient({ adapter: new PrismaPg({ connectionString: process.env.DATABASE_URL }) });
    const desk = await browser.newContext({viewport:{width:1440,height:900},reducedMotion:'reduce'});
    const deskPage = await desk.newPage();
    deskPage.on('pageerror', error => errors.push(error.message));
    const id = `qa-floor-${randomUUID()}`;
    try {
      const chairs = await records.chair.findMany({ where: { clinicId: 'hcm-q1', active: true } });
      const seated = await records.appointment.findMany({ where: { clinicId: 'hcm-q1', status: 'IN_CHAIR' }, select: { chairId: true } });
      const free = chairs.find(chair => chair.operationalStatus !== 'BUSY' && !seated.some(visit => visit.chairId === chair.id));
      assert.ok(free, 'The seeded clinic has a free chair');
      const patient = await records.patient.findUniqueOrThrow({ where: { id: 'patient-minh-anh' } });
      const startsAt = new Date(), endsAt = new Date(Date.now() + 30 * 60_000);
      await records.appointment.create({ data: { id, clinicId: 'hcm-q1', patientId: patient.id, providerId: 'user-dentist', chairId: free.id, status: 'ARRIVED', startsAt, endsAt, reason: 'Synthetic board visit' } });
      await loginForBrowserAudit(deskPage, { baseUrl: base, email: 'frontdesk@nhavista.vn', password: process.env.BROWSER_QA_PASSWORD ?? 'CodexSmoke2026!', evidencePath: `${output}/login-failure-floor` });
      await deskPage.goto(`${base}/schedule`); await deskPage.waitForLoadState('networkidle');
      const board = deskPage.locator('.day-board'), pane = deskPage.locator('.desk-pane');
      assert.equal(await board.locator('[data-chair]').count(), chairs.length, 'Every chair of the clinic has a column');
      const status = async () => (await records.appointment.findUniqueOrThrow({ where: { id } })).status;
      const visit = board.locator(`[data-chair="${free.id}"] [data-person="${id}"]`);
      assert.ok((await pane.locator('.day-queue').innerText()).includes(patient.fullName), 'Whoever waits is listed beside the board');
      const place = async () => visit.evaluate(node => { const box = node.getBoundingClientRect(); return { top: box.top, left: box.left }; });
      const before = await place();
      await visit.focus(); await deskPage.keyboard.press('Enter');
      const panel = pane.locator('.visit-panel');
      assert.equal(await panel.locator('h2').innerText(), patient.fullName);
      assert.ok(await panel.locator('h2').evaluate(node => node === document.activeElement), 'Opening a visit takes the reader to it');
      assert.ok((await panel.locator('.visit-caution').innerText()).includes(patient.medicalAlerts[0]), 'An allergy is read before anything is done');
      assert.deepEqual(await place(), before, 'The board does not move when a visit is opened');
      await deskPage.keyboard.press('Escape');
      assert.ok(await visit.evaluate(node => node === document.activeElement), 'Escape gives the place on the board back');
      await visit.click();
      await panel.getByRole('button', { name: `Mời vào ${free.name}`, exact: true }).click();
      await deskPage.locator(`[data-chair="${free.id}"] [data-person="${id}"].is-seated`).waitFor();
      assert.equal(await status(), 'IN_CHAIR');
      await deskPage.screenshot({path:`${output}/day-board.png`});
      assert.equal(await panel.locator('select').count(), 1, 'Every other change stays available');
      assert.equal(await panel.locator('nav a').count() > 0, true, 'The record is one press away');
      await panel.getByRole('button', { name: 'Xong ca này', exact: true }).click();
      await deskPage.locator(`[data-chair="${free.id}"] [data-person="${id}"].is-done`).waitFor();
      assert.equal(await status(), 'COMPLETED');
      // A tablet's browser hides its bars on the first scroll and the window grows: nothing on the board may change size or place.
      await deskPage.keyboard.press('Escape');
      const sizes = [];
      for (const height of [744, 850]) {
        await deskPage.setViewportSize({width:1450,height});
        assert.deepEqual(await deskPage.evaluate(() => [document.documentElement.scrollHeight <= innerHeight, document.documentElement.scrollWidth <= innerWidth]), [true, true], 'The working screen itself never scrolls');
        sizes.push(await visit.evaluate(node => { const box = node.getBoundingClientRect(); return [Math.round(box.width), Math.round(box.height)]; }));
      }
      assert.deepEqual(sizes[0], sizes[1], 'A visit keeps its size when the window grows');
      for (const width of [768, 390, 320]) {
        await deskPage.setViewportSize({width,height:844});
        assert.ok(await deskPage.evaluate(() => document.documentElement.scrollWidth <= innerWidth + 2), `The board must fit ${width}px`);
        assert.equal(await board.locator('[data-chair]').count(), chairs.length);
        await board.locator('[data-person]').first().evaluate(node => node.click());
        await deskPage.locator('dialog[open] .visit-panel').waitFor();
        await deskPage.keyboard.press('Escape');
        await deskPage.locator('dialog[open]').waitFor({ state: 'detached' });
      }
    } finally {
      await records.appointment.deleteMany({ where: { id } });
      await records.$disconnect(); await desk.close();
    }
  });
  await test('Front desk: schedule first, phone shortcuts and a way out of a forbidden page', async () => {
    const desk = await browser.newContext({viewport:{width:1440,height:900},reducedMotion:'reduce'});
    const deskPage = await desk.newPage();
    deskPage.on('pageerror', error => errors.push(error.message));
    try {
      await loginForBrowserAudit(deskPage, { baseUrl: base, email: 'frontdesk@nhavista.vn',
        password: process.env.BROWSER_QA_PASSWORD ?? 'CodexSmoke2026!', evidencePath: `${output}/login-failure-front-desk` });
      for (const [width, height, limit] of [[1440, 900, 400], [390, 844, 500]]) {
        await deskPage.setViewportSize({width,height});
        await deskPage.goto(`${base}/schedule`); await deskPage.waitForLoadState('networkidle');
        const top = async selector => deskPage.locator(selector).first().evaluate(node => node.getBoundingClientRect().top + scrollY);
        await deskPage.getByRole('button', {name:'Theo ghế', exact:true}).click();
        const board = await top('.day-board');
        assert.ok(board < limit, `The board must start above ${limit}px at ${width}px, got ${board}`);
        await deskPage.getByRole('button', {name:'Danh sách', exact:true}).click();
        const list = await top('.schedule-row:not(.schedule-row-head), .schedule-empty-row');
        assert.ok(list < limit, `The schedule must start above ${limit}px at ${width}px, got ${list}`);
        await deskPage.screenshot({path:`${output}/front-desk-schedule-${width}.png`});
      }
      await deskPage.setViewportSize({width:1440,height:900});
      const listed = await deskPage.locator('.schedule-row:not(.schedule-row-head)').count();
      assert.ok(listed > 0, 'The seeded day has appointments');
      for (const [label, name] of [['Theo ghế','chair'],['Theo bác sĩ','provider']]) {
        await deskPage.getByRole('button', {name:label, exact:true}).click();
        assert.equal(await deskPage.locator('.day-visit').count(), listed, `Every listed appointment has a place in the ${name} grid`);
        await deskPage.screenshot({path:`${output}/front-desk-schedule-${name}.png`});
      }
      await deskPage.reload(); await deskPage.waitForLoadState('networkidle');
      assert.equal(await deskPage.getByRole('button', {name:'Theo bác sĩ', exact:true}).getAttribute('aria-pressed'), 'true', 'The chosen view is remembered');
      await deskPage.locator('.day-visit').first().click();
      await deskPage.locator('.visit-panel select').waitFor();
      await deskPage.keyboard.press('Escape');
      await deskPage.getByRole('button', {name:'Theo ghế', exact:true}).click();
      await deskPage.getByRole('button', {name:'Khoảng sau', exact:true}).click();
      await deskPage.locator('.filter-bar-toggle').first().click();
      const clinic = deskPage.locator('.filter-bar-fields select').first();
      await clinic.selectOption(await clinic.locator('option').nth(1).getAttribute('value'));
      await deskPage.locator('.day-head button').first().click();
      const booking = deskPage.locator('dialog[open] form');
      await booking.waitFor();
      assert.ok(await booking.locator('select[name=chairId]').inputValue(), 'Booking from a chair column keeps that chair');
      assert.ok(await booking.locator('input[name=date]').inputValue() > new Date(Date.now()+7*3600000).toISOString().slice(0,10), 'Booking from the grid keeps the shown day');
      await deskPage.keyboard.press('Escape');
      await deskPage.getByRole('button', {name:'Tuần', exact:true}).click();
      assert.equal(await deskPage.locator('.schedule-week thead th').count(), 8);
      await deskPage.screenshot({path:`${output}/front-desk-schedule-week.png`});
      await deskPage.getByRole('button', {name:'Danh sách', exact:true}).click();
      await deskPage.setViewportSize({width:390,height:844});
      const shortcuts = deskPage.locator('.workspace-shortcuts');
      assert.deepEqual(await shortcuts.locator('a').evaluateAll(nodes => nodes.map(node => node.getAttribute('href'))), ['/schedule','/patients','/crm','/forms']);
      assert.equal(await shortcuts.locator('[aria-current=page]').getAttribute('href'), '/schedule');
      await shortcuts.locator('a[href="/patients"]').click();
      await deskPage.waitForURL(url => url.pathname === '/patients');
      await shortcuts.getByRole('button').click();
      const menu = deskPage.locator('.workspace-menu-dialog');
      await menu.waitFor({state:'visible'});
      assert.equal(await menu.locator('a[href="/lab"]').count(), 1, 'The full menu keeps every permitted destination');
      assert.equal(await menu.locator('a[href="/dashboard"]').count(), 0);
      await deskPage.keyboard.press('Escape');
      await deskPage.goto(`${base}/unauthorized`); await deskPage.waitForLoadState('networkidle');
      await deskPage.getByRole('heading', {name:'Bạn chưa có quyền mở trang này', exact:true}).waitFor();
      await deskPage.screenshot({path:`${output}/front-desk-access-denied.png`});
      await deskPage.locator('.access-denied a').click();
      await deskPage.waitForURL(url => url.pathname === '/schedule');
      await deskPage.locator('.workspace-account > summary').waitFor();
    } finally { await desk.close(); }
  });
  await test('Runtime has no unhandled page errors', async () => assert.deepEqual(errors,[]));
} catch(error) {
  console.error(error); process.exitCode=1;
} finally {
  await writeFile(`${output}/results.json`,JSON.stringify({commit:process.env.GITHUB_SHA,results,errors},null,2));
  await context.close(); await browser.close();
  console.log(JSON.stringify({output,results},null,2));
}
