import { useEffect, useState } from "react";

/** The present, renewed twice a minute; or the fixed moment of an illustration. */
export function useNow(fixed?: number) {
  const [clock, setClock] = useState(() => Date.now());
  useEffect(() => {
    if (fixed !== undefined) return;
    const timer = window.setInterval(() => setClock(Date.now()), 30_000);
    return () => window.clearInterval(timer);
  }, [fixed]);
  return fixed ?? clock;
}
