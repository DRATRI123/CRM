"use client";

import { Suspense, useMemo } from "react";
import { useRouter, useSearchParams } from "next/navigation";
import { Plug } from "lucide-react";

import { ApiKeysTab } from "@/components/integrations/api-keys";
import { MessagingTab } from "@/components/integrations/messaging";
import { SetupTab } from "@/components/integrations/setup";
import { WebhooksTab } from "@/components/integrations/webhooks";
import { EmptyState, PageHeader } from "@/components/ui/page";
import { Tabs } from "@/components/ui/tabs";
import { useCompany } from "@/lib/company";
import { useI18n } from "@/lib/i18n";

type Tab = "setup" | "keys" | "webhooks" | "messaging";

export default function IntegrationsPage() {
  return (
    <Suspense fallback={null}>
      <Centre />
    </Suspense>
  );
}

function Centre() {
  const { t } = useI18n();
  const { can, access } = useCompany();
  const router = useRouter();
  const params = useSearchParams();

  const tabs = useMemo(() => {
    const out: { key: Tab; label: string }[] = [];
    if (can("integrations.providers.configure") || can("integrations.webhooks.manage") || can("integrations.api_keys.manage")) {
      out.push({ key: "setup", label: t("int.tab.setup") });
    }
    if (can("integrations.api_keys.create") || can("integrations.api_keys.manage")) out.push({ key: "keys", label: t("int.tab.keys") });
    if (can("integrations.webhooks.manage")) out.push({ key: "webhooks", label: t("int.tab.webhooks") });
    if (can("integrations.providers.configure")) out.push({ key: "messaging", label: t("int.tab.messaging") });
    return out;
  }, [can, t]);

  const asked = params.get("tab") as Tab | null;
  const tab = tabs.find((x) => x.key === asked)?.key ?? tabs[0]?.key;

  return (
    <div className="space-y-6">
      <PageHeader eyebrow={t("nav.section.organisation")} title={t("int.title")} description={t("int.subtitle")} />
      {!access ? null : !tab ? (
        <EmptyState icon={Plug} title={t("int.noAccess")} description={t("int.noAccessHint")} />
      ) : (
        <>
          {tabs.length > 1 && (
            <Tabs
              label={t("int.title")}
              value={tab}
              onChange={(k) => router.replace(`/integrations?tab=${k}`)}
              items={tabs}
            />
          )}
          {tab === "setup" && <SetupTab onOpenMessaging={tabs.some((x) => x.key === "messaging") ? () => router.replace("/integrations?tab=messaging") : undefined} />}
          {tab === "keys" && <ApiKeysTab />}
          {tab === "webhooks" && <WebhooksTab />}
          {tab === "messaging" && <MessagingTab />}
        </>
      )}
    </div>
  );
}
