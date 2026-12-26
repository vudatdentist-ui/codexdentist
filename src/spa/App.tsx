import { useEffect } from "react";
import Link from "@/shared/navigation/Link";
import { LandingPage } from "@/spa/public/landing/LandingPage";
import DocsPage from "@/spa/public/DocsPage";
import FeaturesPage from "@/spa/public/FeaturesPage";
import { PublicOdontogram } from "@/components/PublicOdontogram";
import { PwaInstallPrompt } from "@/components/PwaInstallPrompt";
import type { ViewKey } from "@/lib/permissions";
import {
  SpaDemoPage,
  SpaLoginPage,
  SpaResetPasswordPage,
  SpaSetupPage,
  SpaSignupPage,
} from "./pages/AuthPages";
import { ErrorScreen } from "./ErrorScreen";
import { SpaLabPage, SpaSterilizationPage } from "./pages/OperationsPages";
import {
  SpaBillingPrintPage,
  SpaFormTemplatePrintPage,
  SpaPharmacyPrintPage,
  SpaPharmacyTemplatePrintPage,
} from "./pages/PrintPages";
import { SpaUnauthorizedPage } from "./pages/UnauthorizedPage";
import { WorkspaceViewPage } from "./pages/WorkspaceViewPage";
import { NavigationProvider, navigateTo, usePathname } from "@/shared/navigation/router";

const WORKSPACE_VIEW_ROUTES: Record<string, ViewKey> = {
  "/dashboard": "dashboard",
  "/patients": "patients",
  "/schedule": "schedule",
  "/journey": "journey",
  "/clinical": "clinical",
  "/treatment": "treatment",
  "/billing": "billing",
  "/accounting": "accounting",
  "/inventory": "inventory",
  "/pharmacy": "pharmacy",
  "/services": "services",
  "/forms": "forms",
  "/crm": "crm",
  "/staff": "staff",
  "/settings": "settings",
  "/reports": "reports",
  "/learning": "learning",
  "/community": "community",
  "/employee-app": "employee-app",
  "/patient-app": "patient-app",
};

function normalizePath(raw: string): string {
  if (!raw || raw === "/") return "/";
  return raw.replace(/\/+$/, "") || "/";
}

function getSubdomainKind(): "docs" | "odontogram" | "demo" | "app" | "tenant" | null {
  if (typeof window === "undefined") return null;
  const host = window.location.hostname.toLowerCase();
  const rootDomain = (import.meta.env.VITE_APP_ROOT_DOMAIN || "codexdentist.com").toLowerCase();
  if (!host.endsWith(`.${rootDomain}`)) return null;
  const sub = host.slice(0, -(rootDomain.length + 1));
  if (!sub || sub === "www") return null;
  if (sub === "docs") return "docs";
  if (sub === "odontogram") return "odontogram";
  if (sub === "demo") return "demo";
  if (sub === "app" || sub === "admin") return "app";
  return "tenant";
}

function RedirectEffect({ to }: { to: string }) {
  useEffect(() => {
    navigateTo(to, { replace: true });
  }, [to]);
  return null;
}

function Screen() {
  const pathname = normalizePath(usePathname());
  return (
    <ErrorScreen pathname={pathname}>
      <SpaRouter pathname={pathname} />
    </ErrorScreen>
  );
}

function SpaRouter({ pathname }: { pathname: string }) {
  const sub = getSubdomainKind();
  if (sub === "demo") return <main>Trang này đã ngừng hoạt động.</main>;
  if (pathname === "/") {
    if (sub === "docs") return <RedirectEffect to="/docs" />;
    if (sub === "odontogram") return <PublicOdontogram />;
    if (sub === "app" || sub === "tenant") return <RedirectEffect to="/dashboard" />;
    return <LandingPage />;
  }

  if (pathname === "/docs") return <DocsPage />;
  if (pathname === "/features") return <FeaturesPage />;
  if (pathname === "/odontogram") return <PublicOdontogram />;
  if (pathname === "/demo") return <SpaDemoPage />;
  if (pathname === "/setup") return <SpaSetupPage />;
  if (pathname === "/signup") return <SpaSignupPage />;
  if (pathname === "/login") return <SpaLoginPage />;
  if (pathname === "/reset-password") return <SpaResetPasswordPage />;
  if (pathname === "/unauthorized") return <SpaUnauthorizedPage />;
  if (pathname === "/lab") return <SpaLabPage />;
  if (pathname === "/sterilization") return <SpaSterilizationPage />;

  const workspaceView = WORKSPACE_VIEW_ROUTES[pathname];
  if (workspaceView) {
    return <WorkspaceViewPage view={workspaceView} />;
  }

  const billingPrintMatch = pathname.match(/^\/billing\/print\/([^/]+)$/);
  if (billingPrintMatch) {
    return <SpaBillingPrintPage invoiceNo={decodeURIComponent(billingPrintMatch[1])} />;
  }

  const pharmacyPrintMatch = pathname.match(/^\/pharmacy\/print\/([^/]+)$/);
  if (pharmacyPrintMatch) {
    return <SpaPharmacyPrintPage prescriptionNo={decodeURIComponent(pharmacyPrintMatch[1])} />;
  }

  const pharmacyTemplatePrintMatch = pathname.match(/^\/pharmacy\/template-print\/([^/]+)$/);
  if (pharmacyTemplatePrintMatch) {
    return (
      <SpaPharmacyTemplatePrintPage
        templateId={decodeURIComponent(pharmacyTemplatePrintMatch[1])}
      />
    );
  }

  const formTemplatePrintMatch = pathname.match(/^\/forms\/template-print\/([^/]+)$/);
  if (formTemplatePrintMatch) {
    return (
      <SpaFormTemplatePrintPage templateId={decodeURIComponent(formTemplatePrintMatch[1])} />
    );
  }

  return (
    <main className="workspace">
      <section className="panel empty-route">
        <p className="eyebrow">404</p>
        <h1>Không tìm thấy trang</h1>
        <p>Đường dẫn bạn yêu cầu không tồn tại hoặc đã thay đổi.</p>
        <Link className="primary-button link-button" href="/dashboard">
          Về bảng điều khiển
        </Link>
      </section>
    </main>
  );
}

export function App() {
  return (
    <NavigationProvider>
      <Screen />
      <PwaInstallPrompt />
    </NavigationProvider>
  );
}
