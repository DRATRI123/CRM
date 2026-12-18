import type { NextConfig } from "next";

// Empty NEXT_PUBLIC_API_URL: the API is served on the same origin ('self' covers it).
const apiUrl = process.env.NEXT_PUBLIC_API_URL ?? "http://localhost:8080";
const apiOrigin = apiUrl ? new URL(apiUrl).origin : "";
const dev = process.env.NODE_ENV !== "production";

/**
 * Content Security Policy. Next.js inlines its bootstrap scripts, so scripts need 'unsafe-inline'
 * (no nonces: pages are static). Data only comes from the API; document previews are blob: URLs.
 */
const csp = [
  "default-src 'self'",
  `script-src 'self' 'unsafe-inline'${dev ? " 'unsafe-eval'" : ""}`,
  "style-src 'self' 'unsafe-inline'",
  "img-src 'self' data: blob:",
  "font-src 'self'",
  `connect-src 'self'${apiOrigin ? ` ${apiOrigin}` : ""}${dev ? " ws:" : ""}`,
  "frame-src 'self' blob:",
  "media-src 'self' blob:",
  "worker-src 'self'",
  "manifest-src 'self'",
  "object-src 'none'",
  "base-uri 'self'",
  "form-action 'self'",
  "frame-ancestors 'none'",
].join("; ");

const securityHeaders = [
  { key: "Content-Security-Policy", value: csp },
  { key: "X-Content-Type-Options", value: "nosniff" },
  { key: "X-Frame-Options", value: "DENY" },
  { key: "Referrer-Policy", value: "strict-origin-when-cross-origin" },
  { key: "Permissions-Policy", value: "camera=(), microphone=(), geolocation=()" },
];

/** Identifies this build; the service worker is registered per build so each deploy refreshes saved pages. */
const buildId = process.env.BUILD_ID || new Date().toISOString().replace(/\D/g, "").slice(0, 14);

const config: NextConfig = {
  output: "standalone",
  env: { NEXT_PUBLIC_BUILD_ID: buildId },
  poweredByHeader: false,
  reactStrictMode: true,
  async headers() {
    return [
      { source: "/:path*", headers: securityHeaders },
      // Always check for a new service worker.
      { source: "/sw.js", headers: [{ key: "Cache-Control", value: "no-cache" }] },
    ];
  },
};

export default config;
