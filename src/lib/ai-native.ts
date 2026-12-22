import type { DashboardWorkspace } from "@/lib/dashboard-types";
import type { TaskInboxWorkspace, TaskInboxPriority } from "@/lib/task-inbox-types";
import { viewRoutes, type ViewKey } from "@/lib/permissions";

const topics = {
  lab: ["Kiểm tra phiếu labo sẵn sàng giao", "Review ready lab cases", "labo|phieu labo|lab cases|lab"],
  sterilization: ["Rà soát chu trình tiệt trùng không đạt", "Review failed sterilization cycles", "tiet trung|chu trinh khong dat|sterilization|failed cycles"],
  billing: ["Đối soát hóa đơn quá hạn", "Review overdue invoices", "hoa don qua han|cong no|thu tien|no qua han|thanh toan|overdue invoices|billing|outstanding debt"],
  inventory: ["Kiểm tra vật tư sắp hết", "Review low stock", "ton kho|kho|vat tu|sap het|vat tu sap het|hang sap het|nhap hang|low stock|inventory|supplies"],
  schedule: ["Xác nhận yêu cầu đặt lịch", "Review appointment requests", "lich hen|yeu cau dat lich|appointment requests|lich kham|dat lich|xac nhan lich|lich hen cho xac nhan|appointments|schedule|bookings"],
  crm: ["Rà soát CRM", "Review CRM follow-ups", "crm|cham soc khach hang|goi lai|cham soc sau hen|follow up|follow ups|leads"],
  staff: ["Rà soát đơn nghỉ phép", "Review leave requests", "nhan su|nghi phep|don nghi|leave requests|staff"],
  learning: ["Kiểm tra tiến độ học tập", "Review learning progress", "hoc tap|dao tao|khoa hoc|training|learning"],
  patients: ["Kiểm tra đồng thuận", "Review consents", "dong thuan|dong y|consent"],
  notifications: ["Kiểm tra thông báo lỗi", "Review failed notifications", "thong bao loi|email loi|gui that bai|failed notifications|email failures"],
  tasks: ["Rà soát việc đang mở", "Review open tasks", "cong viec|giao viec|viec dang mo|tasks|assignments"],
  capacity: ["Điều phối lịch đội ngũ", "Coordinate staff schedules", "cong suat|bac si|lich doi ngu|provider load|capacity|dentists"],
} as const;
type Topic = keyof typeof topics;
const handoff: Record<Topic, [string, string]> = {
  lab: ["Đối chiếu phiếu đã sẵn sàng với lịch nhận từ labo.", "Check ready cases against the lab delivery schedule."],
  sterilization: ["Rà soát các chu trình không đạt và ghi nhận bước xử lý.", "Review failed cycles and document follow-up."],
  billing: ["Đối chiếu số dư với các phiếu thu và ghi lại hóa đơn còn cần xử lý.", "Reconcile receipts and list invoices that still need attention."],
  inventory: ["Kiểm kê vật tư dưới định mức và đề xuất số lượng cần nhập.", "Verify stock against minimum levels and propose replenishment quantities."],
  schedule: ["Kiểm tra giờ trống của bác sĩ và ghế trước khi xác nhận yêu cầu đặt lịch.", "Check provider and chair availability before confirming requests."],
  crm: ["Rà soát lịch chăm sóc, người phụ trách và bước tiếp theo.", "Review follow-up dates, owners and next steps."],
  staff: ["Đối chiếu đơn nghỉ với ca làm và đề xuất phương án thay ca.", "Check leave requests against shifts and propose coverage."],
  learning: ["Kiểm tra các khóa chưa hoàn tất và hạn hoàn thành.", "Review unfinished courses and due dates."],
  patients: ["Kiểm tra hồ sơ thiếu đồng thuận và ghi lại mục cần bổ sung.", "Review missing consents and document outstanding items."],
  notifications: ["Kiểm tra trạng thái gửi và nguyên nhân lỗi trước khi thử lại.", "Verify delivery status and error before retrying."],
  tasks: ["Rà soát hạn và người phụ trách các việc chưa hoàn thành.", "Review deadlines and owners of open tasks."],
  capacity: ["Đối chiếu lịch đội ngũ với số ghế và các khung giờ còn trống.", "Compare staff schedules with chair and time slot availability."],
};
const topicKeys = Object.keys(topics) as Topic[];
const order = { high: 0, medium: 1, low: 2 };
const destination = (key: Topic): ViewKey => key === "tasks" || key === "notifications" ? "dashboard"
  : key === "capacity" ? "schedule" : key;

// Local nearest-neighbour intent classifier. Only the fixed examples form the index.
function terms(value: string) {
  const words = value.slice(0, 180).toLowerCase().normalize("NFD").replace(/\p{M}/gu, "")
    .replaceAll("đ", "d").match(/[a-z0-9]+/g) ?? [];
  return new Set([...words, ...words.slice(1).map((word, i) => words[i] + " " + word)]);
}

const examples = topicKeys.flatMap(key => topics[key][2].split("|").map(label => ({ key, tokens: terms(label) })));
const frequencies = new Map<string, number>();
for (const { tokens } of examples) {
  for (const token of tokens) frequencies.set(token, (frequencies.get(token) ?? 0) + 1);
}
function weight(token: string) {
  return Math.log((examples.length + 1) / (1 + (frequencies.get(token) ?? 0))) ** 2;
}
function norm(tokens: Set<string>) {
  return Math.sqrt([...tokens].reduce((sum, token) => sum + weight(token), 0));
}

export function inferTopic(question: string) {
  const input = terms(question);
  const known = new Set([...input].filter(token => frequencies.has(token)));
  const length = norm(known);
  if (!length) return null;
  const scores = new Map<Topic, number>();
  for (const { key, tokens } of examples) {
    const shared = [...tokens].filter(token => known.has(token));
    if (tokens.size > 1 && !shared.some(token => token.includes(" "))) continue;
    const score = shared.reduce((sum, token) => sum + weight(token), 0) / (length * norm(tokens));
    scores.set(key, Math.max(scores.get(key) ?? 0, score));
  }
  const [first, second] = [...scores].sort((a, b) => b[1] - a[1]);
  return first && first[1] >= 0.48 && first[1] - (second?.[1] ?? 0) > 0.08 ? first[0] : null;
}

export type AssistantInput = {
  operations?: { view: "lab" | "sterilization"; count: number };
  dashboardWorkspace?: DashboardWorkspace | null;
  taskInboxWorkspace?: TaskInboxWorkspace | null;
  permittedViews: ReadonlySet<ViewKey>;
  vi: boolean;
};

type Signal = { count: number; money?: boolean; priority: TaskInboxPriority; source: "operations" | "dashboard" | "inbox" | "capacity" };

export function buildAiNativeBriefing({ operations, dashboardWorkspace, taskInboxWorkspace, permittedViews, vi }: AssistantInput) {
  const dashboard = permittedViews.has("dashboard") && !dashboardWorkspace?.message ? dashboardWorkspace : null;
  const inbox = taskInboxWorkspace?.message ? null : taskInboxWorkspace;
  const signals = new Map<Topic, Signal>();
  const allowed = (key: Topic) => permittedViews.has(destination(key));
  let openItemCount = 0;
  for (const item of inbox?.items ?? []) {
    if (/^(done|completed|cancelled|canceled|sent|paid|closed)$/i.test(item.status)) continue;
    const key = item.kind === "hr" ? "staff" : item.kind === "notification"
      ? item.id.startsWith("work-") ? "tasks" : item.status === "FAILED" ? "notifications" : null
      : item.kind;
    if (!key || !allowed(key)) continue;
    openItemCount++;
    const prev = signals.get(key);
    const priority = prev && order[prev.priority] < order[item.priority] ? prev.priority : item.priority;
    signals.set(key, { count: (prev?.count ?? 0) + 1, priority, source: "inbox" });
  }
  // Dashboard totals supersede overlapping, capped inbox previews.
  for (const risk of dashboard?.risks ?? []) {
    const key = risk.href === "/dashboard" ? risk.label === "Thông báo lỗi" ? "notifications"
      : risk.label === "Công việc đang mở" ? "tasks" : null
      : topicKeys.find(topic => viewRoutes[destination(topic)] === risk.href);
    const money = key === "billing" && risk.value.endsWith("₫");
    const count = Number(money ? risk.value.replace(/[.\s,₫]/g, "") : risk.value);
    if (!risk.value.trim() || !key || !allowed(key) || !Number.isSafeInteger(count) || count < 0) continue;
    const priority = risk.tone === "rose" ? "high" : signals.get(key)?.priority ?? "medium";
    signals.set(key, { count, priority, money, source: "dashboard" });
  }
  if (dashboard && allowed("capacity")) {
    const count = dashboard.providerLoads.filter(provider => provider.activeCount > 0).length;
    signals.set("capacity", { count, priority: "low", source: "capacity" });
  }
  if (operations && allowed(operations.view)) {
    signals.set(operations.view, { count: operations.count, priority: operations.view === "lab" ? "medium" : "high", source: "operations" });
  }
  const answers = topicKeys.filter(allowed).map(key => {
    const signal = signals.get(key);
    const source = signal?.source ?? (inbox && !["patients", "capacity", "lab", "sterilization"].includes(key) ? "inbox" : null);
    const count = signal?.count ?? (source ? 0 : null);
    const detail = signal?.money ? new Intl.NumberFormat(vi ? "vi-VN" : "en-US", { style: "currency", currency: "VND" }).format(signal.count)
      : source === "capacity" ? (vi ? `${count} nhân sự có lịch đang xử lý` : `${count} staff with active visits`)
      : source === "operations" ? (vi ? `${count} mục trên trang này` : `${count} items on this page`)
      : source === "dashboard" ? (vi ? `${count} mục trên bảng tổng quan` : `${count} dashboard items`)
      : source === "inbox" ? (vi ? `${count} mục trong hộp việc hiện có` : `${count} items in the current inbox`)
      : vi ? "Chưa có dữ liệu trên trang này" : "Data unavailable on this page";
    return { key, note: handoff[key][vi ? 0 : 1], title: topics[key][vi ? 0 : 1], count, detail, href: viewRoutes[destination(key)],
      priority: signal?.priority ?? "low", source };
  });
  const suggestions = answers.filter(item => item.count && item.count > 0)
    .sort((a, b) => order[a.priority] - order[b.priority]);
  return { generatedAt: dashboard?.generatedAt ?? inbox?.generatedAt ?? null, openItemCount, answers, suggestions, highPriorityCount: suggestions.filter(item => item.priority === "high").length };
}
