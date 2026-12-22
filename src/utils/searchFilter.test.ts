import { describe, expect, it } from "vitest";
import { filterSearchRecords, matchesResultFilter } from "./searchFilter";

const records = [
  {
    name: "İstanbul Raporu.pdf",
    dir: "D:\\Belgeler\\2026",
    file: "D:\\Belgeler\\2026\\İstanbul Raporu.pdf",
    snipset: "Yıllık bütçe değerlendirmesi",
    ext: "pdf",
  },
  {
    name: "fatura.xlsx",
    dir: "D:\\Muhasebe",
    file: "D:\\Muhasebe\\fatura.xlsx",
    snipset: "Toplam 12.500 TL",
    ext: "xlsx",
  },
  {
    name: "notlar.txt",
    dir: "D:\\Belgeler\\2026",
    file: "D:\\Belgeler\\2026\\notlar.txt",
    snipset: "ISTANBUL gezisi planı",
    ext: "txt",
  },
];

describe("searchFilter", () => {
  it("matches Turkish case-insensitively", () => {
    expect(matchesResultFilter(records[0], "istanbul")).toBe(true);
    expect(matchesResultFilter(records[0], "İSTANBUL raporu")).toBe(true);
    expect(matchesResultFilter(records[2], "istanbul")).toBe(true);
    expect(matchesResultFilter(records[1], "istanbul")).toBe(false);
  });

  it("requires all terms to match across fields", () => {
    expect(matchesResultFilter(records[1], "muhasebe 12500")).toBe(false);
    expect(matchesResultFilter(records[1], "muhasebe 12.500")).toBe(true);
    expect(matchesResultFilter(records[1], "xlsx")).toBe(true);
  });

  it("returns all records for empty filter and filters otherwise", () => {
    expect(filterSearchRecords(records, "")).toHaveLength(3);
    expect(filterSearchRecords(records, "  ")).toHaveLength(3);
    expect(filterSearchRecords(records, "belgeler")).toHaveLength(2);
    expect(filterSearchRecords(records, "pdf")).toHaveLength(1);
  });
});
