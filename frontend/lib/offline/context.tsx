"use client";

import { useCallback, useEffect, useState } from "react";

import { useAuth } from "../auth";
import type { DownloadSummary } from "./download";
import type { OutboxEntry } from "./engine";

/** Offline state for the UI: whether it is on, reachability and the changes waiting to sync. */
export function useOffline() {
  const { offline, reachable, syncNow, me } = useAuth();
  const [entries, setEntries] = useState<OutboxEntry[]>([]);
  const [lastSync, setLastSync] = useState<string>();
  const [lastDownload, setLastDownload] = useState<DownloadSummary>();
  const [enabled, setEnabledState] = useState(false);
  const [syncing, setSyncing] = useState(false);

  useEffect(() => {
    if (!offline) {
      setEntries([]);
      setEnabledState(false);
      return;
    }
    let live = true;
    const load = async () => {
      const [e, s, d] = await Promise.all([
        offline.outbox(),
        offline.getMeta<string>("lastSync"),
        offline.getMeta<DownloadSummary>("lastDownload"),
      ]);
      if (!live) return;
      setEntries(e);
      setLastSync(s);
      setLastDownload(d);
      setEnabledState(offline.enabled);
      setSyncing(offline.syncing);
    };
    void load();
    const off = offline.subscribe(() => void load());
    return () => {
      live = false;
      off();
    };
  }, [offline]);

  const setEnabled = useCallback(
    async (on: boolean) => {
      await offline?.setEnabled(on);
      // Keep who is signed in, so the app can open without a network from now on.
      if (on && me) await offline?.saveProfile(me);
    },
    [offline, me],
  );
  const sync = useCallback(async () => {
    setSyncing(true);
    try {
      return await syncNow();
    } finally {
      setSyncing(false);
    }
  }, [syncNow]);

  return {
    engine: offline,
    enabled,
    reachable,
    entries,
    pending: entries.filter((e) => e.status === "pending"),
    needsAttention: entries.filter((e) => e.status !== "pending"),
    syncing,
    lastSync,
    lastDownload,
    setEnabled,
    sync,
  };
}
