"use client";

import { useEffect, type ReactNode } from "react";
import { usePathname, useRouter } from "next/navigation";
import { Loader2 } from "lucide-react";

import { AppShell } from "@/components/shell/app-shell";
import { useAuth } from "@/lib/auth";
import { CompanyProvider } from "@/lib/company";

/** Pages that make sense before the user belongs to any company. */
const COMPANY_OPTIONAL = ["/onboarding", "/account", "/status", "/design"];

function Spinner() {
  return (
    <div className="grid min-h-dvh place-items-center" aria-busy="true">
      <Loader2 className="size-5 animate-spin text-ink-subtle" aria-label="Loading" />
    </div>
  );
}

/** Every route in this group requires a signed-in user; most also need a company. */
export default function AppLayout({ children }: { children: ReactNode }) {
  const { status, me } = useAuth();
  const router = useRouter();
  const pathname = usePathname();
  const companyOptional = COMPANY_OPTIONAL.some((p) => pathname === p || pathname.startsWith(`${p}/`));
  const needsOnboarding = status === "authenticated" && me?.companies.length === 0 && !companyOptional;

  useEffect(() => {
    if (status === "unauthenticated") router.replace(`/login?next=${encodeURIComponent(pathname)}`);
    else if (needsOnboarding) router.replace("/onboarding");
  }, [status, needsOnboarding, router, pathname]);

  if (status !== "authenticated" || needsOnboarding) return <Spinner />;
  return (
    <CompanyProvider>
      <AppShell>{children}</AppShell>
    </CompanyProvider>
  );
}
