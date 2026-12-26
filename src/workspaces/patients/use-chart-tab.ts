"use client";

import { useEffect, useState } from "react";
import { chartTabFromHash, chartTabs, defaultChartTab, type PatientRecordTab } from "./patient-record-tabs";

const openTabKey = "codexdentist:chart-tab";

const patientInAddress = () => new URLSearchParams(window.location.search).get("patientId") ?? "";

function rememberTab(tab: PatientRecordTab) {
  try {
    window.sessionStorage.setItem(openTabKey, `${patientInAddress()}|${tab}`);
  } catch {
    // Without storage a save simply returns to the first section.
  }
}

/** A save reloads the chart without naming a section; reopen the last one, for the same patient only. */
function lastOpenTab(): PatientRecordTab | null {
  try {
    const [patientId, tab] = (window.sessionStorage.getItem(openTabKey) ?? "").split("|");
    return patientId === patientInAddress() ? chartTabs.find((item) => item.id === tab)?.id ?? null : null;
  } catch {
    return null;
  }
}

/** The chart section named in the address; it stays put when a save returns without one. */
export function useChartTab() {
  const [tab, setTab] = useState(defaultChartTab);
  const [landing, setLanding] = useState<{ anchor: string } | null>(null);
  useEffect(() => {
    if (landing) document.getElementById(landing.anchor)?.scrollIntoView();
  }, [landing]);
  useEffect(() => {
    const follow = () => {
      const next = chartTabFromHash(window.location.hash);
      if (!next) return;
      setTab(next);
      rememberTab(next);
      // The browser looked for the section while its tab was still closed.
      const anchor = window.location.hash.slice(1);
      if (!chartTabs.some((item) => item.anchor === anchor)) setLanding({ anchor });
    };
    const returned = chartTabFromHash(window.location.hash) ? null : lastOpenTab();
    if (returned) setTab(returned);
    else follow();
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
    rememberTab(next);
    requestAnimationFrame(() => {
      const section = document.getElementById(anchor);
      if (section && section.getBoundingClientRect().top < parseFloat(getComputedStyle(section).scrollMarginTop)) section.scrollIntoView();
    });
  };
  return [tab, select] as const;
}
