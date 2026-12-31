const { test } = require('node:test');
const assert = require('node:assert/strict');
const React = require('react');
const { renderToStaticMarkup } = require('react-dom/server');
const { load } = require('./source-loader.cjs');

const permissions = load('src/lib/permissions.ts');
const data = load('src/lib/data.ts');
const owner = {
  organizationId: 'org', userId: 'owner', fullName: 'Synthetic owner', role: 'OWNER', roles: ['OWNER'],
  roleAssignments: [{ organizationId: 'org', clinicId: null, role: 'OWNER' }],
  activeClinicId: null, clinicIds: ['a1', 'a2', 'b', 'empty'],
  clinics: ['a1', 'a2', 'b', 'empty'].map(id => ({ id, name: id, city: 'Synthetic' })),
};
const clinic = (clinicId, chainId, production, collectedToday) => ({ clinicId, chainId, chainName: chainId, name: clinicId,
  city: 'Synthetic', chairs: 1, providers: 1, todayAppointments: 0, inChair: 0, completed: 0, utilization: 0, production, collectedToday });
const workspace = clinicSummaries => ({ source: 'database', message: null, generatedAt: '2026-11-13T00:00:00Z',
  metrics: [], flow: [], clinicSummaries, risks: [], providerLoads: [], appointments: [] });

function suite(dashboardWorkspace, session = owner) {
  const values = []; let index = 0;
  const { useDentalSuiteModel } = load('src/components/suite-model.tsx', {
    react: { useMemo: fn => fn(), useEffect() {}, useLayoutEffect() {}, useState(initial) {
      const slot = index++;
      if (!(slot in values)) values[slot] = initial;
      return [values[slot], value => { values[slot] = value; }];
    } },
    '@/shared/navigation/router': { useRouter: () => ({}), usePathname: () => '/dashboard', useSearchParams: () => new URLSearchParams() },
    './suite-shared': { initialLanguage: 'en', uiText: { en: {}, vi: {} }, normalizeSearchText: value => value,
      patientSearchMatches: list => list, moduleAiOutput: () => null, buildModuleAiContext: () => ({}), stringifyAiContext: JSON.stringify },
  });
  return () => { index = 0; return useDentalSuiteModel({ activeView: 'dashboard', dashboardWorkspace, session }); };
}

function html(model, language) {
  const { Dashboard } = load('src/modules/dashboard/Dashboard.tsx', {
    'react/jsx-runtime': require('react/jsx-runtime'),
    'lucide-react': new Proxy({}, { get: () => () => null }),
    '@/shared/navigation/Link': ({ children, ...props }) => React.createElement('a', props, children),
    '@/shared/navigation/router': { useSearchParams: () => new URLSearchParams() },
    '@/spa/actions/dashboard': {}, '@/components/AppLanguage': { useAppLanguage: () => ({ language }) },
    '@/components/WorkspaceNotifications': { NotificationComposer: () => null },
    // The home screen hands its own parts to the schedule as tabs; all of them count here.
    '@/modules/schedule/ScheduleBoard': { ScheduleBoard: ({ tabs }) => tabs.map(tab => React.createElement('div', { key: tab.id }, tab.content)) },
    '@/shared/ui': { EmptyState: () => null, PanelHeader: () => null, StatusPill: () => null, WorkspaceNotice: () => null },
  });
  // With the schedule and without it, for roles that may not see it, the figures are the same.
  const pages = [null, { appointments: [] }].map(scheduleWorkspace => renderToStaticMarkup(React.createElement(Dashboard, { ...model, scheduleWorkspace })));
  return { includes: text => pages.every(page => page.includes(text)) };
}

test('the dashboard shows the totals of the selected chain in both languages', () => {
  const render = suite(workspace([clinic('a1', 'one', 180000, 120000), clinic('a2', 'one', 200000, 200000),
    clinic('b', 'two', 300000, 50000), clinic('empty', null, 0, 0)]));
  let model = render();
  assert.equal(model.production, 680000); assert.equal(model.collection, 370000);
  assert.deepEqual(Array.from(model.chainOptions, chain => chain.id), ['one', 'two']);
  for (const [chain, production, cash] of [['one', 380000, 320000], ['two', 300000, 50000], ['missing', 0, 0], ['all', 680000, 370000]]) {
    model.setChainScopeId(chain); model = render();
    assert.equal(model.production, production); assert.equal(model.collection, cash);
    for (const [language, label] of [['en', 'Production (month to date)'], ['vi', 'Doanh thu từ đầu tháng']]) {
      assert.ok(html(model, language).includes(`<dt>${label}</dt><dd>${data.formatVnd(production)}</dd>`), `${language}: ${chain}`);
    }
  }
  const none = suite(workspace([]), { ...owner, clinicIds: [], clinics: [] })();
  assert.equal(none.production, 0); assert.equal(none.collection, 0);
});

test('the dashboard follows the role held in the active clinic', () => {
  for (const role of ['OWNER', 'AREA_MANAGER', 'CLINIC_MANAGER', 'DENTIST', 'HYGIENIST', 'FRONT_DESK', 'BILLING', 'PATIENT']) {
    assert.equal(permissions.canAccessView(role, 'dashboard'), ['OWNER', 'AREA_MANAGER', 'CLINIC_MANAGER'].includes(role));
  }
  const actor = { ...owner, role: 'CLINIC_MANAGER', activeClinicId: 'b', roleAssignments: [
    { organizationId: 'org', clinicId: 'a1', role: 'CLINIC_MANAGER' },
    { organizationId: 'org', clinicId: 'b', role: 'DENTIST' },
  ] };
  assert.equal(permissions.canAccessView(actor, 'dashboard'), false);
  assert.equal(permissions.canAccessView({ ...actor, activeClinicId: 'a1' }, 'dashboard'), true);
});
