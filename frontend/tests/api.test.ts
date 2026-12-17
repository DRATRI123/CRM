import { describe, expect, it, vi } from "vitest";

import { ApiError, apiRequest } from "@/lib/api";

const json = (status: number, body: unknown, headers: Record<string, string> = {}) =>
  new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json", ...headers } });

describe("apiRequest", () => {
  it("returns parsed JSON and sends the company header", async () => {
    const fetchImpl = vi.fn().mockResolvedValue(json(200, { ok: true }));
    await expect(apiRequest("/x", { companyId: "c-1", fetchImpl })).resolves.toEqual({ ok: true });
    const init = fetchImpl.mock.calls[0]![1] as RequestInit;
    expect((init.headers as Record<string, string>)["X-Company-Id"]).toBe("c-1");
    expect(init.credentials).toBe("include");
  });

  it("maps the error envelope to ApiError", async () => {
    const fetchImpl = vi
      .fn()
      .mockResolvedValue(json(403, { error: { code: "forbidden", message: "nope", request_id: "rid-12345678" } }));
    const err = await apiRequest("/x", { fetchImpl }).catch((e: unknown) => e);
    expect(err).toBeInstanceOf(ApiError);
    expect(err).toMatchObject({ status: 403, code: "forbidden", message: "nope", requestId: "rid-12345678" });
  });

  it("reports network failures with a stable code", async () => {
    const fetchImpl = vi.fn().mockRejectedValue(new TypeError("Failed to fetch"));
    await expect(apiRequest("/x", { fetchImpl })).rejects.toMatchObject({ code: "network", status: 0 });
  });

  it("falls back to request id header for non-JSON errors", async () => {
    const fetchImpl = vi
      .fn()
      .mockResolvedValue(new Response("boom", { status: 502, headers: { "x-request-id": "hdr-12345678" } }));
    await expect(apiRequest("/x", { fetchImpl })).rejects.toMatchObject({ code: "internal", requestId: "hdr-12345678" });
  });
});
