"use client";

import { useState } from "react";

import { Button } from "@/components/ui/button";
import { Dialog } from "@/components/ui/dialog";
import { Field } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { useI18n } from "@/lib/i18n";

/** Ask why an opportunity was lost (optional) before closing it. */
export function LostDialog({ pending, onClose, onConfirm }: { pending: unknown; onClose: () => void; onConfirm: (reason: string) => void }) {
  const { t } = useI18n();
  const [reason, setReason] = useState("");
  return (
    <Dialog
      open={!!pending}
      onClose={onClose}
      title={t("sales.lost.title")}
      description={t("sales.lost.hint")}
      footer={
        <>
          <Button variant="ghost" onClick={onClose}>
            {t("common.cancel")}
          </Button>
          <Button
            variant="danger"
            onClick={() => {
              onConfirm(reason.trim());
              setReason("");
            }}
          >
            {t("sales.lost.confirm")}
          </Button>
        </>
      }
    >
      <Field label={t("sales.lost.reason")} htmlFor="lost-reason">
        <Input id="lost-reason" value={reason} onChange={(e) => setReason(e.target.value)} maxLength={500} autoFocus />
      </Field>
    </Dialog>
  );
}
