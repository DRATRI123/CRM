import { describe, expect, it } from "vitest";

import { catalogs, LOCALES, translate } from "@/lib/i18n";
import { en } from "@/lib/i18n/en";

describe("i18n catalogs", () => {
  it("every locale defines exactly the source keys", () => {
    const source = Object.keys(en).sort();
    for (const l of LOCALES) expect(Object.keys(catalogs[l]).sort()).toEqual(source);
  });

  it("every locale keeps the same interpolation variables", () => {
    const vars = (s: string) => [...s.matchAll(/\{(\w+)\}/g)].map((m) => m[1]).sort();
    for (const l of LOCALES)
      for (const [k, v] of Object.entries(en)) expect(vars(catalogs[l][k as keyof typeof en]), `${l}:${k}`).toEqual(vars(v));
  });

  it("interpolates and leaves unknown placeholders intact", () => {
    expect(translate("en", "status.permissions.count", { count: 22 })).toBe("22 permissions");
    expect(translate("en", "status.lastChecked")).toBe("Last checked {time}");
  });
});
