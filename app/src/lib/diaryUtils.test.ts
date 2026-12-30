import { describe, expect, it } from "vitest";
import type { DiaryEntry } from "@contracts/types";
import { diaryDraftKey } from "./drafts";
import {
  buildDiaryExportPayload,
  buildMonthGrid,
  buildYearDates,
  countChars,
  diariesInMonth,
  diaryQueryKey,
  firstLineSummary,
  groupDiariesByDate,
  heatLevel,
  isValidDiaryDate,
  parseDiaryBackup,
  previewDiaryImport,
} from "./diaryUtils";

const entry = (date: string, content: string): DiaryEntry => ({
  date,
  content,
  createdAt: 1,
  updatedAt: 2,
});

describe("diary date and text helpers", () => {
  it("validates strict YYYY-MM-DD real dates", () => {
    expect(isValidDiaryDate("2028-02-29")).toBe(true);
    expect(isValidDiaryDate("2026-12-30")).toBe(true);
    expect(isValidDiaryDate("2026-02-30")).toBe(false);
    expect(isValidDiaryDate("2026-13-01")).toBe(false);
    expect(isValidDiaryDate("2026-1-01")).toBe(false);
    expect(isValidDiaryDate("not-a-date")).toBe(false);
  });

  it("counts Unicode characters and extracts first non-empty line", () => {
    expect(countChars("  😀ab  ")).toBe(3);
    expect(firstLineSummary("\n  第一行  \n第二行")).toBe("第一行");
    expect(firstLineSummary("  \n \n")).toBe("");
  });

  it("builds Monday-start month grids and year date ranges", () => {
    const feb26 = buildMonthGrid(2026, 1);
    expect(feb26).toHaveLength(35);
    expect(feb26[0]).toBe("2026-01-26");
    expect(feb26[feb26.length - 1]).toBe("2026-03-01");
    expect(feb26).toContain("2026-02-01");
    expect(feb26).toContain("2026-02-28");

    const feb24 = buildMonthGrid(2024, 1);
    expect(feb24).toHaveLength(35);
    expect(feb24).toContain("2024-02-29");

    const y2026 = buildYearDates(2026);
    expect(y2026).toHaveLength(371);
    expect(y2026[0]).toBe("2025-12-29");
    expect(y2026[y2026.length - 1]).toBe("2027-01-03");
    expect(y2026.filter((d) => d.startsWith("2026-"))).toHaveLength(365);
    expect(buildYearDates(2024).filter((d) => d.startsWith("2024-"))).toHaveLength(366);
  });

  it("computes heat levels by character count thresholds", () => {
    expect(heatLevel(undefined)).toBe(0);
    expect(heatLevel("   ")).toBe(0);
    expect(heatLevel("a")).toBe(1);
    expect(heatLevel("a".repeat(200))).toBe(1);
    expect(heatLevel("a".repeat(201))).toBe(2);
    expect(heatLevel("a".repeat(800))).toBe(2);
    expect(heatLevel("a".repeat(801))).toBe(3);
    expect(heatLevel("a".repeat(2000))).toBe(3);
    expect(heatLevel("a".repeat(2001))).toBe(4);
  });

  it("groups and filters entries by date and month", () => {
    const list = [entry("2026-12-30", "b"), entry("2026-11-01", "c"), entry("2026-12-01", "a")];
    expect(groupDiariesByDate(list).get("2026-11-01")?.content).toBe("c");
    expect(diariesInMonth(list, 2026, 11).map((item) => item.date)).toEqual([
      "2026-12-01",
      "2026-12-30",
    ]);
  });
});

describe("diary export and import preview", () => {
  it("builds the kempt-diaries v1 export payload and parses it back", () => {
    const payload = buildDiaryExportPayload([entry("2026-12-30", "x")], "2026-12-30T00:00:00.000Z");
    expect(payload).toEqual({
      app: "Kempt",
      format: "kempt-diaries",
      version: 1,
      exportedAt: "2026-12-30T00:00:00.000Z",
      entries: [{ date: "2026-12-30", content: "x", createdAt: 1, updatedAt: 2 }],
    });
    const text = JSON.stringify(payload);
    expect(parseDiaryBackup(text)).toEqual(payload.entries);
    expect(parseDiaryBackup('{"format":"other","version":1,"entries":[]}')).toBeNull();
    expect(parseDiaryBackup('{"format":"kempt-diaries","version":2,"entries":[]}')).toBeNull();
    expect(() => parseDiaryBackup("not json")).toThrow();
  });

  it("previews added, merged and invalid entries matching merge semantics", () => {
    const local = [entry("2026-12-30", "已有 A\n共有 B")];
    const preview = previewDiaryImport(local, [
      { date: "2026-12-30", content: "共有 B\n新增 C" },
      { date: "2026-12-30", content: "新增 D" },
      { date: "2026-12-31", content: "全新一天\r\n第二行" },
      { date: "2026-01-01", content: "   " },
      { date: "2026-02-30", content: "假日期" },
      { date: "2026-01-02", content: 123 },
    ]);
    expect(preview.total).toBe(3);
    expect(preview.added).toBe(1);
    expect(preview.merged).toBe(2);
    expect(preview.invalid).toBe(3);
    expect(preview.items[2]).toEqual({ date: "2026-12-31", content: "全新一天\n第二行" });

    const afterImport: DiaryEntry[] = [
      entry("2026-12-30", "已有 A\n共有 B\n新增 C\n新增 D"),
      entry("2026-12-31", "全新一天\n第二行"),
    ];
    const second = previewDiaryImport(afterImport, preview.items);
    expect([second.added, second.merged]).toEqual([0, 0]);
  });
});

describe("diary keys", () => {
  it("uses project-compliant localStorage and react-query keys", () => {
    expect(diaryDraftKey("admin", "2026-12-30")).toBe("kempt.draft.diary.admin.2026-12-30");
    expect(diaryQueryKey("admin")).toEqual(["rpc", "diary.list", '{"userId":"admin"}']);
  });
});
