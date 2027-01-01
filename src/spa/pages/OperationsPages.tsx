import { useEffect, useState } from "react";
import Link from "@/shared/navigation/Link";
import { WorkspaceStatusBanner } from "@/components/WorkspaceStatusBanner";
import { OperationsWorkspaceShell } from "@/workspaces/operations/OperationsWorkspaceShell";
import { CreateLabCaseForm, LabCaseStatusForm } from "@/workspaces/operations/lab-forms";
import { labStatusLabels } from "@/workspaces/operations/lab-labels";
import labStyles from "@/workspaces/operations/lab.module.css";
import {
  SterilizationCreateForms,
  SterilizationStatusForm,
} from "@/workspaces/operations/sterilization-forms";
import { sterilizationStatusLabels } from "@/workspaces/operations/sterilization-labels";
import sterilizationStyles from "@/workspaces/operations/sterilization.module.css";
import { canPerformAction } from "@/lib/actions/permissions";
import { accessibleClinicIds } from "@/lib/tenant-scope";
import { accessibleViews, effectiveRoles, roleLabels } from "@/lib/permissions";
import type { TaskInboxWorkspace } from "@/lib/task-inbox-types";
import type { AppSession } from "@/lib/session";
import { fetchRustJson, SpaApiError } from "../api";
import { clearCachedSession, getCachedSession, setCachedSession } from "../session-cache";
import { navigateTo, useRefreshVersion } from "@/shared/navigation/router";

function loadInbox() {
  return fetchRustJson<TaskInboxWorkspace>("/workspaces/task-inbox").catch(() => null);
}

type LabCaseItem = {
  id: string;
  caseNo: string;
  status: string;
  title: string;
  workType: string;
  laboratoryName: string | null;
  dueAt: string | null;
  patient: { fullName: string };
  clinic: { name: string };
};

type SterilizationCycleItem = {
  id: string;
  cycleNo: string;
  status: string;
  method: string;
  machineName: string | null;
  createdAt: string;
  instruments: Array<{ instrument: { code: string; name: string } }>;
};

type SterilizationInstrumentItem = {
  id: string;
  clinicId: string;
  code: string;
  name: string;
  category: string;
  status: string;
  busy?: boolean;
};

let cachedLabCases: LabCaseItem[] | null = null;
let cachedSterilizationData: {
  cycles: SterilizationCycleItem[];
  instruments: SterilizationInstrumentItem[];
} | null = null;

export function SpaLabPage() {
  const refreshVersion = useRefreshVersion();
  const [inbox, setInbox] = useState<TaskInboxWorkspace | null>();
  const [session, setSession] = useState<AppSession | null>(() => getCachedSession());
  const [casesLoaded, setCasesLoaded] = useState(false);
  const [cases, setCases] = useState<LabCaseItem[]>(() => cachedLabCases ?? []);

  useEffect(() => {
    let cancelled = false;
    async function load() {
      try {
        const [me, res, inboxData] = await Promise.all([
          fetchRustJson<{ session: AppSession }>("/auth/me"),
          fetchRustJson<{ cases: LabCaseItem[] }>("/lab/cases").catch(() => ({ cases: null })),
          loadInbox(),
        ]);
        if (cancelled) return;
        setCachedSession(me.session);
        if (!canPerformAction(me.session, "lab.case.view")) {
          navigateTo("/unauthorized", { replace: true });
          return;
        }
        const nextCases = res.cases ?? [];
        cachedLabCases = nextCases;
        setSession(me.session);
        setCasesLoaded(res.cases !== null);
        setInbox(inboxData);
        setCases(nextCases);
      } catch (err) {
        if (cancelled) return;
        if (err instanceof SpaApiError && err.status === 401) {
          clearCachedSession();
          cachedLabCases = null;
          navigateTo("/login?next=/lab", { replace: true });
          return;
        }
      }
    }
    void load();
    return () => {
      cancelled = true;
    };
  }, [refreshVersion]);

  if (!session) {
    return (
      <main className="workspace" aria-busy="true">
        <section className="panel empty-route">
          <p>Đang tải danh sách ca labo...</p>
        </section>
      </main>
    );
  }

  return (
    <>
    <WorkspaceStatusBanner session={session} />
    <OperationsWorkspaceShell
      view="lab"
      permittedViews={accessibleViews(session)}
      assistant={inbox !== undefined && session.role !== "PATIENT" ? {
        scope: [session.organizationId, session.userId, session.activeClinicId].join(":"),
        taskInboxWorkspace: inbox,
        operations: casesLoaded ? { view: "lab", count: cases.filter(c => c.status === "READY").length } : undefined,
      } : undefined}
      userName={session.fullName}
      organizationName={session.organizationName}
      roleLabel={roleLabels[effectiveRoles(session)[0] ?? session.role]}
    >
      <div className={labStyles.page}>
        <header className={labStyles.header}>
          <div>
            <p className={labStyles.eyebrow}>
              {session.clinics.find((clinic) => clinic.id === session.activeClinicId)?.name ??
                "Các phòng khám được phép"}
            </p>
            <h2>Phiếu gửi và tiến độ labo</h2>
            <p className={labStyles.lede}>
              Theo dõi phiếu gửi labo theo đúng bệnh nhân, phòng khám và dịch vụ điều trị.
            </p>
          </div>
          <Link className={labStyles.backLink} href="/patients">
            Về danh sách bệnh nhân
          </Link>
        </header>
        {canPerformAction(session, "lab.case.create") && <CreateLabCaseForm />}
        {cases.length === 0 ? (
          <section className={labStyles.empty}>
            <h2>Chưa có ca labo</h2>
            <p>Các phiếu gửi labo và tiến độ thực hiện sẽ xuất hiện tại đây.</p>
          </section>
        ) : (
          <section className={labStyles.grid} aria-label="Danh sách ca labo">
            {cases.map((labCase) => (
              <article className={labStyles.card} key={labCase.id}>
                <div className={labStyles.topline}>
                  <strong>{labCase.caseNo}</strong>
                  <span>{labStatusLabels[labCase.status] ?? labCase.status}</span>
                </div>
                <h2>{labCase.title}</h2>
                <p className={labStyles.meta}>
                  {labCase.patient.fullName} · {labCase.clinic.name}
                </p>
                <dl>
                  <div>
                    <dt>Loại phục hình</dt>
                    <dd>{labCase.workType}</dd>
                  </div>
                  <div>
                    <dt>Labo</dt>
                    <dd>{labCase.laboratoryName || "Chưa chỉ định"}</dd>
                  </div>
                  <div>
                    <dt>Hạn giao</dt>
                    <dd>{formatDate(labCase.dueAt)}</dd>
                  </div>
                </dl>
                {canPerformAction(session, "lab.case.update") && (
                  <LabCaseStatusForm id={labCase.id} status={labCase.status} />
                )}
              </article>
            ))}
          </section>
        )}
      </div>
    </OperationsWorkspaceShell>
    </>
  );
}

export function SpaSterilizationPage() {
  const refreshVersion = useRefreshVersion();
  const [inbox, setInbox] = useState<TaskInboxWorkspace | null>();
  const [session, setSession] = useState<AppSession | null>(() => getCachedSession());
  const [cycles, setCycles] = useState<SterilizationCycleItem[]>(
    () => cachedSterilizationData?.cycles ?? [],
  );
  const [instruments, setInstruments] = useState<SterilizationInstrumentItem[]>(
    () => cachedSterilizationData?.instruments ?? [],
  );

  useEffect(() => {
    let cancelled = false;
    async function load() {
      try {
        const me = await fetchRustJson<{ session: AppSession }>("/auth/me");
        if (cancelled) return;
        setCachedSession(me.session);
        if (!canPerformAction(me.session, "sterilization.view")) {
          navigateTo("/unauthorized", { replace: true });
          return;
        }
        const canCreate = canPerformAction(me.session, "sterilization.create");
        const [cyclesRes, instrumentsRes, inboxData] = await Promise.all([
          fetchRustJson<{ cycles: SterilizationCycleItem[] }>("/sterilization/cycles"),
          canCreate
            ? fetchRustJson<{ instruments: SterilizationInstrumentItem[] }>(
                "/sterilization/instruments",
              )
            : Promise.resolve({ instruments: [] }),
          loadInbox(),
        ]);
        if (cancelled) return;
        const nextCycles = cyclesRes.cycles ?? [];
        const nextInstruments = instrumentsRes.instruments ?? [];
        cachedSterilizationData = { cycles: nextCycles, instruments: nextInstruments };
        setSession(me.session);
        setInbox(inboxData);
        setCycles(nextCycles);
        setInstruments(nextInstruments);
      } catch (err) {
        if (cancelled) return;
        if (err instanceof SpaApiError && err.status === 401) {
          clearCachedSession();
          cachedSterilizationData = null;
          navigateTo("/login?next=/sterilization", { replace: true });
          return;
        }
      }
    }
    void load();
    return () => {
      cancelled = true;
    };
  }, [refreshVersion]);

  if (!session) {
    return (
      <main className="workspace" aria-busy="true">
        <section className="panel empty-route">
          <p>Đang tải lịch sử vô trùng...</p>
        </section>
      </main>
    );
  }

  const clinicIds = accessibleClinicIds(session);
  const clinics = session.clinics
    .filter((clinic) => clinicIds.includes(clinic.id))
    .map(({ id, name }) => ({ id, name }));
  const activeClinicId =
    session.activeClinicId && clinicIds.includes(session.activeClinicId)
      ? session.activeClinicId
      : null;

  return (
    <>
    <WorkspaceStatusBanner session={session} />
    <OperationsWorkspaceShell
      view="sterilization"
      permittedViews={accessibleViews(session)}
      assistant={inbox !== undefined && session.role !== "PATIENT" ? {
        scope: [session.organizationId, session.userId, session.activeClinicId].join(":"),
        taskInboxWorkspace: inbox,
        operations: { view: "sterilization", count: cycles.filter(c => c.status === "FAILED").length },
      } : undefined}
      userName={session.fullName}
      organizationName={session.organizationName}
      roleLabel={roleLabels[effectiveRoles(session)[0] ?? session.role]}
    >
      <div className={sterilizationStyles.page}>
        <header className={sterilizationStyles.header}>
          <div>
            <p className={sterilizationStyles.eyebrow}>
              {session.clinics.find((clinic) => clinic.id === session.activeClinicId)?.name ??
                "Các phòng khám được phép"}
            </p>
            <h2>Dụng cụ và lịch sử vô trùng</h2>
            <p className={sterilizationStyles.lede}>
              Theo dõi từng chu kỳ và các dụng cụ được xử lý cùng nhau.
            </p>
          </div>
          <Link className={sterilizationStyles.backLink} href="/inventory">
            Về kho
          </Link>
        </header>
        {canPerformAction(session, "sterilization.create") && (
          <SterilizationCreateForms
            instruments={instruments
              .filter((item) => clinicIds.includes(item.clinicId))
              .map((item) => ({ ...item, busy: Boolean(item.busy) }))}
            clinics={clinics}
            activeClinicId={activeClinicId}
          />
        )}
        {cycles.length === 0 ? (
          <section className={sterilizationStyles.empty}>
            <h2>Chưa có chu kỳ</h2>
            <p>Lịch sử xử lý và kết quả kiểm tra dụng cụ sẽ xuất hiện tại đây.</p>
          </section>
        ) : (
          <section className={sterilizationStyles.grid} aria-label="Danh sách chu kỳ vô trùng">
            {cycles.map((cycle) => (
              <article className={sterilizationStyles.card} key={cycle.id}>
                <div className={sterilizationStyles.topline}>
                  <strong>{cycle.cycleNo}</strong>
                  <span>{sterilizationStatusLabels[cycle.status] ?? cycle.status}</span>
                </div>
                <h2>{cycle.method}</h2>
                <p className={sterilizationStyles.meta}>
                  {cycle.machineName || "Chưa chỉ định máy"}
                </p>
                <p className={sterilizationStyles.instruments}>
                  {cycle.instruments
                    .map((item) => `${item.instrument.code} · ${item.instrument.name}`)
                    .join("; ")}
                </p>
                <p className={sterilizationStyles.date}>
                  Tạo lúc {formatDateTime(cycle.createdAt)}
                </p>
                {canPerformAction(session, "sterilization.update") && (
                  <SterilizationStatusForm id={cycle.id} status={cycle.status} />
                )}
              </article>
            ))}
          </section>
        )}
      </div>
    </OperationsWorkspaceShell>
    </>
  );
}

function formatDate(value: string | null) {
  if (!value) return "Chưa có";
  const date = new Date(value);
  if (Number.isNaN(date.getTime())) return value;
  return new Intl.DateTimeFormat("vi-VN", {
    dateStyle: "medium",
    timeZone: "Asia/Ho_Chi_Minh",
  }).format(date);
}

function formatDateTime(value: string) {
  const date = new Date(value);
  if (Number.isNaN(date.getTime())) return value;
  return new Intl.DateTimeFormat("vi-VN", {
    dateStyle: "medium",
    timeStyle: "short",
    timeZone: "Asia/Ho_Chi_Minh",
  }).format(date);
}
