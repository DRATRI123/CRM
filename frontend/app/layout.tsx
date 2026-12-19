import type { Metadata, Viewport } from "next";
import localFont from "next/font/local";
import type { ReactNode } from "react";

import { themeBootScript } from "@/lib/theme";

import { Providers } from "./providers";
import "./globals.css";

// Shipped with the app (variable fonts, SIL Open Font License; see fonts/LICENSE.txt),
// so building needs no download from Google Fonts and pages need no third party.
const inter = localFont({ src: "./fonts/inter-latin-wght-normal.woff2", variable: "--font-inter", display: "swap", weight: "100 900" });
const mono = localFont({ src: "./fonts/jetbrains-mono-latin-wght-normal.woff2", variable: "--font-jetbrains", display: "swap", weight: "100 800" });
const gujarati = localFont({ src: "./fonts/noto-sans-gujarati-gujarati-wght-normal.woff2", variable: "--font-gujarati", display: "swap", weight: "100 900", preload: false });
const devanagari = localFont({ src: "./fonts/noto-sans-devanagari-devanagari-wght-normal.woff2", variable: "--font-devanagari", display: "swap", weight: "100 900", preload: false });

export const metadata: Metadata = {
  title: { default: "Ledger", template: "%s · Ledger" },
  description: "Multi-company CRM and business operating system",
  applicationName: "Ledger",
};

export const viewport: Viewport = {
  themeColor: [
    { media: "(prefers-color-scheme: light)", color: "#f6f5f1" },
    { media: "(prefers-color-scheme: dark)", color: "#0d0f12" },
  ],
};

export default function RootLayout({ children }: { children: ReactNode }) {
  return (
    <html lang="en" suppressHydrationWarning className={`${inter.variable} ${gujarati.variable} ${devanagari.variable} ${mono.variable}`}>
      <head>
        <script dangerouslySetInnerHTML={{ __html: themeBootScript }} />
      </head>
      <body className="font-sans print:bg-white">
        <Providers>{children}</Providers>
      </body>
    </html>
  );
}
