"use client";

import { Suspense, useCallback, useState } from "react";
import Link from "next/link";
import { useRouter, useSearchParams } from "next/navigation";
import { Loader2, MailWarning, PartyPopper } from "lucide-react";

import { CompanyMark } from "@/components/shell/company-switcher";
import { Button } from "@/components/ui/button";
import { Alert } from "@/components/ui/field";
import { apiRequest, type InvitationPreview } from "@/lib/api";
import { useAuth } from "@/lib/auth";
import { COMPANY_STORAGE_KEY } from "@/lib/company";
import { toFormErrors } from "@/lib/form";
import { useI18n } from "@/lib/i18n";
import { useResource } from "@/lib/use-resource";

export default function InvitePage() {
  return (
    <Suspense>
      <Invite />
    </Suspense>
  );
}

function Invite() {
  const { t } = useI18n();
  const { status, me, request, reloadMe, logout } = useAuth();
  const router = useRouter();
  const token = useSearchParams().get("token") ?? "";
  const fetcher = useCallback(
    () => apiRequest<InvitationPreview>(`/api/v1/invitations/preview?token=${encodeURIComponent(token)}`),
    [token],
  );
  const preview = useResource(token ? fetcher : null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string>();
  const here = `/invite?token=${encodeURIComponent(token)}`;

  const accept = async () => {
    setBusy(true);
    setError(undefined);
    try {
      const res = await request<{ company_id: string }>("/api/v1/invitations/accept", { method: "POST", body: { token } });
      localStorage.setItem(COMPANY_STORAGE_KEY, res.company_id);
      await reloadMe();
      router.push("/");
    } catch (e) {
      setError(toFormErrors(e).form ?? Object.values(toFormErrors(e).fields)[0]);
      setBusy(false);
    }
  };

  if (!token || preview.error) {
    return (
      <div className="flex flex-col items-center gap-3 text-center">
        <MailWarning className="size-8 text-ink-subtle" aria-hidden />
        <h1 className="text-[20px] font-semibold tracking-[-0.015em]">{t("invite.invalid.title")}</h1>
        <p className="text-[13.5px] text-ink-muted">{t("invite.invalid.body")}</p>
        <Link href="/" className="mt-2 text-[13px] font-medium text-accent hover:underline">{t("invite.goHome")}</Link>
      </div>
    );
  }
  const p = preview.data;
  if (!p || status === "loading") {
    return (
      <div className="grid place-items-center py-10" aria-busy="true">
        <Loader2 className="size-5 animate-spin text-ink-subtle" aria-label={t("common.loading")} />
      </div>
    );
  }

  const header = (
    <div className="flex flex-col items-center gap-3 text-center">
      <CompanyMark name={p.company_name} color={null} size="lg" />
      <div>
        <h1 className="text-[20px] font-semibold tracking-[-0.015em]">{t("invite.title", { company: p.company_name })}</h1>
        <p className="mt-1.5 text-[13.5px] text-ink-muted">
          {p.inviter_name ? t("invite.from", { name: p.inviter_name }) : t("invite.fromSomeone")} · {p.email}
        </p>
      </div>
    </div>
  );

  if (p.status !== "pending") {
    return (
      <div className="flex flex-col gap-5">
        {header}
        <Alert tone="info">{t(`invite.status.${p.status}`)}</Alert>
        <Link href="/" className="text-center text-[13px] font-medium text-accent hover:underline">{t("invite.goHome")}</Link>
      </div>
    );
  }

  if (status !== "authenticated") {
    return (
      <div className="flex flex-col gap-5">
        {header}
        <p className="text-center text-[13.5px] text-ink-muted">{t("invite.signInFirst", { email: p.email })}</p>
        <div className="flex flex-col gap-2">
          <Link href={`/register?next=${encodeURIComponent(here)}&email=${encodeURIComponent(p.email)}`}>
            <Button variant="primary" className="h-10 w-full justify-center">{t("auth.login.createAccount")}</Button>
          </Link>
          <Link href={`/login?next=${encodeURIComponent(here)}`}>
            <Button className="h-10 w-full justify-center">{t("auth.login.submit")}</Button>
          </Link>
        </div>
      </div>
    );
  }

  const mismatch = me && me.user.email !== p.email;
  return (
    <div className="flex flex-col gap-5">
      {header}
      {error && <Alert tone="danger">{error}</Alert>}
      {mismatch ? (
        <>
          <Alert tone="info">{t("invite.mismatch", { current: me.user.email, invited: p.email })}</Alert>
          <Button className="h-10 justify-center" onClick={() => void logout()}>{t("invite.switchAccount")}</Button>
        </>
      ) : (
        <Button variant="primary" className="h-10 justify-center" loading={busy} onClick={() => void accept()}>
          {!busy && <PartyPopper className="size-4" aria-hidden />}
          {t("invite.accept", { company: p.company_name })}
        </Button>
      )}
    </div>
  );
}
