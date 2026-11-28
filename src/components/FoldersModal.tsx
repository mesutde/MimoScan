import React, { useState } from "react";
import {
  Database,
  FolderCog,
  FolderOpen,
  FolderPlus,
  RefreshCw,
  Sparkles,
  Trash2,
  X,
} from "lucide-react";
import { api } from "../api";
import type { Lang, TDict } from "../i18n";
import type { IndexRoot } from "../types";
import { formatBytes, formatDate } from "./PreviewPane";

interface FoldersModalProps {
  open: boolean;
  onClose: () => void;
  roots: IndexRoot[];
  dbDir: string;
  dbPath: string;
  dbFileBytes: number;
  syncRunning: boolean;
  lang: Lang;
  t: TDict;
  onAddFolder: () => void;
  onToggleRoot: (id: number, enabled: boolean) => void;
  onRemoveRoot: (id: number) => void;
  onSyncRoot: (path: string) => void;
  onOpenDbDir: (dir: string) => void;
}

export const FoldersModal: React.FC<FoldersModalProps> = ({
  open,
  onClose,
  roots,
  dbDir,
  dbPath,
  dbFileBytes,
  syncRunning,
  lang,
  t,
  onAddFolder,
  onToggleRoot,
  onRemoveRoot,
  onSyncRoot,
  onOpenDbDir,
}) => {
  const [shortcutNotice, setShortcutNotice] = useState<string | null>(null);

  React.useEffect(() => {
    setShortcutNotice(null);
  }, [open]);

  if (!open) return null;

  const localeStr = lang === "tr" ? "tr-TR" : "en-US";

  const handleCreateShortcut = async () => {
    try {
      const lnkPath = await api.createDesktopShortcut();
      setShortcutNotice(t.shortcutCreatedMsg(lnkPath));
    } catch (err) {
      setShortcutNotice(String(err));
    }
  };

  return (
    <div className="modal-backdrop" onClick={onClose}>
      <div
        className="modal-card modal-card-wide"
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
          <div className="roots-toolbar">
            <p className="muted-text">{t.rootsIntro}</p>
            <button className="btn btn-primary" onClick={onAddFolder}>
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
      </div>
    </div>
  );
};
