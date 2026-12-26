"use client";

import { Settings } from "lucide-react";
import { useSearchParams } from "next/navigation";
import { useState, type ChangeEvent } from "react";
import { useAppLanguage } from "@/components/AppLanguage";
import { visibleActionNoticeParam } from "@/lib/action-notices";
import { formatVnd } from "@/lib/data";
import type { ServicesWorkspace } from "@/lib/services-types";
import { normalizeSearchText } from "@/shared/search";
import { Button, type DataColumn } from "@/shared/ui";
import { type ServicePolicyDraftShareKey, StatusPill, defaultServicePolicyDraftShares, servicePolicyShareTotalsWarning, useNoticeText } from "./services-shared";
import { getLabels } from "./services-labels";

export function useServicesModel({
  servicesWorkspace,
}: {
  servicesWorkspace?: ServicesWorkspace | null;
}) {
  const { language } = useAppLanguage();
  const searchParams = useSearchParams();
  const notice = useNoticeText(visibleActionNoticeParam(searchParams.get("notice")));
  const labels = getLabels(language);
  const categories = servicesWorkspace?.categories ?? [];
  const policies = servicesWorkspace?.policies ?? [];
  const inventoryItems = servicesWorkspace?.inventoryItems ?? [];
  const services = servicesWorkspace?.services ?? [];
  const canMutate = servicesWorkspace?.canMutate ?? false;
  const canDeleteServices = servicesWorkspace?.canDelete ?? false;
  const [serviceModal, setServiceModal] = useState<"service" | "policy" | null>(
    null,
  );
  const [serviceSection, setServiceSection] = useState<"catalog" | "compensation">("catalog");
  const [serviceConfigTab, setServiceConfigTab] = useState<"details" | "steps" | "materials">("details");
  const [serviceSearchText, setServiceSearchText] = useState("");
  const [serviceCategoryFilter, setServiceCategoryFilter] = useState("all");
  const [editingServiceId, setEditingServiceId] = useState("");
  const [policyDraftShares, setPolicyDraftShares] = useState(
    defaultServicePolicyDraftShares,
  );
  const editingService =
    services.find((service) => service.id === editingServiceId) ?? null;
  const activeCount = services.filter((service) => service.status === "ACTIVE").length;
  const stepCount = services.reduce(
    (total, service) => total + service.steps.length,
    0,
  );
  const policyDraftWarning = servicePolicyShareTotalsWarning(
    policyDraftShares.consultant +
      policyDraftShares.operator +
      policyDraftShares.clinicalSupport,
    policyDraftShares.assistantPrimary + policyDraftShares.assistantSecondary,
    language,
  );
  const normalizedServiceSearch = normalizeSearchText(serviceSearchText);
  const filteredServices = services.filter((service) => {
    const matchesCategory =
      serviceCategoryFilter === "all" || service.categoryCode === serviceCategoryFilter;
    const matchesSearch =
      !normalizedServiceSearch ||
      normalizeSearchText(
        [
          service.code,
          service.name,
          service.nameEn ?? "",
          service.categoryName,
          service.status,
          service.targetMode,
          service.defaultCompensationRuleName ?? "",
          String(service.defaultPrice),
        ].join(" "),
      ).includes(normalizedServiceSearch);

    return matchesCategory && matchesSearch;
  });
  const updatePolicyDraftShare =
    (key: ServicePolicyDraftShareKey) =>
    (event: ChangeEvent<HTMLInputElement>) => {
      const parsed = Number(event.currentTarget.value);

      setPolicyDraftShares((current) => ({
        ...current,
        [key]: Number.isFinite(parsed) ? parsed : 0,
      }));
    };
  const serviceColumns: Array<DataColumn<ServicesWorkspace["services"][number]>> = [
    { key: "name", header: labels.services, cell: (service) => (
      <span className="cell-stack"><strong>{service.name}</strong><small>{service.code}</small></span>
    ) },
    { key: "category", header: labels.category, cell: (service) => service.categoryName },
    { key: "price", header: labels.defaultPrice, align: "end", cell: (service) => formatVnd(service.defaultPrice) },
    { key: "policy", header: labels.policy, cell: (service) => service.defaultCompensationRuleName ?? (language === "vi" ? "Chưa có" : "None") },
    { key: "status", header: labels.status, cell: (service) => <StatusPill status={service.status} /> },
    { key: "configure", header: "", align: "end", cell: (service) => (
      <Button
        compact
        onClick={() => {
          setEditingServiceId(service.id);
          setServiceConfigTab("details");
        }}
      >
        <Settings size={16} aria-hidden="true" />
        {labels.configure}<span className="visually-hidden"> {service.name}</span>
      </Button>
    ) },
  ];

  return { activeCount, canDeleteServices, canMutate, categories, editingService, filteredServices, inventoryItems, labels, language, notice, policies, policyDraftWarning, serviceCategoryFilter, serviceColumns, serviceConfigTab, serviceModal, serviceSearchText, serviceSection, services, servicesWorkspace, setEditingServiceId, setPolicyDraftShares, setServiceCategoryFilter, setServiceConfigTab, setServiceModal, setServiceSearchText, setServiceSection, stepCount, updatePolicyDraftShare };
}

export type ServicesModel = ReturnType<typeof useServicesModel>;
