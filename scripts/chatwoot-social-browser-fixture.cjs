const assert = require('node:assert/strict');
const { createServer } = require('node:http');
const { once } = require('node:events');

async function startSocialChatwoot() {
  const messageBodies = [];
  const channels = { 3: 'Channel::FacebookPage', 4: 'Channel::WebWidget' };
  const conversation = inbox => ({
    id: inbox * 10, account_id: 1, inbox_id: inbox, status: 'open', can_reply: true,
    meta: { channel: channels[inbox], sender: { name: inbox === 3 ? 'Khách Messenger' : 'Khách website' } },
    last_activity_at: 1796115600, unread_count: 1,
  });
  const message = (inbox, id, content, type = 0) => ({
    id, conversation_id: inbox * 10, inbox_id: inbox, message_type: type, content,
    private: false, status: 'sent', created_at: 1796115600,
  });
  const sent = { 3: [], 4: [] };
  const server = createServer(async (req, res) => {
    const url = new URL(req.url, 'http://127.0.0.1');
    const path = url.pathname.replace(/^\/api\/v1\/accounts\/1/, '');
    const json = (data, status = 200) => res.writeHead(status, { 'Content-Type': 'application/json' }).end(JSON.stringify(data));
    if (req.headers.authorization !== 'Bearer synthetic-social-inbox') return json({}, 401);
    if (path === '') return json({ id: 1 });
    if (path === '/inboxes/2') return json({ id: 2, channel_type: 'Channel::Api', greeting_enabled: false });
    const inbox = Number(path.match(/^\/inboxes\/(3|4)$/)?.[1]);
    if (inbox) return json({ id: inbox, channel_type: channels[inbox] });
    if (path === '/conversations') {
      const id = Number(url.searchParams.get('inbox_id'));
      return json({ data: { payload: channels[id] ? [conversation(id)] : [] } });
    }
    const result = path.match(/^\/conversations\/(3|4)0(\/messages)?$/);
    if (!result) return json({}, 404);
    const id = Number(result[1]);
    if (!result[2]) return json(conversation(id));
    if (req.method === 'GET') {
      const privateNote = { ...message(id, 2, 'Synthetic private note', 1), private: true };
      return json({ payload: url.searchParams.has('before') ? [] : [
        message(id, 1, 'Tôi muốn đặt lịch khám răng.'), privateNote, ...sent[id],
      ] });
    }
    let raw = '';
    for await (const chunk of req) raw += chunk;
    try {
      const data = JSON.parse(raw);
      messageBodies.push({ channel: id, ...data });
      const row = { ...message(id, 10 + messageBodies.length, data.content, 1), echo_id: data.echo_id };
      sent[id].push(row);
      return json(row);
    } catch { return json({}, 400); }
  });
  server.listen(0, '127.0.0.1');
  await once(server, 'listening');
  return {
    origin: `http://127.0.0.1:${server.address().port}`, messageBodies,
    async close() { server.close(); server.closeAllConnections(); await once(server, 'close'); },
  };
}

async function checkSocialInbox({ page, browser, loginForBrowserAudit, clinic, org, password, passwordHash, prisma, provider, base, output }) {
  await prisma.user.create({ data: {
    organizationId: org.id, email: 'social-dentist@example.test', fullName: 'Bác sĩ thử nghiệm',
    role: 'DENTIST', passwordHash, clinics: { create: { clinicId: clinic.id } },
  } });
  const receptionist = await prisma.user.create({ data: {
    organizationId: org.id, email: 'social-front-desk@example.test', fullName: 'Lễ tân thử nghiệm',
    role: 'FRONT_DESK', passwordHash, clinics: { create: { clinicId: clinic.id } },
  } });
  const url = '/api/integrations/optional-providers/chatwoot';
  for (const data of [
    { clinicId: null, action: 'save', credentials: {
      baseUrl: provider.origin, apiToken: 'synthetic-social-inbox', accountId: '1', inboxId: '2',
      socialClinicId: clinic.id, messengerInboxId: '3', websiteInboxId: '4',
    } },
    { clinicId: null, action: 'verify' },
  ]) {
    const response = await page.request.post(url, { headers: { origin: base }, data });
    assert.equal(response.status(), 200, JSON.stringify(await response.json()));
  }
  const context = await browser.newContext({ baseURL: base, viewport: { width: 1440, height: 1000 } });
  try {
    const desk = await context.newPage();
    desk.setDefaultTimeout(45000);
    const errors = [];
    desk.on('pageerror', error => errors.push(error.message));
    await loginForBrowserAudit(desk, { baseUrl: base, email: receptionist.email, password, evidencePath: output + '/social-login' });
    await desk.goto('/crm');
    await desk.getByRole('button', { name: 'Hộp thư khách hàng', exact: true }).click();
    await desk.getByRole('button', { name: /Khách Messenger/ }).click();
    await desk.getByText('Tôi muốn đặt lịch khám răng.', { exact: true }).waitFor();
    assert.equal(await desk.getByText('Synthetic private note', { exact: true }).count(), 0);
    await desk.getByLabel('Trả lời khách').fill('Phòng khám có thể nhận lịch sáng mai.');
    await desk.getByRole('button', { name: 'Gửi trả lời', exact: true }).click();
    await desk.getByText('Đã chuyển tin nhắn đến kênh.', { exact: true }).waitFor();
    assert.equal(provider.messageBodies[0]?.channel, 3);
    await desk.getByLabel('Kênh', { exact: true }).selectOption('website');
    await desk.getByRole('button', { name: /Khách website/ }).click();
    await desk.getByLabel('Trả lời khách').fill('Bạn muốn đặt lịch giờ nào?');
    const outbound = desk.waitForRequest(request => request.method() === 'POST' && request.postData()?.includes('Bạn muốn đặt lịch giờ nào?'));
    await desk.getByRole('button', { name: 'Gửi trả lời', exact: true }).click();
    await desk.getByText('Đã chuyển tin nhắn đến kênh.', { exact: true }).waitFor();
    assert.equal(provider.messageBodies[1]?.channel, 4);
    const original = await outbound;
    const headers = { 'next-action': original.headers()['next-action'], 'content-type': original.headers()['content-type'], origin: base };
    const replay = await desk.request.post('/crm', { headers, data: original.postData() });
    assert.match(await replay.text(), /chatwoot-operation-unconfirmed/);
    const changedScope = JSON.parse(original.postData());
    changedScope[0] = 'messenger';
    const foreignInbox = await desk.request.post('/crm', { headers, data: JSON.stringify(changedScope) });
    assert.match(await foreignInbox.text(), /chatwoot-conversation-mismatch/);
    for (const width of [1440, 390, 320]) {
      await desk.setViewportSize({ width, height: 1000 });
      assert.ok(await desk.evaluate(() => document.documentElement.scrollWidth <= innerWidth + 2));
      await desk.screenshot({ path: `${output}/social-inbox-${width}.png`, fullPage: true });
    }
    await desk.getByRole('button', { name: 'Đặt lịch hẹn', exact: true }).click();
    const dialog = desk.getByRole('dialog', { name: 'Đặt lịch từ hội thoại' });
    await dialog.getByRole('button', { name: 'Hồ sơ mới', exact: true }).click();
    await dialog.getByLabel('Họ tên bệnh nhân').fill('Bệnh nhân hội thoại QA');
    await dialog.getByLabel('Số điện thoại đã xác nhận').fill('0900000123');
    await dialog.getByRole('button', { name: 'Tạo hồ sơ', exact: true }).click();
    await dialog.getByLabel('Người khám').selectOption({ label: 'Bác sĩ thử nghiệm' });
    await dialog.getByLabel('Ngày hẹn').fill('2031-01-10');
    await dialog.getByLabel('Giờ hẹn (Việt Nam)').fill('10:00');
    await dialog.getByLabel('Lý do khám').fill('Khám tư vấn');
    await desk.screenshot({ path: `${output}/social-booking-320.png` });
    await dialog.getByRole('button', { name: 'Xác nhận đặt lịch', exact: true }).click();
    await desk.getByText('Đã tạo lịch hẹn.', { exact: true }).waitFor();
    assert.equal(await prisma.appointment.count({ where: { clinicId: clinic.id, reason: 'Khám tư vấn' } }), 1);
    const audit = await prisma.auditLog.findFirstOrThrow({ where: { organizationId: org.id, actorId: receptionist.id, action: 'appointment.created' } });
    assert.equal(audit.metadata.conversation.channel, 'website');
    assert.equal(await prisma.auditLog.count({ where: { organizationId: org.id, actorId: receptionist.id, action: 'chatwoot.reply_requested' } }), 2);
    assert.equal(provider.messageBodies.length, 2);
    assert.deepEqual(errors, []);
    console.log('PASS Chatwoot Messenger and website replies, replay and wrong-inbox denial, CRM booking and 1440/390/320px layout');
  } finally { await context.close(); }
}

module.exports = { startSocialChatwoot, checkSocialInbox };
