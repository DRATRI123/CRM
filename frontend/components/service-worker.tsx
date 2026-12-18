"use client";

import { useEffect } from "react";

/** Registers the offline service worker in production builds. */
export function ServiceWorker() {
  useEffect(() => {
    if (process.env.NODE_ENV !== "production" || !("serviceWorker" in navigator)) return;
    const build = process.env.NEXT_PUBLIC_BUILD_ID ?? "dev";
    navigator.serviceWorker.register(`/sw.js?build=${encodeURIComponent(build)}`, { scope: "/" }).catch(() => {
      /* not available (e.g. private mode): the app works online as before */
    });
  }, []);
  return null;
}
