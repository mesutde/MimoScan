import React, { useState } from "react";
import { openUrl } from "@tauri-apps/plugin-opener";
import {
  Archive,
  CheckCircle2,
  Clock,
  Copy,
  Database,
  ExternalLink,
  FolderOpen,
  FolderPlus,
  Globe,
  Monitor,
  RefreshCw,
  Settings,
  Sparkles,
  Trash2,
  X,
} from "lucide-react";
import { api } from "../api";
import type { Lang, TDict } from "../i18n";
import type { AppSettings, IndexRoot, OcrEngineInfo } from "../types";
import { formatBytes, formatDate } from "./PreviewPane";

interface FoldersModalProps {
  open: boolean;
  onClose: () => void;
  roots: IndexRoot[];
  settings: AppSettings;
  dbDir: string;
  dbPath: string;
  dbFileBytes: number;
  httpApiRunning: boolean;
  httpApiUrl: string;
  httpLanUrl: string;
  availableOcrEngines: OcrEngineInfo[];
  syncRunning: boolean;
  lang: Lang;
  t: TDict;
  onAddFolder: () => void;
  onToggleRoot: (id: number, enabled: boolean) => void;
  onRemoveRoot: (id: number) => void;
  onSyncRoot: (path: string) => void;
  onSaveSettings: (settings: AppSettings) => void;
  onOpenDbDir: (dir: string) => void;
}

export const FoldersModal: React.FC<FoldersModalProps> = ({
  open,
  onClose,
  roots,
  settings,
  dbDir,
  dbPath,
  dbFileBytes,
  httpApiRunning,
  httpApiUrl,
  httpLanUrl,
  availableOcrEngines,
  syncRunning,
  lang,
  t,
  onAddFolder,
  onToggleRoot,
  onRemoveRoot,
  onSyncRoot,
  onSaveSettings,
  onOpenDbDir,
}) => {
  const [tab, setTab] = useState<"roots" | "settings">("roots");
  const [draftSettings, setDraftSettings] = useState<AppSettings>(settings);
  const [excludedDirsText, setExcludedDirsText] = useState(
    settings.excludedDirs.join(", ")
  );
  const [excludedExtsText, setExcludedExtsText] = useState(
    settings.excludedExts.join(", ")
  );
  const [shortcutNotice, setShortcutNotice] = useState<string | null>(null);
  const [copiedKey, setCopiedKey] = useState<string | null>(null);

  React.useEffect(() => {
    setDraftSettings(settings);
    setExcludedDirsText(settings.excludedDirs.join(", "));
    setExcludedExtsText(settings.excludedExts.join(", "));
    setShortcutNotice(null);
  }, [settings, open]);

  if (!open) return null;

  const localeStr = lang === "tr" ? "tr-TR" : "en-US";

  const handleSave = (e: React.FormEvent) => {
    e.preventDefault();
    const dirs = excludedDirsText
      .split(",")
      .map((s) => s.trim())
      .filter(Boolean);
    const exts = excludedExtsText
      .split(",")
      .map((s) => s.trim().replace(/^\./, ""))
      .filter(Boolean);
    onSaveSettings({
      ...draftSettings,
      excludedDirs: dirs,
      excludedExts: exts,
    });
    onClose();
  };

  const handleCreateShortcut = async () => {
    try {
      const lnkPath = await api.createDesktopShortcut();
      setShortcutNotice(t.shortcutCreatedMsg(lnkPath));
    } catch (err) {
      setShortcutNotice(String(err));
    }
  };

  const copyText = async (key: string, val: string) => {
    try {
      await navigator.clipboard.writeText(val);
      setCopiedKey(key);
      setTimeout(() => setCopiedKey(null), 1500);
    } catch {
      // ignore
    }
  };

  const activeLocalUrl =
    httpApiUrl || `http://127.0.0.1:${draftSettings.httpApiPort}`;

  return (
    <div className="modal-backdrop" onClick={onClose}>
      <div
        className="modal-card modal-card-wide"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="modal-header">
          <div className="modal-tabs">
            <button
              className={`tab-btn ${tab === "roots" ? "active" : ""}`}
              onClick={() => setTab("roots")}
            >
              {t.tabRoots} ({roots.length})
            </button>
            <button
              className={`tab-btn ${tab === "settings" ? "active" : ""}`}
              onClick={() => setTab("settings")}
            >
              <Settings size={14} /> {t.tabSettings}
            </button>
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

        {tab === "roots" ? (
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
        ) : (
          <form className="modal-body settings-form" onSubmit={handleSave}>
            <div className="form-check">
              <label>
                <input
                  type="checkbox"
                  checked={draftSettings.ocrEnabled}
                  onChange={(e) =>
                    setDraftSettings({
                      ...draftSettings,
                      ocrEnabled: e.target.checked,
                    })
                  }
                />
                {t.ocrSettingLabel}
              </label>
            </div>

            <div className="ocr-engine-section">
              <div className="ocr-section-title">{t.ocrSectionTitle}</div>
              <div className="ocr-engine-grid">
                {availableOcrEngines.map((eng) => {
                  const selected = draftSettings.ocrEngine === eng.id;
                  return (
                    <label
                      key={eng.id}
                      className={`ocr-engine-card ${selected ? "selected" : ""}`}
                    >
                      <div className="ocr-card-top">
                        <input
                          type="radio"
                          name="ocrEngine"
                          value={eng.id}
                          checked={selected}
                          onChange={() =>
                            setDraftSettings({
                              ...draftSettings,
                              ocrEngine: eng.id,
                            })
                          }
                        />
                        <strong>{eng.name}</strong>
                        <span
                          className={`status-pill ${
                            eng.available ? "status-indexed" : "status-skipped"
                          }`}
                        >
                          {eng.available ? (
                            <>
                              <CheckCircle2 size={11} /> {t.ocrReady}
                            </>
                          ) : (
                            t.ocrMissing
                          )}
                        </span>
                      </div>
                      <p className="ocr-desc">{eng.description}</p>
                      {eng.languages.length > 0 && (
                        <div className="ocr-langs">
                          {t.langsLabel}:{" "}
                          <code>{eng.languages.join(", ")}</code>
                        </div>
                      )}
                    </label>
                  );
                })}
              </div>
            </div>

            <div className="form-check">
              <label>
                <input
                  type="checkbox"
                  checked={draftSettings.indexArchives}
                  onChange={(e) =>
                    setDraftSettings({
                      ...draftSettings,
                      indexArchives: e.target.checked,
                    })
                  }
                />
                <Archive size={14} className="accent-icon" />{" "}
                {t.archiveSettingLabel}
              </label>
            </div>

            <div className="form-check">
              <label>
                <input
                  type="checkbox"
                  checked={draftSettings.comprehensiveSearch}
                  onChange={(e) =>
                    setDraftSettings({
                      ...draftSettings,
                      comprehensiveSearch: e.target.checked,
                    })
                  }
                />
                <Sparkles size={14} className="accent-icon" />{" "}
                {t.comprehensiveSettingLabel}
              </label>
            </div>

            <div className="settings-group-card">
              <div className="settings-group-title">
                <Clock size={14} /> {t.scheduleSectionTitle}
              </div>
              <div className="inline-controls-row">
                <select
                  className="filter-select"
                  value={draftSettings.scheduleMode}
                  onChange={(e) =>
                    setDraftSettings({
                      ...draftSettings,
                      scheduleMode: e.target.value,
                    })
                  }
                >
                  <option value="off">{t.scheduleOff}</option>
                  <option value="interval_hours">{t.scheduleInterval}</option>
                  <option value="daily_time">{t.scheduleDaily}</option>
                </select>
                {draftSettings.scheduleMode === "interval_hours" && (
                  <label className="inline-label">
                    {t.scheduleHoursLabel}
                    <input
                      type="number"
                      min={1}
                      max={168}
                      value={draftSettings.scheduleIntervalHours}
                      onChange={(e) =>
                        setDraftSettings({
                          ...draftSettings,
                          scheduleIntervalHours: Math.max(
                            1,
                            Number(e.target.value) || 4
                          ),
                        })
                      }
                    />
                  </label>
                )}
                {draftSettings.scheduleMode === "daily_time" && (
                  <label className="inline-label">
                    {t.scheduleTimeLabel}
                    <input
                      type="time"
                      value={draftSettings.scheduleDailyTime}
                      onChange={(e) =>
                        setDraftSettings({
                          ...draftSettings,
                          scheduleDailyTime: e.target.value || "12:00",
                        })
                      }
                    />
                  </label>
                )}
              </div>
            </div>

            <div className="settings-group-card">
              <div className="settings-group-title">
                <Globe size={14} /> {t.httpSectionTitle}
              </div>
              <div className="form-check">
                <label>
                  <input
                    type="checkbox"
                    checked={draftSettings.httpApiEnabled}
                    onChange={(e) =>
                      setDraftSettings({
                        ...draftSettings,
                        httpApiEnabled: e.target.checked,
                      })
                    }
                  />
                  {t.httpSettingLabel}
                </label>
              </div>
              <div className="form-check">
                <label>
                  <input
                    type="checkbox"
                    checked={draftSettings.httpBindAll}
                    onChange={(e) =>
                      setDraftSettings({
                        ...draftSettings,
                        httpBindAll: e.target.checked,
                      })
                    }
                  />
                  {t.httpBindAllLabel}
                </label>
              </div>
              <div className="inline-controls-row">
                <label className="inline-label">
                  {t.httpPortLabel}
                  <input
                    type="number"
                    min={1024}
                    max={65535}
                    value={draftSettings.httpApiPort}
                    onChange={(e) =>
                      setDraftSettings({
                        ...draftSettings,
                        httpApiPort: Math.min(
                          65535,
                          Math.max(1024, Number(e.target.value) || 19780)
                        ),
                      })
                    }
                  />
                </label>
                <label className="inline-label">
                  {t.httpTokenLabel}
                  <input
                    type="text"
                    placeholder="örn: 2026"
                    value={draftSettings.httpAccessToken}
                    onChange={(e) =>
                      setDraftSettings({
                        ...draftSettings,
                        httpAccessToken: e.target.value,
                      })
                    }
                  />
                </label>
              </div>

              <div className="web-urls-box">
                <div className="inline-controls-row">
                  <span className="muted-text">{t.webLocalUrlLabel}</span>
                  <code>{activeLocalUrl}</code>
                  <button
                    type="button"
                    className="btn btn-sm"
                    onClick={() => copyText("local", activeLocalUrl)}
                  >
                    <Copy size={12} />{" "}
                    {copiedKey === "local" ? t.copiedBtn : t.copyUrlBtn}
                  </button>
                  {httpApiRunning && (
                    <button
                      type="button"
                      className="btn btn-sm"
                      onClick={() => openUrl(activeLocalUrl).catch(() => {})}
                    >
                      <ExternalLink size={12} /> {t.openWebBtn}
                    </button>
                  )}
                </div>
                {httpLanUrl && (
                  <div className="inline-controls-row">
                    <span className="muted-text">{t.webLanUrlLabel}</span>
                    <code>{httpLanUrl}</code>
                    <button
                      type="button"
                      className="btn btn-sm"
                      onClick={() => copyText("lan", httpLanUrl)}
                    >
                      <Copy size={12} />{" "}
                      {copiedKey === "lan" ? t.copiedBtn : t.copyUrlBtn}
                    </button>
                  </div>
                )}
                <div className="web-remote-tip">{t.webRemoteTip}</div>
              </div>
            </div>

            <div className="settings-group-card">
              <div className="settings-group-title">
                <Monitor size={14} /> {t.windowsSectionTitle}
              </div>
              <div className="form-check">
                <label>
                  <input
                    type="checkbox"
                    checked={draftSettings.launchOnWindowsStartup}
                    onChange={(e) =>
                      setDraftSettings({
                        ...draftSettings,
                        launchOnWindowsStartup: e.target.checked,
                      })
                    }
                  />
                  {t.startupSettingLabel}
                </label>
              </div>
              <div className="form-check">
                <label>
                  <input
                    type="checkbox"
                    checked={draftSettings.globalHotkeyEnabled}
                    onChange={(e) =>
                      setDraftSettings({
                        ...draftSettings,
                        globalHotkeyEnabled: e.target.checked,
                      })
                    }
                  />
                  {t.hotkeySettingLabel}
                </label>
              </div>
            </div>

            <div className="form-row">
              <label>{t.maxSizeLabel}</label>
              <input
                type="number"
                min={1}
                max={4096}
                value={draftSettings.maxFileSizeMb}
                onChange={(e) =>
                  setDraftSettings({
                    ...draftSettings,
                    maxFileSizeMb: Math.max(1, Number(e.target.value) || 500),
                  })
                }
              />
            </div>

            <div className="form-check">
              <label>
                <input
                  type="checkbox"
                  checked={draftSettings.watchEnabled}
                  onChange={(e) =>
                    setDraftSettings({
                      ...draftSettings,
                      watchEnabled: e.target.checked,
                    })
                  }
                />
                {t.watchSettingLabel}
              </label>
            </div>

            <div className="form-check">
              <label>
                <input
                  type="checkbox"
                  checked={draftSettings.autoSyncOnStartup}
                  onChange={(e) =>
                    setDraftSettings({
                      ...draftSettings,
                      autoSyncOnStartup: e.target.checked,
                    })
                  }
                />
                {t.autoSyncLabel}
              </label>
            </div>

            <div className="form-row">
              <label>{t.excludedDirsLabel}</label>
              <textarea
                rows={2}
                value={excludedDirsText}
                onChange={(e) => setExcludedDirsText(e.target.value)}
              />
            </div>

            <div className="form-row">
              <label>{t.excludedExtsLabel}</label>
              <textarea
                rows={2}
                value={excludedExtsText}
                onChange={(e) => setExcludedExtsText(e.target.value)}
              />
            </div>

            <div className="modal-footer">
              <button type="button" className="btn" onClick={onClose}>
                {t.cancel}
              </button>
              <button type="submit" className="btn btn-primary">
                {t.saveSettings}
              </button>
            </div>
          </form>
        )}
      </div>
    </div>
  );
};
