"use client";

import { useState } from "react";
import { useFormStatus } from "react-dom";
import { ArrowRight, Sparkles } from "lucide-react";
import Link from "next/link";
import { createWorkItemAction } from "@/app/(app)/dashboard/actions";
import { useDismissableDetails } from "@/shared/ui/dismissable-details";
import { buildAiNativeBriefing, inferTopic, type AssistantInput } from "@/lib/ai-native";

function ConfirmTask({ vi }: { vi: boolean }) {
  const { pending } = useFormStatus();
  return <button className="primary-button" disabled={pending} type="submit">
    {pending ? (vi ? "Đang giao…" : "Assigning…") : (vi ? "Xác nhận giao việc" : "Confirm assignment")}
  </button>;
}

export function AiNativeAssistant(input: AssistantInput) {
  const { vi, taskInboxWorkspace: inbox, permittedViews } = input;
  const details = useDismissableDetails();
  const [query, setQuery] = useState("");
  const [draft, setDraft] = useState<string | null>(null);
  const [clinic, setClinic] = useState("");
  const { answers, suggestions, highPriorityCount } = buildAiNativeBriefing(input);
  const topic = query.trim() ? inferTopic(query) : null;
  const shown = query.trim() ? answers.filter(item => item.key === topic) : suggestions;
  const selected = shown.find(item => item.key === draft && item.count);
  const recipients = inbox?.users.filter(user => user.clinicIds.includes(clinic)) ?? [];
  const canAssign = permittedViews.has("dashboard") && inbox?.source === "database" &&
    inbox.canMutate && !inbox.message && inbox.clinics.length > 0;
  const text = (v: string, e: string) => vi ? v : e;
  const priorities = { high: text("Cao", "High"), medium: text("Trung bình", "Medium"), low: text("Thấp", "Low") };

  return <details className="ai-native-assistant" ref={details}>
    <summary><Sparkles size={18} aria-hidden="true" /><span className="ai-native-label">{text("Trợ lý vận hành", "Operations assistant")}</span>
      {highPriorityCount > 0 && <span className="notification-badge"><span aria-hidden="true">{highPriorityCount}</span><span className="visually-hidden">{highPriorityCount} {text("ưu tiên cao", "high priority")}</span></span>}
    </summary>
    <div className="ai-native-panel">
    <p className="ai-native-assistant-note">{text(
      "Tất cả phòng khám bạn được truy cập · Hộp việc hiển thị tối đa 60 mục. Câu hỏi được xử lý trên thiết bị.",
      "All accessible clinics · Inbox preview limited to 60 items. Questions stay on this device.")}</p>
    <input type="search" spellCheck={false} maxLength={180} autoComplete="off" value={query}
      aria-label={text("Hỏi trợ lý vận hành", "Ask the operations assistant")}
      placeholder={text("Ví dụ, còn bao nhiêu yêu cầu đặt lịch?", "For example, any low stock?")}
      onChange={event => { setQuery(event.currentTarget.value); setDraft(null); }} />
    <div className="ai-native-topics">
      {answers.filter(item => ["schedule", "inventory", "billing", "crm"].includes(item.key)).map(item =>
        <button key={item.key} type="button" onClick={() => { setDraft(null); setQuery(item.title); }}>{item.title}</button>)}
    </div>
    <div aria-live="polite">
      {!shown.length && <p className="workspace-caption">{query.trim()
        ? text("Chưa nhận diện được chủ đề phù hợp. Hãy chọn một gợi ý.", "No matching topic. Choose a suggestion.")
        : !inbox || inbox.message ? text("Chưa tải được hộp việc.", "Inbox unavailable.")
        : text("Chưa có mục cần ưu tiên trong dữ liệu hiện có.", "No priorities in the available data.")}</p>}
      {shown.map(item => <div className="ai-native-row" key={item.key}>
        <Link className={`ai-native-suggestion ${item.priority}`} href={item.href} prefetch={false}>
          <span className="ai-native-priority" aria-hidden="true" />
          <span><strong>{item.title}</strong><small>{item.detail}{!!item.count && ` · ${text("Ưu tiên", "Priority")} ${priorities[item.priority].toLowerCase()}`}</small></span>
          <ArrowRight size={16} aria-hidden="true" />
        </Link>
        {canAssign && !!item.count && !draft &&
          <button className="workspace-text-button" type="button" onClick={() => {
            setClinic(inbox.clinics.length === 1 ? inbox.clinics[0].id : "");
            setDraft(item.key);
          }}>{text("Soạn giao việc", "Draft task")}</button>}
      </div>)}
    </div>
    {canAssign && selected && <form className="staff-form compact task-inbox-form" action={createWorkItemAction} key={selected.key}>
      <label>{text("Công việc", "Task")}<input required name="title" defaultValue={selected.title} /></label>
      <label>{text("Phòng khám", "Clinic")}<select name="clinicId" required value={clinic} onChange={e => setClinic(e.target.value)}>
        <option value="">{text("Chọn phòng khám", "Choose clinic")}</option>
        {inbox.clinics.map(c => <option key={c.id} value={c.id}>{c.name}</option>)}
      </select></label>
      <label>{text("Người phụ trách", "Assignee")}<select key={clinic} required name="assignedToId" disabled={!clinic}>
        <option value="">{clinic && !recipients.length ? text("Chưa có nhân sự tại đây", "No staff at this clinic") : text("Chọn người phụ trách", "Choose assignee")}</option>
        {recipients.map(user => <option key={user.id} value={user.id}>{user.fullName}</option>)}
      </select></label>
      <label>{text("Ưu tiên", "Priority")}<select name="priority" defaultValue={selected.priority}>
        {Object.entries(priorities).map(([key, label]) => <option key={key} value={key}>{label}</option>)}
      </select></label>
      <label>{text("Hạn xử lý", "Due date")}<input type="date" required name="dueAt" /></label>
      <label>{text("Ghi chú", "Notes")}<textarea rows={3} name="detail" defaultValue={selected.note} /></label>
      <button type="button" className="secondary-button" onClick={() => setDraft(null)}>{text("Hủy bản nháp", "Discard draft")}</button>
      <ConfirmTask vi={vi} />
    </form>}
    </div>
  </details>;
}
