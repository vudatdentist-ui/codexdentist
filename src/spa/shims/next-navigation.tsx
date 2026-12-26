import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useState,
  type ReactNode,
} from "react";

type NavigationState = {
  pathname: string;
  search: string;
  hash: string;
  refreshVersion: number;
};

type NavigationListener = () => void;

const listeners = new Set<NavigationListener>();
let globalRefreshVersion = 0;

function readLocation(): NavigationState {
  if (typeof window === "undefined") {
    return { pathname: "/", search: "", hash: "", refreshVersion: globalRefreshVersion };
  }
  return {
    pathname: window.location.pathname || "/",
    search: window.location.search || "",
    hash: window.location.hash || "",
    refreshVersion: globalRefreshVersion,
  };
}

function emitNavigation() {
  for (const listener of listeners) {
    listener();
  }
}

export function refreshActiveView() {
  globalRefreshVersion += 1;
  emitNavigation();
}

export function navigateTo(
  href: string,
  options?: { replace?: boolean; scroll?: boolean; refresh?: boolean },
) {
  if (typeof window === "undefined") return;

  if (/^https?:\/\//i.test(href)) {
    const target = new URL(href);
    if (target.origin !== window.location.origin) {
      window.location.assign(href);
      return;
    }
    href = `${target.pathname}${target.search}${target.hash}`;
  }

  const resolved = new URL(href, window.location.origin);
  const nextUrl = `${resolved.pathname}${resolved.search}${resolved.hash}`;
  const currentUrl = `${window.location.pathname}${window.location.search}${window.location.hash}`;

  if (nextUrl !== currentUrl) {
    if (options?.replace) {
      window.history.replaceState(null, "", nextUrl);
    } else {
      window.history.pushState(null, "", nextUrl);
    }
    if (options?.scroll !== false) {
      if (resolved.hash) {
        const target = document.getElementById(resolved.hash.slice(1));
        if (target) {
          target.scrollIntoView();
        }
      } else if (resolved.pathname !== window.location.pathname) {
        window.scrollTo(0, 0);
      }
    }
  }

  if (options?.refresh) {
    globalRefreshVersion += 1;
  }

  emitNavigation();
}

const NavigationContext = createContext<NavigationState>({
  pathname: "/",
  search: "",
  hash: "",
  refreshVersion: 0,
});

export function NavigationProvider({ children }: { children: ReactNode }) {
  const [state, setState] = useState<NavigationState>(() => readLocation());

  useEffect(() => {
    const sync = () => setState(readLocation());
    listeners.add(sync);
    window.addEventListener("popstate", sync);
    window.addEventListener("hashchange", sync);
    // An address changed through the browser's own history API counts too: a record
    // must never stay on screen under the address of another patient.
    const { pushState, replaceState } = window.history;
    window.history.pushState = function (...args) {
      pushState.apply(this, args);
      sync();
    };
    window.history.replaceState = function (...args) {
      replaceState.apply(this, args);
      sync();
    };
    return () => {
      window.history.pushState = pushState;
      window.history.replaceState = replaceState;
      listeners.delete(sync);
      window.removeEventListener("popstate", sync);
      window.removeEventListener("hashchange", sync);
    };
  }, []);

  return (
    <NavigationContext.Provider value={state}>
      {children}
    </NavigationContext.Provider>
  );
}

export function usePathname(): string {
  return useContext(NavigationContext).pathname;
}

export function useSearchParams(): URLSearchParams {
  const { search } = useContext(NavigationContext);
  return useMemo(() => new URLSearchParams(search), [search]);
}

export function useRefreshVersion(): number {
  return useContext(NavigationContext).refreshVersion;
}

export function useRouter() {
  const push = useCallback((href: string, options?: { scroll?: boolean }) => {
    navigateTo(href, { replace: false, scroll: options?.scroll });
  }, []);

  const replace = useCallback((href: string, options?: { scroll?: boolean }) => {
    navigateTo(href, { replace: true, scroll: options?.scroll });
  }, []);

  const back = useCallback(() => {
    if (typeof window !== "undefined") {
      window.history.back();
    }
  }, []);

  const forward = useCallback(() => {
    if (typeof window !== "undefined") {
      window.history.forward();
    }
  }, []);

  const refresh = useCallback(() => {
    refreshActiveView();
  }, []);

  const prefetch = useCallback((_href: string) => {
    // No-op in static SPA
  }, []);

  return useMemo(
    () => ({ push, replace, back, forward, refresh, prefetch }),
    [push, replace, back, forward, refresh, prefetch],
  );
}

export function redirect(url: string): never {
  navigateTo(url, { replace: true, refresh: true });
  throw new Error(`SPA_REDIRECT:${url}`);
}

export function notFound(): never {
  throw new Error("SPA_NOT_FOUND");
}
