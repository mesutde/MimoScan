import React, { useRef, useState } from "react";
import { openUrl } from "@tauri-apps/plugin-opener";
import {
  AlertTriangle,
  Archive,
  CheckCircle2,
  Clock,
  Copy,
  Download,
  ExternalLink,
  Globe,
  Monitor,
  RefreshCw,
  ScanText,
  Settings,
  ShieldCheck,
  Sparkles,
  X,
} from "lucide-react";
import { api } from "../api";
import { useModalA11y } from "../hooks/useModalA11y";
import type { TDict } from "../i18n";
import type { AppSettings, OcrEngineInfo, RuleTestResult } from "../types";
import { checkForUpdate, installUpdate, type AvailableUpdate } from "../utils/updater";

interface SettingsModalProps {
  open: boolean;
  onClose: () => void;
  settings: AppSettings;
  httpApiRunning: boolean;
  httpApiUrl: string;
  httpLanUrl: string;
  detectedLanIp?: string;
  detectedLanIps?: string[];
  availableOcrEngines: OcrEngineInfo[];
  t: TDict;
  onSaveSettings: (settings: AppSettings, closeModal?: boolean) => Promise<void> | void;
}

export const SettingsModal: React.FC<SettingsModalProps> = ({
  open,
  onClose,
  settings,
  httpApiRunning,
  httpApiUrl,
  httpLanUrl,
  detectedLanIp = "",
  detectedLanIps = [],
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
  const [fwMsg, setFwMsg] = useState<string | null>(null);
  const [ruleTestPath, setRuleTestPath] = useState("");
  const [ruleTestResult, setRuleTestResult] = useState<RuleTestResult | null>(
    null
  );
  const [ruleTestRunning, setRuleTestRunning] = useState(false);
  const [updateInfo, setUpdateInfo] = useState<AvailableUpdate | null>(null);
  const [updateChecking, setUpdateChecking] = useState(false);
  const [updateCheckedOnce, setUpdateCheckedOnce] = useState(false);
  const [updateInstalling, setUpdateInstalling] = useState(false);
  const [updateError, setUpdateError] = useState<string | null>(null);
  const [updateProgress, setUpdateProgress] = useState<{
    downloaded: number;
    total?: number;
  }>({ downloaded: 0 });
  const wasOpenRef = useRef(false);

  React.useEffect(() => {
    if (open && !wasOpenRef.current) {
      setDraftSettings(settings);
      setExcludedDirsText(settings.excludedDirs.join(", "));
      setExcludedExtsText(settings.excludedExts.join(", "));
      setSaveError(null);
      setFwMsg(null);
      setRuleTestPath("");
      setRuleTestResult(null);
      setRuleTestRunning(false);
      setUpdateInfo(null);
      setUpdateChecking(false);
      setUpdateCheckedOnce(false);
      setUpdateInstalling(false);
      setUpdateError(null);
      setUpdateProgress({ downloaded: 0 });
    }
    wasOpenRef.current = open;
  }, [settings, open]);

  const buildCleanedSettings = (override?: Partial<AppSettings>): AppSettings => {
    const dirs = excludedDirsText
      .split(",")
      .map((s) => s.trim())
      .filter(Boolean);
    const exts = excludedExtsText
      .split(",")
      .map((s) => s.trim().replace(/^\./, ""))
      .filter(Boolean);
    return {
      ...draftSettings,
      ...override,
      excludedDirs: dirs,
      excludedExts: exts,
    };
  };

  React.useEffect(() => {
    if (!open) return;
    const path = ruleTestPath.trim();
    if (!path) {
      setRuleTestResult(null);
      setRuleTestRunning(false);
      return;
    }
    setRuleTestRunning(true);
    let cancelled = false;
    const timer = window.setTimeout(async () => {
      try {
        const res = await api.testExclusionRule(path, buildCleanedSettings());
        if (!cancelled) setRuleTestResult(res);
      } catch {
        if (!cancelled) setRuleTestResult(null);
      } finally {
        if (!cancelled) setRuleTestRunning(false);
      }
    }, 220);
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open, ruleTestPath, draftSettings, excludedDirsText, excludedExtsText]);

  const dialogRef = useModalA11y(open, onClose);
  if (!open) return null;

  const handleSave = async (e: React.FormEvent) => {
    e.preventDefault();
    setSaving(true);
    setSaveError(null);
    try {
      await onSaveSettings(buildCleanedSettings(), true);
      onClose();
    } catch (err) {
      setSaveError(String(err));
    } finally {
      setSaving(false);
    }
  };

  const handleApplyHttpNow = async () => {
    setSaving(true);
    setSaveError(null);
    try {
      await onSaveSettings(buildCleanedSettings(), false);
    } catch (err) {
      setSaveError(String(err));
    } finally {
      setSaving(false);
    }
  };

  const handleOpenFirewall = async () => {
    setSaveError(null);
    setFwMsg(null);
    try {
      const msg = await api.openFirewallPort(portNum);
      setFwMsg(msg);
    } catch (err) {
      setSaveError(String(err));
    }
  };

  const handleCheckUpdate = async () => {
    setUpdateChecking(true);
    setUpdateError(null);
    setUpdateInfo(null);
    try {
      const info = await checkForUpdate();
      setUpdateInfo(info);
      setUpdateCheckedOnce(true);
    } catch (err) {
      setUpdateError(String(err));
      setUpdateCheckedOnce(true);
    } finally {
      setUpdateChecking(false);
    }
  };

  const handleInstallUpdate = async () => {
    if (!updateInfo) return;
    setUpdateInstalling(true);
    setUpdateError(null);
    setUpdateProgress({ downloaded: 0 });
    try {
      await installUpdate(updateInfo, (downloaded, total) =>
        setUpdateProgress({ downloaded, total })
      );
    } catch (err) {
      setUpdateError(String(err));
      setUpdateInstalling(false);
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
  const candidateIps =
    detectedLanIps.length > 0
      ? detectedLanIps
      : detectedLanIp
      ? [detectedLanIp]
      : [];
  const lanUrls = candidateIps.map((ip) => `http://${ip}:${portNum}`);
  if (lanUrls.length === 0 && httpLanUrl) {
    lanUrls.push(httpLanUrl);
  }
  const isLiveNow =
    httpApiRunning &&
    settings.httpApiEnabled &&
    draftSettings.httpApiEnabled &&
    portNum === settings.httpApiPort &&
    draftSettings.httpBindAll === settings.httpBindAll;
  const ocrLanguages = Array.from(
    new Set([
      "tr-TR",
      "en-US",
      ...availableOcrEngines.flatMap((e) => e.languages),
    ])
  );

  return (
    <div className="modal-backdrop" onClick={onClose}>
      <div
        ref={dialogRef}
        className="modal-card modal-card-wide"
        role="dialog"
        aria-modal="true"
        aria-label={t.settingsModalTitle}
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

          <div className="settings-group-card">
            <div className="settings-group-title">
              <ScanText size={14} /> {t.ocrOptionsTitle}
            </div>
            <div className="form-row">
              <label>{t.ocrLanguageLabel}</label>
              <select
                className="filter-select"
                value={draftSettings.ocrLanguage || "auto"}
                onChange={(e) =>
                  setDraftSettings({
                    ...draftSettings,
                    ocrLanguage: e.target.value,
                  })
                }
              >
                <option value="auto">{t.ocrLanguageAuto}</option>
                {ocrLanguages.map((lang) => (
                  <option key={lang} value={lang}>
                    {lang}
                  </option>
                ))}
              </select>
            </div>
            <div className="form-row">
              <label>{t.ocrPdfMaxPagesLabel}</label>
              <input
                type="number"
                min={1}
                max={500}
                value={draftSettings.ocrPdfMaxPages ?? 50}
                onChange={(e) =>
                  setDraftSettings({
                    ...draftSettings,
                    ocrPdfMaxPages: Math.max(
                      1,
                      Math.min(500, Number(e.target.value) || 50)
                    ),
                  })
                }
              />
            </div>
            <div className="form-check">
              <label>
                <input
                  type="checkbox"
                  checked={draftSettings.ocrPdfPriority ?? false}
                  onChange={(e) =>
                    setDraftSettings({
                      ...draftSettings,
                      ocrPdfPriority: e.target.checked,
                    })
                  }
                />
                {t.ocrPdfPriorityLabel}
              </label>
            </div>
            <div className="form-check">
              <label>
                <input
                  type="checkbox"
                  checked={draftSettings.skipScannedPdfOcr ?? false}
                  onChange={(e) =>
                    setDraftSettings({
                      ...draftSettings,
                      skipScannedPdfOcr: e.target.checked,
                    })
                  }
                />
                {t.skipScannedPdfOcrLabel}
              </label>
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
            {draftSettings.httpApiEnabled && (
              <div className="web-urls-box web-urls-box-active">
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
                  <button
                    type="button"
                    className="btn btn-primary btn-sm"
                    disabled={saving}
                    onClick={handleApplyHttpNow}
                  >
                    {t.webApplyNowBtn}
                  </button>
                </div>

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

                <div className="form-check" style={{ marginTop: 4 }}>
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

                {draftSettings.httpBindAll ? (
                  <>
                    {lanUrls.map((lurl, idx) => (
                      <div key={lurl} className="inline-controls-row">
                        <span className="muted-text">{t.webLanUrlLabel}</span>
                        <code>{lurl}</code>
                        <button
                          type="button"
                          className="btn btn-sm"
                          onClick={() => copyText(`lan-${idx}`, lurl)}
                        >
                          <Copy size={12} />{" "}
                          {copiedKey === `lan-${idx}` ? t.copiedBtn : t.copyUrlBtn}
                        </button>
                        {isLiveNow && (
                          <button
                            type="button"
                            className="btn btn-sm"
                            onClick={() => openUrl(lurl).catch(() => {})}
                          >
                            <ExternalLink size={12} /> {t.openWebBtn}
                          </button>
                        )}
                      </div>
                    ))}
                    <div className="inline-controls-row">
                      <button
                        type="button"
                        className="btn btn-sm"
                        onClick={handleOpenFirewall}
                      >
                        <ShieldCheck size={13} /> {t.webFirewallBtn} (TCP {portNum})
                      </button>
                      {fwMsg && <span className="status-pill status-indexed">{fwMsg}</span>}
                    </div>
                  </>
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

          <div className="settings-group-card">
            <div className="settings-group-title">
              <RefreshCw size={14} /> {t.updateSectionTitle}
            </div>
            <div className="muted-text">
              {t.updateCurrentVersion(__APP_VERSION__)}
            </div>
            <div className="update-actions">
              <button
                type="button"
                className="btn btn-sm"
                onClick={handleCheckUpdate}
                disabled={updateChecking || updateInstalling}
              >
                <RefreshCw
                  size={13}
                  className={updateChecking ? "spin" : ""}
                />{" "}
                {updateChecking ? t.updateChecking : t.updateCheckBtn}
              </button>
            </div>
            {updateError && <div className="error-banner">{updateError}</div>}
            {updateCheckedOnce &&
              !updateInfo &&
              !updateChecking &&
              !updateError && (
                <div className="update-status update-ok">
                  {t.updateUpToDate}
                </div>
              )}
            {updateInfo && (
              <div className="update-card">
                <strong>
                  {t.updateAvailableTitle(updateInfo.version)}
                </strong>
                {updateInfo.date && (
                  <div className="muted-text">
                    {t.updateDateLabel}: {updateInfo.date}
                  </div>
                )}
                {updateInfo.body && (
                  <pre className="update-notes">{updateInfo.body}</pre>
                )}
                {updateInstalling ? (
                  <div className="update-progress">
                    <div className="progress-track">
                      <div
                        className="progress-fill running"
                        style={{
                          width: updateProgress.total
                            ? `${Math.min(
                                100,
                                Math.round(
                                  (updateProgress.downloaded /
                                    updateProgress.total) *
                                    100
                                )
                              )}%`
                            : "40%",
                        }}
                      />
                    </div>
                    <div className="muted-text">
                      {t.updateInstalling}
                      {updateProgress.total
                        ? ` (${Math.round(
                            (updateProgress.downloaded /
                              updateProgress.total) *
                              100
                          )}%)`
                        : ""}
                    </div>
                  </div>
                ) : (
                  <button
                    type="button"
                    className="btn btn-primary btn-sm"
                    onClick={handleInstallUpdate}
                  >
                    <Download size={13} /> {t.updateInstallBtn}
                  </button>
                )}
              </div>
            )}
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

          <div className="settings-group-card">
            <div className="settings-group-title">
              <ShieldCheck size={14} /> {t.exclusionProfileTitle}
            </div>
            <div className="profile-grid">
              {[
                {
                  id: "custom",
                  title: t.exclusionProfileCustom,
                  desc: t.exclusionProfileCustomDesc,
                },
                {
                  id: "system_safe",
                  title: t.exclusionProfileSystemSafe,
                  desc: t.exclusionProfileSystemSafeDesc,
                },
                {
                  id: "documents_only",
                  title: t.exclusionProfileDocumentsOnly,
                  desc: t.exclusionProfileDocumentsOnlyDesc,
                },
              ].map((p) => {
                const selected =
                  (draftSettings.exclusionProfile || "custom") === p.id;
                return (
                  <label
                    key={p.id}
                    className={`profile-card ${selected ? "selected" : ""}`}
                  >
                    <div className="profile-card-top">
                      <input
                        type="radio"
                        name="exclusionProfile"
                        value={p.id}
                        checked={selected}
                        onChange={() =>
                          setDraftSettings({
                            ...draftSettings,
                            exclusionProfile: p.id,
                            skipSystemDirs:
                              p.id === "custom"
                                ? draftSettings.skipSystemDirs
                                : true,
                          })
                        }
                      />
                      <strong>{p.title}</strong>
                    </div>
                    <div className="profile-card-desc">{p.desc}</div>
                  </label>
                );
              })}
            </div>
            <div className="form-check">
              <label>
                <input
                  type="checkbox"
                  checked={draftSettings.skipSystemDirs ?? true}
                  onChange={(e) =>
                    setDraftSettings({
                      ...draftSettings,
                      skipSystemDirs: e.target.checked,
                    })
                  }
                />
                {t.skipSystemDirsLabel}
              </label>
            </div>
            <div className="web-remote-tip">{t.profileChangedHint}</div>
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

          <div className="settings-group-card">
            <div className="settings-group-title">
              <ShieldCheck size={14} /> {t.ruleTesterTitle}
            </div>
            <p className="muted-text">{t.ruleTesterHint}</p>
            <input
              className="rule-test-input"
              type="text"
              placeholder={t.ruleTesterPlaceholder}
              value={ruleTestPath}
              onChange={(e) => setRuleTestPath(e.target.value)}
            />
            {ruleTestRunning && (
              <div className="muted-text">{t.loading}</div>
            )}
            {ruleTestResult && !ruleTestRunning && (
              <div
                className={`rule-test-result ${
                  ruleTestResult.included ? "included" : "excluded"
                }`}
              >
                {ruleTestResult.included ? (
                  <CheckCircle2 size={16} />
                ) : (
                  <AlertTriangle size={16} />
                )}
                <div>
                  <strong>
                    {ruleTestResult.included
                      ? t.ruleTesterIncluded
                      : t.ruleTesterExcluded}
                  </strong>
                  <div className="rule-test-reason">
                    {ruleTestResult.reason}
                  </div>
                  <div className="rule-test-rule">
                    <code>{ruleTestResult.matchedRule}</code>
                    {ruleTestResult.ext ? ` • .${ruleTestResult.ext}` : ""}
                  </div>
                </div>
              </div>
            )}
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
