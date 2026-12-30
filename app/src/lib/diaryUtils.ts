import { format, isValid, parseISO } from "date-fns";
import type { DiaryEntry } from "@contracts/types";

export interface DiaryImportItem {
  date: string;
  content: string;
}

export interface DiaryImportPreview {
  items: DiaryImportItem[];
  total: number;
  added: number;
  merged: number;
  invalid: number;
}

export const MAX_DIARY_CONTENT_CHARS = 20_000;

export const diaryQueryKey = (userId: string) =>
  ["rpc", "diary.list", JSON.stringify({ userId })] as const;

export function toIsoDate(date: Date): string {
  const y = date.getFullYear();
  const m = String(date.getMonth() + 1).padStart(2, "0");
  const d = String(date.getDate()).padStart(2, "0");
  return `${y}-${m}-${d}`;
}

export function isValidDiaryDate(value: string): boolean {
  if (!/^\d{4}-\d{2}-\d{2}$/.test(value)) return false;
  const parsed = parseISO(value);
  return isValid(parsed) && format(parsed, "yyyy-MM-dd") === value;
}

export function countChars(content: string): number {
  return Array.from(content.trim()).length;
}

export function firstLineSummary(content: string): string {
  for (const line of content.replace(/\r\n/g, "\n").split("\n")) {
    if (line.trim()) return line.trim();
  }
  return "";
}

function nonEmptyLineKeys(content: string): string[] {
  return content
    .replace(/\r\n/g, "\n")
    .split("\n")
    .map((line) => line.trim())
    .filter(Boolean);
}

export function buildMonthGrid(year: number, month0: number): string[] {
  const first = new Date(year, month0, 1);
  const last = new Date(year, month0 + 1, 0);
  const start = new Date(year, month0, 1 - ((first.getDay() + 6) % 7));
  const end = new Date(year, month0 + 1, 0 + (6 - ((last.getDay() + 6) % 7)));
  const days: string[] = [];
  for (
    let cursor = new Date(start);
    cursor <= end;
    cursor = new Date(cursor.getFullYear(), cursor.getMonth(), cursor.getDate() + 1)
  ) {
    days.push(toIsoDate(cursor));
  }
  return days;
}

export function buildYearDates(year: number): string[] {
  const jan1 = new Date(year, 0, 1);
  const dec31 = new Date(year, 11, 31);
  const start = new Date(year, 0, 1 - ((jan1.getDay() + 6) % 7));
  const end = new Date(year, 11, 31 + (6 - ((dec31.getDay() + 6) % 7)));
  const days: string[] = [];
  for (
    let cursor = new Date(start);
    cursor <= end;
    cursor = new Date(cursor.getFullYear(), cursor.getMonth(), cursor.getDate() + 1)
  ) {
    days.push(toIsoDate(cursor));
  }
  return days;
}

export function heatLevel(content?: string): 0 | 1 | 2 | 3 | 4 {
  const size = content ? countChars(content) : 0;
  if (size === 0) return 0;
  if (size <= 200) return 1;
  if (size <= 800) return 2;
  if (size <= 2000) return 3;
  return 4;
}

export function groupDiariesByDate(entries: DiaryEntry[]): Map<string, DiaryEntry> {
  return new Map(entries.map((entry) => [entry.date, entry]));
}

export function diariesInMonth(entries: DiaryEntry[], year: number, month0: number): DiaryEntry[] {
  const prefix = `${year}-${String(month0 + 1).padStart(2, "0")}-`;
  return entries
    .filter((entry) => entry.date.startsWith(prefix))
    .sort((a, b) => a.date.localeCompare(b.date));
}

export function buildDiaryExportPayload(entries: DiaryEntry[], exportedAt: string) {
  return {
    app: "Kempt",
    format: "kempt-diaries",
    version: 1,
    exportedAt,
    entries: entries.map(({ date, content, createdAt, updatedAt }) => ({
      date,
      content,
      createdAt,
      updatedAt,
    })),
  };
}

export function parseDiaryBackup(text: string): unknown[] | null {
  const value: unknown = JSON.parse(text);
  if (!value || typeof value !== "object") return null;
  const record = value as Record<string, unknown>;
  if (
    record.format !== "kempt-diaries"
    || record.version !== 1
    || !Array.isArray(record.entries)
  ) {
    return null;
  }
  return record.entries as unknown[];
}

export function previewDiaryImport(local: DiaryEntry[], imported: unknown[]): DiaryImportPreview {
  const knownLines = new Map<string, Set<string>>();
  for (const item of local) {
    knownLines.set(item.date, new Set(nonEmptyLineKeys(item.content)));
  }
  const items: DiaryImportItem[] = [];
  let added = 0;
  let merged = 0;
  let invalid = 0;

  for (const raw of imported) {
    if (!raw || typeof raw !== "object") {
      invalid += 1;
      continue;
    }
    const candidate = raw as Record<string, unknown>;
    if (typeof candidate.date !== "string" || typeof candidate.content !== "string") {
      invalid += 1;
      continue;
    }
    const content = candidate.content.replace(/\r\n/g, "\n").trim();
    const length = Array.from(content).length;
    if (!isValidDiaryDate(candidate.date) || length < 1 || length > MAX_DIARY_CONTENT_CHARS) {
      invalid += 1;
      continue;
    }

    const date = candidate.date;
    const existingKeys = knownLines.get(date);
    const targetKeys = existingKeys ?? new Set<string>();
    let appended = 0;
    for (const line of nonEmptyLineKeys(content)) {
      if (!targetKeys.has(line)) {
        targetKeys.add(line);
        appended += 1;
      }
    }
    if (!existingKeys) {
      added += 1;
      knownLines.set(date, targetKeys);
    } else if (appended > 0) {
      merged += 1;
    }
    items.push({ date, content });
  }

  return { items, total: items.length, added, merged, invalid };
}
