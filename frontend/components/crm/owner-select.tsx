"use client";

import { Select } from "@/components/ui/select";
import type { Member } from "@/lib/api";
import { useI18n } from "@/lib/i18n";

export function OwnerSelect({
  id,
  value,
  onChange,
  members,
  allowNone,
}: {
  id?: string;
  value: string;
  onChange: (userId: string) => void;
  members: Member[];
  allowNone?: boolean;
}) {
  const { t } = useI18n();
  return (
    <Select id={id} value={value} onChange={(e) => onChange(e.target.value)}>
      {allowNone && <option value="">{t("crm.owner.unassigned")}</option>}
      {members.map((m) => (
        <option key={m.user_id} value={m.user_id}>
          {m.display_name || m.full_name}
          {m.job_title ? ` — ${m.job_title}` : ""}
        </option>
      ))}
    </Select>
  );
}
