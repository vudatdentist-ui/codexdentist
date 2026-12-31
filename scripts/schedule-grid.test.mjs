import test from 'node:test';
import assert from 'node:assert/strict';
import { createRequire } from 'node:module';
const { load } = createRequire(import.meta.url)('./source-loader.cjs');
const plain = value => JSON.parse(JSON.stringify(value));
const model = load('src/modules/schedule/schedule-grid-model.ts');
const floor = load('src/modules/schedule/floor-plan-model.ts');
const dates = load('src/modules/schedule/schedule-dates.ts');
// 08:00 in Vietnam is 01:00 UTC.
const visit = (id, time, duration, extra = {}) => ({ id, duration, chairId: 'c1', providerId: 'p1', provider: 'Dr', room: 'Chair', clinicId: 'A', time,
  startsAt: new Date(Date.parse(`2026-03-02T${time}:00+07:00`)).toISOString(), ...extra });
const chairs = [{ id: 'c1', name: 'Chair 1', clinicId: 'A' }, { id: 'c2', name: 'Chair 2', clinicId: 'A' }];
const providers = [{ id: 'p1', name: 'Dr', role: 'DENTIST', clinicIds: ['A'] }];
const resources = options => plain(model.gridResources({ chairs, providers, onlyInUse: false, unassignedLabel: 'None', view: 'chair', appointments: [], ...options }));

test('grid hours follow Vietnam time and widen for early and late visits', () => {
  assert.deepEqual(plain(model.gridHours([])), { start: 480, end: 1080 });
  assert.deepEqual(plain(model.gridHours([visit('a', '06:40', 30), visit('b', '19:30', 60)])), { start: 360, end: 1260 });
  assert.equal(model.gridHours([visit('late', '23:30', 90)]).end, 1440);
  assert.equal(model.appointmentStart(visit('a', '08:15', 30)), 495);
});
test('every appointment has a column, including unassigned and inactive chairs', () => {
  assert.deepEqual(resources({}).map(item => item.id), ['c1', 'c2']);
  const appointments = [visit('a', '09:00', 30), visit('b', '10:00', 30, { chairId: null }), visit('c', '11:00', 30, { chairId: 'gone', room: 'Old chair' })];
  const listed = resources({ appointments, onlyInUse: true });
  assert.deepEqual(listed.map(item => item.name), ['Chair 1', 'None', 'Old chair']);
  for (const appointment of appointments) assert.ok(listed.some(item => item.id === model.resourceIdOf(appointment, 'chair')));
});
test('overlapping visits share the width; back-to-back visits do not', () => {
  const layout = plain(model.layoutLanes([visit('c', '10:00', 30), visit('a', '09:00', 60), visit('b', '09:30', 30)]));
  assert.deepEqual(layout.map(({ appointment, lane, lanes }) => [appointment.id, lane, lanes]), [['a', 0, 2], ['b', 1, 2], ['c', 0, 1]]);
});
test('bookable half hours skip taken and past time', () => {
  const slots = plain(model.openSlots([visit('a', '08:45', 30)], { start: 480, end: 600 }, 480));
  assert.deepEqual(slots, [480, 570]);
  assert.deepEqual(plain(model.openSlots([], { start: 480, end: 600 }, 570)), [570]);
});
test('date ranges cross months and shift by whole days', () => {
  assert.deepEqual(plain(dates.dateInputRange('2026-02-27', '2026-03-01')), ['2026-02-27', '2026-02-28', '2026-03-01']);
  assert.equal(dates.shiftDateInput('2026-01-01', -1), '2025-12-31');
  assert.equal(dates.vietnamDateInputFromIso('2026-03-01T17:30:00Z'), '2026-03-02');
});

test('the floor plan puts everybody where they are now', () => {
  const at = minute => new Date(Date.UTC(2026, 0, 5, 1, minute)).toISOString();
  const visit = (id, status, minute, more = {}) => ({ id, patientId: `p-${id}`, patient: id, clinicId: 'c', provider: 'D', room: '', procedure: '', time: '', status, duration: 30, startsAt: at(minute), endsAt: at(minute + 30), ...more });
  const chairs = [{ id: 'a', name: 'A', clinicId: 'c' }, { id: 'b', name: 'B', clinicId: 'c' }, { id: 'busy', name: 'C', clinicId: 'c', operationalStatus: 'BUSY' }];
  const people = floor.placePeople([
    visit('late', 'Arrived', 5, { chairId: 'a', providerId: 'one' }), visit('waits', 'Arrived', 10, { chairId: 'b', providerId: 'two' }), visit('seated', 'In chair', 0, { chairId: 'a', providerId: 'one' }),
    visit('owes', 'Completed', 1), visit('again', 'Completed', 2, { patientId: 'p-owes' }), visit('clear', 'Completed', 3), visit('next', 'Confirmed', 50, { chairId: 'b' }), visit('gone', 'Cancelled', 55),
  ], chairs, { 'p-owes': 500_000 });
  assert.deepEqual(plain(people.chairs.map(item => [item.now?.id ?? null, item.next?.id ?? null])), [['seated', null], [null, 'next'], [null, null]]);
  assert.deepEqual(plain(people.waiting.map(item => item.id)), ['late', 'waits']);
  assert.deepEqual(plain(people.paying.map(item => item.id)), ['owes'], 'A person who owes stands at the desk once; one who owes nothing has left');
  assert.deepEqual(plain(people.coming.map(item => item.id)), ['next']);
  assert.equal(floor.nextInvitation(people)?.appointment.id, 'waits', 'The first whose own chair is free, not the first who came');
  assert.equal(floor.nextInvitation(people)?.chairId, 'b');
  assert.equal(floor.nextInvitation(floor.placePeople([visit('only', 'Arrived', 5, { providerId: 'one' })], [chairs[2]])), null, 'A chair out of use is not offered');
  const over = visit('x', 'In chair', 0);
  assert.equal(floor.minutesOver(over, Date.parse(at(45))), 15);
});
test('the building fits every number of chairs and people', () => {
  for (const width of [320, 390, 768, 1376]) for (let chairs = 1; chairs <= 24; chairs++) for (const waiting of [0, 3, 14]) {
    const plan = floor.layOut(width, chairs, waiting, 5, 9);
    const rooms = Array.from({ length: chairs + 1 }, (_, index) => plan.room(index));
    assert.equal(new Set(rooms.map(room => `${room.x},${room.y}`)).size, chairs + 1);
    for (const room of rooms) assert.ok(room.x - plan.cell / 2 >= 0 && room.x + plan.cell / 2 <= plan.W + 1 && room.y + plan.roomHeight <= plan.hall + 1);
    assert.ok(plan.queue(4).y + 70 <= plan.wall, 'The fifth person at the desk is still inside');
    if (waiting) assert.ok(plan.seat(waiting - 1).y + 140 <= plan.wall, 'The last bench is still inside');
    assert.ok(plan.street(plan.shown - 1).y < plan.H);
  }
});
