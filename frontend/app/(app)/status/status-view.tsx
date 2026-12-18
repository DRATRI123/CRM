"use client";

import { useCallback, useEffect, useMemo, useState } from "react";
import { Database, RefreshCw, Server, ShieldAlert, Tag } from "lucide-react";

import { Badge, StatusDot } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardBody, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { apiBase, ApiError, apiRequest, fetchReadiness, type HealthStatus, type Meta, type Permission } from "@/lib/api";
import { useI18n } from "@/lib/i18n";

type State =
  | { kind: "loading" }
  | { kind: "ready"; health: HealthStatus; meta: Meta; permissions: Permission[]; at: Date }
  | { kind: "error"; error: ApiError; at: Date };

const ACTION_ORDER = ["view", "create", "edit", "delete", "approve", "export", "assign", "share", "manage", "configure"];

export function StatusView() {
  const { t, formatDateTime } = useI18n();
  const [state, setState] = useState<State>({ kind: "loading" });
  const [refreshing, setRefreshing] = useState(false);

  const load = useCallback(async (signal?: AbortSignal) => {
    setRefreshing(true);
    try {
      const [health, meta, perms] = await Promise.all([
        fetchReadiness(signal),
        apiRequest<Meta>("/api/v1/meta", { signal }),
        apiRequest<{ data: Permission[] }>("/api/v1/permissions", { signal }),
      ]);
      setState({ kind: "ready", health, meta, permissions: perms.data, at: new Date() });
    } catch (e) {
      if (e instanceof DOMException && e.name === "AbortError") return;
      const error = e instanceof ApiError ? e : new ApiError(0, "network", "Cannot reach the server");
      setState({ kind: "error", error, at: new Date() });
    } finally {
      setRefreshing(false);
    }
  }, []);

  useEffect(() => {
    const ctrl = new AbortController();
    void load(ctrl.signal);
    const id = setInterval(() => void load(), 30_000);
    return () => {
      ctrl.abort();
      clearInterval(id);
    };
  }, [load]);

  const apiTone = state.kind === "ready" ? "success" : state.kind === "error" ? "danger" : "neutral";
  const dbTone =
    state.kind === "ready" ? (state.health.database === "ok" ? "success" : "warning") : state.kind === "error" ? "danger" : "neutral";
  const label = (tone: string) =>
    tone === "success" ? t("status.operational") : tone === "warning" ? t("status.degraded") : tone === "danger" ? t("status.unreachable") : t("status.checking");

  return (
    <div className="flex flex-col gap-8">
      <header className="flex flex-col gap-4 sm:flex-row sm:items-end sm:justify-between">
        <div>
          <h1 className="text-[26px] font-semibold tracking-[-0.02em]">{t("status.title")}</h1>
          <p className="mt-1.5 max-w-xl text-sm text-ink-muted">{t("status.subtitle")}</p>
        </div>
        <div className="flex items-center gap-3">
          {state.kind !== "loading" && (
            <span className="text-xs text-ink-subtle">{t("status.lastChecked", { time: formatDateTime(state.at) })}</span>
          )}
          <Button onClick={() => void load()} loading={refreshing} size="sm">
            {!refreshing && <RefreshCw className="size-3.5" aria-hidden />}
            {t("status.refresh")}
          </Button>
        </div>
      </header>

      <section className="grid gap-4 sm:grid-cols-3" aria-live="polite">
        <ServiceTile icon={Server} title={t("status.api")} tone={apiTone} label={label(apiTone)} />
        <ServiceTile icon={Database} title={t("status.database")} tone={dbTone} label={label(dbTone)} />
        <Card className="p-5">
          <div className="flex items-center gap-2 text-[13px] text-ink-muted">
            <Tag className="size-4 text-ink-subtle" aria-hidden />
            {t("status.version")}
          </div>
          <div className="mt-3 font-mono text-[22px] font-medium tracking-tight">
            {state.kind === "ready" ? `v${state.meta.version}` : "—"}
          </div>
          <div className="mt-1 text-xs text-ink-subtle">
            {state.kind === "ready" ? `API ${state.meta.api_version} · ${state.meta.locales.join(" · ")}` : " "}
          </div>
        </Card>
      </section>

      {state.kind === "error" && (
        <div role="alert" className="flex items-start gap-3 rounded-lg border border-danger/30 bg-danger-soft px-4 py-3 text-sm text-danger">
          <ShieldAlert className="mt-0.5 size-4 shrink-0" aria-hidden />
          <div>
            {state.error.code === "network" ? t("status.error.network", { url: apiBase() }) : state.error.message}
            {state.error.requestId && <div className="mt-1 font-mono text-xs opacity-75">request_id: {state.error.requestId}</div>}
          </div>
        </div>
      )}

      {state.kind === "ready" && <PermissionMatrix permissions={state.permissions} />}
    </div>
  );
}

function ServiceTile({
  icon: Icon,
  title,
  tone,
  label,
}: {
  icon: typeof Server;
  title: string;
  tone: "success" | "warning" | "danger" | "neutral";
  label: string;
}) {
  return (
    <Card className="p-5">
      <div className="flex items-center gap-2 text-[13px] text-ink-muted">
        <Icon className="size-4 text-ink-subtle" aria-hidden />
        {title}
      </div>
      <div className="mt-3 flex items-center gap-2.5 text-[17px] font-medium">
        <StatusDot tone={tone} pulse={tone === "success"} />
        {label}
      </div>
    </Card>
  );
}

function PermissionMatrix({ permissions }: { permissions: Permission[] }) {
  const { t } = useI18n();
  const { rows, actions } = useMemo(() => {
    const byResource = new Map<string, Map<string, Permission>>();
    for (const p of permissions) {
      const k = `${p.module}.${p.resource}`;
      if (!byResource.has(k)) byResource.set(k, new Map());
      byResource.get(k)!.set(p.action, p);
    }
    const used = new Set(permissions.map((p) => p.action));
    return { rows: [...byResource.entries()], actions: ACTION_ORDER.filter((a) => used.has(a as Permission["action"])) };
  }, [permissions]);

  return (
    <Card>
      <CardHeader>
        <div>
          <CardTitle>{t("status.permissions.title")}</CardTitle>
          <CardDescription>{t("status.permissions.subtitle")}</CardDescription>
        </div>
        <Badge tone="accent">{t("status.permissions.count", { count: permissions.length })}</Badge>
      </CardHeader>
      <CardBody className="overflow-x-auto px-0 pb-2">
        <table className="w-full min-w-[640px] border-collapse text-sm">
          <thead>
            <tr className="border-y border-border bg-surface-sunken/60 text-left text-[11px] tracking-wider text-ink-subtle uppercase">
              <th className="px-5 py-2 font-medium">{t("status.permissions.resource")}</th>
              {actions.map((a) => (
                <th key={a} className="px-3 py-2 text-center font-medium">
                  {a}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {rows.map(([resource, perms]) => (
              <tr key={resource} className="border-b border-border last:border-0 hover:bg-surface-sunken/40">
                <td className="px-5 py-2.5 font-mono text-[12.5px] text-ink">{resource}</td>
                {actions.map((a) => {
                  const p = perms.get(a);
                  return (
                    <td key={a} className="px-3 py-2.5 text-center">
                      {p ? (
                        <span title={`${p.key} — ${p.description}`} className="inline-flex items-center justify-center">
                          {p.is_sensitive ? (
                            <Badge tone="saffron">{t("status.permissions.sensitive")}</Badge>
                          ) : (
                            <span className="inline-block size-2 rounded-full bg-accent" aria-label={p.key} />
                          )}
                        </span>
                      ) : (
                        <span className="text-ink-subtle/50">·</span>
                      )}
                    </td>
                  );
                })}
              </tr>
            ))}
          </tbody>
        </table>
      </CardBody>
    </Card>
  );
}
