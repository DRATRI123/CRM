"use client";

import { Suspense, useCallback, useEffect, useRef, useState, type KeyboardEvent } from "react";
import Link from "next/link";
import { useRouter, useSearchParams } from "next/navigation";
import {
  AlertTriangle,
  ArrowUp,
  Check,
  Copy,
  Download,
  History,
  LayoutDashboard,
  MessageSquarePlus,
  Pencil,
  RotateCcw,
  Search,
  ShieldCheck,
  Sparkles,
  Trash2,
} from "lucide-react";

import { Markdown } from "@/components/assistant/markdown";
import { Menu, MenuItem, WidgetBody, type WidgetData } from "@/components/analytics/widget";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { Dialog } from "@/components/ui/dialog";
import { Alert, Field } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { EmptyState, SkeletonRows } from "@/components/ui/page";
import { Select } from "@/components/ui/select";
import {
  ApiError,
  type AssistantAnswer,
  type AssistantArtifact,
  type AssistantConversation,
  type AssistantDetail,
  type AssistantMessage,
  type DashboardDetail,
  type DashboardList,
} from "@/lib/api";
import { answerDocument, fileStem, vizFor } from "@/lib/assistant";
import { saveBlob } from "@/lib/analytics";
import { cn } from "@/lib/cn";
import { useCompany } from "@/lib/company";
import { actionError, toFormErrors } from "@/lib/form";
import { intlLocale, relativeTime, useI18n, type MessageKey } from "@/lib/i18n";
import { useResource } from "@/lib/use-resource";

const MAX_CHARS = 4000;
const SUGGESTIONS: MessageKey[] = ["ai.s.leadsBySource", "ai.s.topCustomers", "ai.s.overdueTasks", "ai.s.salesReport", "ai.s.anomalies", "ai.s.forecast"];
const TOOL_LABELS: Record<string, MessageKey> = {
  list_data_sources: "ai.tool.list_data_sources",
  query_metrics: "ai.tool.query_metrics",
  list_records: "ai.tool.list_records",
  search_records: "ai.tool.search_records",
  get_record: "ai.tool.get_record",
  find_anomalies: "ai.tool.find_anomalies",
  forecast: "ai.tool.forecast",
};

export default function AssistantPage() {
  return (
    <Suspense>
      <Assistant />
    </Suspense>
  );
}

function Assistant() {
  const { t, locale } = useI18n();
  const { api, active } = useCompany();
  const router = useRouter();
  const id = useSearchParams().get("c");

  const statusFetcher = useCallback(() => api<{ available: boolean }>("/api/v1/assistant/status"), [api]);
  const status = useResource(active ? statusFetcher : null);
  const [search, setSearch] = useState("");
  const listFetcher = useCallback(
    () => api<AssistantConversation[]>(`/api/v1/assistant/conversations${search.trim() ? `?q=${encodeURIComponent(search.trim())}` : ""}`),
    [api, search],
  );
  const list = useResource(active ? listFetcher : null);
  const detailFetcher = useCallback(() => api<AssistantDetail>(`/api/v1/assistant/conversations/${id}`), [api, id]);
  const detail = useResource(active && id ? detailFetcher : null);

  const [pending, setPending] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [historyOpen, setHistoryOpen] = useState(false);
  const [renaming, setRenaming] = useState<AssistantConversation | null>(null);
  const [deleting, setDeleting] = useState<AssistantConversation | null>(null);
  const scroller = useRef<HTMLDivElement>(null);

  const messages: AssistantMessage[] = id ? (detail.data?.messages ?? []) : [];
  const available = status.data?.available !== false;

  useEffect(() => {
    const el = scroller.current;
    if (el) el.scrollTo({ top: el.scrollHeight, behavior: "smooth" });
  }, [messages.length, pending]);

  const ask = async (text: string) => {
    const question = text.trim();
    if (!question || pending) return;
    setPending(question);
    setError(null);
    try {
      const res = await api<AssistantAnswer>("/api/v1/assistant/messages", {
        method: "POST",
        body: { conversation_id: id ?? undefined, text: question, locale },
      });
      if (id === res.conversation.id && detail.data) {
        detail.setData((prev) => (prev ? { ...prev, ...res.conversation, messages: [...prev.messages, res.question, res.answer] } : prev));
      } else {
        router.replace(`/assistant?c=${res.conversation.id}`);
      }
      void list.reload();
    } catch (e) {
      if (e instanceof ApiError && e.status === 429) setError(t("ai.rateLimited"));
      else if (e instanceof ApiError && e.status === 503) setError(t("ai.unavailableNow"));
      else setError(actionError(e, t("ai.sendFailed")));
    } finally {
      setPending(null);
    }
  };

  const conversations = (
    <ConversationList
      items={list.data}
      error={list.error}
      current={id}
      search={search}
      onSearch={setSearch}
      onPick={(c) => {
        setHistoryOpen(false);
        router.push(`/assistant?c=${c.id}`);
      }}
      onNew={() => {
        setHistoryOpen(false);
        router.push("/assistant");
      }}
      onRename={setRenaming}
      onDelete={setDeleting}
    />
  );

  return (
    <div className="-mx-4 -my-6 grid h-[calc(100dvh-3.5rem)] grid-cols-1 md:-mx-8 md:-my-10 lg:grid-cols-[17rem_1fr] lg:border-x lg:border-border">
      <aside className="hidden min-h-0 border-e border-border bg-surface lg:flex lg:flex-col" aria-label={t("ai.history")}>
        {conversations}
      </aside>

      <section className="flex min-h-0 flex-col" aria-label={t("nav.assistant")}>
        <header className="flex items-center gap-2 border-b border-border px-4 py-2.5 sm:px-6">
          <Button variant="ghost" size="icon" className="lg:hidden" onClick={() => setHistoryOpen(true)} aria-label={t("ai.history")}>
            <History className="size-4" />
          </Button>
          <h1 className="min-w-0 flex-1 truncate text-[15px] font-semibold tracking-tight">{id ? (detail.data?.title ?? "…") : t("ai.newConversation")}</h1>
          {id && (
            <Button variant="ghost" size="sm" onClick={() => router.push("/assistant")}>
              <MessageSquarePlus className="size-4" />
              <span className="hidden sm:inline">{t("ai.new")}</span>
            </Button>
          )}
        </header>

        <div ref={scroller} className="min-h-0 flex-1 overflow-y-auto">
          <div className="mx-auto w-full max-w-3xl px-4 py-6 sm:px-6">
            {status.data && !status.data.available ? (
              <EmptyState icon={Sparkles} title={t("ai.offTitle")} description={t("ai.offHint")} />
            ) : id && detail.error ? (
              <Alert tone="danger">{toFormErrors(detail.error).form ?? t("ai.loadFailed")}</Alert>
            ) : id && !detail.data ? (
              <SkeletonRows rows={4} />
            ) : messages.length === 0 && !pending ? (
              <Welcome onPick={ask} />
            ) : (
              <ol className="space-y-6">
                {messages.map((m, i) => (
                  <li key={m.id}>
                    {m.role === "user" ? (
                      <Question text={m.content} />
                    ) : (
                      <Answer message={m} question={messages[i - 1]?.role === "user" ? messages[i - 1]!.content : ""} title={detail.data?.title ?? ""} onRetry={ask} busy={!!pending} />
                    )}
                  </li>
                ))}
                {pending && (
                  <>
                    <li>
                      <Question text={pending} />
                    </li>
                    <li aria-live="polite">
                      <Thinking />
                    </li>
                  </>
                )}
              </ol>
            )}
          </div>
        </div>

        <div className="border-t border-border bg-surface px-4 py-3 sm:px-6">
          <div className="mx-auto w-full max-w-3xl">
            {error && (
              <div className="mb-2">
                <Alert tone="danger">{error}</Alert>
              </div>
            )}
            <Composer disabled={!available || !!pending || (!!id && !detail.data)} onSend={ask} />
            <p className="mt-2 flex items-center gap-1.5 text-[11.5px] text-ink-subtle">
              <ShieldCheck className="size-3.5 shrink-0" aria-hidden />
              {t("ai.privacyNote")}
            </p>
          </div>
        </div>
      </section>

      <Dialog open={historyOpen} onClose={() => setHistoryOpen(false)} title={t("ai.history")} side>
        <div className="-mx-5 -my-4 flex h-full flex-col">{conversations}</div>
      </Dialog>
      {renaming && (
        <RenameDialog
          conversation={renaming}
          onClose={() => setRenaming(null)}
          onDone={(c) => {
            setRenaming(null);
            void list.reload();
            if (c.id === id) detail.setData((prev) => (prev ? { ...prev, title: c.title } : prev));
          }}
        />
      )}
      {deleting && (
        <DeleteDialog
          conversation={deleting}
          onClose={() => setDeleting(null)}
          onDone={() => {
            const was = deleting.id;
            setDeleting(null);
            void list.reload();
            if (was === id) router.replace("/assistant");
          }}
        />
      )}
    </div>
  );
}

function ConversationList({
  items,
  error,
  current,
  search,
  onSearch,
  onPick,
  onNew,
  onRename,
  onDelete,
}: {
  items: AssistantConversation[] | undefined;
  error: unknown;
  current: string | null;
  search: string;
  onSearch: (v: string) => void;
  onPick: (c: AssistantConversation) => void;
  onNew: () => void;
  onRename: (c: AssistantConversation) => void;
  onDelete: (c: AssistantConversation) => void;
}) {
  const { t, locale } = useI18n();
  return (
    <>
      <div className="space-y-2 border-b border-border p-3">
        <Button variant="primary" className="w-full justify-center" onClick={onNew}>
          <MessageSquarePlus className="size-4" />
          {t("ai.newConversation")}
        </Button>
        <div className="relative">
          <Search className="pointer-events-none absolute start-2.5 top-1/2 size-3.5 -translate-y-1/2 text-ink-subtle" aria-hidden />
          <Input value={search} onChange={(e) => onSearch(e.target.value)} placeholder={t("ai.searchHistory")} aria-label={t("ai.searchHistory")} className="ps-8" />
        </div>
      </div>
      <div className="min-h-0 flex-1 overflow-y-auto p-2">
        {error ? (
          <div className="p-2">
            <Alert tone="danger">{toFormErrors(error).form ?? t("ai.loadFailed")}</Alert>
          </div>
        ) : !items ? (
          <SkeletonRows rows={4} />
        ) : items.length === 0 ? (
          <p className="px-2 py-6 text-center text-[12.5px] text-ink-subtle">{search ? t("ai.noMatches") : t("ai.noHistory")}</p>
        ) : (
          <ul className="space-y-0.5">
            {items.map((c) => (
              <li key={c.id} className={cn("group flex items-center rounded-md", c.id === current ? "bg-surface-sunken" : "hover:bg-surface-sunken/60")}>
                <button
                  type="button"
                  onClick={() => onPick(c)}
                  aria-current={c.id === current ? "page" : undefined}
                  className="min-w-0 flex-1 px-2.5 py-2 text-start"
                >
                  <span className={cn("block truncate text-[13px]", c.id === current ? "font-medium text-ink" : "text-ink-muted")}>{c.title}</span>
                  <span className="block text-[11px] text-ink-subtle">{relativeTime(locale, new Date(c.updated_at))}</span>
                </button>
                <div className="pe-1 opacity-100 lg:opacity-0 lg:group-hover:opacity-100 lg:focus-within:opacity-100">
                  <Menu label={t("ai.conversationActions")}>
                    {(close) => (
                      <>
                        <MenuItem
                          icon={Pencil}
                          onClick={() => {
                            close();
                            onRename(c);
                          }}
                        >
                          {t("ai.rename")}
                        </MenuItem>
                        <MenuItem
                          icon={Trash2}
                          danger
                          onClick={() => {
                            close();
                            onDelete(c);
                          }}
                        >
                          {t("ai.delete")}
                        </MenuItem>
                      </>
                    )}
                  </Menu>
                </div>
              </li>
            ))}
          </ul>
        )}
      </div>
    </>
  );
}

function Welcome({ onPick }: { onPick: (text: string) => void }) {
  const { t } = useI18n();
  return (
    <div className="py-6 sm:py-10">
      <span className="grid size-11 place-items-center rounded-xl bg-accent-soft text-accent">
        <Sparkles className="size-5" aria-hidden />
      </span>
      <h2 className="mt-4 text-[22px] font-semibold tracking-tight">{t("ai.welcomeTitle")}</h2>
      <p className="mt-1.5 max-w-xl text-[14px] text-ink-muted">{t("ai.welcomeHint")}</p>
      <ul className="mt-6 grid gap-2 sm:grid-cols-2">
        {SUGGESTIONS.map((k) => (
          <li key={k}>
            <button
              type="button"
              onClick={() => onPick(t(k))}
              className="h-full w-full rounded-lg border border-border bg-surface px-3.5 py-3 text-start text-[13px] text-ink-muted shadow-card transition-colors hover:border-border-strong hover:text-ink"
            >
              {t(k)}
            </button>
          </li>
        ))}
      </ul>
    </div>
  );
}

function Question({ text }: { text: string }) {
  return (
    <div className="flex justify-end">
      <div className="max-w-[85%] whitespace-pre-wrap rounded-2xl rounded-ee-md bg-accent px-4 py-2.5 text-[14px] text-accent-ink">{text}</div>
    </div>
  );
}

function Thinking() {
  const { t } = useI18n();
  return (
    <div className="flex items-center gap-3">
      <span className="grid size-8 shrink-0 place-items-center rounded-lg bg-accent-soft text-accent">
        <Sparkles className="size-4 animate-pulse" aria-hidden />
      </span>
      <span className="text-[13.5px] text-ink-muted">{t("ai.thinking")}</span>
      <span className="flex gap-1" aria-hidden>
        {[0, 1, 2].map((i) => (
          <span key={i} className="size-1.5 animate-bounce rounded-full bg-ink-subtle" style={{ animationDelay: `${i * 150}ms` }} />
        ))}
      </span>
    </div>
  );
}

function Answer({ message, question, title, onRetry, busy }: { message: AssistantMessage; question: string; title: string; onRetry: (q: string) => void; busy: boolean }) {
  const { t, locale } = useI18n();
  const [copied, setCopied] = useState(false);
  const failedLookups = message.tools.filter((x) => !x.ok).length;
  const kinds = [...new Set(message.tools.map((x) => x.name))];

  if (message.outcome === "failed") {
    return (
      <div className="flex gap-3">
        <span className="grid size-8 shrink-0 place-items-center rounded-lg bg-danger-soft text-danger">
          <AlertTriangle className="size-4" aria-hidden />
        </span>
        <div className="min-w-0 flex-1 space-y-2">
          <p className="text-[14px] text-ink-muted">{t("ai.failedAnswer")}</p>
          {question && (
            <Button size="sm" onClick={() => onRetry(question)} disabled={busy}>
              <RotateCcw className="size-3.5" />
              {t("ai.retry")}
            </Button>
          )}
        </div>
      </div>
    );
  }

  const copy = async () => {
    try {
      await navigator.clipboard.writeText(message.content);
      setCopied(true);
      setTimeout(() => setCopied(false), 1500);
    } catch {
      setCopied(false);
    }
  };
  const download = () => {
    const doc = answerDocument(title || t("nav.assistant"), question, message.content, new Date(message.created_at), intlLocale[locale]);
    saveBlob(new Blob([doc], { type: "text/markdown;charset=utf-8" }), `${fileStem(title)}.md`);
  };

  return (
    <div className="flex gap-3">
      <span className="grid size-8 shrink-0 place-items-center rounded-lg bg-accent-soft text-accent">
        <Sparkles className="size-4" aria-hidden />
      </span>
      <div className="min-w-0 flex-1">
        {message.outcome === "refused" && (
          <div className="mb-2">
            <Alert tone="info">{t("ai.refused")}</Alert>
          </div>
        )}
        <Markdown source={message.content} />
        {message.outcome === "truncated" && <p className="mt-2 text-[12px] text-ink-subtle">{t("ai.truncated")}</p>}
        {message.artifacts.length > 0 && (
          <div className={cn("mt-4 grid gap-3", message.artifacts.length > 1 && "sm:grid-cols-2")}>
            {message.artifacts.map((a, i) => (
              <ArtifactCard key={i} artifact={a} />
            ))}
          </div>
        )}
        <div className="mt-3 flex flex-wrap items-center gap-x-3 gap-y-1.5 text-[11.5px] text-ink-subtle">
          {kinds.length > 0 && (
            <span title={kinds.map((k) => (TOOL_LABELS[k] ? t(TOOL_LABELS[k]) : k)).join(", ")}>
              {t("ai.lookedUp", { n: message.tools.length })}
              {failedLookups > 0 && <span className="text-warning"> · {t("ai.notPermitted", { n: failedLookups })}</span>}
            </span>
          )}
          <span className="ms-auto flex gap-1">
            <Button variant="ghost" size="sm" onClick={copy} aria-label={t("ai.copy")}>
              {copied ? <Check className="size-3.5" /> : <Copy className="size-3.5" />}
              <span className="hidden sm:inline">{copied ? t("ai.copied") : t("ai.copy")}</span>
            </Button>
            <Button variant="ghost" size="sm" onClick={download} aria-label={t("ai.download")}>
              <Download className="size-3.5" />
              <span className="hidden sm:inline">{t("ai.download")}</span>
            </Button>
          </span>
        </div>
      </div>
    </div>
  );
}

function ArtifactCard({ artifact }: { artifact: AssistantArtifact }) {
  const { t } = useI18n();
  const { can } = useCompany();
  const [saving, setSaving] = useState(false);
  const viz = vizFor(artifact);
  const snapshot: WidgetData = artifact.kind === "forecast" ? { kind: "forecast", f: artifact.result } : { kind: "query", q: artifact.result };
  // Bars grow with their rows; time charts and figures keep a fixed size.
  const height = viz === "kpi" ? 120 : viz === "bar" && artifact.kind === "metric" ? Math.min(360, Math.max(96, artifact.result.points.length * 34 + 24)) : 240;
  return (
    <Card className="p-3.5">
      <div className="mb-2 flex items-start justify-between gap-2">
        <h3 className="min-w-0 truncate text-[13px] font-semibold">{artifact.title || t("ai.chart")}</h3>
        {can("analytics.dashboards.view") && (
          <Button variant="ghost" size="sm" onClick={() => setSaving(true)}>
            <LayoutDashboard className="size-3.5" />
            {t("ai.addToDashboard")}
          </Button>
        )}
      </div>
      <div style={{ height }}>
        <WidgetBody spec={artifact.spec} viz={viz} height={height} snapshot={snapshot} />
      </div>
      {saving && <AddToDashboard artifact={artifact} viz={viz} onClose={() => setSaving(false)} />}
    </Card>
  );
}

function AddToDashboard({ artifact, viz, onClose }: { artifact: AssistantArtifact; viz: ReturnType<typeof vizFor>; onClose: () => void }) {
  const { t } = useI18n();
  const { api } = useCompany();
  const fetcher = useCallback(() => api<DashboardList>("/api/v1/dashboards"), [api]);
  const list = useResource(fetcher);
  const editable = list.data?.data.filter((d) => d.can_edit) ?? [];
  const [target, setTarget] = useState("");
  const [title, setTitle] = useState(artifact.title ?? "");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | undefined>();
  const [done, setDone] = useState<string | null>(null);
  const chosen = target || editable[0]?.id || "";

  const save = async () => {
    setBusy(true);
    setError(undefined);
    try {
      const body = { title: title.trim() || t("ai.chart"), viz, spec: artifact.spec, width: viz === "kpi" ? 3 : 6, height: viz === "kpi" ? 1 : 2 };
      const d = await api<DashboardDetail>(`/api/v1/dashboards/${chosen}/widgets`, { method: "POST", body });
      setDone(d.id);
    } catch (e) {
      const f = toFormErrors(e);
      setError(f.form ?? Object.values(f.fields)[0]);
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog
      open
      onClose={onClose}
      title={t("ai.addToDashboard")}
      description={t("ai.addToDashboardHint")}
      footer={
        done ? (
          <>
            <Button onClick={onClose}>{t("common.close")}</Button>
            <Link href={`/dashboards/view?id=${done}`} className="inline-flex h-9 items-center rounded-md bg-accent px-3.5 text-sm font-medium text-accent-ink hover:bg-accent-hover">
              {t("ai.openDashboard")}
            </Link>
          </>
        ) : (
          <>
            <Button onClick={onClose}>{t("common.cancel")}</Button>
            <Button variant="primary" onClick={save} loading={busy} disabled={!chosen}>
              {t("ai.add")}
            </Button>
          </>
        )
      }
    >
      {done ? (
        <Alert tone="success">{t("ai.added")}</Alert>
      ) : list.error ? (
        <Alert tone="danger">{toFormErrors(list.error).form}</Alert>
      ) : !list.data ? (
        <SkeletonRows rows={2} />
      ) : editable.length === 0 ? (
        <p className="text-[13px] text-ink-muted">
          {t("ai.noDashboards")}{" "}
          <Link href="/dashboards" className="font-medium text-accent hover:underline">
            {t("ai.createDashboard")}
          </Link>
        </p>
      ) : (
        <div className="space-y-3">
          {error && <Alert tone="danger">{error}</Alert>}
          <Field label={t("ai.dashboard")} htmlFor="ai-dash">
            <Select id="ai-dash" value={chosen} onChange={(e) => setTarget(e.target.value)}>
              {editable.map((d) => (
                <option key={d.id} value={d.id}>
                  {d.name}
                </option>
              ))}
            </Select>
          </Field>
          <Field label={t("ai.widgetTitle")} htmlFor="ai-title">
            <Input id="ai-title" value={title} maxLength={120} onChange={(e) => setTitle(e.target.value)} />
          </Field>
        </div>
      )}
    </Dialog>
  );
}

function Composer({ disabled, onSend }: { disabled: boolean; onSend: (text: string) => void }) {
  const { t } = useI18n();
  const [text, setText] = useState("");
  const area = useRef<HTMLTextAreaElement>(null);

  useEffect(() => {
    const el = area.current;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = `${Math.min(el.scrollHeight, 180)}px`;
  }, [text]);

  const send = () => {
    if (disabled || !text.trim() || text.length > MAX_CHARS) return;
    onSend(text);
    setText("");
  };
  const onKey = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
      e.preventDefault();
      send();
    }
  };
  const over = text.length > MAX_CHARS;

  return (
    <div className="flex items-end gap-2 rounded-xl border border-border bg-surface-raised p-2 shadow-card focus-within:border-accent focus-within:shadow-[0_0_0_3px_var(--ring)]">
      <label htmlFor="ai-question" className="sr-only">
        {t("ai.ask")}
      </label>
      <textarea
        id="ai-question"
        ref={area}
        rows={1}
        value={text}
        onChange={(e) => setText(e.target.value)}
        onKeyDown={onKey}
        placeholder={t("ai.placeholder")}
        disabled={disabled}
        aria-invalid={over || undefined}
        className="max-h-[180px] min-h-[36px] flex-1 resize-none bg-transparent px-2 py-1.5 text-[14px] text-ink outline-none placeholder:text-ink-subtle disabled:cursor-not-allowed"
      />
      {text.length > MAX_CHARS - 400 && (
        <span className={cn("self-center text-[11px] tabular-nums", over ? "text-danger" : "text-ink-subtle")}>
          {text.length}/{MAX_CHARS}
        </span>
      )}
      <Button variant="primary" size="icon" onClick={send} disabled={disabled || !text.trim() || over} aria-label={t("ai.send")}>
        <ArrowUp className="size-4" />
      </Button>
    </div>
  );
}

function RenameDialog({ conversation, onClose, onDone }: { conversation: AssistantConversation; onClose: () => void; onDone: (c: AssistantConversation) => void }) {
  const { t } = useI18n();
  const { api } = useCompany();
  const [title, setTitle] = useState(conversation.title);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | undefined>();
  const save = async () => {
    setBusy(true);
    try {
      onDone(await api<AssistantConversation>(`/api/v1/assistant/conversations/${conversation.id}`, { method: "PATCH", body: { title } }));
    } catch (e) {
      const f = toFormErrors(e);
      setError(f.fields.title ?? f.form);
      setBusy(false);
    }
  };
  return (
    <Dialog
      open
      onClose={onClose}
      title={t("ai.rename")}
      footer={
        <>
          <Button onClick={onClose}>{t("common.cancel")}</Button>
          <Button variant="primary" onClick={save} loading={busy} disabled={!title.trim()}>
            {t("common.save")}
          </Button>
        </>
      }
    >
      <Field label={t("ai.title")} htmlFor="ai-rename" error={error}>
        <Input id="ai-rename" value={title} maxLength={120} onChange={(e) => setTitle(e.target.value)} invalid={!!error} autoFocus />
      </Field>
    </Dialog>
  );
}

function DeleteDialog({ conversation, onClose, onDone }: { conversation: AssistantConversation; onClose: () => void; onDone: () => void }) {
  const { t } = useI18n();
  const { api } = useCompany();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | undefined>();
  const remove = async () => {
    setBusy(true);
    try {
      await api(`/api/v1/assistant/conversations/${conversation.id}`, { method: "DELETE" });
      onDone();
    } catch (e) {
      setError(actionError(e, t("ai.deleteFailed")));
      setBusy(false);
    }
  };
  return (
    <Dialog
      open
      onClose={onClose}
      title={t("ai.deleteTitle")}
      description={t("ai.deleteHint", { title: conversation.title })}
      footer={
        <>
          <Button onClick={onClose}>{t("common.cancel")}</Button>
          <Button variant="danger" onClick={remove} loading={busy}>
            {t("ai.delete")}
          </Button>
        </>
      }
    >
      {error && <Alert tone="danger">{error}</Alert>}
    </Dialog>
  );
}
