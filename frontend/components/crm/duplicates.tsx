"use client";

import { useEffect, useState } from "react";
import Link from "next/link";
import { CopyCheck } from "lucide-react";

import type { Duplicate } from "@/lib/api";
import { useCompany } from "@/lib/company";
import { query } from "@/lib/crm";
import { useI18n } from "@/lib/i18n";

/**
 * Looks up leads and customers sharing the email or phone being typed and
 * lists them. `onResult` reports how many were found so the form can ask
 * for confirmation before creating another record.
 */
export function DuplicateHint({
  email,
  phone,
  exclude,
  onResult,
}: {
  email: string;
  phone: string;
  exclude?: string;
  onResult?: (count: number) => void;
}) {
  const { t } = useI18n();
  const { api } = useCompany();
  const [found, setFound] = useState<Duplicate[]>([]);

  useEffect(() => {
    const e = email.trim();
    const digits = phone.replace(/\D/g, "");
    if (!e.includes("@") && digits.length < 6) {
      setFound([]);
      onResult?.(0);
      return;
    }
    let cancelled = false;
    const h = setTimeout(() => {
      api<Duplicate[]>(`/api/v1/crm/duplicates${query({ email: e.includes("@") ? e : undefined, phone: digits.length >= 6 ? phone : undefined, exclude })}`)
        .then((d) => {
          if (cancelled) return;
          setFound(d);
          onResult?.(d.length);
        })
        .catch(() => {
          if (!cancelled) setFound([]);
        });
    }, 400);
    return () => {
      cancelled = true;
      clearTimeout(h);
    };
    // onResult is a callback from the parent; re-running on its identity would refetch on every render.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [api, email, phone, exclude]);

  if (!found.length) return null;
  return (
    <div className="rounded-lg border border-warning/40 bg-warning-soft p-3" role="status">
      <p className="flex items-center gap-2 text-[13px] font-medium text-warning">
        <CopyCheck className="size-4" aria-hidden />
        {t("crm.dup.title", { count: found.length })}
      </p>
      <ul className="mt-2 space-y-1.5">
        {found.map((d) => {
          const label = (
            <>
              <span className="font-medium text-ink">{d.name}</span>
              <span className="text-ink-muted">
                {" "}· {t(`crm.dup.kind.${d.kind}`)} · {t("crm.dup.matched", { on: d.matched_on.split(",").map((m) => t(`crm.dup.on.${m}` as "crm.dup.on.email")).join(", ") })}
                {d.owner_name && ` · ${d.owner_name}`}
              </span>
            </>
          );
          return (
            <li key={`${d.kind}:${d.id}`} className="text-[12.5px]">
              {d.can_open ? (
                <Link href={d.kind === "lead" ? `/crm/lead?id=${d.id}` : `/crm/customer?id=${d.id}`} className="underline-offset-2 hover:underline">
                  {label}
                </Link>
              ) : (
                label
              )}
            </li>
          );
        })}
      </ul>
    </div>
  );
}
