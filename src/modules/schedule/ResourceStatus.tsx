import type { Appointment, Clinic } from "@/lib/data";
import type { ScheduleChairOption, ScheduleProviderOption } from "@/lib/schedule-types";
import { EmptyState } from "@/shared/ui";
import type { ScheduleFilterContext } from "./AppointmentControls";
import { ChairStatusCard, ProviderStatusCard } from "./ResourceStatusCards";

/** Which chairs and which people can work right now, clinic by clinic. */
export function ResourceStatus({ appointments, canMutate, chairs, clinics, empty, labels, providers, scheduleContext }: {
  appointments: Appointment[]; canMutate: boolean; chairs: ScheduleChairOption[]; clinics: Clinic[]; empty: string;
  labels: Record<string, string>; providers: ScheduleProviderOption[]; scheduleContext: ScheduleFilterContext;
}) {
  const seated = appointments.filter(item => item.status === "In chair");
  const block = (title: string, summary: string, own: (clinic: Clinic) => { ready: number; cards: React.ReactNode[] }) => <section className="resource-status">
    <h2>{title}</h2>
    {clinics.map(clinic => {
      const { cards, ready } = own(clinic);
      return <div className="schedule-resource-group" key={clinic.id}>
        <div className="schedule-resource-group-header">{clinics.length > 1 && <strong>{clinic.name}</strong>}<span>{ready}/{cards.length} {summary}</span></div>
        {cards.length > 0 ? cards : <EmptyState label={empty} />}
      </div>;
    })}
  </section>;
  return <>
    {block(labels.chairBoard, labels.chairSummary, clinic => {
      const own = chairs.filter(chair => chair.clinicId === clinic.id), taken = (id: string) => seated.find(item => item.chairId === id);
      return { ready: own.filter(chair => chair.operationalStatus !== "BUSY" && !taken(chair.id)).length,
        cards: own.map(chair => <ChairStatusCard key={chair.id} chair={chair} appointment={taken(chair.id)} canMutate={canMutate} labels={labels} scheduleContext={scheduleContext} />) };
    })}
    {block(labels.doctorBoard, labels.providerSummary, clinic => {
      const own = providers.filter(provider => provider.clinicIds.includes(clinic.id));
      return { ready: own.filter(provider => provider.operationalStatus !== "BUSY").length,
        cards: own.map(provider => <ProviderStatusCard key={provider.id} provider={provider} appointment={seated.find(item => item.providerId === provider.id)} busy={provider.operationalStatus === "BUSY"} canMutate={canMutate} labels={labels} scheduleContext={scheduleContext} />) };
    })}
  </>;
}
