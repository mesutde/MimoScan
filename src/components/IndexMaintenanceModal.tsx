import React, { useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import {
  AlertTriangle,
  CheckCircle2,
  Database,
  RefreshCw,
  RotateCcw,
  Save,
  Search,
  ShieldCheck,
  Square,
  Wrench,
  X,
} from "lucide-react";
import { api } from "../api";
import type { TDict } from "../i18n";
import type {
  BackupInfo,
  BackupResult,
  IndexRoot,
  IntegrityReport,
  OptimizeResult,
  RebuildResult,
  RestoreResult,
  ScanPreviewProgress,
  ScanPreviewReport,
} from "../types";
import { localizeBackendMessage } from "../utils/backendMessages";
import { ConfirmDialog } from "./ConfirmDialog";
import { formatBytes } from "./PreviewPane";
import { useModalA11y } from "../hooks/useModalA11y";

interface IndexMaintenanceModalProps {
  open: boolean;
  onClose: () => void;
  roots: IndexRoot[];
  syncRunning: boolean;
  dbDir: string;
  dbPath: string;
  dbFileBytes: number;
  lang: string;
  t: TDict;
  onAfterChange: () => Promise<void> | void;
  onOpenDbDir: (dir: string) => void;
}

type BusyKind =
  | "check"
  | "optimize"
  | "backup"
  | "validate"
  | "restore"
  | "rebuild"
  | null;

export const IndexMaintenanceModal: React.FC<IndexMaintenanceModalProps> = ({
  open,
  onClose,
  roots,
  syncRunning,
  dbDir,
  dbPath,
  dbFileBytes,
  lang,
  t,
  onAfterChange,
  onOpenDbDir,
}) => {
  const [busy, setBusy] = useState<BusyKind>(null);
  const [error, setError] = useState<string | null>(null);
  const [report, setReport] = useState<IntegrityReport | null>(null);
  const [optimizeResult, setOptimizeResult] = useState<OptimizeResult | null>(
    null
  );
  const [backupResult, setBackupResult] = useState<BackupResult | null>(null);
  const [restoreResult, setRestoreResult] = useState<RestoreResult | null>(
    null
  );
  const [rebuildResult, setRebuildResult] = useState<RebuildResult | null>(
    null
  );
  const [pendingRestore, setPendingRestore] = useState<{
    path: string;
    info: BackupInfo;
  } | null>(null);
  const [confirmRebuild, setConfirmRebuild] = useState(false);
  const [sizeNow, setSizeNow] = useState(dbFileBytes);

  const [previewTarget, setPreviewTarget] = useState<string>("all");
  const [previewRunning, setPreviewRunning] = useState(false);
  const [previewCancelling, setPreviewCancelling] = useState(false);
  const [previewProgress, setPreviewProgress] =
    useState<ScanPreviewProgress | null>(null);
  const [previewReport, setPreviewReport] =
    useState<ScanPreviewReport | null>(null);

  const wasOpenRef = useRef(false);
  const dialogRef = useModalA11y(open, onClose);

  useEffect(() => {
    if (open && !wasOpenRef.current) {
      setBusy(null);
      setError(null);
      setReport(null);
      setOptimizeResult(null);
      setBackupResult(null);
      setRestoreResult(null);
      setRebuildResult(null);
      setPendingRestore(null);
      setConfirmRebuild(false);
      setPreviewTarget("all");
      setPreviewRunning(false);
      setPreviewCancelling(false);
      setPreviewProgress(null);
      setPreviewReport(null);
      setSizeNow(dbFileBytes);
    }
    wasOpenRef.current = open;
  }, [open, dbFileBytes]);

  useEffect(() => {
    if (open) setSizeNow(dbFileBytes);
  }, [dbFileBytes, open]);

  useEffect(() => {
    if (!open) return;
    let unlisten: (() => void) | null = null;
    let disposed = false;
    listen<ScanPreviewProgress>("scan-preview-progress", (event) => {
      setPreviewProgress(event.payload);
    })
      .then((fn) => {
        if (disposed) fn();
        else unlisten = fn;
      })
      .catch(() => {});
    return () => {
      disposed = true;
      if (unlisten) unlisten();
    };
  }, [open]);

  if (!open) return null;

  const maintenanceBlocked = syncRunning || busy !== null;

  const handleCheck = async () => {
    setBusy("check");
    setError(null);
    setReport(null);
    try {
      const r = await api.checkIndexIntegrity();
      setReport(r);
      setSizeNow(r.dbBytes);
    } catch (err) {
      setError(String(err));
    } finally {
      setBusy(null);
    }
  };

  const handleOptimize = async () => {
    if (syncRunning) return;
    setBusy("optimize");
    setError(null);
    setOptimizeResult(null);
    try {
      const r = await api.optimizeIndex();
      setOptimizeResult(r);
      setSizeNow(r.afterBytes);
      await onAfterChange();
    } catch (err) {
      setError(String(err));
    } finally {
      setBusy(null);
    }
  };

  const handleBackup = async () => {
    const stamp = new Date().toISOString().slice(0, 16).replace(/[:T]/g, "-");
    const dest = await api.pickBackupPath(`mimoscan-backup-${stamp}.db`);
    if (!dest) return;
    setBusy("backup");
    setError(null);
    setBackupResult(null);
    try {
      const r = await api.backupIndexTo(dest);
      setBackupResult(r);
    } catch (err) {
      setError(String(err));
    } finally {
      setBusy(null);
    }
  };

  const handlePickRestore = async () => {
    if (syncRunning) return;
    const path = await api.pickBackupToRestore();
    if (!path) return;
    setBusy("validate");
    setError(null);
    setRestoreResult(null);
    try {
      const info = await api.validateIndexBackup(path);
      if (!info.valid) {
        setError(info.message);
        return;
      }
      setPendingRestore({ path, info });
    } catch (err) {
      setError(String(err));
    } finally {
      setBusy(null);
    }
  };

  const handleConfirmRestore = async () => {
    const pending = pendingRestore;
    setPendingRestore(null);
    if (!pending) return;
    setBusy("restore");
    setError(null);
    try {
      const r = await api.restoreIndexFrom(pending.path);
      setRestoreResult(r);
      setReport(null);
      setOptimizeResult(null);
      await onAfterChange();
    } catch (err) {
      setError(String(err));
    } finally {
      setBusy(null);
    }
  };

  const handleConfirmRebuild = async () => {
    setConfirmRebuild(false);
    setBusy("rebuild");
    setError(null);
    setRebuildResult(null);
    try {
      const r = await api.rebuildIndex();
      setRebuildResult(r);
      setReport(null);
      setOptimizeResult(null);
      await onAfterChange();
    } catch (err) {
      setError(String(err));
    } finally {
      setBusy(null);
    }
  };

  const handleStartPreview = async () => {
    if (syncRunning || previewRunning) return;
    setPreviewRunning(true);
    setPreviewCancelling(false);
    setPreviewReport(null);
    setPreviewProgress(null);
    setError(null);
    try {
      const r = await api.previewIndexScan(
        previewTarget === "all" ? null : previewTarget
      );
      setPreviewReport(r);
    } catch (err) {
      setError(String(err));
    } finally {
      setPreviewRunning(false);
      setPreviewCancelling(false);
    }
  };

  const handleCancelPreview = async () => {
    if (!previewRunning || previewCancelling) return;
    setPreviewCancelling(true);
    try {
      await api.cancelScanPreview();
    } catch (err) {
      console.error(err);
      setPreviewCancelling(false);
    }
  };

  const enabledRoots = roots.filter((r) => r.enabled);

  return (
    <div className="modal-backdrop" onClick={onClose}>
      <div
        ref={dialogRef}
        className="modal-card modal-card-wide"
        role="dialog"
        aria-modal="true"
        aria-label={t.maintenanceTitle}
        onClick={(e) => e.stopPropagation()}
      >
        <div className="modal-header">
          <div className="modal-title">
            <Wrench size={16} /> {t.maintenanceTitle}
          </div>
          <button className="btn btn-icon" onClick={onClose} title={t.close}>
            <X size={16} />
          </button>
        </div>

        <div className="modal-body settings-form">
          <p className="muted-text">{t.maintenanceIntro}</p>
          {syncRunning && (
            <div className="confirm-warning">{t.maintenanceBusySyncHint}</div>
          )}

          <div className="maint-db-card">
            <div className="maint-db-row">
              <Database size={15} className="accent-icon" />
              <div className="maint-db-info">
                <div className="maint-db-label">{t.maintenanceDbFileLabel}</div>
                <code title={dbPath}>{dbPath}</code>
              </div>
            </div>
            <div className="maint-db-meta">
              <span>
                {t.maintenanceSize} {formatBytes(sizeNow)}
              </span>
              {dbDir && (
                <button
                  type="button"
                  className="btn btn-sm"
                  onClick={() => onOpenDbDir(dbDir)}
                >
                  {t.openFolderBtn}
                </button>
              )}
            </div>
          </div>

          <div className="maint-actions-grid">
            <button
              type="button"
              className="btn"
              onClick={handleCheck}
              disabled={busy !== null}
            >
              {busy === "check" ? (
                <RefreshCw size={14} className="spin" />
              ) : (
                <ShieldCheck size={14} />
              )}{" "}
              {busy === "check" ? t.checkingIntegrity : t.checkIntegrityBtn}
            </button>
            <button
              type="button"
              className="btn"
              onClick={handleOptimize}
              disabled={maintenanceBlocked}
            >
              {busy === "optimize" ? (
                <RefreshCw size={14} className="spin" />
              ) : (
                <Wrench size={14} />
              )}{" "}
              {busy === "optimize" ? t.optimizingIndex : t.optimizeIndexBtn}
            </button>
            <button
              type="button"
              className="btn btn-primary"
              onClick={handleBackup}
              disabled={busy !== null}
            >
              {busy === "backup" ? (
                <RefreshCw size={14} className="spin" />
              ) : (
                <Save size={14} />
              )}{" "}
              {busy === "backup" ? t.backingUpIndex : t.backupIndexBtn}
            </button>
            <button
              type="button"
              className="btn"
              onClick={handlePickRestore}
              disabled={maintenanceBlocked}
            >
              {busy === "restore" || busy === "validate" ? (
                <RefreshCw size={14} className="spin" />
              ) : (
                <RotateCcw size={14} />
              )}{" "}
              {busy === "restore"
                ? t.restoringIndex
                : busy === "validate"
                ? t.validatingBackup
                : t.restoreBtn}
            </button>
            <button
              type="button"
              className="btn btn-danger"
              onClick={() => setConfirmRebuild(true)}
              disabled={maintenanceBlocked}
            >
              {busy === "rebuild" ? (
                <RefreshCw size={14} className="spin" />
              ) : (
                <RefreshCw size={14} />
              )}{" "}
              {busy === "rebuild" ? t.rebuildingIndex : t.rebuildBtn}
            </button>
          </div>

          {error && <div className="error-banner">{error}</div>}

          {report && (
            <div
              className={`maint-result-card ${
                report.ok ? "maint-ok" : "maint-fail"
              }`}
            >
              <div className="maint-result-title">
                {report.ok ? (
                  <CheckCircle2 size={16} />
                ) : (
                  <AlertTriangle size={16} />
                )}{" "}
                {report.ok ? t.integrityOk : t.integrityFailed}
              </div>
              <div className="maint-result-meta">
                {t.integrityCounts(
                  report.indexedFiles,
                  report.ftsFiles,
                  report.rawFiles
                )}
              </div>
              {report.messages.length > 0 && (
                <ul className="maint-message-list">
                  {report.messages.map((m, idx) => (
                    <li key={idx}>{m}</li>
                  ))}
                </ul>
              )}
            </div>
          )}

          {optimizeResult && (
            <div className="maint-result-card maint-ok">
              <div className="maint-result-title">
                <CheckCircle2 size={16} /> {t.optimizeDoneTitle}
              </div>
              <div className="maint-result-meta">
                {t.optimizeDone(
                  formatBytes(optimizeResult.beforeBytes),
                  formatBytes(optimizeResult.afterBytes),
                  formatBytes(optimizeResult.freedBytes)
                )}{" "}
                ({optimizeResult.durationMs} ms)
              </div>
            </div>
          )}

          {backupResult && (
            <div className="maint-result-card maint-ok">
              <div className="maint-result-title">
                <CheckCircle2 size={16} /> {t.backupDoneTitle}
              </div>
              <div className="maint-result-meta">
                {t.backupDone(
                  backupResult.path,
                  formatBytes(backupResult.bytes)
                )}
              </div>
            </div>
          )}

          {restoreResult && (
            <div className="maint-result-card maint-ok">
              <div className="maint-result-title">
                <CheckCircle2 size={16} /> {t.restoreDoneTitle}
              </div>
              <div className="maint-result-meta">
                {t.restoreDone(
                  restoreResult.restoredFiles,
                  restoreResult.restoredRoots,
                  restoreResult.durationMs,
                  restoreResult.safetyBackupPath
                )}
              </div>
            </div>
          )}

          {rebuildResult && (
            <div className="maint-result-card maint-ok">
              <div className="maint-result-title">
                <CheckCircle2 size={16} /> {t.rebuildDoneTitle}
              </div>
              <div className="maint-result-meta">
                {t.rebuildDone(
                  rebuildResult.clearedFiles,
                  rebuildResult.durationMs,
                  rebuildResult.syncStarted,
                  rebuildResult.safetyBackupPath
                )}
              </div>
            </div>
          )}

          <p className="muted-text maint-restore-hint">{t.restoreHint}</p>

          <div className="maint-preview-section">
            <div className="maint-preview-title">
              <Search size={15} className="accent-icon" /> {t.previewTitle}
            </div>
            <p className="muted-text">{t.previewIntro}</p>

            <div className="maint-preview-controls">
              <label className="maint-preview-target-label">
                {t.previewTargetLabel}
                <select
                  value={previewTarget}
                  onChange={(e) => setPreviewTarget(e.target.value)}
                  disabled={previewRunning}
                >
                  <option value="all">{t.previewAllRoots}</option>
                  {enabledRoots.map((r) => (
                    <option key={r.id} value={r.path}>
                      {r.path}
                    </option>
                  ))}
                </select>
              </label>
              <div className="maint-preview-buttons">
                {previewRunning ? (
                  <button
                    type="button"
                    className="btn btn-danger btn-sm"
                    onClick={handleCancelPreview}
                    disabled={previewCancelling}
                  >
                    <Square size={12} />{" "}
                    {previewCancelling ? t.cancelling : t.previewCancelBtn}
                  </button>
                ) : (
                  <button
                    type="button"
                    className="btn btn-primary btn-sm"
                    onClick={handleStartPreview}
                    disabled={syncRunning || busy !== null}
                  >
                    <Search size={13} /> {t.previewStartBtn}
                  </button>
                )}
              </div>
            </div>

            {previewRunning && (
              <div className="maint-preview-progress">
                <div className="progress-track">
                  <div
                    className="progress-fill running"
                    style={{ width: "35%" }}
                  />
                </div>
                <div className="progress-current">
                  {previewProgress
                    ? localizeBackendMessage(previewProgress.message, lang)
                    : t.previewRunningBtn}
                </div>
              </div>
            )}

            {previewReport && (
              <div className="maint-preview-report">
                {previewReport.cancelled && (
                  <div className="confirm-warning">{t.previewCancelled}</div>
                )}
                <div className="preview-summary-grid">
                  <div className="preview-stat preview-new">
                    <span>{t.previewSummaryNew}</span>
                    <strong>{previewReport.newCount.toLocaleString()}</strong>
                  </div>
                  <div className="preview-stat preview-mod">
                    <span>{t.previewSummaryModified}</span>
                    <strong>
                      {previewReport.modifiedCount.toLocaleString()}
                    </strong>
                  </div>
                  <div className="preview-stat">
                    <span>{t.previewSummaryUnchanged}</span>
                    <strong>
                      {previewReport.unchangedCount.toLocaleString()}
                    </strong>
                  </div>
                  <div className="preview-stat preview-del">
                    <span>{t.previewSummaryDeleted}</span>
                    <strong>{previewReport.deletedCount.toLocaleString()}</strong>
                  </div>
                  <div className="preview-stat preview-skip">
                    <span>{t.previewSummarySkipped}</span>
                    <strong>{previewReport.skippedCount.toLocaleString()}</strong>
                  </div>
                  <div className="preview-stat">
                    <span>{t.previewSummaryBytes}</span>
                    <strong>{formatBytes(previewReport.newBytes)}</strong>
                  </div>
                </div>

                {previewReport.skipReasons.length > 0 && (
                  <details className="preview-details" open>
                    <summary>{t.previewSkipReasonsTitle}</summary>
                    <ul className="preview-reason-list">
                      {previewReport.skipReasons
                        .slice(0, 12)
                        .map((r, idx) => (
                          <li key={idx}>
                            <span>
                              {localizeBackendMessage(r.reason, lang)}
                            </span>
                            <strong>{r.count.toLocaleString()}</strong>
                          </li>
                        ))}
                    </ul>
                  </details>
                )}

                <details className="preview-details">
                  <summary>{t.previewSamplesTitle}</summary>
                  {previewReport.sampleNew.length === 0 &&
                  previewReport.sampleModified.length === 0 &&
                  previewReport.sampleDeleted.length === 0 ? (
                    <div className="muted-text">{t.previewNoCandidates}</div>
                  ) : (
                    <div className="preview-sample-groups">
                      {previewReport.sampleNew.length > 0 && (
                        <div>
                          <div className="preview-sample-title">
                            {t.previewNewSamples}
                          </div>
                          <ul className="preview-path-list">
                            {previewReport.sampleNew.map((p, i) => (
                              <li key={i} title={p}>
                                {p}
                              </li>
                            ))}
                          </ul>
                        </div>
                      )}
                      {previewReport.sampleModified.length > 0 && (
                        <div>
                          <div className="preview-sample-title">
                            {t.previewModifiedSamples}
                          </div>
                          <ul className="preview-path-list">
                            {previewReport.sampleModified.map((p, i) => (
                              <li key={i} title={p}>
                                {p}
                              </li>
                            ))}
                          </ul>
                        </div>
                      )}
                      {previewReport.sampleDeleted.length > 0 && (
                        <div>
                          <div className="preview-sample-title">
                            {t.previewDeletedSamples}
                          </div>
                          <ul className="preview-path-list">
                            {previewReport.sampleDeleted.map((p, i) => (
                              <li key={i} title={p}>
                                {p}
                              </li>
                            ))}
                          </ul>
                        </div>
                      )}
                    </div>
                  )}
                </details>
              </div>
            )}
          </div>
        </div>

        <ConfirmDialog
          open={pendingRestore !== null}
          icon={<RotateCcw size={20} />}
          title={t.restoreConfirmTitle}
          message={
            pendingRestore
              ? t.restoreConfirmMsg(
                  pendingRestore.path,
                  pendingRestore.info.indexedFiles,
                  pendingRestore.info.rootCount
                )
              : ""
          }
          cancelLabel={t.cancel}
          confirmLabel={t.restoreBtn}
          onCancel={() => setPendingRestore(null)}
          onConfirm={handleConfirmRestore}
        />

        <ConfirmDialog
          open={confirmRebuild}
          icon={<RefreshCw size={20} />}
          title={t.rebuildConfirmTitle}
          message={t.rebuildConfirmMsg}
          cancelLabel={t.cancel}
          confirmLabel={t.rebuildBtn}
          onCancel={() => setConfirmRebuild(false)}
          onConfirm={handleConfirmRebuild}
        />
      </div>
    </div>
  );
};
