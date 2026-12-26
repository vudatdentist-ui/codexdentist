"use client";

import { ClipboardList, WalletCards } from "lucide-react";
import { Button, FilterBar, MetricCard, WorkspaceTabs } from "@/shared/ui";
import { ServiceCreateDialog } from "./ServiceCreateDialog";
import { CompensationPolicyDialog } from "./CompensationPolicyDialog";
import { CompensationPolicySection } from "./CompensationPolicySection";
import { ServiceCatalogSection } from "./ServiceCatalogSection";
import { ServiceConfigDialog } from "./ServiceConfigDialog";
import { defaultServicePolicyDraftShares, workspaceMessageText } from "./services-shared";
import { useServicesModel } from "./services-model";

export function ServicesPanel(props: Parameters<typeof useServicesModel>[0]) {
  const model = useServicesModel(props);
  const { activeCount, canMutate, categories, labels, language, notice, policies, serviceCategoryFilter, serviceSearchText, serviceSection, services, servicesWorkspace, setPolicyDraftShares, setServiceCategoryFilter, setServiceModal, setServiceSearchText, setServiceSection, stepCount } = model;

  return (
    <section className="view-stack">
      {(servicesWorkspace?.message || notice) && (
        <div className={notice ? "schedule-alert action" : "schedule-alert"}>
          {notice ?? workspaceMessageText(servicesWorkspace?.message, language)}
        </div>
      )}
      <div className="metric-grid">
        <MetricCard label={labels.services} value={String(services.length)} tone="blue" />
        <MetricCard label={labels.active} value={String(activeCount)} tone="teal" />
        <MetricCard label={labels.policy} value={String(policies.length)} tone="green" />
        <MetricCard label={labels.steps} value={String(stepCount)} tone="violet" />
      </div>
      <WorkspaceTabs className="service-section-tabs" role="tablist" aria-label={labels.services}>
        <button
          className={serviceSection === "catalog" ? "active" : ""}
          type="button"
          role="tab"
          aria-selected={serviceSection === "catalog"}
          onClick={() => setServiceSection("catalog")}
        >
          {labels.catalog}
        </button>
        <button
          className={serviceSection === "compensation" ? "active" : ""}
          type="button"
          role="tab"
          aria-selected={serviceSection === "compensation"}
          onClick={() => setServiceSection("compensation")}
        >
          {labels.compensation}
        </button>
      </WorkspaceTabs>
      <div className="service-action-row">
        {serviceSection === "catalog" ? (
          <Button
            variant="primary"
            disabled={!canMutate || categories.length === 0}
            onClick={() => setServiceModal("service")}
          >
            <ClipboardList size={16} />
            {labels.addService}
          </Button>
        ) : (
          <Button
            variant="primary"
            disabled={!canMutate}
            onClick={() => {
              setPolicyDraftShares(defaultServicePolicyDraftShares);
              setServiceModal("policy");
            }}
          >
            <WalletCards size={16} />
            {labels.addPolicy}
          </Button>
        )}
      </div>
      {serviceSection === "catalog" && (
        <FilterBar label={language === "vi" ? "Bộ lọc" : "Filters"} leading={<input aria-label={labels.searchServices} type="search"
              value={serviceSearchText}
              onChange={(event) => setServiceSearchText(event.currentTarget.value)}
              placeholder={labels.searchServicesPlaceholder}
            />}>
          <label>
            <span>{labels.category}</span>
            <select
              value={serviceCategoryFilter}
              onChange={(event) => setServiceCategoryFilter(event.currentTarget.value)}
            >
              <option value="all">{labels.allCategories}</option>
              {categories.map((category) => (
                <option value={category.code} key={category.id}>
                  {language === "en" ? category.nameEn ?? category.name : category.name}
                </option>
              ))}
            </select>
          </label>
        </FilterBar>
      )}
      <ServiceCreateDialog {...model} />
      <CompensationPolicyDialog {...model} />
      <CompensationPolicySection {...model} />
      <ServiceCatalogSection {...model} />
      <ServiceConfigDialog {...model} />
    </section>
  );
}
