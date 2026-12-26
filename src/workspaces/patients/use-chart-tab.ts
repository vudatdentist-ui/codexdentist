"use client";

import { useEffect, useState } from "react";
import { chartTabFromHash, chartTabs, defaultChartTab, type PatientRecordTab } from "./patient-record-tabs";

/** The chart section named in the address; it stays put when a save returns without one. */
export function useChartTab() {
  const [tab, setTab] = useState(defaultChartTab);
  useEffect(() => {
    const follow = () => {
      const next = chartTabFromHash(window.location.hash);
      if (next) setTab(next);
    };
    follow();
    window.addEventListener("hashchange", follow);
    window.addEventListener("popstate", follow);
    return () => {
      window.removeEventListener("hashchange", follow);
      window.removeEventListener("popstate", follow);
    };
  }, []);
  const select = (next: PatientRecordTab) => {
    const anchor = chartTabs.find((item) => item.id === next)?.anchor;
    if (!anchor || next === tab) return;
    // Going through history keeps Back working in both runtimes; a plain "#" link does not in one of them.
    window.history.pushState(null, "", `#${anchor}`);
    setTab(next);
    requestAnimationFrame(() => {
      const section = document.getElementById(anchor);
      if (section && section.getBoundingClientRect().top < parseFloat(getComputedStyle(section).scrollMarginTop)) section.scrollIntoView();
    });
  };
  return [tab, select] as const;
}
