import { forwardRef, type AnchorHTMLAttributes, type MouseEvent } from "react";
import { navigateTo } from "./next-navigation";

type UrlObject = {
  pathname?: string | null;
  query?: Record<string, string | number | boolean | null | undefined>;
  hash?: string | null;
};

export type LinkProps = Omit<AnchorHTMLAttributes<HTMLAnchorElement>, "href"> & {
  href: string | UrlObject;
  replace?: boolean;
  scroll?: boolean;
  prefetch?: boolean;
};

const RUST_API_DOWNLOAD_PREFIXES = [
  "/billing/export",
  "/patient-files/",
  "/accounting-attachments/",
  "/learning-assets/",
  "/staff-avatars/",
  "/staff/payroll-export",
  "/staff/payroll-policy-export",
  "/reports/export",
  "/settings/source-commission-export",
];

function formatHref(href: string | UrlObject): string {
  if (typeof href === "string") {
    return rewriteDownloadHref(href);
  }
  const pathname = href.pathname ?? "";
  const params = new URLSearchParams();
  if (href.query) {
    for (const [key, value] of Object.entries(href.query)) {
      if (value !== null && value !== undefined) {
        params.set(key, String(value));
      }
    }
  }
  const search = params.toString() ? `?${params.toString()}` : "";
  const hash = href.hash ? (href.hash.startsWith("#") ? href.hash : `#${href.hash}`) : "";
  return rewriteDownloadHref(`${pathname}${search}${hash}`);
}

export function rewriteDownloadHref(href: string): string {
  if (href.startsWith("/api/v1/")) return href;
  for (const prefix of RUST_API_DOWNLOAD_PREFIXES) {
    if (href === prefix || href.startsWith(prefix) || href.startsWith(`${prefix}?`)) {
      return `/api/v1${href}`;
    }
  }
  return href;
}

function isDirectBrowserNavigation(href: string): boolean {
  if (!href) return true;
  if (href.startsWith("#")) return true;
  if (/^(https?:|mailto:|tel:|javascript:|blob:|data:)/i.test(href)) return true;
  if (href.startsWith("/api/")) return true;
  return false;
}

const Link = forwardRef<HTMLAnchorElement, LinkProps>(function Link(
  {
    href,
    replace,
    scroll,
    prefetch: _prefetch,
    onClick,
    target,
    download,
    ...rest
  },
  ref,
) {
  const resolvedHref = formatHref(href);

  function handleClick(event: MouseEvent<HTMLAnchorElement>) {
    onClick?.(event);
    if (event.defaultPrevented) return;
    if (target && target !== "_self") return;
    if (download !== undefined) return;
    if (event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) {
      return;
    }
    if (isDirectBrowserNavigation(resolvedHref)) {
      return;
    }

    event.preventDefault();
    navigateTo(resolvedHref, { replace, scroll });
  }

  return (
    <a
      ref={ref}
      href={resolvedHref}
      target={target}
      download={download}
      onClick={handleClick}
      {...rest}
    />
  );
});

export default Link;
