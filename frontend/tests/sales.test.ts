import { describe, expect, it } from "vitest";

import { afterIdFor, centsToString, documentTotals, lineMath, monthRange, quoteState, toFixedInt, toInputs } from "@/lib/sales";

describe("line arithmetic", () => {
  it("parses fixed-scale decimals strictly", () => {
    expect(toFixedInt("1,250.5", 2)).toBe(125050n);
    expect(toFixedInt("2", 3)).toBe(2000n);
    expect(toFixedInt("1.2345", 3)).toBeNull();
    expect(toFixedInt("-1", 2)).toBeNull();
    expect(toFixedInt("1e3", 2)).toBeNull();
    expect(toFixedInt("", 2)).toBeNull();
  });

  it("matches the server's rounding to the paisa", () => {
    const m = lineMath({ description: "x", quantity: "2", unit_price: "349.50", discount_pct: "5", tax_pct: "12" })!;
    expect([centsToString(m.gross), centsToString(m.net), centsToString(m.tax)]).toEqual(["699.00", "664.05", "79.69"]);
    const t = documentTotals([
      { description: "a", quantity: "2", unit_price: "349.50", discount_pct: "5", tax_pct: "12" },
      { description: "b", quantity: "1", unit_price: "1000", tax_pct: "18" },
    ]);
    expect(t).toEqual({ subtotal: "1699.00", discount: "34.95", tax: "259.69", total: "1923.74", complete: true });
  });

  it("handles fractional quantities and flags incomplete lines", () => {
    const m = lineMath({ description: "x", quantity: "0.125", unit_price: "99.99" })!;
    expect(centsToString(m.gross)).toBe("12.50");
    const t = documentTotals([{ description: "", quantity: "1", unit_price: "" }]);
    expect(t.complete).toBe(false);
    expect(t.total).toBe("0.00");
    expect(lineMath({ description: "x", quantity: "1", unit_price: "1", tax_pct: "101" })).toBeNull();
    expect(lineMath({ description: "x", quantity: "0", unit_price: "1" })).toBeNull();
  });

  it("turns saved lines back into tidy inputs", () => {
    expect(
      toInputs([{ description: "d", quantity: "2.500", unit: null, unit_price: "10.00", discount_pct: "0.00", tax_pct: "18.00" }]),
    ).toEqual([{ description: "d", quantity: "2.5", unit: "", unit_price: "10.00", discount_pct: "", tax_pct: "18" }]);
  });
});

describe("sales helpers", () => {
  it("shows expired quotations as expired", () => {
    expect(quoteState({ status: "sent", expired: true })).toBe("expired");
    expect(quoteState({ status: "draft", expired: false })).toBe("draft");
  });

  it("computes month ranges and drop targets", () => {
    expect(monthRange(new Date(2028, 1, 10))).toEqual({ from: "2028-02-01", to: "2028-02-29" });
    expect(afterIdFor(["a", "b", "c"], 0)).toBeNull();
    expect(afterIdFor(["a", "b", "c"], 2)).toBe("b");
    expect(afterIdFor(["a", "b", "c"], 9)).toBe("c");
  });
});
