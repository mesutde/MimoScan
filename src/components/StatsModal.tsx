import React, { useEffect, useState } from "react";
import {
  AlertTriangle,
  BarChart3,
  CheckCircle2,
  FileWarning,
  RefreshCw,
  Search,
  X,
} from "lucide-react";
import { api } from "../api";
import { useModalA11y } from "../hooks/useModalA11y";
import type { Lang, TDict } from "../i18n";
import type { IndexStatsReport } from "../types";
import { localizeBackendMessage } from "../utils/backendMessages";
import { formatBytes } from "./PreviewPane";

interface StatsModalProps {
  open: boolean;
  onClose: () => void;
  onSyncNow: () => void;
  syncRunning: boolean;
  lang: Lang;
  t: TDict;
}

export const StatsModal: React.FC<StatsModalProps> = ({
  open,
  onClose,
  onSyncNow,
  syncRunning,
  lang,
  t,
}) => {
  const [report, setReport] = useState<IndexStatsReport | null>(null);
  const [statusFilter, setStatusFilter] = useState<string>("all");
  const [searchFilter, setSearchFilter] = useState<string>("");
  const [loading, setLoading] = useState(false);

  const localeStr = lang === "tr" ? "tr-TR" : "en-US";

  const loadReport = React.useCallback(async () => {
    if (!open) return;
    setLoading(true);
    try {
      const data = await api.getIndexStatsReport(statusFilter, searchFilter, 600);
      setReport(data);
    } catch (err) {
      console.error(err);
    } finally {
      setLoading(false);
    }
  }, [open, statusFilter, searchFilter]);

  useEffect(() => {
    const timer = setTimeout(() => {
      loadReport();
    }, 120);
    return () => clearTimeout(timer);
  }, [loadReport]);

  const dialogRef = useModalA11y(open, onClose);
  if (!open) return null;

  return (
    <div className="modal-backdrop" onClick={onClose}>
      <div
        ref={dialogRef}
        className="modal-card modal-card-wide"
        role="dialog"
        aria-modal="true"
        aria-label={t.statsTitle}
        onClick={(e) => e.stopPropagation()}
      >
        <div className="modal-header">
          <div className="stats-title">
            <BarChart3 size={17} className="accent-icon" />
            <span>{t.statsTitle}</span>
          </div>
          <div className="stats-header-actions">
            <button
              className="btn btn-sm"
              disabled={syncRunning}
              onClick={onSyncNow}
            >
              <RefreshCw size={13} className={syncRunning ? "spin" : ""} />{" "}
              {t.resyncBtn}
            </button>
            <button className="btn btn-icon" onClick={onClose} title={t.close}>
              <X size={16} />
            </button>
          </div>
        </div>

        <div className="modal-body stats-body">
          {report && (
            <>
              <div className="stats-kpi-grid">
                <div
                  className={`kpi-card ${statusFilter === "all" ? "active" : ""}`}
                  onClick={() => setStatusFilter("all")}
                >
                  <div className="kpi-label">{t.totalScanned}</div>
                  <div className="kpi-value">
                    {report.totalAudited.toLocaleString(localeStr)}
                  </div>
                  <div className="kpi-sub">
                    {formatBytes(report.totalIndexedBytes)}
                  </div>
                </div>

                <div
                  className={`kpi-card kpi-ok ${statusFilter === "indexed" ? "active" : ""}`}
                  onClick={() => setStatusFilter("indexed")}
                >
                  <div className="kpi-label">
                    <CheckCircle2 size={13} /> {t.indexedWord}
                  </div>
                  <div className="kpi-value">
                    {report.indexedCount.toLocaleString(localeStr)}
                  </div>
                  <div className="kpi-sub">{t.readyToSearch}</div>
                </div>

                <div
                  className={`kpi-card kpi-warn ${statusFilter === "skipped" ? "active" : ""}`}
                  onClick={() => setStatusFilter("skipped")}
                >
                  <div className="kpi-label">
                    <FileWarning size={13} /> {t.skippedWord}
                  </div>
                  <div className="kpi-value">
                    {report.skippedCount.toLocaleString(localeStr)}
                  </div>
                  <div className="kpi-sub">{t.skippedSub}</div>
                </div>

                <div
                  className={`kpi-card kpi-err ${statusFilter === "error" ? "active" : ""}`}
                  onClick={() => setStatusFilter("error")}
                >
                  <div className="kpi-label">
                    <AlertTriangle size={13} /> {t.errorWord}
                  </div>
                  <div className="kpi-value">
                    {report.errorCount.toLocaleString(localeStr)}
                  </div>
                  <div className="kpi-sub">{t.errorSub}</div>
                </div>
              </div>

              {report.categoryCounts.length > 0 && (
                <div className="stats-section">
                  <div className="stats-section-title">{t.catDistTitle}</div>
                  <div className="chip-wrap">
                    {report.categoryCounts.map((c) => (
                      <span key={c.category} className="stat-chip">
                        <strong>{c.category}</strong>:{" "}
                        {c.count.toLocaleString(localeStr)} (
                        {formatBytes(c.totalBytes)})
                      </span>
                    ))}
                  </div>
                </div>
              )}

              {report.reasonCounts.length > 0 && (
                <div className="stats-section">
                  <div className="stats-section-title">{t.reasonDistTitle}</div>
                  <div className="chip-wrap">
                    {report.reasonCounts.slice(0, 14).map((rc) => (
                      <button
                        key={`${rc.status}-${rc.reason}`}
                        className={`reason-chip reason-${rc.status}`}
                        onClick={() => {
                          setStatusFilter(rc.status);
                          setSearchFilter(rc.reason);
                        }}
                      >
                        <span>{localizeBackendMessage(rc.reason, lang)}</span>
                        <strong>{rc.count.toLocaleString(localeStr)}</strong>
                      </button>
                    ))}
                  </div>
                </div>
              )}

              <div className="stats-filter-row">
                <div className="local-search-box">
                  <Search size={14} />
                  <input
                    type="text"
                    value={searchFilter}
                    onChange={(e) => setSearchFilter(e.target.value)}
                    placeholder={t.auditSearchPlaceholder}
                  />
                  {searchFilter && (
                    <button
                      className="icon-clear"
                      onClick={() => setSearchFilter("")}
                    >
                      <X size={13} />
                    </button>
                  )}
                </div>
                <select
                  value={statusFilter}
                  onChange={(e) => setStatusFilter(e.target.value)}
                >
                  <option value="all">{t.statusAll}</option>
                  <option value="indexed">{t.statusIndexed}</option>
                  <option value="skipped">{t.statusSkipped}</option>
                  <option value="error">{t.statusError}</option>
                </select>
                <button className="btn btn-sm" onClick={loadReport}>
                  {t.refresh}
                </button>
              </div>

              <div className="audit-table-wrap">
                {loading && report.entries.length === 0 ? (
                  <div className="empty-state">{t.loading}</div>
                ) : report.entries.length === 0 ? (
                  <div className="empty-state">{t.noMatchingAudit}</div>
                ) : (
                  <table className="audit-table">
                    <thead>
                      <tr>
                        <th>{t.colFile}</th>
                        <th>{t.colExt}</th>
                        <th>{t.colSize}</th>
                        <th>{t.colStatus}</th>
                        <th>{t.colReason}</th>
                      </tr>
                    </thead>
                    <tbody>
                      {report.entries.map((entry) => (
                        <tr key={entry.path}>
                          <td className="audit-path-cell" title={entry.path}>
                            <div className="audit-name">{entry.name}</div>
                            <div className="audit-path">{entry.path}</div>
                          </td>
                          <td>
                            <code>.{entry.ext || "-"}</code>
                          </td>
                          <td className="nowrap-cell">
                            {formatBytes(entry.size)}
                          </td>
                          <td>
                            <span
                              className={`status-pill status-${entry.status}`}
                            >
                              {entry.status === "indexed"
                                ? t.badgeIndexed
                                : entry.status === "skipped"
                                  ? t.badgeSkipped
                                  : t.badgeError}
                            </span>
                          </td>
                          <td className="audit-reason-cell">
                    {localizeBackendMessage(entry.reason, lang)}
                  </td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                )}
              </div>
            </>
          )}
        </div>
      </div>
    </div>
  );
};
