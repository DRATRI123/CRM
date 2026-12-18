"use client";

import { useCallback, useState, useSyncExternalStore } from "react";
import { KeyRound, Plus } from "lucide-react";

import { SecretReveal } from "@/components/integrations/secret";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { ConfirmDialog, Dialog } from "@/components/ui/dialog";
import { Alert, Field } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { EmptyState, SkeletonRows } from "@/components/ui/page";
import { Select } from "@/components/ui/select";
import { API_URL, apiBase, type ApiKey, type ApiKeyList, type CreatedApiKey } from "@/lib/api";
import { useCompany } from "@/lib/company";
import { actionError, fieldMessage, toFormErrors, type FormErrors } from "@/lib/form";
import { useI18n } from "@/lib/i18n";
import { maskKey } from "@/lib/integrations";
import { useResource } from "@/lib/use-resource";

export function ApiKeysTab() {
  const { t, formatRelative, formatDate } = useI18n();
  const { api } = useCompany();
  const [everyone, setEveryone] = useState(false);
  const fetcher = useCallback(() => api<ApiKeyList>(`/api/v1/api-keys${everyone ? "?all=true" : ""}`), [api, everyone]);
  const { data, error, reload } = useResource(fetcher);
  const [creating, setCreating] = useState(false);
  const [revoking, setRevoking] = useState<ApiKey | null>(null);
  const [busy, setBusy] = useState(false);
  const [revokeError, setRevokeError] = useState<string>();

  const statusTone = (s: ApiKey["status"]) => (s === "active" ? "success" : s === "expired" ? "warning" : "neutral");

  return (
    <div className="space-y-4">
      <div className="flex flex-col gap-3 sm:flex-row sm:items-center sm:justify-between">
        <p className="max-w-2xl text-[13.5px] text-ink-muted">{t("int.keysIntro")}</p>
        <div className="flex shrink-0 items-center gap-3">
          {data?.can_manage && (
            <label className="flex items-center gap-2 text-[13px] text-ink-muted">
              <input
                type="checkbox"
                className="size-4 accent-[var(--accent)]"
                checked={everyone}
                onChange={(e) => setEveryone(e.target.checked)}
              />
              {t("int.everyonesKeys")}
            </label>
          )}
          {data?.can_create && (
            <Button variant="primary" onClick={() => setCreating(true)}>
              <Plus className="size-4" aria-hidden />
              {t("int.newKey")}
            </Button>
          )}
        </div>
      </div>
      {error ? (
        <Alert tone="danger">{t("int.loadFailed")}</Alert>
      ) : (
        <Card className="overflow-hidden">
          {!data ? (
            <SkeletonRows rows={3} />
          ) : data.items.length === 0 ? (
            <EmptyState icon={KeyRound} title={t("int.noKeys")} description={t("int.noKeysHint")} />
          ) : (
            <ul className="divide-y divide-border">
              {data.items.map((k) => (
                <li key={k.id} className="flex flex-col gap-2 px-5 py-3.5 sm:flex-row sm:items-center sm:gap-4">
                  <div className="min-w-0 flex-1">
                    <div className="flex flex-wrap items-center gap-2">
                      <span className="font-medium">{k.name}</span>
                      <Badge tone={k.read_only ? "info" : "saffron"}>{k.read_only ? t("int.readOnly") : t("int.readWrite")}</Badge>
                      <Badge tone={statusTone(k.status)}>{t(`int.keyStatus.${k.status}`)}</Badge>
                    </div>
                    <p className="mt-1 flex flex-wrap gap-x-3 gap-y-0.5 text-[12.5px] text-ink-subtle">
                      <code className="font-mono">{maskKey(k.prefix)}</code>
                      {everyone && <span>{k.user_name}</span>}
                      <span>
                        {k.last_used_at ? t("int.lastUsed", { when: formatRelative(new Date(k.last_used_at)) }) : t("int.neverUsed")}
                      </span>
                      <span>
                        {k.expires_at ? t("int.expiresOn", { date: formatDate(new Date(k.expires_at)) }) : t("int.noExpiry")}
                      </span>
                    </p>
                  </div>
                  {k.status === "active" && (
                    <Button variant="ghost" size="sm" className="self-start text-danger sm:self-auto" onClick={() => setRevoking(k)}>
                      {t("int.revoke")}
                    </Button>
                  )}
                </li>
              ))}
            </ul>
          )}
        </Card>
      )}
      <UsageCard />
      <CreateKeyDialog open={creating} onClose={() => setCreating(false)} onCreated={() => void reload()} />
      <ConfirmDialog
        open={!!revoking}
        onClose={() => {
          setRevoking(null);
          setRevokeError(undefined);
        }}
        title={t("int.revokeTitle", { name: revoking?.name ?? "" })}
        description={t("int.revokeBody")}
        confirmLabel={t("int.revoke")}
        busy={busy}
        error={revokeError}
        onConfirm={async () => {
          if (!revoking) return;
          setBusy(true);
          try {
            await api(`/api/v1/api-keys/${revoking.id}/revoke`, { method: "POST" });
            setRevoking(null);
            void reload();
          } catch (e) {
            setRevokeError(actionError(e, t("int.saveFailed")));
          } finally {
            setBusy(false);
          }
        }}
      />
    </div>
  );
}

const noSubscription = () => () => {};

function UsageCard() {
  const { t } = useI18n();
  // Pre-rendered pages cannot know the browser's origin: hydrate with the build's value, then update.
  const base = useSyncExternalStore(noSubscription, apiBase, () => API_URL);
  return (
    <Card className="p-5">
      <h3 className="text-[14px] font-semibold">{t("int.usageTitle")}</h3>
      <p className="mt-1 text-[13px] text-ink-muted">{t("int.usageBody")}</p>
      <pre className="mt-3 overflow-x-auto rounded-md bg-surface-sunken px-3 py-2.5 font-mono text-[12px] leading-relaxed">
        {`import requests

r = requests.get(
    "${base}/api/v1/leads",
    headers={"Authorization": "Bearer crm_…"},
    params={"status": "all", "per_page": 100},
)
r.raise_for_status()
for lead in r.json()["data"]:
    print(lead["full_name"], lead["status"])`}
      </pre>
      <p className="mt-2 text-[12.5px] text-ink-subtle">
        {t("int.usageDocs")}{" "}
        <a className="text-accent underline-offset-2 hover:underline" href={`${base}/api/openapi.json`} target="_blank" rel="noreferrer">
          openapi.json
        </a>
      </p>
    </Card>
  );
}

function CreateKeyDialog({ open, onClose, onCreated }: { open: boolean; onClose: () => void; onCreated: () => void }) {
  const { t } = useI18n();
  const { api } = useCompany();
  const [name, setName] = useState("");
  const [access, setAccess] = useState<"read" | "write">("read");
  const [expiry, setExpiry] = useState("90");
  const [errors, setErrors] = useState<FormErrors>({ fields: {} });
  const [busy, setBusy] = useState(false);
  const [created, setCreated] = useState<CreatedApiKey | null>(null);

  const close = () => {
    onClose();
    window.setTimeout(() => {
      setName("");
      setAccess("read");
      setExpiry("90");
      setErrors({ fields: {} });
      setCreated(null);
    }, 200);
  };

  const submit = async () => {
    setBusy(true);
    setErrors({ fields: {} });
    try {
      const r = await api<CreatedApiKey>("/api/v1/api-keys", {
        method: "POST",
        body: { name, read_only: access === "read", expires_in_days: expiry === "never" ? null : Number(expiry) },
      });
      setCreated(r);
      onCreated();
    } catch (e) {
      setErrors(toFormErrors(e, t("int.saveFailed")));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog
      open={open}
      onClose={close}
      title={created ? t("int.keyCreated") : t("int.newKey")}
      description={created ? undefined : t("int.newKeyHint")}
      footer={
        created ? (
          <Button variant="primary" onClick={close}>
            {t("int.done")}
          </Button>
        ) : (
          <>
            <Button variant="ghost" onClick={close}>
              {t("common.cancel")}
            </Button>
            <Button variant="primary" onClick={() => void submit()} disabled={busy || !name.trim()}>
              {t("int.create")}
            </Button>
          </>
        )
      }
    >
      {created ? (
        <SecretReveal value={created.token} label={created.key.name} />
      ) : (
        <form
          className="space-y-4"
          onSubmit={(e) => {
            e.preventDefault();
            void submit();
          }}
        >
          {errors.form && <Alert tone="danger">{errors.form}</Alert>}
          <Field label={t("int.keyName")} htmlFor="key-name" error={fieldMessage(t("int.keyName"), errors.fields.name)} hint={t("int.keyNameHint")}>
            <Input id="key-name" value={name} maxLength={80} onChange={(e) => setName(e.target.value)} autoFocus />
          </Field>
          <fieldset>
            <legend className="mb-1.5 text-[13px] font-medium">{t("int.access")}</legend>
            <div className="grid gap-2 sm:grid-cols-2">
              {(["read", "write"] as const).map((a) => (
                <label
                  key={a}
                  className="flex cursor-pointer items-start gap-2.5 rounded-lg border border-border p-3 has-[:checked]:border-accent has-[:checked]:bg-accent-soft/40"
                >
                  <input
                    type="radio"
                    name="access"
                    className="mt-0.5 accent-[var(--accent)]"
                    checked={access === a}
                    onChange={() => setAccess(a)}
                  />
                  <span>
                    <span className="block text-[13.5px] font-medium">{a === "read" ? t("int.readOnly") : t("int.readWrite")}</span>
                    <span className="block text-[12.5px] text-ink-subtle">{a === "read" ? t("int.readOnlyHint") : t("int.readWriteHint")}</span>
                  </span>
                </label>
              ))}
            </div>
          </fieldset>
          <Field label={t("int.expiry")} htmlFor="key-expiry" error={fieldMessage(t("int.expiry"), errors.fields.expires_in_days)}>
            <Select id="key-expiry" value={expiry} onChange={(e) => setExpiry(e.target.value)}>
              <option value="30">{t("int.days", { n: 30 })}</option>
              <option value="90">{t("int.days", { n: 90 })}</option>
              <option value="365">{t("int.days", { n: 365 })}</option>
              <option value="never">{t("int.never")}</option>
            </Select>
          </Field>
        </form>
      )}
    </Dialog>
  );
}
