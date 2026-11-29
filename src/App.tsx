import React, {
  startTransition,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { listen } from "@tauri-apps/api/event";
import { openUrl } from "@tauri-apps/plugin-opener";
import {
  Activity,
  BarChart3,
  ChevronDown,
  Clock,
  Copy,
  Database,
  Download,
  FileSpreadsheet,
  Files,
  FileText,
  FolderCog,
  FolderInput,
  FolderPlus,
  FolderSearch,
  Heart,
  HelpCircle,
  Languages,
  LayoutList,
  Moon,
  RefreshCw,
  Regex as RegexIcon,
  ScanText,
  Search,
  Settings,
  Sparkles,
  Star,
  Sun,
  Table as TableIcon,
  X,
} from "lucide-react";
import { api } from "./api";
import {
  CombineExportModal,
  type MergeListItem,
} from "./components/CombineExportModal";
import { FoldersModal } from "./components/FoldersModal";
import { HighlightBySpans } from "./components/HighlightText";
import { formatBytes, formatDate, PreviewPane } from "./components/PreviewPane";
import { SettingsModal } from "./components/SettingsModal";
import { StatsModal } from "./components/StatsModal";
import { SyncLogModal } from "./components/SyncLogModal";
import { detectDefaultLang, type Lang, TRANSLATIONS } from "./i18n";
import type {
  AppSettings,
  EngineStatus,
  FragmentHit,
  IndexLogEntry,
  IndexProgressEvent,
  IndexRoot,
  RawTextResponse,
  SavedSearch,
  SearchHistoryItem,
  SearchMode,
  SearchResponse,
  SearchResultRecord,
} from "./types";

const EXAMPLE_QUERIES = [
  "mesut---demirci",
  "mesut!!!taslak",
  "mesut,, demirci,, davetname",
  "0505[\\s-]330",
];

const DEFAULT_PROGRESS: IndexProgressEvent = {
  phase: "Idle",
  rootPath: "",
  currentFile: "",
  scannedCount: 0,
  indexedCount: 0,
  skippedCount: 0,
  removedCount: 0,
  processedCount: 0,
  totalEstimated: 0,
  running: false,
  message: "Hazır",
};

export function App() {
  const [lang, setLang] = useState<Lang>(detectDefaultLang);
  const t = TRANSLATIONS[lang];

  const [query, setQuery] = useState("");
  const [committedQuery, setCommittedQuery] = useState("");
  const [useRegex, setUseRegex] = useState(false);
  const [nameOnly, setNameOnly] = useState(false);
  const [searchMode, setSearchMode] = useState<SearchMode>("exact_first");
  const [category, setCategory] = useState("all");
  const [extension, setExtension] = useState("");
  const [sizePreset, setSizePreset] = useState("all");
  const [datePreset, setDatePreset] = useState("all");
  const [filterDir, setFilterDir] = useState("all");
  const [sortBy, setSortBy] = useState("score_desc");
  const [viewMode, setViewMode] = useState<"cards" | "table">("cards");

  const [status, setStatus] = useState<EngineStatus | null>(null);
  const [progress, setProgress] = useState<IndexProgressEvent>(DEFAULT_PROGRESS);
  const [logs, setLogs] = useState<IndexLogEntry[]>([]);
  const [roots, setRoots] = useState<IndexRoot[]>([]);
  const [settings, setSettings] = useState<AppSettings | null>(null);
  const [history, setHistory] = useState<SearchHistoryItem[]>([]);
  const [savedSearches, setSavedSearches] = useState<SavedSearch[]>([]);

  const [searchResp, setSearchResp] = useState<SearchResponse | null>(null);
  const [records, setRecords] = useState<SearchResultRecord[]>([]);
  const [searching, setSearching] = useState(false);

  const [selectedRecord, setSelectedRecord] =
    useState<SearchResultRecord | null>(null);
  const [selectedItems, setSelectedItems] = useState<MergeListItem[]>([]);
  const [combineModalMode, setCombineModalMode] = useState<
    "closed" | "selection" | "standalone"
  >("closed");
  const [standaloneMergeItems, setStandaloneMergeItems] = useState<
    MergeListItem[]
  >([]);
  const [rawText, setRawText] = useState<RawTextResponse | null>(null);
  const [fragments, setFragments] = useState<FragmentHit[]>([]);
  const [totalFragments, setTotalFragments] = useState(0);
  const [previewLoading, setPreviewLoading] = useState(false);
  const [reindexingFile, setReindexingFile] = useState(false);

  const [foldersModalOpen, setFoldersModalOpen] = useState(false);
  const [settingsModalOpen, setSettingsModalOpen] = useState(false);
  const [statsModalOpen, setStatsModalOpen] = useState(false);
  const [logModalOpen, setLogModalOpen] = useState(false);
  const [showHistory, setShowHistory] = useState(false);
  const [showPresets, setShowPresets] = useState(false);
  const [showSyntaxHelp, setShowSyntaxHelp] = useState(false);
  const [showSavePopover, setShowSavePopover] = useState(false);
  const [saveNameInput, setSaveNameInput] = useState("");
  const [toastMsg, setToastMsg] = useState<string | null>(null);
  const [splitPct, setSplitPct] = useState(50);

  const [showDedication, setShowDedication] = useState<boolean>(() => {
    try {
      return localStorage.getItem("anytext-dedication-dismissed") !== "1";
    } catch {
      return true;
    }
  });

  const [theme, setTheme] = useState<"light" | "dark">(() => {
    try {
      return localStorage.getItem("anytext-theme") === "dark"
        ? "dark"
        : "light";
    } catch {
      return "light";
    }
  });

  const requestCounterRef = useRef(0);
  const searchInputRef = useRef<HTMLInputElement | null>(null);
  const draggingRef = useRef(false);

  const showToast = useCallback((msg: string) => {
    setToastMsg(msg);
    setTimeout(() => {
      setToastMsg((prev) => (prev === msg ? null : prev));
    }, 3400);
  }, []);

  useEffect(() => {
    document.documentElement.setAttribute("data-theme", theme);
    try {
      localStorage.setItem("anytext-theme", theme);
    } catch {
      // ignore
    }
  }, [theme]);

  useEffect(() => {
    document.title = t.appTitle;
    try {
      localStorage.setItem("anytext-lang", lang);
    } catch {
      // ignore
    }
  }, [lang, t.appTitle]);

  const refreshMetadata = useCallback(async () => {
    try {
      const [st, rts, cfg, hist, initLogs, saved] = await Promise.all([
        api.isSearchEngineStarted(),
        api.listIndexRoots(),
        api.getSettings(),
        api.getSearchHistory(15),
        api.getIndexLogs(),
        api.listSavedSearches(),
      ]);
      setStatus(st);
      setProgress(st.progress);
      setRoots(rts);
      setSettings(cfg);
      setHistory(hist);
      setLogs(initLogs);
      setSavedSearches(saved);
    } catch (err) {
      console.error(err);
    }
  }, []);

  useEffect(() => {
    refreshMetadata();
    const unlistenProg = listen<IndexProgressEvent>(
      "index-progress",
      (event) => {
        setProgress(event.payload);
        if (!event.payload.running && event.payload.phase === "Idle") {
          refreshMetadata();
        }
      }
    );
    const unlistenLog = listen<IndexLogEntry>("index-log", (event) => {
      setLogs((prev) => {
        const next = [...prev, event.payload];
        return next.length > 600 ? next.slice(next.length - 600) : next;
      });
    });
    const unlistenFocus = listen("focus-search", () => {
      searchInputRef.current?.focus();
      searchInputRef.current?.select();
    });

    return () => {
      unlistenProg.then((u) => u()).catch(() => {});
      unlistenLog.then((u) => u()).catch(() => {});
      unlistenFocus.then((u) => u()).catch(() => {});
    };
  }, [refreshMetadata]);

  useEffect(() => {
    const onGlobalKey = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && (e.key === "k" || e.key === "f")) {
        e.preventDefault();
        searchInputRef.current?.focus();
        searchInputRef.current?.select();
      } else if (e.key === "F5") {
        e.preventDefault();
        if (!progress.running && roots.length > 0) {
          api.syncIndex(null);
        }
      }
    };
    window.addEventListener("keydown", onGlobalKey);
    return () => window.removeEventListener("keydown", onGlobalKey);
  }, [progress.running, roots.length]);

  const executeSearch = useCallback(
    async (
      qText: string,
      opts?: { offset?: number; append?: boolean; recordHistory?: boolean }
    ) => {
      const trimmed = qText.trim();
      if (!trimmed) {
        setSearchResp(null);
        setRecords([]);
        setSelectedRecord(null);
        setRawText(null);
        setFragments([]);
        return;
      }

      const reqId = ++requestCounterRef.current;
      setSearching(true);
      try {
        const res = await api.search({
          query: trimmed,
          limit: 100,
          offset: opts?.offset ?? 0,
          fileCategory: category,
          extension: extension.trim() || undefined,
          sizePreset,
          datePreset,
          filterDir,
          sortBy,
          requestId: reqId,
          recordHistory: opts?.recordHistory ?? false,
          useRegex,
          nameOnly,
          searchMode,
        });

        if (reqId !== requestCounterRef.current) return;

        startTransition(() => {
          setSearchResp(res);
          setRecords((prev) =>
            opts?.append ? [...prev, ...res.records] : res.records
          );

          if (!opts?.append) {
            if (res.records.length > 0) {
              setSelectedRecord(res.records[0]);
            } else {
              setSelectedRecord(null);
              setRawText(null);
              setFragments([]);
            }
          }
        });
        if (opts?.recordHistory) {
          api.getSearchHistory(15).then(setHistory).catch(() => {});
        }
      } catch (err) {
        console.error(err);
      } finally {
        if (reqId === requestCounterRef.current) {
          setSearching(false);
        }
      }
    },
    [
      category,
      extension,
      sizePreset,
      datePreset,
      filterDir,
      sortBy,
      useRegex,
      nameOnly,
      searchMode,
    ]
  );

  useEffect(() => {
    const trimmed = query.trim();
    if (!trimmed) {
      setCommittedQuery("");
      return;
    }
    if (trimmed.length === 1 && !trimmed.startsWith("@")) {
      return;
    }
    const timer = setTimeout(() => {
      setCommittedQuery(trimmed);
    }, 280);
    return () => clearTimeout(timer);
  }, [query]);

  useEffect(() => {
    executeSearch(committedQuery, {
      offset: 0,
      append: false,
      recordHistory: false,
    });
  }, [committedQuery, executeSearch]);

  const applyQueryImmediate = (val: string) => {
    setQuery(val);
    setCommittedQuery(val.trim());
  };

  const loadPreviewForRecord = useCallback(
    async (fid: string, currentQuery: string, regexFlag: boolean) => {
      setPreviewLoading(true);
      try {
        const [raw, frag] = await Promise.all([
          api.getRawTextByFid(fid),
          api.getFragmentAll(fid, currentQuery, 150, regexFlag),
        ]);
        setRawText(raw);
        setFragments(frag.hits);
        setTotalFragments(frag.totalHits);
      } catch (err) {
        console.error(err);
      } finally {
        setPreviewLoading(false);
      }
    },
    []
  );

  useEffect(() => {
    if (!selectedRecord) {
      setRawText(null);
      setFragments([]);
      setTotalFragments(0);
      return;
    }

    let cancelled = false;
    setPreviewLoading(true);

    Promise.all([
      api.getRawTextByFid(selectedRecord.fid),
      api.getFragmentAll(selectedRecord.fid, committedQuery, 150, useRegex),
    ])
      .then(([raw, frag]) => {
        if (cancelled) return;
        setRawText(raw);
        setFragments(frag.hits);
        setTotalFragments(frag.totalHits);
      })
      .catch((err) => {
        if (!cancelled) console.error(err);
      })
      .finally(() => {
        if (!cancelled) setPreviewLoading(false);
      });

    return () => {
      cancelled = true;
    };
  }, [selectedRecord?.fid, committedQuery, useRegex]);

  useEffect(() => {
    const onMove = (e: MouseEvent) => {
      if (!draggingRef.current) return;
      const pct = (e.clientX / window.innerWidth) * 100;
      setSplitPct(Math.max(28, Math.min(72, pct)));
    };
    const onUp = () => {
      draggingRef.current = false;
    };
    window.addEventListener("mousemove", onMove);
    window.addEventListener("mouseup", onUp);
    return () => {
      window.removeEventListener("mousemove", onMove);
      window.removeEventListener("mouseup", onUp);
    };
  }, []);

  const handleAddFolder = async () => {
    const picked = await api.pickFolder();
    if (!picked) return;
    try {
      await api.addIndexRoot(picked, true);
      await refreshMetadata();
    } catch (err) {
      alert(String(err));
    }
  };

  const handleToggleOcrQuick = async () => {
    if (!settings) return;
    const next = { ...settings, ocrEnabled: !settings.ocrEnabled };
    await api.updateSettings(next);
    setSettings(next);
    await refreshMetadata();
    if (next.ocrEnabled && roots.length > 0 && !progress.running) {
      await api.syncIndex(null);
    }
  };

  const handleExport = async (format: "txt" | "csv" | "json") => {
    if (records.length === 0) return;
    const outPath = await api.pickExportPath(
      `mimoscan-report.${format}`,
      format
    );
    if (!outPath) return;
    try {
      await api.exportResults(outPath, query, records, format);
    } catch (err) {
      alert(String(err));
    }
  };

  const handleReindexFile = async (fid: string) => {
    setReindexingFile(true);
    try {
      await api.reindexSingleFile(fid);
      await Promise.all([
        loadPreviewForRecord(fid, query, useRegex),
        refreshMetadata(),
      ]);
    } catch (err) {
      alert(String(err));
    } finally {
      setReindexingFile(false);
    }
  };

  const handleSaveCurrentSearch = async (e: React.FormEvent) => {
    e.preventDefault();
    const label = saveNameInput.trim() || query.trim();
    if (!label) return;
    try {
      const saved = await api.saveSearch({
        id: 0,
        name: label,
        query: query.trim(),
        useRegex,
        nameOnly,
        fileCategory: category,
        extension,
        sizePreset,
        datePreset,
        filterDir,
        sortBy,
        createdAt: Date.now(),
      });
      setSavedSearches((prev) => [saved, ...prev]);
      setShowSavePopover(false);
      setSaveNameInput("");
    } catch (err) {
      alert(String(err));
    }
  };

  const applySavedSearch = (s: SavedSearch) => {
    setUseRegex(s.useRegex);
    setNameOnly(s.nameOnly);
    setCategory(s.fileCategory || "all");
    setExtension(s.extension || "");
    setSizePreset(s.sizePreset || "all");
    setDatePreset(s.datePreset || "all");
    setFilterDir(s.filterDir || "all");
    setSortBy(s.sortBy || "score_desc");
    applyQueryImmediate(s.query);
  };

  const selectedFidSet = useMemo(
    () => new Set(selectedItems.map((i) => i.fid).filter(Boolean) as string[]),
    [selectedItems]
  );

  const toggleRecordSelection = (rec: SearchResultRecord) => {
    setSelectedItems((prev) => {
      if (prev.some((i) => i.fid === rec.fid || i.path === rec.file)) {
        return prev.filter((i) => i.fid !== rec.fid && i.path !== rec.file);
      }
      return [
        ...prev,
        {
          fid: rec.fid,
          name: rec.name,
          path: rec.file,
          dir: rec.dir,
          ext: rec.ext,
          size: rec.size,
        },
      ];
    });
  };

  const toggleAllVisibleSelection = () => {
    if (allSelected) {
      const visibleFids = new Set(records.map((r) => r.fid));
      setSelectedItems((prev) =>
        prev.filter((i) => !i.fid || !visibleFids.has(i.fid))
      );
    } else {
      setSelectedItems((prev) => {
        const existingPaths = new Set(prev.map((i) => i.path));
        const additions: MergeListItem[] = records
          .filter((r) => !existingPaths.has(r.file))
          .map((r) => ({
            fid: r.fid,
            name: r.name,
            path: r.file,
            dir: r.dir,
            ext: r.ext,
            size: r.size,
          }));
        return [...prev, ...additions];
      });
    }
  };

  const handleBulkCopy = async () => {
    if (selectedItems.length === 0) return;
    const dest = await api.pickFolder(t.bulkCopyBtn);
    if (!dest) return;
    try {
      const count = await api.copyFilesToDir(
        selectedItems.map((r) => r.path),
        dest
      );
      showToast(t.bulkCopiedToast(count));
    } catch (err) {
      alert(String(err));
    }
  };

  const handleBulkMove = async () => {
    if (selectedItems.length === 0) return;
    const dest = await api.pickFolder(t.bulkMoveBtn);
    if (!dest) return;
    if (!window.confirm(t.bulkMoveConfirm(selectedItems.length, dest))) {
      return;
    }
    try {
      const count = await api.moveFilesToDir(
        selectedItems.map((r) => r.path),
        dest
      );
      setSelectedItems([]);
      showToast(t.bulkMovedToast(count));
      await refreshMetadata();
      await executeSearch(query, { offset: 0, append: false });
    } catch (err) {
      alert(String(err));
    }
  };

  const handleBulkExportHashes = async () => {
    if (selectedItems.length === 0) return;
    const outPath = await api.pickExportPath("mimoscan-hashes.csv", "csv");
    if (!outPath) return;
    try {
      const count = await api.exportHashesCsv(
        outPath,
        selectedItems.map((r) => r.path)
      );
      showToast(t.bulkHashExportedToast(count));
    } catch (err) {
      alert(String(err));
    }
  };

  const handleBulkExportSnippets = async () => {
    const fids = selectedItems.filter((r) => r.fid).map((r) => r.fid as string);
    if (fids.length === 0) return;
    const outPath = await api.pickExportPath(
      "mimoscan-matching-snippets.txt",
      "txt"
    );
    if (!outPath) return;
    try {
      const count = await api.exportMatchingSnippets(
        outPath,
        fids,
        query,
        useRegex
      );
      showToast(t.bulkExportedToast(count));
    } catch (err) {
      alert(String(err));
    }
  };

  const cycleSortCol = (ascKey: string, descKey: string) => {
    setSortBy((prev) => (prev === ascKey ? descKey : ascKey));
  };

  const sortArrow = (ascKey: string, descKey: string) => {
    if (sortBy === ascKey) return " ↑";
    if (sortBy === descKey) return " ↓";
    return "";
  };

  const handleListKeyDown = (e: React.KeyboardEvent) => {
    if (records.length === 0) return;
    const idx = selectedRecord
      ? records.findIndex((r) => r.fid === selectedRecord.fid)
      : -1;
    if (e.key === "ArrowDown") {
      e.preventDefault();
      const next = records[Math.min(records.length - 1, idx + 1)];
      if (next) setSelectedRecord(next);
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      const prev = records[Math.max(0, idx - 1)];
      if (prev) setSelectedRecord(prev);
    } else if (e.key === "Enter" && selectedRecord) {
      api.openFile(selectedRecord.file).catch((err) => alert(String(err)));
    }
  };

  const catCounts = searchResp?.categoryCounts ?? {};
  const hasSearch = Boolean(query.trim() && searchResp && !searchResp.queryError);
  const countForPill = (id: string): number | null => {
    if (!hasSearch) return null;
    if (id === "all") {
      return Object.values(catCounts).reduce((a, b) => a + b, 0);
    }
    if (id === "office_pdf") {
      return (catCounts["office"] ?? 0) + (catCounts["pdf"] ?? 0);
    }
    if (id === "ebook_mindmap") {
      return (
        (catCounts["ebook"] ?? 0) +
        (catCounts["mindmap"] ?? 0) +
        (catCounts["email"] ?? 0)
      );
    }
    return catCounts[id] ?? 0;
  };

  const localeStr = lang === "tr" ? "tr-TR" : "en-US";
  const hasMore =
    searchResp !== null && records.length < searchResp.totalHits;
  const allSelected =
    records.length > 0 && records.every((r) => selectedFidSet.has(r.fid));
  const versionStr = status?.version || "0.6.0";

  return (
    <div className="app-shell">
      {/* Top Search Header */}
      <header className="top-bar">
        <div className="brand">
          <div className="brand-icon">
            <Search size={18} />
          </div>
          <div>
            <div className="brand-name-row">
              <span className="brand-name">MimoScan</span>
              <span className="version-badge">v{versionStr}</span>
            </div>
            <div className="brand-sub">{t.engineSub}</div>
          </div>
        </div>

        <div className="search-wrap">
          <div className="search-box">
            <button
              type="button"
              className={`search-icon-btn ${showPresets ? "active" : ""}`}
              onClick={() => {
                setShowPresets((v) => !v);
                setShowHistory(false);
                setShowSyntaxHelp(false);
                setShowSavePopover(false);
              }}
              title={t.smartPresetsTitle}
            >
              <Search size={15} />
              <ChevronDown size={11} />
            </button>
            <input
              ref={searchInputRef}
              type="text"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter") {
                  setShowHistory(false);
                  setShowPresets(false);
                  const trimmed = query.trim();
                  setCommittedQuery(trimmed);
                  executeSearch(trimmed, {
                    offset: 0,
                    append: false,
                    recordHistory: true,
                  });
                } else if (e.key === "Escape") {
                  setShowPresets(false);
                }
              }}
              placeholder={useRegex ? t.regexPlaceholder : t.searchPlaceholder}
              autoFocus
            />
            {query && (
              <button
                className="icon-clear"
                onClick={() => {
                  applyQueryImmediate("");
                  searchInputRef.current?.focus();
                }}
                title={t.clear}
              >
                <X size={14} />
              </button>
            )}
            <button
              className={`regex-pill-btn ${nameOnly ? "active" : ""}`}
              onClick={() => setNameOnly((v) => !v)}
              title={t.nameOnlyHint}
            >
              <FolderSearch size={13} /> {t.nameOnlyLabel}
            </button>
            <button
              className={`regex-pill-btn ${useRegex ? "active" : ""}`}
              onClick={() => setUseRegex((v) => !v)}
              title="Regex"
            >
              <RegexIcon size={13} /> Regex
            </button>
            <button
              className={`icon-clear ${showSavePopover ? "active" : ""}`}
              onClick={() => {
                if (!query.trim()) return;
                setSaveNameInput(query.trim().slice(0, 36));
                setShowSavePopover((v) => !v);
                setShowPresets(false);
                setShowHistory(false);
                setShowSyntaxHelp(false);
              }}
              disabled={!query.trim()}
              title={t.saveSearchBtn}
            >
              <Star size={14} />
            </button>
            <button
              className={`icon-clear ${showHistory ? "active" : ""}`}
              onClick={() => {
                setShowHistory((v) => !v);
                setShowPresets(false);
                setShowSyntaxHelp(false);
                setShowSavePopover(false);
              }}
              title={t.historyTitle}
            >
              <Clock size={14} />
            </button>
            <button
              className={`icon-clear ${showSyntaxHelp ? "active" : ""}`}
              onClick={() => {
                setShowSyntaxHelp((v) => !v);
                setShowPresets(false);
                setShowHistory(false);
                setShowSavePopover(false);
              }}
              title={t.syntaxTitle}
            >
              <HelpCircle size={14} />
            </button>
          </div>

          {showPresets && (
            <div className="dropdown-panel presets-panel">
              <div className="dropdown-header">
                <span>{t.smartPresetsTitle}</span>
                <button
                  type="button"
                  className="link-btn"
                  onClick={() => setShowPresets(false)}
                >
                  {t.close}
                </button>
              </div>
              <div className="presets-hint">{t.smartPresetsHint}</div>
              {t.smartPresets.map((p) => (
                <button
                  key={p.token}
                  type="button"
                  className="dropdown-item preset-item"
                  onClick={() => {
                    setUseRegex(false);
                    setNameOnly(false);
                    applyQueryImmediate(p.token);
                    setShowPresets(false);
                    searchInputRef.current?.focus();
                  }}
                >
                  <code className="preset-token">{p.token}</code>
                  <span className="preset-label">{p.label}</span>
                  <span className="preset-example">{p.example}</span>
                </button>
              ))}
            </div>
          )}

          {showSavePopover && (
            <form
              className="dropdown-panel save-search-popover"
              onSubmit={handleSaveCurrentSearch}
            >
              <div className="dropdown-header">
                <span>{t.saveSearchBtn}</span>
                <button
                  type="button"
                  className="link-btn"
                  onClick={() => setShowSavePopover(false)}
                >
                  {t.close}
                </button>
              </div>
              <div className="save-popover-body">
                <label className="muted-text">{t.saveSearchPrompt}</label>
                <div className="save-popover-row">
                  <input
                    type="text"
                    value={saveNameInput}
                    onChange={(e) => setSaveNameInput(e.target.value)}
                    autoFocus
                  />
                  <button type="submit" className="btn btn-primary btn-sm">
                    <Star size={13} /> {t.saveSearchBtn}
                  </button>
                </div>
              </div>
            </form>
          )}

          {showHistory && (
            <div className="dropdown-panel">
              <div className="dropdown-header">
                <span>{t.historyTitle}</span>
                {history.length > 0 && (
                  <button
                    className="link-btn"
                    onClick={async () => {
                      await api.clearSearchHistory();
                      setHistory([]);
                    }}
                  >
                    {t.clear}
                  </button>
                )}
              </div>
              {history.length === 0 ? (
                <div className="dropdown-empty">{t.historyEmpty}</div>
              ) : (
                history.map((item) => (
                  <button
                    key={item.query}
                    className="dropdown-item"
                    onClick={() => {
                      applyQueryImmediate(item.query);
                      setShowHistory(false);
                    }}
                  >
                    <Clock size={13} />
                    <span>{item.query}</span>
                  </button>
                ))
              )}
            </div>
          )}

          {showSyntaxHelp && (
            <div className="dropdown-panel syntax-panel">
              <div className="dropdown-header">
                <span>{t.syntaxTitle}</span>
                <button
                  className="link-btn"
                  onClick={() => setShowSyntaxHelp(false)}
                >
                  {t.close}
                </button>
              </div>
              <div className="syntax-grid">
                <code>a,, b</code>
                <span>{t.opDoubleComma}</span>
                <code>a---b</code>
                <span>{t.opTripleDash}</span>
                <code>a!!!b</code>
                <span>{t.opTripleBang}</span>
                <code>name:x path:y</code>
                <span>{t.opNamePath}</span>
                <code>&amp;</code>
                <span>{t.opAnd}</span>
                <code>|</code>
                <span>{t.opOr}</span>
                <code>!</code>
                <span>{t.opNot}</span>
                <code>&quot;...&quot;</code>
                <span>{t.opPhrase}</span>
                <code>NEAR/n</code>
                <span>{t.opNear}</span>
                <code>Regex</code>
                <span>{t.opRegex}</span>
                <code>Ctrl+Alt+F / Ctrl+K / F5</code>
                <span>{t.opShortcuts}</span>
              </div>
            </div>
          )}
        </div>

        <div className="top-actions">
          <button
            className="btn btn-primary btn-icon-only"
            onClick={handleAddFolder}
            title={t.addFolder}
            aria-label={t.addFolder}
          >
            <FolderPlus size={16} />
          </button>
          <button
            className="btn"
            disabled={progress.running || roots.length === 0}
            onClick={() => api.syncIndex(null)}
            title="F5"
          >
            <RefreshCw
              size={15}
              className={progress.running ? "spin" : ""}
            />{" "}
            {t.sync}
          </button>
          <button
            className={`btn ${settings?.ocrEnabled ? "btn-ocr-on" : ""}`}
            onClick={handleToggleOcrQuick}
          >
            <ScanText size={15} />{" "}
            {settings?.ocrEnabled ? t.ocrOn : t.ocrOff}
          </button>
          <button
            className="btn"
            onClick={() => setFoldersModalOpen(true)}
          >
            <FolderCog size={15} /> {t.folders} ({roots.length})
          </button>
          <button
            className="btn btn-icon-only"
            onClick={() => setSettingsModalOpen(true)}
            title={t.settingsModalTitle}
            aria-label={t.settingsModalTitle}
          >
            <Settings size={16} />
          </button>
          <button
            className="btn btn-sm"
            onClick={() => setLang((l) => (l === "tr" ? "en" : "tr"))}
            title={lang === "tr" ? "Switch to English" : "Türkçeye geç"}
          >
            <Languages size={14} /> {lang === "tr" ? "EN" : "TR"}
          </button>
          <button
            className="btn btn-icon"
            onClick={() =>
              setTheme((th) => (th === "light" ? "dark" : "light"))
            }
            title={theme === "light" ? t.darkTheme : t.lightTheme}
          >
            {theme === "light" ? <Moon size={15} /> : <Sun size={15} />}
          </button>
        </div>
      </header>

      {/* Filter Bar */}
      <div className="filter-bar">
        <div className="category-row">
          <div className="category-pills">
            {[
              { id: "all", label: t.catAll },
              { id: "office_pdf", label: t.catOfficePdf },
              { id: "text", label: t.catText },
              { id: "data", label: t.catData },
              { id: "code", label: t.catCode },
              { id: "ebook_mindmap", label: t.catEbook },
              { id: "archive", label: t.catArchive },
              { id: "image", label: t.catImage },
            ].map((c) => {
              const cnt = countForPill(c.id);
              return (
                <button
                  key={c.id}
                  className={`pill ${category === c.id ? "active" : ""}`}
                  onClick={() => startTransition(() => setCategory(c.id))}
                >
                  {c.label}
                  {cnt !== null ? ` (${cnt.toLocaleString(localeStr)})` : ""}
                </button>
              );
            })}
          </div>
          <button
            className="btn btn-sm stats-inline-btn"
            onClick={() => setStatsModalOpen(true)}
            title={t.stats}
          >
            <BarChart3 size={14} /> {t.stats}
          </button>
        </div>

        <div className="filter-controls">
          <input
            type="text"
            className="ext-input"
            value={extension}
            onChange={(e) => setExtension(e.target.value)}
            placeholder={t.extPlaceholder}
          />

          <select
            value={sizePreset}
            onChange={(e) => startTransition(() => setSizePreset(e.target.value))}
          >
            <option value="all">{t.sizeAll}</option>
            <option value="tiny">&lt; 100 KB</option>
            <option value="small">100 KB – 1 MB</option>
            <option value="medium">1 MB – 10 MB</option>
            <option value="large">&gt; 10 MB</option>
          </select>

          <select
            value={datePreset}
            onChange={(e) => startTransition(() => setDatePreset(e.target.value))}
          >
            <option value="all">{t.dateAll}</option>
            <option value="today">{t.dateToday}</option>
            <option value="week">{t.dateWeek}</option>
            <option value="month">{t.dateMonth}</option>
            <option value="year">{t.dateYear}</option>
          </select>

          <select
            value={filterDir}
            onChange={(e) => startTransition(() => setFilterDir(e.target.value))}
          >
            <option value="all">{t.folderAll}</option>
            {roots.map((r) => (
              <option key={r.id} value={r.path}>
                {r.path}
              </option>
            ))}
          </select>

          <select
            className="search-mode-select"
            value={searchMode}
            onChange={(e) =>
              startTransition(() => setSearchMode(e.target.value as SearchMode))
            }
            title={t.modeExactFirst}
          >
            <option value="exact_first">{t.modeExactFirst}</option>
            <option value="exact_only">{t.modeExactOnly}</option>
            <option value="broad">{t.modeBroad}</option>
          </select>

          <select
            value={sortBy}
            onChange={(e) => startTransition(() => setSortBy(e.target.value))}
          >
            <option value="score_desc">{t.sortScore}</option>
            <option value="mtime_desc">{t.sortMtimeDesc}</option>
            <option value="mtime_asc">{t.sortMtimeAsc}</option>
            <option value="size_desc">{t.sortSizeDesc}</option>
            <option value="size_asc">{t.sortSizeAsc}</option>
            <option value="name_asc">{t.sortNameAsc}</option>
            <option value="name_desc">{t.sortNameDesc}</option>
          </select>

          <div className="view-switch">
            <button
              className={`btn btn-sm ${viewMode === "cards" ? "active" : ""}`}
              onClick={() => setViewMode("cards")}
              title={t.viewCards}
            >
              <LayoutList size={13} /> {t.viewCards}
            </button>
            <button
              className={`btn btn-sm ${viewMode === "table" ? "active" : ""}`}
              onClick={() => setViewMode("table")}
              title={t.viewTable}
            >
              <TableIcon size={13} /> {t.viewTable}
            </button>
          </div>

          <div className="export-group">
            <button
              className="btn btn-sm"
              disabled={records.length === 0}
              onClick={() => handleExport("txt")}
            >
              <Download size={13} /> TXT
            </button>
            <button
              className="btn btn-sm"
              disabled={records.length === 0}
              onClick={() => handleExport("csv")}
            >
              CSV
            </button>
            <button
              className="btn btn-sm"
              onClick={() => setCombineModalMode("standalone")}
              title={t.mergeModalTitle}
            >
              <Files size={13} /> {t.mergeBtn}
            </button>
          </div>
        </div>
      </div>

      {/* Saved Searches Ribbon */}
      {savedSearches.length > 0 && (
        <div className="saved-searches-bar">
          <span className="saved-bar-label">
            <Star size={12} /> {t.savedSearchesTitle}:
          </span>
          <div className="saved-chips-scroll">
            {savedSearches.map((s) => (
              <div key={s.id} className="saved-chip">
                <button
                  className="saved-chip-btn"
                  onClick={() => applySavedSearch(s)}
                  title={s.query}
                >
                  {s.name}
                </button>
                <button
                  className="saved-chip-del"
                  onClick={async () => {
                    await api.deleteSavedSearch(s.id);
                    setSavedSearches((prev) => prev.filter((x) => x.id !== s.id));
                  }}
                  title={t.clear}
                >
                  <X size={11} />
                </button>
              </div>
            ))}
          </div>
        </div>
      )}

      {toastMsg && <div className="toast-banner">{toastMsg}</div>}

      {/* Main Split Workspace */}
      <main className="workspace">
        <section
          className="results-pane"
          style={{ width: `${splitPct}%` }}
          tabIndex={0}
          onKeyDown={handleListKeyDown}
        >
          {searchResp?.queryError && (
            <div className="error-banner">{searchResp.queryError}</div>
          )}

          {searchResp && !searchResp.queryError && (
            <div className="results-summary">
              <span>
                <strong>
                  {searchResp.totalHits.toLocaleString(localeStr)}
                </strong>{" "}
                {t.matchedFiles} ({searchResp.elapsedMs} ms)
              </span>
              <div className="summary-right">
                {records.length > 0 && (
                  <button
                    className="link-btn"
                    onClick={toggleAllVisibleSelection}
                  >
                    {allSelected ? t.clearSelection : t.selectAllPage}
                  </button>
                )}
                {searchResp.ftsQuery && (
                  <code className="fts-badge">{searchResp.ftsQuery}</code>
                )}
              </div>
            </div>
          )}

          {selectedItems.length > 0 && (
            <div className="bulk-action-bar">
              <span className="bulk-count">
                {t.selectedCount(selectedItems.length)}
              </span>
              <div className="bulk-buttons">
                <button className="btn btn-sm" onClick={handleBulkCopy}>
                  <Copy size={13} /> {t.bulkCopyBtn}
                </button>
                <button className="btn btn-sm" onClick={handleBulkMove}>
                  <FolderInput size={13} /> {t.bulkMoveBtn}
                </button>
                <button className="btn btn-sm" onClick={handleBulkExportHashes}>
                  <FileSpreadsheet size={13} /> {t.bulkHashCsvBtn}
                </button>
                <button className="btn btn-sm" onClick={handleBulkExportSnippets}>
                  <FileText size={13} /> {t.bulkSnippetsBtn}
                </button>
                <button
                  className="btn btn-sm btn-primary"
                  onClick={() => setCombineModalMode("selection")}
                >
                  <Files size={13} /> {t.editMergeBtn}
                </button>
                <button
                  className="btn btn-sm"
                  onClick={() => setSelectedItems([])}
                >
                  <X size={13} /> {t.clearSelection}
                </button>
              </div>
            </div>
          )}

          {!query.trim() ? (
            <div className="onboarding-pane">
              <div className="onboarding-card">
                <Sparkles size={28} className="accent-icon" />
                <h2>{t.readyTitle}</h2>
                <div className="engine-highlight-pill">{t.fastEngineSummary}</div>
                <p>
                  {roots.length === 0
                    ? t.emptyRootsMsg
                    : t.indexedReadyMsg(
                        (status?.indexedFiles ?? 0).toLocaleString(localeStr),
                        formatBytes(status?.totalBytes ?? 0),
                        status?.dbDir ?? ""
                      )}
                </p>

                {roots.length === 0 && (
                  <button className="btn btn-primary" onClick={handleAddFolder}>
                    <FolderPlus size={16} /> {t.addFirstFolder}
                  </button>
                )}

                <div className="example-block">
                  <div className="example-title">{t.exampleTitle}</div>
                  <div className="example-chips">
                    {EXAMPLE_QUERIES.map((ex) => (
                      <button
                        key={ex}
                        className="example-chip"
                        onClick={() => {
                          setUseRegex(ex.includes("[\\s-]"));
                          setNameOnly(false);
                          applyQueryImmediate(ex);
                        }}
                      >
                        {ex}
                      </button>
                    ))}
                  </div>
                </div>
              </div>
            </div>
          ) : searching && records.length === 0 ? (
            <div className="empty-state">{t.searching}</div>
          ) : records.length === 0 && !searchResp?.queryError ? (
            <div className="empty-state">
              <p>{t.noResults(query)}</p>
              <span className="muted-text">{t.noResultsHint}</span>
            </div>
          ) : viewMode === "table" ? (
            <div className="results-table-wrap">
              <table className="results-table">
                <thead>
                  <tr>
                    <th className="th-check">
                      <input
                        type="checkbox"
                        checked={allSelected}
                        onChange={toggleAllVisibleSelection}
                      />
                    </th>
                    <th
                      className="sortable"
                      onClick={() => cycleSortCol("name_asc", "name_desc")}
                    >
                      {t.thName}
                      {sortArrow("name_asc", "name_desc")}
                    </th>
                    <th
                      className="sortable"
                      onClick={() => cycleSortCol("ext_asc", "ext_desc")}
                    >
                      {t.thExt}
                      {sortArrow("ext_asc", "ext_desc")}
                    </th>
                    <th
                      className="sortable"
                      onClick={() => cycleSortCol("path_asc", "path_desc")}
                    >
                      {t.thDir}
                      {sortArrow("path_asc", "path_desc")}
                    </th>
                    <th
                      className="sortable"
                      onClick={() => cycleSortCol("mtime_desc", "mtime_asc")}
                    >
                      {t.thDate}
                      {sortArrow("mtime_desc", "mtime_asc")}
                    </th>
                    <th
                      className="sortable"
                      onClick={() => cycleSortCol("size_desc", "size_asc")}
                    >
                      {t.thSize}
                      {sortArrow("size_desc", "size_asc")}
                    </th>
                    <th
                      className="sortable"
                      onClick={() => setSortBy("score_desc")}
                    >
                      {t.thScore}
                      {sortBy === "score_desc" ? " ↓" : ""}
                    </th>
                  </tr>
                </thead>
                <tbody>
                  {records.map((rec) => {
                    const isSelected = selectedRecord?.fid === rec.fid;
                    const checked = selectedFidSet.has(rec.fid);
                    return (
                      <tr
                        key={rec.fid}
                        className={isSelected ? "selected" : ""}
                        onClick={() => setSelectedRecord(rec)}
                        onDoubleClick={() =>
                          api.openFile(rec.file).catch((e) => alert(String(e)))
                        }
                      >
                        <td
                          className="td-check"
                          onClick={(e) => e.stopPropagation()}
                        >
                          <input
                            type="checkbox"
                            checked={checked}
                            onChange={() => toggleRecordSelection(rec)}
                          />
                        </td>
                        <td className="td-name" title={rec.name}>
                          <span className={`cat-dot cat-${rec.category}`} />
                          <span>{rec.name}</span>
                          {rec.exactMatch === false && (
                            <span className="prefix-match-badge">
                              {t.prefixMatchPill}
                            </span>
                          )}
                        </td>
                        <td className="td-ext">.{rec.ext}</td>
                        <td className="td-dir" title={rec.dir}>
                          {rec.dir}
                        </td>
                        <td className="td-date">
                          <span className="td-date-pill">
                            {formatDate(rec.lastModify, lang)}
                          </span>
                          {Boolean(rec.createdAt) && (
                            <div className="td-created-sub">
                              {t.createdAtLabel} {formatDate(rec.createdAt!, lang)}
                            </div>
                          )}
                        </td>
                        <td className="td-size">{formatBytes(rec.size)}</td>
                        <td className="td-score">{rec.score.toFixed(1)}</td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>

              {hasMore && (
                <div className="load-more-wrap">
                  <button
                    className="btn"
                    disabled={searching}
                    onClick={() =>
                      executeSearch(committedQuery, {
                        offset: records.length,
                        append: true,
                      })
                    }
                  >
                    {searching
                      ? t.loading
                      : t.loadMore(
                          records.length,
                          searchResp?.totalHits ?? 0
                        )}
                  </button>
                </div>
              )}
            </div>
          ) : (
            <div className="results-list">
              {records.map((rec) => {
                const isSelected = selectedRecord?.fid === rec.fid;
                const checked = selectedFidSet.has(rec.fid);
                return (
                  <div
                    key={rec.fid}
                    className={`result-card ${isSelected ? "selected" : ""}`}
                    onClick={() => setSelectedRecord(rec)}
                    onDoubleClick={() =>
                      api.openFile(rec.file).catch((e) => alert(String(e)))
                    }
                  >
                    <div className="result-top">
                      <div className="result-title-group">
                        <input
                          type="checkbox"
                          className="result-check"
                          checked={checked}
                          onClick={(e) => e.stopPropagation()}
                          onChange={() => toggleRecordSelection(rec)}
                        />
                        <span className={`cat-dot cat-${rec.category}`} />
                        <span className="result-name">{rec.name}</span>
                        <span className="ext-mini">.{rec.ext}</span>
                        {rec.exactMatch === false && (
                          <span className="prefix-match-badge">
                            {t.prefixMatchPill}
                          </span>
                        )}
                      </div>
                      <div className="result-metrics">
                        <span className="score-pill">
                          {rec.score.toFixed(1)}
                        </span>
                        <span>{formatBytes(rec.size)}</span>
                        <div className="date-stack">
                          <span className="date-pill" title={t.thDate}>
                            <Clock size={11} />
                            <span>
                              {t.lastModifiedLabel}{" "}
                              <strong>{formatDate(rec.lastModify, lang)}</strong>
                            </span>
                          </span>
                          {Boolean(rec.createdAt) && (
                            <span className="created-date-line">
                              {t.createdAtLabel} {formatDate(rec.createdAt!, lang)}
                            </span>
                          )}
                        </div>
                      </div>
                    </div>

                    <div className="result-path" title={rec.file}>
                      {rec.dir}
                    </div>

                    <div className="result-snipset">
                      <HighlightBySpans
                        text={rec.snipset}
                        selection={rec.selection}
                      />
                    </div>
                  </div>
                );
              })}

              {hasMore && (
                <div className="load-more-wrap">
                  <button
                    className="btn"
                    disabled={searching}
                    onClick={() =>
                      executeSearch(committedQuery, {
                        offset: records.length,
                        append: true,
                      })
                    }
                  >
                    {searching
                      ? t.loading
                      : t.loadMore(
                          records.length,
                          searchResp?.totalHits ?? 0
                        )}
                  </button>
                </div>
              )}
            </div>
          )}
        </section>

        <div
          className="split-resizer"
          onMouseDown={() => {
            draggingRef.current = true;
          }}
        />

        <section
          className="right-pane"
          style={{ width: `${100 - splitPct}%` }}
        >
          <PreviewPane
            record={selectedRecord}
            rawText={rawText}
            fragments={fragments}
            totalFragments={totalFragments}
            parsedTerms={searchResp?.parsedTerms ?? []}
            useRegex={useRegex}
            loading={previewLoading}
            lang={lang}
            t={t}
            onOpenFile={(p) =>
              api.openFile(p).catch((e) => alert(String(e)))
            }
            onRevealFile={(p) =>
              api.revealInExplorer(p).catch((e) => alert(String(e)))
            }
            onReindexFile={handleReindexFile}
            reindexing={reindexingFile}
          />
        </section>
      </main>

      {/* Dismissible Bottom Dedication Panel */}
      {showDedication && (
        <div className="bottom-dedication-bar">
          <div className="bottom-dedication-content">
            <Heart size={13} className="heart-icon" />
            <span>
              {t.dedicationBefore}
              <a
                href="https://github.com/mesutde/MimoScan"
                className="dedication-link"
                title="https://github.com/mesutde/MimoScan"
                onClick={(e) => {
                  e.preventDefault();
                  openUrl("https://github.com/mesutde/MimoScan").catch(() => {});
                }}
              >
                {t.dedicationLinkText}
              </a>
              {t.dedicationAfter}
            </span>
          </div>
          <button
            className="icon-clear"
            onClick={() => {
              setShowDedication(false);
              try {
                localStorage.setItem("anytext-dedication-dismissed", "1");
              } catch {
                // ignore
              }
            }}
            title={t.close}
          >
            <X size={14} />
          </button>
        </div>
      )}

      {/* Bottom Status Bar */}
      <footer className="status-bar">
        <button
          className="status-left status-click-btn"
          onClick={() => setLogModalOpen(true)}
        >
          <span
            className={`status-dot ${progress.running ? "busy" : "ready"}`}
          />
          <span className="phase-badge">{progress.phase}</span>
          <Activity size={13} />
          <span className="status-msg" title={progress.currentFile}>
            {progress.message}
          </span>
          <span className="log-hint">
            ({t.logsLabel}: {logs.length})
          </span>
        </button>

        <div className="status-right">
          {status && (
            <>
              <button
                className="status-db-btn"
                onClick={() => api.openFolder(status.dbDir).catch(() => {})}
                title={status.dbPath}
              >
                <Database size={13} />{" "}
                {status.indexedFiles.toLocaleString(localeStr)} {t.filesWord} (
                {formatBytes(status.totalBytes)})
              </button>
              {status.httpApiRunning && (
                <button
                  className="watch-on status-click-btn"
                  onClick={() => setSettingsModalOpen(true)}
                  title={status.httpLanUrl || status.httpApiUrl}
                >
                  {t.apiOn}
                </button>
              )}
              <span className={status.ocrEnabled ? "watch-on" : "watch-off"}>
                OCR: {status.ocrEnabled ? status.ocrEngine : "Off"}
              </span>
              <span className={status.watcherActive ? "watch-on" : "watch-off"}>
                {status.watcherActive ? t.watchOn : t.watchOff}
              </span>
            </>
          )}
        </div>
      </footer>

      <FoldersModal
        open={foldersModalOpen}
        onClose={() => setFoldersModalOpen(false)}
        roots={roots}
        dbDir={status?.dbDir ?? ""}
        dbPath={status?.dbPath ?? ""}
        dbFileBytes={status?.dbFileBytes ?? 0}
        syncRunning={progress.running}
        lang={lang}
        t={t}
        onAddFolder={handleAddFolder}
        onToggleRoot={async (id, enabled) => {
          await api.toggleIndexRoot(id, enabled);
          refreshMetadata();
        }}
        onRemoveRoot={async (id) => {
          await api.removeIndexRoot(id);
          refreshMetadata();
        }}
        onSyncRoot={(path) => api.syncIndex(path)}
        onOpenDbDir={(dir) =>
          api.openFolder(dir).catch((e) => alert(String(e)))
        }
      />

      {settings && (
        <SettingsModal
          open={settingsModalOpen}
          onClose={() => setSettingsModalOpen(false)}
          settings={settings}
          httpApiRunning={status?.httpApiRunning ?? false}
          httpApiUrl={status?.httpApiUrl ?? ""}
          httpLanUrl={status?.httpLanUrl ?? ""}
          detectedLanIp={status?.detectedLanIp ?? ""}
          detectedLanIps={status?.detectedLanIps ?? []}
          availableOcrEngines={status?.availableOcrEngines ?? []}
          t={t}
          onSaveSettings={async (next) => {
            await api.updateSettings(next);
            setSettings(next);
            await refreshMetadata();
            showToast(t.settingsSavedToast);
          }}
        />
      )}

      <StatsModal
        open={statsModalOpen}
        onClose={() => setStatsModalOpen(false)}
        onSyncNow={() => api.syncIndex(null)}
        syncRunning={progress.running}
        lang={lang}
        t={t}
      />

      <SyncLogModal
        open={logModalOpen}
        onClose={() => setLogModalOpen(false)}
        progress={progress}
        logs={logs}
        lang={lang}
        t={t}
        onClearLogs={async () => {
          await api.clearIndexLogs();
          setLogs([]);
        }}
        onCancelSync={() => api.cancelSync()}
      />

      <CombineExportModal
        open={combineModalMode !== "closed"}
        onClose={() => setCombineModalMode("closed")}
        items={
          combineModalMode === "selection" ? selectedItems : standaloneMergeItems
        }
        onChangeItems={(next) => {
          if (combineModalMode === "selection") {
            setSelectedItems(next);
          } else {
            setStandaloneMergeItems(next);
          }
        }}
        t={t}
        onDoneToast={showToast}
      />
    </div>
  );
}

export default App;
