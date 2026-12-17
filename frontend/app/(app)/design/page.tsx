import type { Metadata } from "next";
import { Plus, Trash2 } from "lucide-react";

import { Badge, StatusDot } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardBody, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Kbd } from "@/components/ui/kbd";

export const metadata: Metadata = { title: "Design system" };

const surfaces = ["canvas", "surface", "surface-raised", "surface-sunken", "border", "border-strong"];
const inks = ["ink", "ink-muted", "ink-subtle"];
const accents = ["accent", "accent-soft", "saffron", "saffron-soft"];
const statuses = ["success", "warning", "danger", "info"];

function Swatch({ name }: { name: string }) {
  return (
    <div className="flex items-center gap-3">
      <div className="size-10 shrink-0 rounded-md border border-border" style={{ background: `var(--${name})` }} />
      <div className="font-mono text-[12px] text-ink-muted">--{name}</div>
    </div>
  );
}

function Section({ title, description, children }: { title: string; description: string; children: React.ReactNode }) {
  return (
    <Card>
      <CardHeader>
        <div>
          <CardTitle>{title}</CardTitle>
          <CardDescription>{description}</CardDescription>
        </div>
      </CardHeader>
      <CardBody>{children}</CardBody>
    </Card>
  );
}

export default function DesignPage() {
  return (
    <div className="flex flex-col gap-6">
      <header>
        <h1 className="text-[26px] font-semibold tracking-[-0.02em]">Design system</h1>
        <p className="mt-1.5 max-w-2xl text-sm text-ink-muted">
          The “Ledger” language: warm paper neutrals, ink typography, Jade for action and focus, Saffron for brand moments
          and sensitive markers. Toggle the theme from the top bar — every token below switches with it.
        </p>
      </header>

      <Section title="Color tokens" description="Semantic variables; components never use raw hex values.">
        <div className="grid gap-6 md:grid-cols-4">
          {[surfaces, inks, accents, statuses].map((group, i) => (
            <div key={i} className="flex flex-col gap-3">
              {group.map((n) => (
                <Swatch key={n} name={n} />
              ))}
            </div>
          ))}
        </div>
      </Section>

      <Section title="Typography" description="Inter for Latin, Noto Sans for Gujarati and Devanagari, tight tracking on headings.">
        <div className="flex flex-col gap-3">
          <div className="text-[26px] font-semibold tracking-[-0.02em]">Page title · 26/semibold</div>
          <div className="text-[17px] font-medium">Section heading · 17/medium</div>
          <div className="text-[15px] font-semibold tracking-[-0.01em]">Card title · 15/semibold</div>
          <div className="text-sm">Body text · 14/regular — the quick brown fox jumps over the lazy dog.</div>
          <div className="text-[13px] text-ink-muted">Secondary · 13/regular</div>
          <div className="text-sm">ગુજરાતી: ગ્રાહક સંબંધ વ્યવસ્થાપન · हिन्दी: ग्राहक संबंध प्रबंधन</div>
          <div className="font-mono text-[13px] text-ink-muted">Mono · ₹ 12,45,000.00 · company.members.assign</div>
        </div>
      </Section>

      <Section title="Buttons" description="One primary action per view. Loading and disabled states are built in.">
        <div className="flex flex-wrap items-center gap-3">
          <Button variant="primary">
            <Plus className="size-4" aria-hidden />
            Primary
          </Button>
          <Button>Secondary</Button>
          <Button variant="ghost">Ghost</Button>
          <Button variant="danger">
            <Trash2 className="size-4" aria-hidden />
            Danger
          </Button>
          <Button variant="primary" loading>
            Saving
          </Button>
          <Button disabled>Disabled</Button>
          <Button size="sm">Small</Button>
        </div>
      </Section>

      <div className="grid gap-6 md:grid-cols-2">
        <Section title="Badges & status" description="Tone carries meaning; text always accompanies color.">
          <div className="flex flex-wrap gap-2">
            {(["neutral", "accent", "saffron", "success", "warning", "danger", "info"] as const).map((tone) => (
              <Badge key={tone} tone={tone}>
                {tone}
              </Badge>
            ))}
          </div>
          <div className="mt-4 flex items-center gap-4 text-sm text-ink-muted">
            <span className="flex items-center gap-2">
              <StatusDot tone="success" pulse /> Live
            </span>
            <span className="flex items-center gap-2">
              <StatusDot tone="warning" /> Degraded
            </span>
            <span className="flex items-center gap-2">
              <StatusDot tone="danger" /> Down
            </span>
          </div>
        </Section>
        <Section title="Inputs & keys" description="3px focus ring in the accent color; invalid state uses danger.">
          <div className="flex flex-col gap-3">
            <Input placeholder="Company name" aria-label="Example input" />
            <Input placeholder="GSTIN" defaultValue="24ABCDE1234F1Z" invalid aria-label="Example invalid input" />
            <div className="flex items-center gap-1.5 text-[13px] text-ink-muted">
              Open the command palette with <Kbd>⌘</Kbd>
              <Kbd>K</Kbd> or <Kbd>Ctrl</Kbd>
              <Kbd>K</Kbd>
            </div>
          </div>
        </Section>
      </div>
    </div>
  );
}
