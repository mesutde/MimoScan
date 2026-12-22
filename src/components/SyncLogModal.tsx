import React, { useMemo, useState } from "react";
import { Activity, Square, Trash2, X } from "lucide-react";
import type { Lang, TDict } from "../i18n";
import type { IndexLogEntry, IndexProgressEvent } from "../types";
import { localizeBackendMessage } from "../utils/backendMessages";
import { useModalA11y } from "../hooks/useModalA11y";

interface SyncLogModalProps {
  open: boolean;
  onClose: () => void;
  progress: IndexProgressEvent;
  logs: IndexLogEntry[];
  lang: Lang;
  t: TDict;
  onClearLogs: () => void;
  onCancelSync: () => void;
  cancelling?: boolean;
}

export const SyncLogModal: React.FC<SyncLogModalProps> = ({
  open,
  onClose,
  progress,
  logs,
  lang,
  t,
  onClearLogs,
  onCancelSync,
  cancelling = false,
}) => {
  const [levelFilter, setLevelFilter] = useState("all");

  const filtered = useMemo(() => {
    const items =
      levelFilter === "all"
        ? logs
        : logs.filter((l) => l.level === levelFilter);
    return [...items].reverse();
  }, [logs, levelFilter]);

  const dialogRef = useModalA11y(open, onClose);
  if (!open) return null;

  const pct =
    progress.totalEstimated > 0
      ? Math.min(
          100,
          Math.round((progress.processedCount / progress.totalEstimated) * 100)
        )
      : 0;

  return (
    <div className="modal-backdrop" onClick={onClose}>
      <div
        ref={dialogRef}
        className="modal-card modal-card-wide"
        role="dialog"
        aria-modal="true"
        aria-label={t.logModalTitle}
        onClick={(e) => e.stopPropagation()}
      >
        <div className="modal-header">
          <div className="stats-title">
            <Activity size={17} className="accent-icon" />
            <span>{t.logModalTitle}</span>
          </div>
          <div className="stats-header-actions">
            {progress.running && (
              <button
                className="btn btn-sm btn-danger"
                onClick={onCancelSync}
                disabled={cancelling}
              >
                <Square size={12} /> {cancelling ? t.cancelling : t.stopBtn}
              </button>
            )}
            <button className="btn btn-sm" onClick={onClearLogs}>
              <Trash2 size={13} /> {t.clear}
            </button>
            <button className="btn btn-icon" onClick={onClose} title={t.close}>
              <X size={16} />
            </button>
          </div>
        </div>

        <div className="modal-body stats-body">
          <div className="progress-panel">
            <div className="progress-top">
              <div>
                <span className="phase-badge">{progress.phase}</span>{" "}
                <strong>
                  {localizeBackendMessage(progress.message, lang)}
                </strong>
              </div>
              {progress.totalEstimated > 0 && (
                <span className="progress-pct">
                  {progress.processedCount} / {progress.totalEstimated} ({pct}%)
                </span>
              )}
            </div>
            <div className="progress-track">
              <div
                className={`progress-fill ${progress.running ? "running" : ""}`}
                style={{
                  width: `${progress.running ? Math.max(4, pct) : 100}%`,
                }}
              />
            </div>
            {progress.currentFile && (
              <div className="progress-current" title={progress.currentFile}>
                {t.currentFilePrefix}: {progress.currentFile}
              </div>
            )}
            <div className="progress-counters">
              <span>
                {t.scannedStat}: {progress.scannedCount}
              </span>
              <span>
                {t.indexedStat}: {progress.indexedCount}
              </span>
              <span>
                {t.skippedStat}: {progress.skippedCount}
              </span>
              <span>
                {t.removedStat}: {progress.removedCount}
              </span>
            </div>
          </div>

          <div className="stats-filter-row">
            <div className="category-pills">
              {[
                { id: "all", label: `${t.logAll} (${logs.length})` },
                {
                  id: "error",
                  label: `${t.logErrors} (${logs.filter((l) => l.level === "error").length})`,
                },
                {
                  id: "warn",
                  label: `${t.logWarn} (${logs.filter((l) => l.level === "warn").length})`,
                },
                {
                  id: "info",
                  label: `${t.logInfo} (${logs.filter((l) => l.level === "info").length})`,
                },
              ].map((f) => (
                <button
                  key={f.id}
                  className={`pill ${levelFilter === f.id ? "active" : ""}`}
                  onClick={() => setLevelFilter(f.id)}
                >
                  {f.label}
                </button>
              ))}
            </div>
          </div>

          <div className="audit-table-wrap">
            {filtered.length === 0 ? (
              <div className="empty-state">{t.noLogsMsg}</div>
            ) : (
              <table className="audit-table">
                <thead>
                  <tr>
                    <th>{t.colTime}</th>
                    <th>{t.colLevel}</th>
                    <th>{t.colPhase}</th>
                    <th>{t.colDetail}</th>
                  </tr>
                </thead>
                <tbody>
                  {filtered.map((entry, idx) => (
                    <tr key={`${entry.timestamp}-${idx}`}>
                      <td className="nowrap-cell">
                        {new Date(entry.timestamp).toLocaleTimeString(
                          lang === "tr" ? "tr-TR" : "en-US"
                        )}
                      </td>
                      <td>
                        <span
                          className={`status-pill status-${
                            entry.level === "error"
                              ? "error"
                              : entry.level === "warn"
                                ? "skipped"
                                : "indexed"
                          }`}
                        >
                          {entry.level.toUpperCase()}
                        </span>
                      </td>
                      <td className="nowrap-cell">
                        <code>{entry.phase}</code>
                      </td>
                      <td className="audit-path-cell">
                        <div className="audit-name">
                {localizeBackendMessage(entry.message, lang)}
              </div>
                        {entry.file && (
                          <div className="audit-path" title={entry.file}>
                            {entry.file}
                          </div>
                        )}
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            )}
          </div>
        </div>
      </div>
    </div>
  );
};
