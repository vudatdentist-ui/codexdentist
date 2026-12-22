import type { DashboardRiskSignal, DashboardWorkspace } from "@/lib/dashboard-types";
import type { TaskInboxWorkspace } from "@/lib/task-inbox-types";

export type AiNativePriority = "high" | "medium" | "low";

export type AiNativeSuggestion = {
  id: string;
  priority: AiNativePriority;
  title: string;
  detail: string;
  href: string;
  source: "dashboard-risk" | "task-inbox" | "capacity" | "healthy";
};

export type AiNativeBriefing = {
  generatedAt: string | null;
  suggestions: AiNativeSuggestion[];
  openItemCount: number;
  highPriorityCount: number;
};

type AiNativeInput = {
  dashboardWorkspace?: DashboardWorkspace | null;
  taskInboxWorkspace?: TaskInboxWorkspace | null;
};

const riskPriority: Record<DashboardRiskSignal["tone"], AiNativePriority> = {
  rose: "high",
  amber: "medium",
  violet: "medium",
  blue: "low",
  teal: "low",
  green: "low",
};

export function buildAiNativeBriefing({
  dashboardWorkspace,
  taskInboxWorkspace,
}: AiNativeInput): AiNativeBriefing {
  const suggestions: AiNativeSuggestion[] = [];

  for (const risk of dashboardWorkspace?.risks ?? []) {
    const numericValue = Number.parseInt(risk.value.replace(/[^0-9-]/g, ""), 10);
    if (Number.isFinite(numericValue) && numericValue <= 0) {
      continue;
    }

    suggestions.push({
      id: `risk-${risk.label}`,
      priority: riskPriority[risk.tone],
      title: risk.label,
      detail: risk.detail,
      href: risk.href,
      source: "dashboard-risk",
    });
  }

  const openTasks = taskInboxWorkspace?.items.filter((item) => item.status.toUpperCase() !== "DONE") ?? [];
  if (openTasks.length > 0) {
    suggestions.push({
      id: "task-inbox",
      priority: openTasks.some((item) => item.priority.toLowerCase() === "high") ? "high" : "medium",
      title: "Công việc cần xử lý",
      detail: `${openTasks.length} việc đang mở trong phạm vi được cấp quyền.`,
      href: "/dashboard",
      source: "task-inbox",
    });
  }

  const activeProviderCount = (dashboardWorkspace?.providerLoads ?? []).filter(
    (provider) => provider.activeCount > 0,
  ).length;
  if (activeProviderCount > 0) {
    suggestions.push({
      id: "capacity-review",
      priority: "low",
      title: "Điều phối công suất",
      detail: `${activeProviderCount} nhân sự đang có lượt hẹn cần theo dõi.`,
      href: "/schedule",
      source: "capacity",
    });
  }

  if (suggestions.length === 0) {
    suggestions.push({
      id: "healthy-practice",
      priority: "low",
      title: "Vận hành ổn định",
      detail: "Không có tín hiệu cần ưu tiên trong dữ liệu hiện tại.",
      href: "/reports",
      source: "healthy",
    });
  }

  const priorityOrder: Record<AiNativePriority, number> = { high: 0, medium: 1, low: 2 };
  suggestions.sort((left, right) => priorityOrder[left.priority] - priorityOrder[right.priority]);

  return {
    generatedAt: dashboardWorkspace?.generatedAt ?? taskInboxWorkspace?.generatedAt ?? null,
    suggestions: suggestions.slice(0, 6),
    openItemCount: openTasks.length,
    highPriorityCount: suggestions.filter((suggestion) => suggestion.priority === "high").length,
  };
}
