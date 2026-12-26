"use client";

import { ClipboardList, Printer, Settings } from "lucide-react";
import { EmptyState, IconButton, PanelHeader } from "@/shared/ui";
import type { PharmacyModel } from "./pharmacy-model";

type Props = Pick<PharmacyModel, "activePharmacySection" | "canMutate" | "setEditingTemplateId" | "setPrintPatientId" | "setPrintingTemplateId" | "templates" | "text">;

export function TemplateListSection({ activePharmacySection, canMutate, setEditingTemplateId, setPrintPatientId, setPrintingTemplateId, templates, text }: Props) {
  return (
    <>
      {activePharmacySection === "templates" ? (
        <section className="panel">
          <PanelHeader icon={ClipboardList} title={text.templateList} action={`${templates.length}`} />
          <div className="record-grid">
            {templates.length > 0 ? (
              templates.map((template) => (
                <article className="record-tile pharmacy-edit-tile pharmacy-template-card" key={template.id}>
                  <IconButton
                    small className="pharmacy-card-print"
                    onClick={() => {
                      setPrintingTemplateId(template.id);
                      setPrintPatientId("");
                    }}
                    label={`${text.print} ${template.name}`}
                  >
                    <Printer size={15} />
                  </IconButton>
                  <IconButton
                    small className="pharmacy-card-edit"
                    disabled={!canMutate}
                    onClick={() => setEditingTemplateId(template.id)}
                    label={`${text.edit} ${template.name}`}
                  >
                    <Settings size={15} />
                  </IconButton>
                  <span>{template.code}</span>
                  <strong>{template.name}</strong>
                  <small>{template.items.map((item) => item.drugName).join(" · ")}</small>
                </article>
              ))
            ) : (
              <EmptyState label={text.empty} />
            )}
          </div>
        </section>
      ) : null}
    </>
  );
}
