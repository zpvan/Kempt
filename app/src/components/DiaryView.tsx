import { useEffect, useState } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { ArrowDownToLine, ArrowUpFromLine, CheckCircle2 } from "lucide-react";
import type { DiaryEntry, DiaryImportSummary } from "@contracts/types";
import { usePreferences } from "@/providers/preferences";
import { useFiles } from "@/services/fileProvider";
import { useRpcMutation, useRpcQuery } from "@/services/rpc";
import { buildDiaryExportPayload, diaryQueryKey, type DiaryImportItem } from "@/lib/diaryUtils";
import DiaryMonthView from "@/components/DiaryMonthView";
import DiaryYearView from "@/components/DiaryYearView";
import DiaryImportDialog from "@/components/DiaryImportDialog";

function formatToday(now: Date): string {
  return `${now.getFullYear()}-${String(now.getMonth() + 1).padStart(2, "0")}-${String(now.getDate()).padStart(2, "0")}`;
}

export default function DiaryView({ userId }: { userId: string }) {
  const { t } = usePreferences();
  const files = useFiles();
  const queryClient = useQueryClient();
  const [initial] = useState(() => {
    const now = new Date();
    return { today: formatToday(now), year: now.getFullYear(), month: now.getMonth() };
  });
  const [mode, setMode] = useState<"month" | "year">("month");
  const [cursorYear, setCursorYear] = useState(initial.year);
  const [cursorMonth, setCursorMonth] = useState(initial.month);
  const [selectedDate, setSelectedDate] = useState(initial.today);
  const [importOpen, setImportOpen] = useState(false);
  const [toast, setToast] = useState("");
  const [exportError, setExportError] = useState("");

  const listQuery = useRpcQuery<DiaryEntry[]>("diary.list", { userId });
  const entries = listQuery.data ?? [];

  const upsertMutation = useRpcMutation<{ userId: string; entry: { date: string; content: string } }, DiaryEntry[]>("diary.upsert");
  const deleteMutation = useRpcMutation<{ userId: string; date: string }, DiaryEntry[]>("diary.delete");
  const importMutation = useRpcMutation<{ userId: string; entries: DiaryImportItem[] }, DiaryImportSummary>("diary.import");

  useEffect(() => {
    if (!toast) return;
    const timer = window.setTimeout(() => setToast(""), 3200);
    return () => window.clearTimeout(timer);
  }, [toast]);

  const handleSave = async (date: string, content: string) => {
    const next = await upsertMutation.mutateAsync({ userId, entry: { date, content } });
    queryClient.setQueryData(diaryQueryKey(userId), next);
    setToast(t("diarySaved"));
  };

  const handleDelete = async (date: string) => {
    const next = await deleteMutation.mutateAsync({ userId, date });
    queryClient.setQueryData(diaryQueryKey(userId), next);
    setToast(t("diaryDeleted"));
  };

  const handleImport = async (items: DiaryImportItem[]) => {
    const summary = await importMutation.mutateAsync({ userId, entries: items });
    queryClient.setQueryData(diaryQueryKey(userId), summary.diaries);
    setToast(t("diaryImported", { added: summary.added, merged: summary.merged }));
  };

  const moveMonth = (delta: number) => {
    const next = new Date(cursorYear, cursorMonth + delta, 1);
    const year = next.getFullYear();
    const month = next.getMonth();
    const maxDay = new Date(year, month + 1, 0).getDate();
    const day = Math.min(Number(selectedDate.slice(8, 10)) || 1, maxDay);
    setCursorYear(year);
    setCursorMonth(month);
    setSelectedDate(`${year}-${String(month + 1).padStart(2, "0")}-${String(day).padStart(2, "0")}`);
  };

  const handleSelectDate = (date: string) => {
    setSelectedDate(date);
    const year = Number(date.slice(0, 4));
    const month = Number(date.slice(5, 7)) - 1;
    if (year !== cursorYear || month !== cursorMonth) {
      setCursorYear(year);
      setCursorMonth(month);
    }
  };

  const goToday = () => {
    setCursorYear(initial.year);
    setCursorMonth(initial.month);
    setSelectedDate(initial.today);
    setMode("month");
  };

  const openDate = (date: string) => {
    setCursorYear(Number(date.slice(0, 4)));
    setCursorMonth(Number(date.slice(5, 7)) - 1);
    setSelectedDate(date);
    setMode("month");
  };

  const openMonth = (year: number, month: number) => {
    setCursorYear(year);
    setCursorMonth(month);
    const prefix = `${year}-${String(month + 1).padStart(2, "0")}-`;
    if (!selectedDate.startsWith(prefix)) setSelectedDate(`${prefix}01`);
    setMode("month");
  };

  const exportDiaries = async () => {
    setExportError("");
    try {
      const payload = buildDiaryExportPayload(entries, new Date().toISOString());
      await files.saveJson(`kempt-diaries-${initial.today}.json`, JSON.stringify(payload, null, 2));
    } catch (reason) {
      setExportError(reason instanceof Error ? reason.message : t("readFileFailed"));
    }
  };

  if (listQuery.isLoading) {
    return <div className="diary-layout"><div className="diary-state glass-panel">{t("diaryLoading")}</div></div>;
  }
  if (listQuery.error) {
    return <div className="diary-layout">
      <div className="diary-state glass-panel" role="alert">
        <p>{listQuery.error.message}</p>
        <button type="button" className="button primary" onClick={() => void listQuery.refetch()}>{t("retry")}</button>
      </div>
    </div>;
  }

  return <div className="diary-layout">
    <div className="diary-toolbar glass-panel">
      <div className="segment-control diary-mode-tabs" role="tablist">
        <button type="button" role="tab" aria-selected={mode === "month"} className={`diary-mode-month ${mode === "month" ? "active" : ""}`} onClick={() => setMode("month")}>{t("diaryMonthView")}</button>
        <button type="button" role="tab" aria-selected={mode === "year"} className={`diary-mode-year ${mode === "year" ? "active" : ""}`} onClick={() => setMode("year")}>{t("diaryYearView")}</button>
      </div>
      <div className="diary-io-actions">
        <button type="button" className="button secondary compact diary-import-btn" onClick={() => setImportOpen(true)}><ArrowUpFromLine size={15} />{t("diaryImport")}</button>
        <button type="button" className="button secondary compact diary-export-btn" disabled={!listQuery.isSuccess} onClick={() => void exportDiaries()}><ArrowDownToLine size={15} />{t("diaryExport")}</button>
      </div>
    </div>

    {exportError && <div className="form-error" role="alert">{exportError}</div>}

    {mode === "month" ? (
      <DiaryMonthView
        userId={userId}
        entries={entries}
        year={cursorYear}
        month={cursorMonth}
        selectedDate={selectedDate}
        saving={upsertMutation.isPending}
        deleting={deleteMutation.isPending}
        onSelectDate={handleSelectDate}
        onPrevMonth={() => moveMonth(-1)}
        onNextMonth={() => moveMonth(1)}
        onToday={goToday}
        onSave={handleSave}
        onDelete={handleDelete}
      />
    ) : (
      <DiaryYearView
        year={cursorYear}
        entries={entries}
        onPrevYear={() => setCursorYear((year) => year - 1)}
        onNextYear={() => setCursorYear((year) => year + 1)}
        onThisYear={() => { setCursorYear(initial.year); setMode("year"); }}
        onOpenDate={openDate}
        onOpenMonth={openMonth}
      />
    )}

    {importOpen && <DiaryImportDialog diaries={entries} onClose={() => setImportOpen(false)} onImport={handleImport} />}
    {toast && <div className="toast" role="status"><CheckCircle2 size={18} /><span>{toast}</span></div>}
  </div>;
}
