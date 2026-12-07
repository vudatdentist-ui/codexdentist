"use client";

import { useEffect, useState, useTransition, type FormEvent } from "react";
import { CalendarPlus, Inbox, RefreshCw, Send, X } from "lucide-react";
import { OperationalDialog } from "@/components/ui/WorkspaceControls";
import type { SocialChannel, SocialConversation, SocialInboxActions, SocialInboxScope, SocialMessage } from "@/features/integrations/chatwoot-inbox";
import styles from "./SocialInbox.module.css";

type Labels = (vi: string, en: string) => string;
type WithActions = { actions: SocialInboxActions };
const channelName = (channel: SocialChannel) => channel === "messenger" ? "Messenger" : "Chat website";

function messageFor(code: string, t: Labels) {
  switch (code) {
    case "conflict": return t("Khung giờ đã có lịch. Hãy chọn giờ khác.", "That time is booked. Choose another slot.");
    case "patient-duplicate-phone": return t("Số điện thoại đã có hồ sơ. Hãy tìm bệnh nhân theo số này.", "This phone number already has a record. Search for it.");
    case "chatwoot-reply-closed": return t("Kênh đã đóng thời gian trả lời.", "The channel's reply window has closed.");
    case "chatwoot-input-invalid": return t("Kiểm tra thông tin vừa nhập.", "Check the details you entered.");
    default: return t("Chưa xác nhận được thao tác. Hãy tải lại để kiểm tra.", "The operation could not be confirmed. Reload to check.");
  }
}

export function SocialInbox({ language, actions }: { language: "vi" | "en" } & WithActions) {
  const [scope, setScope] = useState<SocialInboxScope | null>(null);
  const [opened, setOpened] = useState(false);
  const [unavailable, setUnavailable] = useState(false);
  const t: Labels = (vi, en) => language === "vi" ? vi : en;

  useEffect(() => {
    let ignore = false;
    actions.getSocialInboxAction().then(result => {
      if (ignore) return;
      if (result.ok) setScope(result.data);
      else setUnavailable(true);
    }).catch(() => { if (!ignore) setUnavailable(true); });
    return () => { ignore = true; };
  }, [actions]);

  if (!scope) return unavailable ? <p role="status">{t("Chưa tải được hộp thư.", "Could not load the inbox.")}</p> : null;
  return <section className={styles.section}>
    <button type="button" className="secondary-button" onClick={() => setOpened(value => !value)} aria-expanded={opened}>
      <Inbox size={16} aria-hidden /> {t("Hộp thư khách hàng", "Customer inbox")}
    </button>
    {opened && <InboxContent scope={scope} t={t} actions={actions} />}
  </section>;
}

function InboxContent({ scope, t, actions }: { scope: SocialInboxScope; t: Labels } & WithActions) {
  const [channel, setChannel] = useState(scope.channels[0]);
  const [selected, select] = useState<SocialConversation | null>(null);
  return <div className={styles.panel}>
    <header className={styles.header}>
      <h2>{t("Hộp thư khách hàng", "Customer inbox")}</h2>
      <label>{scope.clinicName}
        <select aria-label={t("Kênh", "Channel")} value={channel} onChange={event => {
          setChannel(event.target.value as SocialChannel);
          select(null);
        }}>
          {scope.channels.map(value => <option key={value} value={value}>{channelName(value)}</option>)}
        </select>
      </label>
    </header>
    <div className={styles.inbox}>
      <ConversationList key={channel} channel={channel} selected={selected?.id} select={select} t={t} actions={actions} />
      {selected ? <Thread key={`${channel}/${selected.id}`} channel={channel} initial={selected} t={t} actions={actions} />
        : <p>{t("Chọn một hội thoại để xem tin nhắn.", "Select a conversation to read its messages.")}</p>}
    </div>
  </div>;
}

function ConversationList({ channel, selected, select, t, actions }: {
  channel: SocialChannel; selected?: string; select: (row: SocialConversation) => void; t: Labels;
} & WithActions) {
  const [rows, setRows] = useState<SocialConversation[]>([]);
  const [page, setPage] = useState(1);
  const [refresh, setRefresh] = useState(0);
  const [hasMore, setHasMore] = useState(false);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState(false);
  useEffect(() => {
    let ignore = false;
    actions.getSocialConversationsAction(channel, page).then(result => {
      if (ignore) return;
      setError(!result.ok);
      if (result.ok) {
        setRows(result.data.conversations);
        setHasMore(result.data.hasMore);
      }
    }).catch(() => { if (!ignore) setError(true); }).finally(() => { if (!ignore) setLoading(false); });
    return () => { ignore = true; };
  }, [actions, channel, page, refresh]);
  return <aside className={styles.list}>
    <button type="button" disabled={loading} onClick={() => { setLoading(true); setRefresh(value => value + 1); }}>
      <RefreshCw size={15} aria-hidden /> {t("Làm mới hội thoại", "Refresh conversations")}
    </button>
    {error ? <p role="alert">{t("Chưa tải được hội thoại.", "Could not load conversations.")}</p>
      : loading ? <p role="status">{t("Đang tải…", "Loading…")}</p>
      : rows.length === 0 ? <p>{t("Chưa có hội thoại ở trang này.", "No conversations on this page.")}</p>
      : <ul>{rows.map(row => <li key={row.id}>
        <button type="button" aria-pressed={selected === row.id} onClick={() => select(row)}>
          {row.name || t("Khách chưa có tên", "Unnamed visitor")}
          {row.unread > 0 && <span className={styles.badge} aria-label={t("Tin chưa đọc", "Unread messages")}>{row.unread}</span>}
        </button>
      </li>)}</ul>}
    <div className={styles.actions}>
      <button type="button" disabled={loading || page === 1} onClick={() => { setLoading(true); setPage(value => value - 1); }}>{t("Trước", "Previous")}</button>
      <button type="button" disabled={loading || !hasMore || page === 1000} onClick={() => { setLoading(true); setPage(value => value + 1); }}>{t("Sau", "Next")}</button>
    </div>
  </aside>;
}

function Thread({ channel, initial, t, actions }: { channel: SocialChannel; initial: SocialConversation; t: Labels } & WithActions) {
  const [conversation, setConversation] = useState(initial);
  const [messages, setMessages] = useState<SocialMessage[]>([]);
  const [before, setBefore] = useState<string | null>(null);
  const [loaded, setLoaded] = useState(false);
  const [text, setText] = useState("");
  const [error, setError] = useState("");
  const [notice, setNotice] = useState("");
  const [operationId, setOperationId] = useState<string | null>(null);
  const [needsReview, setNeedsReview] = useState(false);
  const [booking, setBooking] = useState(false);
  const [pending, start] = useTransition();

  function applyThread(result: Awaited<ReturnType<SocialInboxActions["getSocialThreadAction"]>>, older = false) {
    if (!result.ok) { setError(result.error); return; }
    setConversation(result.data.conversation);
    setMessages(current => older ? [...new Map([...result.data.messages, ...current].map(message => [message.id, message])).values()] : result.data.messages);
    setBefore(result.data.before);
    setLoaded(true);
    if (!older) {
      setOperationId(result.data.operationId);
      setNeedsReview(false);
    }
  }

  useEffect(() => {
    let ignore = false;
    actions.getSocialThreadAction(channel, initial.id).then(result => { if (!ignore) applyThread(result); })
      .catch(() => { if (!ignore) setError("chatwoot-operation-unconfirmed"); });
    return () => { ignore = true; };
  }, [actions, channel, initial.id]);

  function load(older = false) {
    setError("");
    start(async () => {
      try { applyThread(await actions.getSocialThreadAction(channel, initial.id, older ? before ?? undefined : undefined), older); }
      catch { setError("chatwoot-operation-unconfirmed"); }
    });
  }

  function reply(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (pending || needsReview || !operationId || !conversation.canReply || !text.trim()) return;
    setError("");
    setNotice("");
    // Keep the draft out of the composer after an uncertain outcome to avoid sending it twice.
    const submitted = text;
    start(async () => {
      try {
        const result = await actions.sendSocialReplyAction(channel, conversation.id, submitted, operationId);
        if (!result.ok) { setError(result.error); setNeedsReview(true); setText(""); return; }
        setMessages(current => [...current, result.data.message]);
        setOperationId(result.data.nextOperationId);
        setText("");
        setNotice(result.data.message.status === "failed" ? t("Kênh báo gửi thất bại.", "The channel reported a send failure.")
          : t("Đã chuyển tin nhắn đến kênh.", "Reply submitted to the channel."));
      } catch { setError("chatwoot-operation-unconfirmed"); setNeedsReview(true); setText(""); }
    });
  }

  return <div className={styles.thread}>
    <header className={styles.header}>
      <h3>{conversation.name || t("Khách chưa có tên", "Unnamed visitor")}</h3>
      <div className={styles.actions}>
        <button type="button" disabled={pending} onClick={() => load()}><RefreshCw size={15} aria-hidden />{t("Tải tin mới", "Refresh messages")}</button>
        <button type="button" disabled={!loaded} onClick={() => setBooking(true)}><CalendarPlus size={15} aria-hidden />{t("Đặt lịch hẹn", "Book appointment")}</button>
      </div>
    </header>
    {error && <p role="alert">{messageFor(error, t)}</p>}
    {notice && <p role="status">{notice}</p>}
    {!loaded && !error && <p role="status">{t("Đang tải tin nhắn…", "Loading messages…")}</p>}
    {before && <button type="button" disabled={pending} onClick={() => load(true)}>{t("Tin nhắn cũ hơn", "Older messages")}</button>}
    <ol aria-label={t("Tin nhắn", "Messages")} className={styles.messages}>
      {messages.map(message => <li key={message.id} data-direction={message.direction}>
        <p>{message.content}</p>
        {message.hasAttachment && <small>{t("Có tệp đính kèm", "Attachment included")}</small>}
        <small>{message.createdAt > 0 && new Date(message.createdAt * 1000).toLocaleString("vi-VN", { timeZone: "Asia/Ho_Chi_Minh" })}
          {message.status === "failed" && ` · ${t("Gửi thất bại", "Send failed")}`}</small>
      </li>)}
    </ol>
    {loaded && (conversation.canReply ? <form className={styles.form} onSubmit={reply}>
      <label>{t("Trả lời khách", "Reply to customer")}
        <textarea value={text} onChange={event => setText(event.target.value)} maxLength={2000} rows={3} required disabled={pending} />
      </label>
      <button type="submit" className="primary-button" disabled={pending || needsReview || !text.trim()}>
        <Send size={15} aria-hidden />{t("Gửi trả lời", "Send reply")}
      </button>
    </form> : <p>{t("Kênh hiện không cho phép trả lời hội thoại này.", "This channel currently disallows replies to this conversation.")}</p>)}
    {booking && <Booking channel={channel} conversation={conversation} t={t} actions={actions}
      close={() => setBooking(false)} onBooked={() => {
        setBooking(false);
        setNotice(t("Đã tạo lịch hẹn.", "Appointment booked."));
      }} />}
  </div>;
}

function Booking({ channel, conversation, t, close, onBooked, actions }: {
  channel: SocialChannel; conversation: SocialConversation; t: Labels; close: () => void; onBooked: () => void;
} & WithActions) {
  const [providers, setProviders] = useState<Array<{ id: string; fullName: string }> | null>(null);
  const [patients, setPatients] = useState<Array<{ id: string; fullName: string; phone: string | null }> | null>(null);
  const [query, setQuery] = useState("");
  const [newPatient, setNewPatient] = useState(false);
  const [patient, setPatient] = useState<{ id: string; fullName: string } | null>(null);
  const [error, setError] = useState("");
  const [pending, start] = useTransition();
  const title = t("Đặt lịch từ hội thoại", "Book from conversation");
  useEffect(() => {
    let ignore = false;
    actions.getSocialAppointmentOptionsAction(channel, conversation.id).then(result => {
      if (ignore) return;
      if (result.ok) setProviders(result.data);
      else setError(result.error);
    }).catch(() => { if (!ignore) setError("chatwoot-operation-unconfirmed"); });
    return () => { ignore = true; };
  }, [actions, channel, conversation.id]);

  function search(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    setError("");
    start(async () => {
      try {
        const result = await actions.findSocialAppointmentPatientsAction(channel, conversation.id, query);
        if (result.ok) setPatients(result.data);
        else setError(result.error);
      } catch { setError("chatwoot-operation-unconfirmed"); }
    });
  }

  function createPatient(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const fields = new FormData(event.currentTarget);
    const name = String(fields.get("name") ?? "");
    const phone = String(fields.get("phone") ?? "");
    setError("");
    start(async () => {
      try {
        const result = await actions.createSocialAppointmentPatientAction(channel, conversation.id, name, phone);
        if (result.ok) { setPatient({ id: result.data.id, fullName: name.trim() }); setNewPatient(false); }
        else setError(result.error);
      } catch { setError("chatwoot-operation-unconfirmed"); }
    });
  }

  function book(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!patient) return;
    const fields = new FormData(event.currentTarget);
    fields.set("patientId", patient.id);
    setError("");
    start(async () => {
      try {
        const result = await actions.bookSocialAppointmentAction(channel, conversation.id, fields);
        if (result.ok) onBooked();
        else setError(result.error);
      } catch { setError("chatwoot-operation-unconfirmed"); }
    });
  }

  return <OperationalDialog label={title} onClose={close}>
    <div className={styles.booking}>
      <header className={styles.header}><h2>{title}</h2>
        <button type="button" aria-label={t("Đóng", "Close")} onClick={close}><X size={18} aria-hidden /></button>
      </header>
      {error && <p role="alert">{messageFor(error, t)}</p>}
      {patient ? <div className={styles.actions}><strong>{patient.fullName}</strong>
        <button type="button" disabled={pending} onClick={() => setPatient(null)}>{t("Đổi bệnh nhân", "Change patient")}</button></div>
        : newPatient ? <form className={styles.form} onSubmit={createPatient}>
          <label>{t("Họ tên bệnh nhân", "Patient name")}<input name="name" defaultValue={conversation.name} required maxLength={150} /></label>
          <label>{t("Số điện thoại đã xác nhận", "Confirmed phone number")}<input name="phone" type="tel" required maxLength={24} /></label>
          <div className={styles.actions}><button type="submit" disabled={pending}>{t("Tạo hồ sơ", "Create patient")}</button>
            <button type="button" disabled={pending} onClick={() => setNewPatient(false)}>{t("Tìm hồ sơ có sẵn", "Find existing patient")}</button></div>
        </form> : <>
          <form className={styles.form} onSubmit={search}>
            <label>{t("Tên hoặc số điện thoại", "Name or phone number")}
              <input value={query} onChange={event => setQuery(event.target.value)} minLength={2} maxLength={80} required />
            </label>
            <div className={styles.actions}><button type="submit" disabled={pending}>{t("Tìm bệnh nhân", "Search patients")}</button>
              <button type="button" disabled={pending} onClick={() => setNewPatient(true)}>{t("Hồ sơ mới", "New patient")}</button></div>
          </form>
          {patients && (patients.length ? <ul className={styles.patientResults}>{patients.map(row => <li key={row.id}>
            <button type="button" disabled={pending} onClick={() => setPatient(row)}>{row.fullName} {row.phone}</button>
          </li>)}</ul> : <p>{t("Không tìm thấy hồ sơ phù hợp.", "No matching patient records.")}</p>)}
        </>}
      {patient && (providers?.length ? <form className={styles.form} onSubmit={book}>
        <label>{t("Người khám", "Provider")}<select name="providerId" required defaultValue="">
          <option value="" disabled>{t("Chọn người khám", "Select a provider")}</option>
          {providers.map(provider => <option key={provider.id} value={provider.id}>{provider.fullName}</option>)}
        </select></label>
        <div className={styles.when}>
          <label>{t("Ngày hẹn", "Date")}<input type="date" name="date" required /></label>
          <label>{t("Giờ hẹn (Việt Nam)", "Time (Vietnam)")}<input type="time" name="time" required /></label>
          <label>{t("Số phút", "Minutes")}<input type="number" name="duration" min={15} max={240} defaultValue={30} required /></label>
        </div>
        <label>{t("Lý do khám", "Visit reason")}<input name="reason" required maxLength={250} /></label>
        <button type="submit" className="primary-button" disabled={pending}>{t("Xác nhận đặt lịch", "Confirm appointment")}</button>
      </form> : <p>{providers ? t("Phòng khám chưa có người khám để đặt lịch.", "No providers can be booked at this clinic.")
        : t("Đang tải danh sách người khám…", "Loading providers…")}</p>)}
    </div>
  </OperationalDialog>;
}
