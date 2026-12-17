"use client";

import { Field } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import type { Address } from "@/lib/api";
import { useI18n } from "@/lib/i18n";

const FIELDS = ["line1", "line2", "city", "state", "postal_code", "country"] as const;

export function AddressFields({
  value,
  onChange,
  idPrefix,
  disabled,
}: {
  value: Address;
  onChange: (a: Address) => void;
  idPrefix: string;
  disabled?: boolean;
}) {
  const { t } = useI18n();
  return (
    <fieldset className="grid gap-4 sm:grid-cols-2">
      <legend className="mb-3 text-[13px] font-semibold">{t("address.title")}</legend>
      {FIELDS.map((f) => (
        <Field key={f} label={t(`address.${f}`)} htmlFor={`${idPrefix}-${f}`} className={f.startsWith("line") ? "sm:col-span-2" : undefined}>
          <Input
            id={`${idPrefix}-${f}`}
            value={value[f] ?? ""}
            disabled={disabled}
            onChange={(e) => onChange({ ...value, [f]: e.target.value })}
            autoComplete={{ line1: "address-line1", line2: "address-line2", city: "address-level2", state: "address-level1", postal_code: "postal-code", country: "country-name" }[f]}
          />
        </Field>
      ))}
    </fieldset>
  );
}

export function formatAddress(a: Address): string {
  return [a.city, a.state, a.country].filter(Boolean).join(", ");
}
