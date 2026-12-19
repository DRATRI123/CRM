"use client";

import { useCallback } from "react";
import Link from "next/link";
import { Cloud, Gauge, KeyRound, Mail, MessageSquare, ServerCog, Smartphone, Sparkles, type LucideIcon } from "lucide-react";

import { Badge } from "@/components/ui/badge";
import { buttonClass } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { Alert } from "@/components/ui/field";
import { SkeletonRows } from "@/components/ui/page";
import { useAuth } from "@/lib/auth";
import { useCompany } from "@/lib/company";
import { actionError } from "@/lib/form";
import { useI18n } from "@/lib/i18n";
import type { MessageKey } from "@/lib/i18n/en";
import { useResource } from "@/lib/use-resource";

type ServiceStatus = { id: string; configured: boolean; detail?: string };
type IntegrationStatus = { server: ServiceStatus[]; company: ServiceStatus[]; signup_open: boolean };

const ICONS: Record<string, LucideIcon> = {
  email: Mail,
  google_sign_in: KeyRound,
  ai: Sparkles,
  storage: Cloud,
  rate_limiting: Gauge,
  sms: Smartphone,
  whatsapp: MessageSquare,
};

/** What is set up on this server and for this company, and how to set up the rest. */
export function SetupTab({ onOpenMessaging }: { onOpenMessaging?: () => void }) {
  const { t } = useI18n();
  const { api } = useCompany();
  const { me } = useAuth();
  const fetcher = useCallback(() => api<IntegrationStatus>("/api/v1/integrations/status"), [api]);
  const { data, error } = useResource(fetcher);

  if (error) return <Alert tone="danger">{actionError(error, t("int.setup.loadFailed"))}</Alert>;
  if (!data) return <SkeletonRows rows={5} />;

  return (
    <div className="flex flex-col gap-6">
      <section className="flex flex-col gap-3">
        <div className="flex flex-wrap items-end justify-between gap-3">
          <div>
            <h2 className="text-[15px] font-semibold">{t("int.setup.server")}</h2>
            <p className="text-[13px] text-ink-muted">{t("int.setup.serverHint")}</p>
          </div>
          {me?.user.is_platform_admin && (
            <Link href="/setup" className={buttonClass("primary", "sm")}>
              <ServerCog className="size-3.5" aria-hidden />
              {t("int.setup.openSetup")}
            </Link>
          )}
        </div>
        <div className="grid gap-3 md:grid-cols-2">
          {data.server.map((s) => (
            <ServiceCard key={s.id} service={s} />
          ))}
        </div>
      </section>
      <section className="flex flex-col gap-3">
        <div>
          <h2 className="text-[15px] font-semibold">{t("int.setup.company")}</h2>
          <p className="text-[13px] text-ink-muted">{t("int.setup.companyHint")}</p>
        </div>
        <div className="grid gap-3 md:grid-cols-2">
          {data.company.map((s) => (
            <ServiceCard key={s.id} service={s} onSetUp={onOpenMessaging} />
          ))}
        </div>
      </section>
      <p className="text-[12.5px] text-ink-subtle">{t(data.signup_open ? "int.setup.signupOpen" : "int.setup.signupClosed")}</p>
    </div>
  );
}

function ServiceCard({ service, onSetUp }: { service: ServiceStatus; onSetUp?: () => void }) {
  const { t } = useI18n();
  const Icon = ICONS[service.id] ?? Cloud;
  const key = (suffix: string) => `int.svc.${service.id}.${suffix}` as MessageKey;
  return (
    <Card className="flex flex-col gap-2 p-4">
      <div className="flex items-start justify-between gap-3">
        <div className="flex items-center gap-2.5">
          <span className="grid size-8 place-items-center rounded-md bg-surface-sunken text-ink-muted">
            <Icon className="size-4" aria-hidden />
          </span>
          <div>
            <div className="text-[14px] font-medium">{t(key("name"))}</div>
            {service.detail && <div className="text-[12px] text-ink-subtle">{service.detail}</div>}
          </div>
        </div>
        <Badge tone={service.configured ? "success" : "neutral"}>{t(service.configured ? "int.setup.on" : "int.setup.off")}</Badge>
      </div>
      <p className="text-[13px] text-ink-muted">{t(key("what"))}</p>
      {!service.configured && (
        <div className="rounded-md bg-surface-sunken px-3 py-2 text-[12.5px] leading-relaxed">
          <span className="font-medium">{t("int.setup.how")} </span>
          {t(key("how"))}
          {onSetUp && (
            <>
              {" "}
              <button type="button" onClick={onSetUp} className="font-medium text-accent hover:underline">
                {t("int.setup.openMessaging")}
              </button>
            </>
          )}
        </div>
      )}
    </Card>
  );
}
