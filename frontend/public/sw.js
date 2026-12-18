/*
 * Service worker: lets the app open without a network.
 *
 * - Pages are network-first; the last copy of each page is kept for offline
 *   use. Pages carry no data (it comes from the API), so they are safe to keep.
 * - Build assets under /_next/static are content-hashed: cache-first.
 * - API calls go to another origin and are never touched here; the app keeps
 *   its own offline copy of API answers when the person turns that on.
 *
 * Registered as /sw.js?build=<id>, so each deploy installs a fresh copy that
 * saves the new pages and drops the previous build's.
 */

const BUILD = new URL(self.location.href).searchParams.get("build") || "dev";
const PAGES = `crm-pages-${BUILD}`;
const ASSETS = "crm-assets";
const ASSET_LIMIT = 600;
const ROUTES = [
  "/",
  "/login",
  "/crm",
  "/crm/leads",
  "/crm/lead",
  "/crm/customers",
  "/crm/customer",
  "/work",
  "/work/tasks",
  "/work/task",
  "/account/offline",
];

async function saveAssets(html) {
  const assets = await caches.open(ASSETS);
  const urls = new Set();
  // Asset paths can hold parentheses (route groups), so stop only at quotes, space or escapes.
  for (const m of html.matchAll(/\/_next\/static\/[^"'\s\\]+?\.(?:js|css|woff2?|png|svg|ico|jpg|webp)/g)) urls.add(m[0]);
  await Promise.all(
    [...urls].map(async (u) => {
      if (await assets.match(u)) return;
      try {
        const r = await fetch(u);
        if (r.ok) await assets.put(u, r);
        else await r.body?.cancel(); // an unread body holds its connection open
      } catch {
        /* offline while installing: the page still works online */
      }
    }),
  );
}

async function savePage(path, res) {
  if (!res.ok || !(res.headers.get("content-type") || "").includes("text/html")) {
    await res.body?.cancel();
    return;
  }
  // Read the body once: a response cloned twice can stall its unread branch.
  const html = await res.text();
  const pages = await caches.open(PAGES);
  await pages.put(path, new Response(html, { status: res.status, statusText: res.statusText, headers: res.headers }));
  await saveAssets(html);
}

async function trimAssets() {
  const assets = await caches.open(ASSETS);
  const keys = await assets.keys();
  for (const k of keys.slice(0, Math.max(0, keys.length - ASSET_LIMIT))) await assets.delete(k);
}

self.addEventListener("install", (event) => {
  event.waitUntil(
    (async () => {
      await Promise.all(
        ROUTES.map(async (route) => {
          try {
            await savePage(route, await fetch(route, { cache: "no-cache", credentials: "same-origin" }));
          } catch {
            /* skipped; saved on the first visit instead */
          }
        }),
      );
      await self.skipWaiting();
    })(),
  );
});

self.addEventListener("activate", (event) => {
  event.waitUntil(
    (async () => {
      for (const name of await caches.keys()) if (name.startsWith("crm-pages-") && name !== PAGES) await caches.delete(name);
      await trimAssets();
      await self.clients.claim();
    })(),
  );
});

function offlinePage() {
  return new Response(
    '<!doctype html><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">' +
      "<title>Offline</title><body style=\"font:15px system-ui;margin:3rem auto;max-width:28rem;padding:0 1rem\">" +
      "<h1 style=\"font-size:20px\">You're offline</h1><p>This page has not been saved on this device yet. " +
      'Connect to the internet and try again, or go back to <a href="/">the start page</a>.</p>',
    { status: 503, headers: { "content-type": "text/html; charset=utf-8" } },
  );
}

self.addEventListener("fetch", (event) => {
  const req = event.request;
  if (req.method !== "GET") return;
  const url = new URL(req.url);
  if (url.origin !== self.location.origin) return;
  // The API may share this origin (production behind one domain). Its responses are personal
  // and are cached, per user, by the app itself; the service worker never touches them.
  if (url.pathname.startsWith("/api/") || url.pathname.startsWith("/health/")) return;
  // React Server Component fetches: on failure Next falls back to a full page load, served below.
  if (req.headers.get("RSC") === "1" || url.searchParams.has("_rsc")) return;

  if (url.pathname.startsWith("/_next/static/")) {
    event.respondWith(
      (async () => {
        const assets = await caches.open(ASSETS);
        const hit = await assets.match(url.pathname);
        if (hit) return hit;
        const res = await fetch(req);
        if (res.ok) await assets.put(url.pathname, res.clone());
        return res;
      })(),
    );
    return;
  }

  if (req.mode === "navigate") {
    event.respondWith(
      (async () => {
        try {
          const res = await fetch(req);
          event.waitUntil(savePage(url.pathname, res.clone()));
          return res;
        } catch {
          const pages = await caches.open(PAGES);
          return (await pages.match(url.pathname)) || offlinePage();
        }
      })(),
    );
    return;
  }

  if (url.pathname === "/sw.js") return;
  // Only the app's own public files (icons, manifest) from here on.
  if (!/\.(?:png|svg|ico|webmanifest|json|txt|woff2?)$/.test(url.pathname)) return;
  // Icons, manifest: use the saved copy, refresh it in the background.
  event.respondWith(
    (async () => {
      const assets = await caches.open(ASSETS);
      const hit = await assets.match(req);
      const fresh = fetch(req)
        .then(async (res) => {
          if (res.ok) await assets.put(req, res.clone());
          return res;
        })
        .catch(() => hit || Response.error());
      return hit || fresh;
    })(),
  );
});
