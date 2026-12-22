import { describe, expect, it } from "vitest";
import {
  findOverlappingRoots,
  isParentPath,
  isSameRoot,
  normalizeRootPath,
} from "./paths";

describe("paths utilities", () => {
  it("normalizes drive roots and trailing separators", () => {
    expect(normalizeRootPath("C:/")).toBe("C:\\");
    expect(normalizeRootPath("C:\\")).toBe("C:\\");
    expect(normalizeRootPath("C:\\Users\\Mesut\\")).toBe("C:\\Users\\Mesut");
    expect(normalizeRootPath("  D:\\veri  ")).toBe("D:\\veri");
  });

  it("detects parent/child relationships including drive roots", () => {
    expect(isParentPath("C:\\", "C:\\Users\\Mesut")).toBe(true);
    expect(isParentPath("C:\\Users", "C:\\Users\\Mesut")).toBe(true);
    expect(isParentPath("C:\\Users", "C:\\Users2\\Mesut")).toBe(false);
    expect(isParentPath("C:\\Users", "C:\\Users")).toBe(false);
    expect(isParentPath("c:/users/", "C:\\Users\\Mesut")).toBe(true);
  });

  it("compares roots case-insensitively", () => {
    expect(isSameRoot("c:\\users", "C:/Users/")).toBe(true);
    expect(isSameRoot("C:\\Users", "C:\\Projects")).toBe(false);
  });

  it("finds overlapping parent and child roots", () => {
    const roots = [
      { path: "C:\\Users\\Mesut\\Belgeler" },
      { path: "C:\\Kutuphane" },
    ];
    const insideExisting = findOverlappingRoots(
      "C:\\Users\\Mesut\\Belgeler\\2026",
      roots
    );
    expect(insideExisting.parents).toEqual(["C:\\Users\\Mesut\\Belgeler"]);
    expect(insideExisting.children).toEqual([]);

    const parentOfExisting = findOverlappingRoots("C:\\Users", roots);
    expect(parentOfExisting.parents).toEqual([]);
    expect(parentOfExisting.children).toEqual(["C:\\Users\\Mesut\\Belgeler"]);

    const noOverlap = findOverlappingRoots("D:\\Arsiv", roots);
    expect(noOverlap.parents).toEqual([]);
    expect(noOverlap.children).toEqual([]);
  });
});
