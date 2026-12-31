import { useState } from "react";
import ReactMarkdown from "react-markdown";
import remarkGfm from "remark-gfm";
import { ChevronLeft, ChevronRight, Edit3, NotebookPen, Trash2 } from "lucide-react";
import { format, parseISO } from "date-fns";
import { enUS, zhCN } from "date-fns/locale";
import type { DiaryEntry } from "@contracts/types";
import { usePreferences } from "@/providers/preferences";
import { clearDraft, diaryDraftKey, useDraftState } from "@/lib/drafts";
import { buildMonthGrid, countChars, firstLineSummary, groupDiariesByDate } from "@/lib/diaryUtils";

interface DiaryMonthViewProps {
  userId: string;
  entries: DiaryEntry[];
  year: number;
  month: number;
  selectedDate: string;
  saving: boolean;
  deleting: boolean;
  onSelectDate: (date: string) => void;
  onPrevMonth: () => void;
  onNextMonth: () => void;
  onToday: () => void;
  onSave: (date: string, content: string) => Promise<void>;
  onDelete: (date: string) => Promise<void>;
}

function DiaryEditor({
  userId,
  date,
  initialContent,
  saving,
  onSave,
  onDone,
  onCancel,
}: {
  userId: string;
  date: string;
  initialContent: string;
  saving: boolean;
  onSave: (content: string) => Promise<void>;
  onDone: () => void;
  onCancel: () => void;
}) {
  const { t } = usePreferences();
  const draftKey = diaryDraftKey(userId, date);
  const [draft, setDraft, restored] = useDraftState(draftKey, initialContent);
  const [error, setError] = useState("");
  const length = countChars(draft);
  const tooLong = length > 20_000;
  const empty = length === 0;

  const submit = async () => {
    if (empty || tooLong || saving) return;
    setError("");
    try {
      await onSave(draft);
      clearDraft(draftKey);
      onDone();
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : String(reason));
    }
  };

  return <div className="diary-editor">
    {restored && draft !== initialContent && <p className="draft-restored">{t("draftRestored")}</p>}
    <textarea
      className="diary-textarea"
      autoFocus
      rows={10}
      value={draft}
      onChange={(event) => setDraft(event.target.value)}
      placeholder={t("diaryWrite")}
      aria-label={t("diaryWrite")}
    />
    <div className="diary-meta-row">
      <span className={tooLong ? "diary-limit-warning" : ""}>{tooLong ? t("diaryTooLong") : `${length} / 20,000`}</span>
    </div>
    {error && <p className="form-error" role="alert">{error}</p>}
    <div className="diary-day-actions">
      <button type="button" className="button secondary compact" onClick={onCancel} disabled={saving}>{t("cancel")}</button>
      <button type="button" className="button primary compact diary-save-btn" disabled={empty || tooLong || saving} onClick={() => void submit()}>{t("diarySave")}</button>
    </div>
  </div>;
}

function DiaryDayPanel({
  userId,
  date,
  entry,
  saving,
  deleting,
  onSave,
  onDelete,
}: {
  userId: string;
  date: string;
  entry?: DiaryEntry;
  saving: boolean;
  deleting: boolean;
  onSave: (date: string, content: string) => Promise<void>;
  onDelete: (date: string) => Promise<void>;
}) {
  const { t, language } = usePreferences();
  const locale = language === "zh" ? zhCN : enUS;
  const [editing, setEditing] = useState(false);
  const [confirming, setConfirming] = useState(false);
  const [deleteError, setDeleteError] = useState("");
  const dateLabel = format(parseISO(date), language === "zh" ? "yyyy年M月d日 EEEE" : "EEEE, MMMM d, yyyy", { locale });

  const confirmDelete = async () => {
    setDeleteError("");
    try {
      await onDelete(date);
      clearDraft(diaryDraftKey(userId, date));
      setConfirming(false);
    } catch (reason) {
      setDeleteError(reason instanceof Error ? reason.message : String(reason));
    }
  };

  return <section className="diary-day-panel glass-panel">
    <header className="diary-day-panel-head">
      <div>
        <h3>{dateLabel}</h3>
        {entry && <span className="diary-day-updated">{t("diaryLastModified", { date: format(new Date(entry.updatedAt), language === "zh" ? "M月d日 HH:mm" : "MMM d, HH:mm", { locale }) })}</span>}
      </div>
    </header>

    {editing ? (
      <DiaryEditor
        userId={userId}
        date={date}
        initialContent={entry?.content ?? ""}
        saving={saving}
        onSave={(content) => onSave(date, content)}
        onDone={() => setEditing(false)}
        onCancel={() => setEditing(false)}
      />
    ) : entry ? (
      <>
        <div className="chat-markdown diary-markdown"><ReactMarkdown remarkPlugins={[remarkGfm]}>{entry.content}</ReactMarkdown></div>
        <div className="diary-day-actions">
          <button type="button" className="button secondary compact diary-edit-btn" onClick={() => setEditing(true)}><Edit3 size={14} />{t("diaryEdit")}</button>
          <button type="button" className="button danger compact diary-delete-btn" onClick={() => { setConfirming(true); setDeleteError(""); }}><Trash2 size={14} />{t("diaryDelete")}</button>
        </div>
      </>
    ) : (
      <div className="diary-empty-day">
        <NotebookPen size={28} />
        <p>{t("diaryEmptyDay")}</p>
        <button type="button" className="button primary diary-write-btn" onClick={() => setEditing(true)}><NotebookPen size={15} />{t("diaryWrite")}</button>
      </div>
    )}

    {confirming && !editing && <div className="diary-confirm" role="alert">
      <span>{t("diaryDeleteConfirm")}</span>
      {deleteError && <p className="form-error">{deleteError}</p>}
      <div className="diary-io-actions">
        <button type="button" className="button secondary compact" onClick={() => setConfirming(false)} disabled={deleting}>{t("cancel")}</button>
        <button type="button" className="button danger compact" disabled={deleting} onClick={() => void confirmDelete()}>{t("confirm")}</button>
      </div>
    </div>}
  </section>;
}

export default function DiaryMonthView({
  userId,
  entries,
  year,
  month,
  selectedDate,
  saving,
  deleting,
  onSelectDate,
  onPrevMonth,
  onNextMonth,
  onToday,
  onSave,
  onDelete,
}: DiaryMonthViewProps) {
  const { t, language } = usePreferences();
  const locale = language === "zh" ? zhCN : enUS;
  const byDate = groupDiariesByDate(entries);
  const cells = buildMonthGrid(year, month);
  const prefix = `${year}-${String(month + 1).padStart(2, "0")}-`;
  const monthCount = entries.filter((entry) => entry.date.startsWith(prefix)).length;
  const todayStr = format(new Date(), "yyyy-MM-dd");
  const title = language === "zh"
    ? `${year}年${month + 1}月`
    : format(new Date(year, month, 1), "MMMM yyyy", { locale });
  const weekLabels = language === "zh"
    ? ["一", "二", "三", "四", "五", "六", "日"]
    : Array.from({ length: 7 }, (_, index) => format(new Date(2024, 0, 1 + index), "EEE", { locale }));

  return <div className="diary-month-wrap">
    <div className="diary-subbar">
      <div className="diary-period-nav">
        <button type="button" className="icon-button small" aria-label={t("diaryPrevMonth")} title={t("diaryPrevMonth")} onClick={onPrevMonth}><ChevronLeft size={17} /></button>
        <h3 className="diary-period-title">{title}</h3>
        <button type="button" className="icon-button small" aria-label={t("diaryNextMonth")} title={t("diaryNextMonth")} onClick={onNextMonth}><ChevronRight size={17} /></button>
        <button type="button" className="button secondary compact" onClick={onToday}>{t("diaryBackToday")}</button>
      </div>
      <span className="diary-stat-pill">{t("diaryMonthDays", { count: monthCount })}</span>
    </div>

    <div className="diary-month-grid-layout">
      <section className="diary-calendar-card glass-panel">
        <div className="diary-weekdays">
          {weekLabels.map((label) => <span className="diary-weekday" key={label}>{label}</span>)}
        </div>
        <div className="diary-calendar" role="grid">
          {cells.map((cellDate) => {
            const inMonth = cellDate.startsWith(prefix);
            const entry = byDate.get(cellDate);
            const className = [
              "diary-day-cell",
              inMonth ? "" : "outside",
              entry ? "has-entry" : "",
              cellDate === todayStr ? "today" : "",
              cellDate === selectedDate ? "selected" : "",
            ].filter(Boolean).join(" ");
            return <button
              type="button"
              key={cellDate}
              data-date={cellDate}
              className={className}
              aria-label={cellDate}
              title={entry ? `${cellDate} · ${firstLineSummary(entry.content)}` : cellDate}
              aria-pressed={cellDate === selectedDate}
              onClick={() => onSelectDate(cellDate)}
            >
              <span className="diary-day-head"><b>{Number(cellDate.slice(8, 10))}</b>{entry && <i className="diary-day-dot" />}</span>
              {entry && <small>{firstLineSummary(entry.content)}</small>}
            </button>;
          })}
        </div>
      </section>

      <DiaryDayPanel
        key={selectedDate}
        userId={userId}
        date={selectedDate}
        entry={byDate.get(selectedDate)}
        saving={saving}
        deleting={deleting}
        onSave={onSave}
        onDelete={onDelete}
      />
    </div>
  </div>;
}
