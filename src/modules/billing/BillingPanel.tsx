"use client";

import { useBillingPanelModel } from "./billing-model";
import { BillingPanelView } from "./billing-view";

export function BillingPanel({ permittedViews, ...props }: Parameters<typeof useBillingPanelModel>[0] & { permittedViews: ReadonlySet<string> }) {
  const model = useBillingPanelModel(props);
  return <BillingPanelView {...model} permittedViews={permittedViews} />;
}
