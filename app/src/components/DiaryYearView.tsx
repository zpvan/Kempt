import { useMemo } from "react";
import { ChevronLeft, ChevronRight } from "lucide-react";
import { format, parseISO } from "date-fns";
import { enUS, zhCN } from "date-fns/locale";
import type { DiaryEntry } from "@contracts/types";
import { usePreferences } from "@/providers/preferences";
import { buildYearDates, diariesInMonth, firstLineSummary, groupDiariesByDate, heatLevel } from "@/lib/diaryUtils";

interface DiaryYearViewProps {
  year: number;
  entries: DiaryEntry[];
  onPrevYear: () => void;
  onNextYear: () => void;
  onThisYear: () => void;
  onOpenDate: (date: string) => void;
  onOpenMonth: (year: number, month: number) => void;
}

export default function DiaryYearView({
  year,
  entries,
  onPrevYear,
  onNextYear,
  onThisYear,
  onOpenDate,
  onOpenMonth,
}: DiaryYearViewProps) {
  const { t, language } = usePreferences();
  const locale = language === "zh" ? zhCN : enUS;
  const days = useMemo(() => buildYearDates(year), [year]);
  const byDate = useMemo(() => groupDiariesByDate(entries), [entries]);
  const months = Array.from({ length: 12 }, (_, index) => diariesInMonth(entries, year, index));
  const yearPrefix = `${year}-`;
  const yearCount = entries.filter((entry) => entry.date.startsWith(yearPrefix)).length;

  return <div className="diary-year-view">
    <div className="diary-subbar">
      <div className="diary-period-nav">
        <button type="button" className="icon-button small" aria-label={t("diaryPrevYear")} title={t("diaryPrevYear")} onClick={onPrevYear}><ChevronLeft size={17} /></button>
        <h3 className="diary-period-title">{language === "zh" ? `${year}年` : String(year)}</h3>
        <button type="button" className="icon-button small" aria-label={t("diaryNextYear")} title={t("diaryNextYear")} onClick={onNextYear}><ChevronRight size={17} /></button>
        <button type="button" className="button secondary compact" onClick={onThisYear}>{t("diaryBackThisYear")}</button>
      </div>
      <span className="diary-stat-pill">{t("diaryYearDays", { count: yearCount })}</span>
    </div>

    <section className="diary-heat-shell glass-panel">
      <div className="diary-heat-grid">
        {days.map((day) => {
          if (!day.startsWith(yearPrefix)) {
            return <span key={day} className="diary-heat-cell placeholder" aria-hidden="true" />;
          }
          const entry = byDate.get(day);
          const summary = entry ? firstLineSummary(entry.content) : "";
          const shortSummary = Array.from(summary).slice(0, 80).join("");
          return <button
            key={day}
            type="button"
            data-date={day}
            className={`diary-heat-cell level-${heatLevel(entry?.content)}`}
            title={`${day} · ${shortSummary || t("diaryNoContent")}`}
            aria-label={`${day}${shortSummary ? `: ${shortSummary}` : ""}`}
            onClick={() => onOpenDate(day)}
          />;
        })}
      </div>
      <div className="diary-heat-legend">
        <span>{t("diaryLess")}</span>
        <i className="diary-heat-cell level-0" />
        <i className="diary-heat-cell level-1" />
        <i className="diary-heat-cell level-2" />
        <i className="diary-heat-cell level-3" />
        <i className="diary-heat-cell level-4" />
        <span>{t("diaryMore")}</span>
      </div>
    </section>

    <div className="diary-month-cards">
      {months.map((monthEntries, index) => {
        const monthName = format(new Date(year, index, 1), language === "zh" ? "M月" : "MMM", { locale });
        return <section className="diary-month-card glass-panel" key={index} data-month={index + 1}>
          <button type="button" className="diary-month-card-head" onClick={() => onOpenMonth(year, index)}>
            <span className="diary-month-card-title">{monthName}</span>
            <span className="diary-month-card-count">{t("diaryDaysCount", { count: monthEntries.length })}<ChevronRight size={13} /></span>
          </button>
          {monthEntries.length ? (
            <div className="diary-month-list">
              {monthEntries.map((item) => (
                <button type="button" className="diary-month-item" key={item.date} onClick={() => onOpenDate(item.date)}>
                  <time>{format(parseISO(item.date), language === "zh" ? "M月d日" : "MMM d", { locale })}</time>
                  <span>{firstLineSummary(item.content)}</span>
                </button>
              ))}
            </div>
          ) : (
            <div className="diary-month-empty">{t("diaryMonthEmpty")}</div>
          )}
        </section>;
      })}
    </div>
  </div>;
}
