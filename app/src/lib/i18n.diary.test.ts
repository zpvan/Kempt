import { describe, expect, it } from "vitest";
import { translate, type TranslationKey } from "./i18n";

const diaryKeys = [
  "diary",
  "diarySubheading",
  "diaryLoading",
  "diaryMonthView",
  "diaryYearView",
  "diaryImport",
  "diaryExport",
  "diaryPrevMonth",
  "diaryNextMonth",
  "diaryBackToday",
  "diaryPrevYear",
  "diaryNextYear",
  "diaryBackThisYear",
  "diaryMonthDays",
  "diaryYearDays",
  "diaryDaysCount",
  "diaryWrite",
  "diaryEdit",
  "diarySave",
  "diaryDelete",
  "diaryDeleteConfirm",
  "diaryEmptyDay",
  "diarySaved",
  "diaryDeleted",
  "diaryTooLong",
  "diaryLastModified",
  "diaryNoContent",
  "diaryLess",
  "diaryMore",
  "diaryMonthEmpty",
  "diaryImportTitle",
  "diaryImportNote",
  "diaryImportPreview",
  "diaryImportIgnored",
  "diaryImportEmpty",
  "diaryInvalidFormat",
  "diaryConfirmImport",
  "diaryImported",
] as const satisfies readonly TranslationKey[];

describe("diary i18n messages", () => {
  it("has non-empty Chinese and English text for every diary key", () => {
    for (const key of diaryKeys) {
      expect(translate("zh", key).trim().length, key).toBeGreaterThan(0);
      expect(translate("en", key).trim().length, key).toBeGreaterThan(0);
    }
  });

  it("interpolates diary values", () => {
    expect(translate("zh", "diaryImported", { added: 2, merged: 3 })).toBe("导入完成：新增 2 篇，合并 3 篇");
    expect(translate("en", "diaryMonthDays", { count: 5 })).toBe("5 days recorded this month");
    expect(translate("zh", "diaryDaysCount", { count: 4 })).toBe("4 天");
  });
});
