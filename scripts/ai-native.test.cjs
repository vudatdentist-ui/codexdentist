const { test } = require('node:test');
const assert = require('node:assert/strict');
const { load } = require('./audit-source-loader.cjs');

const { buildAiNativeBriefing } = load('src/lib/ai-native.ts');

const baseDashboard = {
  generatedAt: '2026-12-13T08:00:00+07:00',
  risks: [],
  providerLoads: [],
};

test('builds scoped suggestions with stable priority ordering', () => {
  const briefing = buildAiNativeBriefing({
    dashboardWorkspace: {
      ...baseDashboard,
      risks: [
        { label: 'Công nợ quá hạn', value: '2.000.000 ₫', detail: 'Theo dõi công nợ', tone: 'amber', href: '/billing' },
        { label: 'Lịch hẹn cần xử lý', value: '3', detail: 'Có lịch hẹn', tone: 'rose', href: '/schedule' },
      ],
      providerLoads: [{ providerId: 'u1', name: 'Bác sĩ', role: 'DENTIST', appointmentCount: 2, activeCount: 1 }],
    },
    taskInboxWorkspace: {
      items: [{ id: 'task-1', status: 'OPEN', priority: 'high' }],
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
    dashboardWorkspace: {
      ...baseDashboard,
      risks: [{ label: 'Không còn công nợ', value: '0 ₫', detail: 'Ổn định', tone: 'rose', href: '/billing' }],
    },
    taskInboxWorkspace: { items: [{ id: 'done', status: 'done', priority: 'high' }] },
  });

  assert.equal(briefing.openItemCount, 0);
  assert.equal(briefing.suggestions.length, 1);
  assert.equal(briefing.suggestions[0].source, 'healthy');
});
