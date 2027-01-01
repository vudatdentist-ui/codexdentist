import test from 'node:test';
import assert from 'node:assert/strict';
import { createRequire } from 'node:module';
const { load } = createRequire(import.meta.url)('./source-loader.cjs');
const plain = value => JSON.parse(JSON.stringify(value));
const model = load('src/modules/schedule/schedule-grid-model.ts');
const board = load('src/modules/schedule/day-board-model.ts');
const dates = load('src/modules/schedule/schedule-dates.ts');
// 08:00 in Vietnam is 01:00 UTC.
const visit = (id, time, duration, extra = {}) => ({ id, duration, chairId: 'c1', providerId: 'p1', provider: 'Dr', room: 'Chair', clinicId: 'A', time,
  startsAt: new Date(Date.parse(`2026-03-02T${time}:00+07:00`)).toISOString(), ...extra });
const chairs = [{ id: 'c1', name: 'Chair 1', clinicId: 'A' }, { id: 'c2', name: 'Chair 2', clinicId: 'A' }];
const providers = [{ id: 'p1', name: 'Dr', role: 'DENTIST', clinicIds: ['A'] }];
const resources = options => plain(model.gridResources({ chairs, providers, onlyInUse: false, unassignedLabel: 'None', view: 'chair', appointments: [], ...options }));

const day = '2026-03-02', at = time => Date.parse(`${day}T${time}:00+07:00`);
const ends = visit => ({ ...visit, endsAt: new Date(Date.parse(visit.startsAt) + visit.duration * 60_000).toISOString() });
const hours = (visits, now = null) => { const span = board.boardSpan(visits.map(ends), day, now); return [board.clockLabel(span.from), (span.to - span.from) / 3_600_000, span.hours.length]; };

test('the hours of the board follow Vietnam time and widen for early and late visits', () => {
  assert.deepEqual(plain(hours([])), ['08:00', 10, 10]);
  assert.deepEqual(plain(hours([visit('a', '06:40', 30), visit('b', '19:30', 60)])), ['06:00', 15, 15]);
  assert.deepEqual(plain(hours([visit('late', '23:30', 90)])), ['08:00', 17, 17], 'A visit past midnight keeps its whole length');
  assert.deepEqual(plain(hours([], at('07:20'))), ['07:00', 11, 11], 'Now is always on the board of today');
});
test('every appointment has a column, including unassigned and inactive chairs', () => {
  assert.deepEqual(resources({}).map(item => item.id), ['c1', 'c2']);
  const appointments = [visit('a', '09:00', 30), visit('b', '10:00', 30, { chairId: null }), visit('c', '11:00', 30, { chairId: 'gone', room: 'Old chair' })];
  const listed = resources({ appointments, onlyInUse: true });
  assert.deepEqual(listed.map(item => item.name), ['Chair 1', 'None', 'Old chair']);
  for (const appointment of appointments) assert.ok(listed.some(item => item.id === model.resourceIdOf(appointment, 'chair')));
});
test('overlapping visits share the width; back-to-back visits do not', () => {
  const layout = plain(board.boardVisits([visit('c', '10:00', 30), visit('a', '09:00', 60), visit('b', '09:30', 30)].map(ends), null));
  assert.deepEqual(layout.map(({ appointment, lane, lanes }) => [appointment.id, lane, lanes]), [['a', 0, 2], ['b', 1, 2], ['c', 0, 1]]);
});
test('a visit that runs over lasts until now and makes room for the next one', () => {
  const visits = [visit('over', '09:00', 30, { status: 'In chair' }), visit('next', '09:30', 30, { status: 'Arrived' }), visit('done', '08:00', 30, { status: 'Completed' })].map(ends);
  const layout = plain(board.boardVisits(visits, at('09:45')));
  assert.deepEqual(layout.map(item => [item.appointment.id, board.clockLabel(item.to), board.clockLabel(item.booked), item.lanes]), [['done', '08:30', '08:30', 1], ['over', '09:45', '09:30', 2], ['next', '10:00', '10:00', 2]]);
  assert.equal(board.freeUntil(board.boardVisits([visit('later', '15:00', 30, { status: 'Confirmed' })].map(ends), at('09:45')), at('09:45')), at('15:00'));
  assert.equal(board.freeUntil([], at('09:45')), null);
});
test('a press on the board books that quarter of an hour, never one that has passed', () => {
  const span = board.boardSpan([], day, null);
  assert.equal(board.clockLabel(board.pressedTime(span, .11, null)), '09:00');
  assert.equal(board.clockLabel(board.pressedTime(span, .11, at('10:20'))), '10:30');
  assert.equal(board.clockLabel(board.pressedTime(span, .5, at('10:20'))), '13:00');
});
test('date ranges cross months and shift by whole days', () => {
  assert.deepEqual(plain(dates.dateInputRange('2026-02-27', '2026-03-01')), ['2026-02-27', '2026-02-28', '2026-03-01']);
  assert.equal(dates.shiftDateInput('2026-01-01', -1), '2025-12-31');
  assert.equal(dates.vietnamDateInputFromIso('2026-03-01T17:30:00Z'), '2026-03-02');
});
test('a week runs from Monday, a month from its first day, and the arrows move by what is shown', () => {
  const range = (...args) => Object.values(plain(dates.shiftRange(...args)));
  assert.deepEqual(plain(dates.rangeAround('week', '2026-03-01')), { start: '2026-02-23', end: '2026-03-01' });
  assert.deepEqual(plain(dates.rangeAround('month', '2026-02-14')), { start: '2026-02-01', end: '2026-02-28' });
  assert.equal(dates.rangeKind('2026-02-01', '2026-02-28'), 'month');
  assert.equal(dates.rangeKind('2026-02-03', '2026-02-05'), null);
  assert.deepEqual(range('2026-03-01', '2026-03-31', -1), ['2026-02-01', '2026-02-28']);
  assert.deepEqual(range('2026-02-23', '2026-03-01', 1), ['2026-03-02', '2026-03-08']);
  assert.deepEqual(range('2026-03-02', '2026-03-02', -1), ['2026-03-01', '2026-03-01']);
  assert.deepEqual(range('2026-02-03', '2026-02-05', 1), ['2026-02-06', '2026-02-08']);
});

test('the pane beside the board knows who waits, who pays and whom to ask in', () => {
  const at = minute => new Date(Date.UTC(2026, 0, 5, 1, minute)).toISOString();
  const visit = (id, status, minute, more = {}) => ({ id, patientId: `p-${id}`, patient: id, clinicId: 'c', provider: 'D', room: '', procedure: '', time: '', status, duration: 30, startsAt: at(minute), endsAt: at(minute + 30), ...more });
  const chairs = [{ id: 'a', name: 'A', clinicId: 'c' }, { id: 'b', name: 'B', clinicId: 'c' }, { id: 'busy', name: 'C', clinicId: 'c', operationalStatus: 'BUSY' }];
  const people = board.placePeople([
    visit('late', 'Arrived', 5, { chairId: 'a', providerId: 'one' }), visit('waits', 'Arrived', 10, { chairId: 'b', providerId: 'two' }), visit('seated', 'In chair', 0, { chairId: 'a', providerId: 'one' }),
    visit('owes', 'Completed', 1), visit('again', 'Completed', 2, { patientId: 'p-owes' }), visit('clear', 'Completed', 3), visit('next', 'Confirmed', 50, { chairId: 'b' }), visit('gone', 'Cancelled', 55),
  ], chairs, { 'p-owes': 500_000 });
  assert.deepEqual(plain(people.chairs.map(item => [item.now?.id ?? null, item.next?.id ?? null])), [['seated', null], [null, 'next'], [null, null]]);
  assert.deepEqual(plain(people.waiting.map(item => item.id)), ['late', 'waits']);
  assert.deepEqual(plain(people.paying.map(item => item.id)), ['owes'], 'A person who owes stands at the desk once; one who owes nothing has left');
  assert.deepEqual(plain(people.coming.map(item => item.id)), ['next']);
  assert.equal(board.nextInvitation(people)?.appointment.id, 'waits', 'The first whose own chair is free, not the first who came');
  assert.equal(board.nextInvitation(people)?.chairId, 'b');
  assert.equal(board.nextInvitation(board.placePeople([visit('only', 'Arrived', 5, { providerId: 'one' })], [chairs[2]])), null, 'A chair out of use is not offered');
  const over = visit('x', 'In chair', 0);
  assert.equal(board.minutesOver(over, Date.parse(at(45))), 15);
});
