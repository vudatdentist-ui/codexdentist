"use client";

import { ArrowRight, Sparkles } from "lucide-react";
import Link from "next/link";
import { buildAiNativeBriefing } from "@/lib/ai-native";
import type { DashboardWorkspace } from "@/lib/dashboard-types";
import type { TaskInboxWorkspace } from "@/lib/task-inbox-types";
import { useAppLanguage } from "@/components/AppLanguage";

export function AiNativeAssistant({
  dashboardWorkspace,
  taskInboxWorkspace,
}: {
  dashboardWorkspace?: DashboardWorkspace | null;
  taskInboxWorkspace?: TaskInboxWorkspace | null;
}) {
  const { language } = useAppLanguage();
  const vi = language === "vi";
  const briefing = buildAiNativeBriefing({ dashboardWorkspace, taskInboxWorkspace });
  const text = (v: string, e: string) => (vi ? v : e);

  return (
    <section className="ai-native-assistant" aria-labelledby="ai-native-assistant-title">
      <div className="ai-native-assistant-heading">
        <div>
          <h2 id="ai-native-assistant-title"><Sparkles size={18} aria-hidden="true" />{text("Trợ lý vận hành", "Operations assistant")}</h2>
          <p className="ai-native-assistant-note">
            {text("Gợi ý tự động từ dữ liệu bạn được cấp quyền. Không gửi dữ liệu ra ngoài và không tự thay đổi hồ sơ.", "Automatic suggestions from your scoped data. No data is sent outside and no records are changed automatically.")}
          </p>
        </div>
        <span className="workspace-caption">{briefing.highPriorityCount} {text("ưu tiên cao", "high priority")}</span>
      </div>
      <div className="ai-native-suggestion-list">
        {briefing.suggestions.map((suggestion) => (
          <Link className={`ai-native-suggestion ${suggestion.priority}`} href={suggestion.href} key={suggestion.id}>
            <span className="ai-native-priority" aria-hidden="true" />
            <span><strong>{suggestion.title}</strong><small>{suggestion.detail}</small></span>
            <ArrowRight size={16} aria-hidden="true" />
          </Link>
        ))}
      </div>
    </section>
  );
}
