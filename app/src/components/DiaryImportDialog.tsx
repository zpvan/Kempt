import { useEffect, useState } from "react";
import { CheckCircle2, FileJson, Upload, X } from "lucide-react";
import type { DiaryEntry } from "@contracts/types";
import { usePreferences } from "@/providers/preferences";
import { useFiles } from "@/services/fileProvider";
import { parseDiaryBackup, previewDiaryImport, type DiaryImportItem, type DiaryImportPreview } from "@/lib/diaryUtils";

interface DiaryImportDialogProps {
  diaries: DiaryEntry[];
  onClose: () => void;
  onImport: (items: DiaryImportItem[]) => Promise<void>;
}

export default function DiaryImportDialog({ diaries, onClose, onImport }: DiaryImportDialogProps) {
  const { t } = usePreferences();
  const files = useFiles();
  const [fileName, setFileName] = useState("");
  const [preview, setPreview] = useState<DiaryImportPreview | null>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    const handler = (event: KeyboardEvent) => {
      if (event.key === "Escape" && !busy) onClose();
    };
    window.addEventListener("keydown", handler);
    return () => window.removeEventListener("keydown", handler);
  }, [onClose, busy]);

  const readFile = async () => {
    if (busy) return;
    setError("");
    setPreview(null);
    setFileName("");
    try {
      const file = await files.readJson();
      if (!file) return;
      let rawEntries: unknown[] | null;
      try {
        rawEntries = parseDiaryBackup(file.contents);
      } catch {
        setError(t("invalidJson"));
        return;
      }
      if (!rawEntries) {
        setError(t("diaryInvalidFormat"));
        return;
      }
      setFileName(file.fileName);
      setPreview(previewDiaryImport(diaries, rawEntries));
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : t("readFileFailed"));
    }
  };

  const confirmImport = async () => {
    if (!preview || preview.total === 0 || busy) return;
    setBusy(true);
    setError("");
    try {
      await onImport(preview.items);
      onClose();
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : t("importFailed"));
      setBusy(false);
    }
  };

  return <div className="modal-backdrop" onMouseDown={(event) => event.target === event.currentTarget && !busy && onClose()}>
    <section className="dialog diary-import-dialog" role="dialog" aria-modal="true" aria-labelledby="diary-import-title">
      <header className="dialog-head">
        <div className="ai-heading"><Upload size={22} /><div><span className="overline">DIARY</span><h2 id="diary-import-title">{t("diaryImportTitle")}</h2></div></div>
        <button type="button" className="icon-button" onClick={onClose} disabled={busy} aria-label={t("close")}><X size={20} /></button>
      </header>
      <div className="diary-import-body">
        <button type="button" className="json-dropzone" onClick={() => void readFile()} disabled={busy}>
          <FileJson size={25} />
          <b>{fileName || t("chooseJson")}</b>
          <span>{t("jsonFileHint")}</span>
        </button>
        <p className="diary-import-note">{t("diaryImportNote")}</p>
        {preview && <div className="diary-import-preview" role="status">
          <CheckCircle2 size={18} />
          <div>
            <b>{t("diaryImportPreview", { total: preview.total, added: preview.added, merged: preview.merged })}</b>
            {preview.invalid > 0 && <span>{t("diaryImportIgnored", { count: preview.invalid })}</span>}
            {preview.total === 0 && <span>{t("diaryImportEmpty")}</span>}
          </div>
        </div>}
        {error && <div className="form-error" role="alert"><b>{t("importFailed")}</b> · {error}</div>}
      </div>
      <footer className="dialog-footer">
        <span />
        <div className="footer-actions">
          <button type="button" className="button secondary" onClick={onClose} disabled={busy}>{t("cancel")}</button>
          <button type="button" className="button primary diary-import-confirm" disabled={!preview || preview.total === 0 || busy} onClick={() => void confirmImport()}>{t("diaryConfirmImport")}</button>
        </div>
      </footer>
    </section>
  </div>;
}
