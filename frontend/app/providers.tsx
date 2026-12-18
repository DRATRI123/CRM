"use client";

import type { ReactNode } from "react";

import { ServiceWorker } from "@/components/service-worker";
import { AuthProvider } from "@/lib/auth";
import { I18nProvider } from "@/lib/i18n";
import { ThemeProvider } from "@/lib/theme";

export function Providers({ children }: { children: ReactNode }) {
  return (
    <ThemeProvider>
      <I18nProvider>
        <AuthProvider>
          <ServiceWorker />
          {children}
        </AuthProvider>
      </I18nProvider>
    </ThemeProvider>
  );
}
