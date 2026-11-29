import React, { useRef, useState } from "react";
import { openUrl } from "@tauri-apps/plugin-opener";
import {
  Archive,
  CheckCircle2,
  Clock,
  Copy,
  ExternalLink,
  Globe,
  Monitor,
  Settings,
  Sparkles,
  X,
} from "lucide-react";
import type { TDict } from "../i18n";
import type { AppSettings, OcrEngineInfo } from "../types";

interface SettingsModalProps {
  open: boolean;
  onClose: () => void;
  settings: AppSettings;
  httpApiRunning: boolean;
  httpApiUrl: string;
  httpLanUrl: string;
  detectedLanIp?: string;
  availableOcrEngines: OcrEngineInfo[];
  t: TDict;
  onSaveSettings: (settings: AppSettings) => Promise<void> | void;
}

export const SettingsModal: React.FC<SettingsModalProps> = ({
  open,
  onClose,
  settings,
  httpApiRunning,
  httpApiUrl,
  httpLanUrl,
  detectedLanIp = "",
  availableOcrEngines,
  t,
  onSaveSettings,
}) => {
  const [draftSettings, setDraftSettings] = useState<AppSettings>(settings);
  const [excludedDirsText, setExcludedDirsText] = useState(
    settings.excludedDirs.join(", ")
  );
  const [excludedExtsText, setExcludedExtsText] = useState(
    settings.excludedExts.join(", ")
  );
  const [copiedKey, setCopiedKey] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [saveError, setSaveError] = useState<string | null>(null);
  const wasOpenRef = useRef(false);

  React.useEffect(() => {
    if (open && !wasOpenRef.current) {
      setDraftSettings(settings);
      setExcludedDirsText(settings.excludedDirs.join(", "));
      setExcludedExtsText(settings.excludedExts.join(", "));
      setSaveError(null);
    }
    wasOpenRef.current = open;
  }, [settings, open]);

  if (!open) return null;

  const handleSave = async (e: React.FormEvent) => {
    e.preventDefault();
    setSaving(true);
    setSaveError(null);
    const dirs = excludedDirsText
      .split(",")
      .map((s) => s.trim())
      .filter(Boolean);
    const exts = excludedExtsText
      .split(",")
      .map((s) => s.trim().replace(/^\./, ""))
      .filter(Boolean);
    try {
      await onSaveSettings({
        ...draftSettings,
        excludedDirs: dirs,
        excludedExts: exts,
      });
      onClose();
    } catch (err) {
      setSaveError(String(err));
    } finally {
      setSaving(false);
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

  const portNum = draftSettings.httpApiPort || 19780;
  const activeLocalUrl = `http://127.0.0.1:${portNum}`;
  const previewLanUrl = draftSettings.httpBindAll
    ? detectedLanIp
      ? `http://${detectedLanIp}:${portNum}`
      : httpLanUrl
    : "";
  const isLiveNow =
    httpApiRunning &&
    settings.httpApiEnabled &&
    draftSettings.httpApiEnabled &&
    portNum === settings.httpApiPort;

  return (
    <div className="modal-backdrop" onClick={onClose}>
      <div
        className="modal-card modal-card-wide"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="modal-header">
          <div className="modal-title">
            <Settings size={16} /> {t.settingsModalTitle}
          </div>
          <button className="btn btn-icon" onClick={onClose} title={t.close}>
            <X size={16} />
          </button>
        </div>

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
                        {t.langsLabel}: <code>{eng.languages.join(", ")}</code>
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

            {draftSettings.httpApiEnabled && (
              <div className="web-urls-box web-urls-box-active">
                <div className="inline-controls-row">
                  <span
                    className={`status-pill ${
                      isLiveNow ? "status-indexed" : "status-pending"
                    }`}
                  >
                    {isLiveNow ? t.webStatusActive : t.webStatusPending}
                  </span>
                </div>
                <div className="inline-controls-row">
                  <span className="muted-text">{t.webLocalUrlLabel}</span>
                  <code>{httpApiRunning && isLiveNow && httpApiUrl ? httpApiUrl : activeLocalUrl}</code>
                  <button
                    type="button"
                    className="btn btn-sm"
                    onClick={() =>
                      copyText(
                        "local",
                        httpApiRunning && isLiveNow && httpApiUrl ? httpApiUrl : activeLocalUrl
                      )
                    }
                  >
                    <Copy size={12} />{" "}
                    {copiedKey === "local" ? t.copiedBtn : t.copyUrlBtn}
                  </button>
                  {isLiveNow && (
                    <button
                      type="button"
                      className="btn btn-sm"
                      onClick={() =>
                        openUrl(httpApiUrl || activeLocalUrl).catch(() => {})
                      }
                    >
                      <ExternalLink size={12} /> {t.openWebBtn}
                    </button>
                  )}
                </div>
                {draftSettings.httpBindAll ? (
                  previewLanUrl && (
                    <div className="inline-controls-row">
                      <span className="muted-text">{t.webLanUrlLabel}</span>
                      <code>{previewLanUrl}</code>
                      <button
                        type="button"
                        className="btn btn-sm"
                        onClick={() => copyText("lan", previewLanUrl)}
                      >
                        <Copy size={12} />{" "}
                        {copiedKey === "lan" ? t.copiedBtn : t.copyUrlBtn}
                      </button>
                    </div>
                  )
                ) : (
                  <div className="web-remote-tip">{t.webLanHintOff}</div>
                )}
                <div className="web-remote-tip">{t.webRemoteTip}</div>
              </div>
            )}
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

          {saveError && <div className="error-banner">{saveError}</div>}

          <div className="modal-footer">
            <button type="button" className="btn" disabled={saving} onClick={onClose}>
              {t.cancel}
            </button>
            <button type="submit" className="btn btn-primary" disabled={saving}>
              {t.saveSettings}
            </button>
          </div>
        </form>
      </div>
    </div>
  );
};
