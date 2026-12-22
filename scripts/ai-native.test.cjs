const { test } = require('node:test');
const assert = require('node:assert/strict');
const { load } = require('./audit-source-loader.cjs');

const { buildAiNativeBriefing, inferTopic } = load('src/lib/ai-native.ts');

const permittedViews = new Set(['dashboard', 'billing', 'inventory', 'schedule', 'crm', 'staff', 'patients', 'learning']);
const baseDashboard = {
  generatedAt: '2026-12-13T08:00:00+07:00',
  risks: [],
  providerLoads: [],
};

test('builds scoped suggestions with stable priority ordering', () => {
  const briefing = buildAiNativeBriefing({
    vi: true, permittedViews,
    dashboardWorkspace: {
      ...baseDashboard,
      risks: [
        { label: 'Công nợ quá hạn', value: '2.000.000 ₫', detail: 'Theo dõi công nợ', tone: 'amber', href: '/billing' },
        { label: 'Lịch hẹn cần xử lý', value: '3', detail: 'Có lịch hẹn', tone: 'rose', href: '/schedule' },
      ],
      providerLoads: [{ providerId: 'u1', name: 'Bác sĩ', role: 'DENTIST', appointmentCount: 2, activeCount: 1 }],
    },
    taskInboxWorkspace: {
      items: [{ id: 'work-1', kind: 'notification', status: 'OPEN', priority: 'high' }],
    },
  });

  assert.equal(briefing.generatedAt, baseDashboard.generatedAt);
  assert.equal(briefing.openItemCount, 1);
  assert.equal(briefing.highPriorityCount, 2);
  assert.equal(briefing.suggestions[0].href, '/schedule');
  assert.equal(briefing.suggestions[1].href, '/dashboard');
  assert.ok(briefing.suggestions.some(item => item.href === '/billing'));
  assert.ok(briefing.suggestions.some(item => item.href === '/schedule' && item.source === 'capacity'));
});

test('ignores completed work and zero-valued risks', () => {
  const briefing = buildAiNativeBriefing({
    vi: true, permittedViews,
    dashboardWorkspace: {
      ...baseDashboard,
      risks: [{ label: 'Không còn công nợ', value: '0 ₫', detail: 'Ổn định', tone: 'rose', href: '/billing' }],
    },
    taskInboxWorkspace: { items: [{ id: 'work-done', kind: 'notification', status: 'done', priority: 'high' }] },
  });

  assert.equal(briefing.openItemCount, 0);
  assert.equal(briefing.suggestions.length, 0);
  assert.equal(briefing.answers.find(x => x.key === 'billing').count, 0);
});

test('local classifier handles unseen bilingual phrasing and abstains on unknown queries', () => {
  for (const [query, expected] of [
    ['còn bao nhiêu yêu cầu đặt lịch?', 'schedule'], ['LỊCH HẸN chờ xác nhận', 'schedule'],
    ['Co nhung hoa don qua han nao?', 'billing'], ['How many overdue invoices?', 'billing'],
    ['Cần nhập thêm vật tư gì?', 'inventory'], ['Any low stock today?', 'inventory'],
    ['nhac goi lai', 'crm'], ['đơn nghỉ phép mới', 'staff'], ['đào tạo', 'learning'],
    ['ai thiếu đồng thuận?', 'patients'], ['email lỗi', 'notifications'], ['công việc', 'tasks'],
    ['công suất', 'capacity'], ['thời tiết hôm nay?', null], ['crm billing', null], ['', null],
  ]) assert.equal(inferTopic(query), expected, query);
  for (const vi of [true, false]) {
    const { answers } = buildAiNativeBriefing({ permittedViews, vi });
    for (const item of answers.filter(x => ['schedule','billing','inventory','crm'].includes(x.key))) {
      assert.equal(inferTopic(item.title), item.key, item.title);
    }
  }
});

test('scoped routes ignore external destinations, inaccessible topics and private free text', () => {
  const result = buildAiNativeBriefing({
    permittedViews: new Set(['schedule']), vi: false,
    dashboardWorkspace: { ...baseDashboard, risks: [{ href: '/billing', value: '9', tone: 'rose' }] },
    taskInboxWorkspace: { items: [
      {kind: 'billing', status: 'OPEN', priority: 'high'},
      {kind: 'schedule', status: 'REQUESTED', title: 'Private', patientName: 'Private', href: '//external', priority: 'medium'},
      {kind: 'schedule', status: 'CANCELLED', priority: 'high'},
    ] },
  });
  assert.equal(result.suggestions.length, 1);
  assert.equal(result.suggestions[0].href, '/schedule');
  assert.equal(result.suggestions[0].count, 1);
  assert.equal(result.highPriorityCount, 0);
  assert.doesNotMatch(JSON.stringify(result), /Private|external|billing/);
});

test('dashboard total supersedes preview and missing inbox is distinct from empty', () => {
  const dashboardWorkspace = { ...baseDashboard, risks: [
    { href: '/billing', tone: 'rose', value: '27' },
    { href: 'https://invalid.example', tone: 'rose', value: '99' },
  ] };
  const {suggestions} = buildAiNativeBriefing({permittedViews, dashboardWorkspace,
    taskInboxWorkspace: { items: [{kind:'billing', status:'PARTIAL', priority:'high'}] }});
  assert.equal(suggestions.length, 1);
  assert.equal(suggestions[0].count, 27);
  for (const taskInboxWorkspace of [null, {message: 'error'}, {items: []}]) {
    const result = buildAiNativeBriefing({permittedViews, taskInboxWorkspace});
    assert.equal(result.answers.find(x => x.key === 'crm').count, taskInboxWorkspace?.items ? 0 : null);
  }
});

test('operational counts are restricted to authorized, loaded sources', () => {
  const input = {vi: true, permittedViews: new Set(['lab','sterilization']), taskInboxWorkspace: {items: []}};
  for (const view of input.permittedViews) {
    const operations = {view, count: 2};
    const {suggestions, answers} = buildAiNativeBriefing({...input, operations});
    assert.equal(suggestions.length, 1);
    assert.equal(suggestions[0].count, 2);
    assert.equal(inferTopic(suggestions[0].title), view);
    assert.equal(answers.find(a => a.key !== view).count, null);
    assert.equal(buildAiNativeBriefing({...input, operations, permittedViews}).suggestions.length, 0);
  }
});
