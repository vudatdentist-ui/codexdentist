"use client";

import { ClipboardList } from "lucide-react";
import { DataTable, PanelHeader } from "@/shared/ui";
import type { ServicesModel } from "./services-model";

type Props = Pick<ServicesModel, "filteredServices" | "labels" | "language" | "serviceColumns" | "serviceSection" | "services">;

export function ServiceCatalogSection({ filteredServices, labels, language, serviceColumns, serviceSection, services }: Props) {
  return (
    <>
      {serviceSection === "catalog" && (
      <section className="panel">
        <PanelHeader
          icon={ClipboardList}
          title={labels.catalog}
          action={
            filteredServices.length === services.length
              ? `${services.length}`
              : `${filteredServices.length}/${services.length}`
          }
        />
        <DataTable
          caption={labels.catalog}
          columns={serviceColumns}
          empty={services.length > 0 ? labels.noMatchingServices : labels.noServices}
          language={language}
          pageSize={25}
          rowKey={(service) => service.id}
          rows={filteredServices}
        />
      </section>
      )}
    </>
  );
}
