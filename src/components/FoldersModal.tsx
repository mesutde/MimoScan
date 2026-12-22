import React, { useState } from "react";
import {
  Check,
  Database,
  FolderCog,
  FolderOpen,
  FolderPlus,
  HardDrive,
  RefreshCw,
  Sparkles,
  Square,
  Trash2,
  Wrench,
  X,
} from "lucide-react";
import { api } from "../api";
import type { Lang, TDict } from "../i18n";
import type { DriveInfo, IndexRoot } from "../types";
import { findOverlappingRoots, isParentPath } from "../utils/paths";
import { ConfirmDialog } from "./ConfirmDialog";
import { formatBytes, formatDate } from "./PreviewPane";
import { useModalA11y } from "../hooks/useModalA11y";

interface FoldersModalProps {
  open: boolean;
  onClose: () => void;
  roots: IndexRoot[];
  dbDir: string;
  dbPath: string;
  dbFileBytes: number;
  syncRunning: boolean;
  progressMessage: string;
  cancelling: boolean;
  lang: Lang;
  t: TDict;
  onAddFolder: () => void;
  onAddRootPath: (path: string) => Promise<void> | void;
  onAddAllDrives: () => Promise<void> | void;
  onCancelIndexing: () => void;
  onToggleRoot: (id: number, enabled: boolean) => void;
  onRemoveRoot: (id: number) => void;
  onSyncRoot: (path: string) => void;
  onOpenDbDir: (dir: string) => void;
  onOpenMaintenance: () => void;
}

type PendingConfirm =
  | { kind: "all"; letters: string }
  | { kind: "drive"; drive: DriveInfo };

export const FoldersModal: React.FC<FoldersModalProps> = ({
  open,
  onClose,
  roots,
  dbDir,
  dbPath,
  dbFileBytes,
  syncRunning,
  progressMessage,
  cancelling,
  lang,
  t,
  onAddFolder,
  onAddRootPath,
  onAddAllDrives,
  onCancelIndexing,
  onToggleRoot,
  onRemoveRoot,
  onSyncRoot,
  onOpenDbDir,
  onOpenMaintenance,
}) => {
  const [shortcutNotice, setShortcutNotice] = useState<string | null>(null);
  const [drives, setDrives] = useState<DriveInfo[]>([]);
  const [drivesLoading, setDrivesLoading] = useState(false);
  const [busyDrive, setBusyDrive] = useState<string | null>(null);
  const [pendingConfirm, setPendingConfirm] = useState<PendingConfirm | null>(
    null
  );
  const dialogRef = useModalA11y(open, onClose);

  React.useEffect(() => {
    setShortcutNotice(null);
    setBusyDrive(null);
    setPendingConfirm(null);
  }, [open]);

  React.useEffect(() => {
    if (!open) return;
    let cancelled = false;
    setDrivesLoading(true);
    api
      .listSystemDrives()
      .then((list) => {
        if (!cancelled) setDrives(list);
      })
      .catch((err) => {
        console.error(err);
        if (!cancelled) setDrives([]);
      })
      .finally(() => {
        if (!cancelled) setDrivesLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [open]);

  if (!open) return null;

  const localeStr = lang === "tr" ? "tr-TR" : "en-US";

  const driveTypeLabel = (type: string) => {
    const map = t.driveTypes as unknown as Record<string, string>;
    return map[type] ?? t.driveTypes.other;
  };

  const handleCreateShortcut = async () => {
    try {
      const lnkPath = await api.createDesktopShortcut();
      setShortcutNotice(t.shortcutCreatedMsg(lnkPath));
    } catch (err) {
      setShortcutNotice(String(err));
    }
  };

  const handleAddDrive = async (path: string) => {
    if (busyDrive !== null || syncRunning) return;
    setBusyDrive(path);
    try {
      await onAddRootPath(path);
    } finally {
      setBusyDrive(null);
    }
  };

  const handleAddAllDrives = async () => {
    if (busyDrive !== null || syncRunning) return;
    setBusyDrive("__all__");
    try {
      await onAddAllDrives();
    } finally {
      setBusyDrive(null);
    }
  };

  const confirmPendingAction = async () => {
    const action = pendingConfirm;
    if (!action) return;
    setPendingConfirm(null);
    if (action.kind === "all") {
      await handleAddAllDrives();
    } else {
      await handleAddDrive(action.drive.path);
    }
  };

  const pendingOverlaps = pendingConfirm
    ? pendingConfirm.kind === "all"
      ? roots
          .filter((r) => drives.some((d) => isParentPath(d.path, r.path)))
          .map((r) => r.path)
      : findOverlappingRoots(pendingConfirm.drive.path, roots).children
    : [];

  return (
    <div className="modal-backdrop" onClick={onClose}>
      <div
        ref={dialogRef}
        className="modal-card modal-card-wide"
        role="dialog"
        aria-modal="true"
        aria-label={t.foldersModalTitle}
        onClick={(e) => e.stopPropagation()}
      >
        <div className="modal-header">
          <div className="modal-title">
            <FolderCog size={16} /> {t.foldersModalTitle} ({roots.length})
          </div>
          <button className="btn btn-icon" onClick={onClose} title={t.close}>
            <X size={16} />
          </button>
        </div>

        <div className="db-location-banner">
          <div className="db-loc-left">
            <Database size={15} className="accent-icon" />
            <div>
              <strong>{t.dbBannerTitle}</strong>{" "}
              <code title={dbPath}>{dbDir || dbPath}</code>
              {dbFileBytes > 0 && (
                <span className="db-size-pill">
                  {" "}
                  • {t.dbSizeLabel}: {formatBytes(dbFileBytes)}
                </span>
              )}
            </div>
          </div>
          <div className="db-loc-actions">
            <button
              type="button"
              className="btn btn-sm"
              onClick={onOpenMaintenance}
            >
              <Wrench size={13} /> {t.maintenanceBtn}
            </button>
            <button
              type="button"
              className="btn btn-sm"
              onClick={handleCreateShortcut}
            >
              <Sparkles size={13} /> {t.desktopShortcutBtn}
            </button>
            {dbDir && (
              <button
                type="button"
                className="btn btn-sm"
                onClick={() => onOpenDbDir(dbDir)}
              >
                <FolderOpen size={13} /> {t.openFolderBtn}
              </button>
            )}
          </div>
        </div>
        {shortcutNotice && (
          <div className="shortcut-notice">{shortcutNotice}</div>
        )}

        <div className="modal-body">
          {syncRunning && (
            <div className="indexing-banner">
              <div className="indexing-banner-info">
                <RefreshCw size={15} className="spin" />
                <div>
                  <strong>{t.indexingInProgress}</strong>
                  {progressMessage && (
                    <div
                      className="indexing-banner-msg"
                      title={progressMessage}
                    >
                      {progressMessage}
                    </div>
                  )}
                </div>
              </div>
              <button
                type="button"
                className="btn btn-sm btn-danger"
                onClick={onCancelIndexing}
                disabled={cancelling}
              >
                <Square size={12} />{" "}
                {cancelling ? t.cancelling : t.cancelIndexing}
              </button>
            </div>
          )}

          <div className="pc-index-section">
            <div className="pc-index-head">
              <div>
                <div className="pc-index-title">
                  <HardDrive size={15} className="accent-icon" />{" "}
                  {t.drivesSectionTitle}
                </div>
                <p className="muted-text">{t.drivesHint}</p>
              </div>
              <button
                type="button"
                className="btn btn-primary"
                disabled={
                  drivesLoading ||
                  busyDrive !== null ||
                  drives.length === 0 ||
                  syncRunning
                }
                onClick={() =>
                  setPendingConfirm({
                    kind: "all",
                    letters: drives.map((d) => d.letter).join(", "),
                  })
                }
              >
                <HardDrive size={15} />{" "}
                {busyDrive === "__all__" ? t.adding : t.indexWholePcBtn}
              </button>
            </div>

            {drivesLoading ? (
              <div className="drives-status muted-text">{t.drivesLoading}</div>
            ) : drives.length === 0 ? (
              <div className="drives-status muted-text">{t.noDrivesFound}</div>
            ) : (
              <div className="drives-grid">
                {drives.map((d) => {
                  const alreadyAdded = roots.some(
                    (r) => r.path.toLowerCase() === d.path.toLowerCase()
                  );
                  const busy = busyDrive === d.path;
                  return (
                    <button
                      key={d.path}
                      type="button"
                      className={`drive-chip ${alreadyAdded ? "added" : ""}`}
                      disabled={busyDrive !== null || syncRunning}
                      onClick={() => {
                        if (alreadyAdded) {
                          void handleAddDrive(d.path);
                        } else {
                          setPendingConfirm({ kind: "drive", drive: d });
                        }
                      }}
                      title={d.path}
                    >
                      <span className="drive-letter">{d.letter}</span>
                      <span className="drive-meta">
                        <span className="drive-name">
                          {d.label || driveTypeLabel(d.driveType)}
                        </span>
                        <span className="drive-sub">
                          {driveTypeLabel(d.driveType)}
                          {d.totalBytes > 0
                            ? ` • ${t.freeSpaceLabel}: ${formatBytes(d.freeBytes)}`
                            : ""}
                        </span>
                      </span>
                      <span className="drive-action">
                        {busy ? (
                          <RefreshCw size={13} className="spin" />
                        ) : alreadyAdded ? (
                          <>
                            <Check size={13} /> {t.driveAdded}
                          </>
                        ) : (
                          <FolderPlus size={14} />
                        )}
                      </span>
                    </button>
                  );
                })}
              </div>
            )}
          </div>

          <div className="roots-toolbar">
            <p className="muted-text">{t.rootsIntro}</p>
            <button
              className="btn btn-primary"
              onClick={onAddFolder}
              disabled={syncRunning}
            >
              <FolderPlus size={15} /> {t.addFolder}
            </button>
          </div>

          {roots.length === 0 ? (
            <div className="empty-roots">{t.noRootsMsg}</div>
          ) : (
            <div className="roots-list">
              {roots.map((r) => (
                <div key={r.id} className="root-row">
                  <label className="root-check">
                    <input
                      type="checkbox"
                      checked={r.enabled}
                      onChange={(e) => onToggleRoot(r.id, e.target.checked)}
                    />
                  </label>
                  <div className="root-info">
                    <div className="root-path" title={r.path}>
                      {r.path}
                    </div>
                    <div className="root-sub">
                      <span>
                        {r.fileCount.toLocaleString(localeStr)} {t.filesWord}
                      </span>
                      <span>{formatBytes(r.totalBytes)}</span>
                      <span>
                        {t.lastSync}:{" "}
                        {r.lastSync
                          ? formatDate(r.lastSync, lang)
                          : t.pending}
                      </span>
                    </div>
                  </div>
                  <div className="root-actions">
                    <button
                      className="btn btn-sm"
                      disabled={syncRunning || !r.enabled}
                      onClick={() => onSyncRoot(r.path)}
                    >
                      <RefreshCw size={13} /> {t.sync}
                    </button>
                    <button
                      className="btn btn-sm btn-danger"
                      disabled={syncRunning}
                      onClick={() => onRemoveRoot(r.id)}
                    >
                      <Trash2 size={13} />
                    </button>
                  </div>
                </div>
              ))}
            </div>
          )}
        </div>

        {pendingConfirm && (
          <ConfirmDialog
            open
            overlayClassName="confirm-overlay"
            icon={<HardDrive size={20} />}
            title={
              pendingConfirm.kind === "all"
                ? t.confirmWholePcTitle
                : t.confirmDriveTitle(pendingConfirm.drive.letter)
            }
            message={
              pendingConfirm.kind === "all"
                ? t.confirmWholePcBody(pendingConfirm.letters)
                : t.confirmDriveBody(pendingConfirm.drive.path)
            }
            warning={
              pendingOverlaps.length > 0
                ? t.overlapNestedNote(pendingOverlaps.join(", "))
                : null
            }
            cancelLabel={t.cancel}
            confirmLabel={t.confirmStartBtn}
            busy={busyDrive !== null}
            onCancel={() => {
              if (busyDrive === null) setPendingConfirm(null);
            }}
            onConfirm={confirmPendingAction}
          />
        )}
      </div>
    </div>
  );
};
