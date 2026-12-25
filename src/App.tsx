import React, {
  startTransition,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { listen } from "@tauri-apps/api/event";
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
  Square,
  Star,
  Sun,
  Table as TableIcon,
  X,
} from "lucide-react";
import { api } from "./api";
import { CombineExportModal,
  type MergeListItem,
} from "./components/CombineExportModal";
import { ConfirmDialog } from "./components/ConfirmDialog";
import { FoldersModal } from "./components/FoldersModal";
import { IndexMaintenanceModal } from "./components/IndexMaintenanceModal";
import { IndexMenu } from "./components/IndexMenu";
import { HighlightBySpans } from "./components/HighlightText";
import { formatBytes, formatDate, PreviewPane } from "./components/PreviewPane";
import { SettingsModal } from "./components/SettingsModal";
import { StatsModal } from "./components/StatsModal";
import { SyncLogModal } from "./components/SyncLogModal";
import { detectDefaultLang, type Lang, TRANSLATIONS } from "./i18n";
import { filterSearchRecords } from "./utils/searchFilter";
import { findOverlappingRoots } from "./utils/paths";
import { localizeBackendMessage } from "./utils/backendMessages";
import { checkForUpdate } from "./utils/updater";
import type {
  AppSettings,
  EngineStatus,
  FragmentHit,
  IndexInfo,
  IndexLogEntry,
  IndexProgressEvent,
  IndexRoot,
  RawTextResponse,
  SavedSearch,
  SearchHistoryItem,
  SearchMode,
  SearchProgressEvent,
  SearchResponse,
  SearchResultRecord,
  SearchScope,
  SearchSuggestion,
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

type SearchOverrides = {
  useRegex?: boolean;
  nameOnly?: boolean;
  searchMode?: SearchMode;
  fileCategory?: string;
  extension?: string;
  sizePreset?: string;
  datePreset?: string;
  filterDir?: string;
  sortBy?: string;
  indexScope?: SearchScope;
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
  const [indexes, setIndexes] = useState<IndexInfo[]>([]);
  const [searchScope, setSearchScope] = useState<SearchScope>("active");
  const [indexBusy, setIndexBusy] = useState(false);
  const [indexBusyMsg, setIndexBusyMsg] = useState<string | null>(null);

  const [searchResp, setSearchResp] = useState<SearchResponse | null>(null);
  const [records, setRecords] = useState<SearchResultRecord[]>([]);
  const [searching, setSearching] = useState(false);
  const [searchProgress, setSearchProgress] =
    useState<SearchProgressEvent | null>(null);
  const [searchCancelling, setSearchCancelling] = useState(false);
  const [cancelling, setCancelling] = useState(false);
  const [resultFilter, setResultFilter] = useState("");
  const [suggestions, setSuggestions] = useState<SearchSuggestion[]>([]);
  const [suggestionsOpen, setSuggestionsOpen] = useState(false);
  const [suggestionIndex, setSuggestionIndex] = useState(-1);
  const [appConfirm, setAppConfirm] = useState<{
    title: string;
    message: string;
    warning?: string | null;
    confirmLabel: string;
    onConfirm: () => void | Promise<void>;
  } | null>(null);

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
  const [maintenanceModalOpen, setMaintenanceModalOpen] = useState(false);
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

  const [theme, setTheme] = useState<"light" | "dark">(() => {
    try {
      const savedTheme =
        localStorage.getItem("mimoscan-theme") ??
        localStorage.getItem("anytext-theme");
      return savedTheme === "dark" ? "dark" : "light";
    } catch {
      return "light";
    }
  });

  const requestCounterRef = useRef(0);
  const rollbackAddedRootsRef = useRef<string[]>([]);
  const rollbackPreservedRootsRef = useRef<string[]>([]);
  const cancelInFlightRef = useRef(false);
  const searchInputRef = useRef<HTMLInputElement | null>(null);
  const resultFilterRef = useRef<HTMLInputElement | null>(null);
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
      localStorage.setItem("mimoscan-theme", theme);
    } catch {
      // ignore
    }
  }, [theme]);

  useEffect(() => {
    document.title = t.appTitle;
    try {
      localStorage.setItem("mimoscan-lang", lang);
    } catch {
      // ignore
    }
    api.setUiLanguage(lang).catch(() => {});
  }, [lang, t.appTitle]);

  const refreshMetadata = useCallback(async () => {
    try {
      const [st, rts, cfg, hist, initLogs, saved, idxList] = await Promise.all([
        api.isSearchEngineStarted(),
        api.listIndexRoots(),
        api.getSettings(),
        api.getSearchHistory(15),
        api.getIndexLogs(),
        api.listSavedSearches(),
        api.listIndexes(),
      ]);
      setStatus(st);
      setProgress(st.progress);
      setRoots(rts);
      setSettings(cfg);
      setHistory(hist);
      setLogs(initLogs);
      setSavedSearches(saved);
      setIndexes(idxList);
    } catch (err) {
      console.error(err);
    }
  }, []);

  useEffect(() => {
    refreshMetadata();
    let lastProgressUi = 0;
    let pendingProgress: IndexProgressEvent | null = null;
    let progressTimer: number | null = null;

    const flushProgress = () => {
      progressTimer = null;
      if (pendingProgress) {
        const ev = pendingProgress;
        pendingProgress = null;
        lastProgressUi = Date.now();
        setProgress(ev);
      }
    };

    const unlistenProg = listen<IndexProgressEvent>(
      "index-progress",
      (event) => {
        const ev = event.payload;
        if (!ev.running) {
          if (progressTimer !== null) {
            window.clearTimeout(progressTimer);
            progressTimer = null;
          }
          pendingProgress = null;
          lastProgressUi = Date.now();
          setProgress(ev);
          if (!cancelInFlightRef.current) {
            rollbackAddedRootsRef.current = [];
            rollbackPreservedRootsRef.current = [];
          }
          if (ev.phase === "Idle") refreshMetadata();
          return;
        }
        // Yüksek hızlı ilerleme olaylarını arayüzü kilitlememesi için sınırla
        const now = Date.now();
        if (now - lastProgressUi >= 180) {
          lastProgressUi = now;
          setProgress(ev);
        } else {
          pendingProgress = ev;
          if (progressTimer === null) {
            progressTimer = window.setTimeout(
              flushProgress,
              180 - (now - lastProgressUi)
            );
          }
        }
      }
    );

    let logBuffer: IndexLogEntry[] = [];
    let logTimer: number | null = null;
    const flushLogs = () => {
      logTimer = null;
      if (logBuffer.length === 0) return;
      const batch = logBuffer;
      logBuffer = [];
      setLogs((prev) => {
        const next = [...prev, ...batch];
        return next.length > 600 ? next.slice(next.length - 600) : next;
      });
    };
    const unlistenLog = listen<IndexLogEntry>("index-log", (event) => {
      logBuffer.push(event.payload);
      if (logTimer === null) {
        logTimer = window.setTimeout(flushLogs, 250);
      }
    });
    const unlistenFocus = listen("focus-search", () => {
      searchInputRef.current?.focus();
      searchInputRef.current?.select();
    });
    const unlistenSearchProg = listen<SearchProgressEvent>(
      "search-progress",
      (event) => {
        setSearchProgress(event.payload);
      }
    );

    return () => {
      if (progressTimer !== null) window.clearTimeout(progressTimer);
      if (logTimer !== null) window.clearTimeout(logTimer);
      unlistenProg.then((u) => u()).catch(() => {});
      unlistenLog.then((u) => u()).catch(() => {});
      unlistenFocus.then((u) => u()).catch(() => {});
      unlistenSearchProg.then((u) => u()).catch(() => {});
    };
  }, [refreshMetadata]);

  useEffect(() => {
    if (!import.meta.env.PROD) return;
    const timer = window.setTimeout(async () => {
      try {
        const info = await checkForUpdate();
        if (info) showToast(t.updateAvailableToast(info.version));
      } catch {
        // Çevrimdışı veya güncelleme sunucusu yok: sessizce yut
      }
    }, 10000);
    return () => window.clearTimeout(timer);
  }, [showToast, t]);

  useEffect(() => {
    const onGlobalKey = (e: KeyboardEvent) => {
      if (
        (e.ctrlKey || e.metaKey) &&
        e.shiftKey &&
        e.key.toLowerCase() === "f"
      ) {
        e.preventDefault();
        resultFilterRef.current?.focus();
        resultFilterRef.current?.select();
      } else if ((e.ctrlKey || e.metaKey) && (e.key === "k" || e.key === "f")) {
        e.preventDefault();
        searchInputRef.current?.focus();
        searchInputRef.current?.select();
      } else if (e.key === "F5") {
        e.preventDefault();
        if (!progress.running && roots.length > 0) {
          rollbackAddedRootsRef.current = [];
          rollbackPreservedRootsRef.current = [];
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
      opts?: {
        offset?: number;
        append?: boolean;
        recordHistory?: boolean;
        overrides?: SearchOverrides;
      }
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
      const ov = opts?.overrides;
      setSearching(true);
      setSearchProgress(null);
      setSearchCancelling(false);
      try {
        const res = await api.search({
          query: trimmed,
          limit: 100,
          offset: opts?.offset ?? 0,
          fileCategory: ov?.fileCategory ?? category,
          extension: (ov?.extension ?? extension).trim() || undefined,
          sizePreset: ov?.sizePreset ?? sizePreset,
          datePreset: ov?.datePreset ?? datePreset,
          filterDir: ov?.filterDir ?? filterDir,
          sortBy: ov?.sortBy ?? sortBy,
          requestId: reqId,
          recordHistory: opts?.recordHistory ?? false,
          useRegex: ov?.useRegex ?? useRegex,
          nameOnly: ov?.nameOnly ?? nameOnly,
          searchMode: ov?.searchMode ?? searchMode,
          indexScope: ov?.indexScope ?? searchScope,
        });

        if (reqId !== requestCounterRef.current) return;

        if (res.cancelled) {
          showToast(t.searchCancelledToast);
          return;
        }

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
          setSearchProgress(null);
          setSearchCancelling(false);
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
      searchScope,
      showToast,
      t,
    ]
  );

  const handleCancelSearch = async () => {
    if (searchCancelling) return;
    setSearchCancelling(true);
    try {
      await api.cancelSearch();
    } catch (err) {
      console.error(err);
      setSearchCancelling(false);
    }
  };

  const submitSearch = (
    rawQuery?: string,
    overrides?: SearchOverrides,
    recordHistory = true
  ) => {
    const text = (rawQuery ?? query).trim();
    if (!text) return;
    setSuggestionsOpen(false);
    setSuggestionIndex(-1);
    setShowHistory(false);
    setShowPresets(false);
    setShowSyntaxHelp(false);
    setCommittedQuery(text);
    executeSearch(
      text,
      { offset: 0, append: false, recordHistory, overrides }
    );
  };

  const applyQueryImmediate = (val: string) => {
    setQuery(val);
    const trimmed = val.trim();
    if (!trimmed) {
      setCommittedQuery("");
      setSearchResp(null);
      setRecords([]);
      setSelectedRecord(null);
      setRawText(null);
      setFragments([]);
      setResultFilter("");
      return;
    }
    setCommittedQuery(trimmed);
  };

  const chooseSuggestion = (text: string) => {
    setSuggestionsOpen(false);
    setSuggestionIndex(-1);
    setShowPresets(false);
    setShowHistory(false);
    setShowSyntaxHelp(false);
    applyQueryImmediate(text);
    submitSearch(text);
    searchInputRef.current?.focus();
  };

  useEffect(() => {
    if (!suggestionsOpen) return;
    let cancelled = false;
    const timer = window.setTimeout(async () => {
      try {
        const items = await api.getSearchSuggestions(query.trim(), 8);
        if (!cancelled) {
          setSuggestions(items);
          setSuggestionIndex(-1);
        }
      } catch {
        if (!cancelled) setSuggestions([]);
      }
    }, 140);
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [query, suggestionsOpen]);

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

  const clearRollbackTracking = () => {
    rollbackAddedRootsRef.current = [];
    rollbackPreservedRootsRef.current = [];
  };

  const handleAddFolder = async () => {
    if (indexBusy) return;
    const picked = await api.pickFolder();
    if (!picked) return;
    try {
      const before = await api.listIndexRoots();
      const overlap = findOverlappingRoots(picked, before);
      const addFolder = async () => {
        clearRollbackTracking();
        await api.addIndexRoot(picked, true);
        await refreshMetadata();
      };
      if (overlap.parents.length > 0) {
        setAppConfirm({
          title: t.overlapFolderTitle,
          message: t.overlapFolderBody(overlap.parents.join(", ")),
          confirmLabel: t.overlapAcceptBtn,
          onConfirm: addFolder,
        });
        return;
      }
      await addFolder();
    } catch (err) {
      showToast(String(err));
    }
  };

  const handleAddRootPath = async (path: string) => {
    try {
      const before = await api.listIndexRoots();
      const existed = before.some(
        (r) => r.path.toLowerCase() === path.toLowerCase()
      );
      const root = await api.addIndexRoot(path, true);
      if (existed) {
        clearRollbackTracking();
      } else {
        rollbackAddedRootsRef.current = [root.path];
        rollbackPreservedRootsRef.current = before.map((r) => r.path);
      }
      await refreshMetadata();
    } catch (err) {
      showToast(String(err));
    }
  };

  const handleAddAllDrives = async () => {
    try {
      const before = await api.listIndexRoots();
      const beforeLower = new Set(before.map((r) => r.path.toLowerCase()));
      const drives = await api.listSystemDrives();
      const newlyAdded: string[] = [];
      for (const d of drives) {
        const root = await api.addIndexRoot(d.path, false);
        if (!beforeLower.has(root.path.toLowerCase())) {
          newlyAdded.push(root.path);
        }
      }
      rollbackAddedRootsRef.current = newlyAdded;
      rollbackPreservedRootsRef.current = before.map((r) => r.path);
      await refreshMetadata();
      if (drives.length > 0) {
        await api.syncIndex(null);
      }
    } catch (err) {
      showToast(String(err));
    }
  };

  const handleStartSyncAll = async () => {
    if (indexBusy) return;
    clearRollbackTracking();
    try {
      await api.syncIndex(null);
    } catch (err) {
      showToast(String(err));
    }
  };

  const handleCancelIndexing = async () => {
    if (cancelling) return;
    cancelInFlightRef.current = true;
    setCancelling(true);
    try {
      const res = await api.cancelSyncAndRollback(
        rollbackAddedRootsRef.current,
        rollbackPreservedRootsRef.current
      );
      if (!res.cancelled) {
        showToast(t.alreadyFinishedToast);
      } else if (res.removedFiles > 0 || res.removedRoots > 0) {
        showToast(t.rollbackDoneToast(res.removedRoots, res.removedFiles));
      } else {
        showToast(t.syncCancelledToast);
      }
    } catch (err) {
      showToast(String(err));
    } finally {
      cancelInFlightRef.current = false;
      clearRollbackTracking();
      setCancelling(false);
      await refreshMetadata();
    }
  };

  const resetSearchForIndexChange = () => {
    // Devam eden arama yanıtlarını geçersiz kıl
    requestCounterRef.current += 1;
    cancelInFlightRef.current = false;
    clearRollbackTracking();
    setQuery("");
    setCommittedQuery("");
    setSearchResp(null);
    setRecords([]);
    setSearching(false);
    setSearchProgress(null);
    setSearchCancelling(false);
    setSelectedRecord(null);
    setSelectedItems([]);
    setRawText(null);
    setFragments([]);
    setTotalFragments(0);
    setPreviewLoading(false);
    setResultFilter("");
    setSuggestions([]);
    setSuggestionsOpen(false);
    setSuggestionIndex(-1);
    setShowHistory(false);
    setShowPresets(false);
    setShowSavePopover(false);
    setFoldersModalOpen(false);
    setMaintenanceModalOpen(false);
    setStatsModalOpen(false);
    setCombineModalMode("closed");
    setStandaloneMergeItems([]);
  };

  const rerunSearchForScope = (nextScope: SearchScope) => {
    if (!committedQuery.trim()) return;
    executeSearch(committedQuery, {
      offset: 0,
      append: false,
      overrides: { indexScope: nextScope },
    });
  };

  const handleSelectAllIndexes = () => {
    if (indexBusy || searchScope === "all") return;
    setSearchScope("all");
    rerunSearchForScope("all");
  };

  const handleSelectIndex = async (id: string) => {
    if (indexBusy) return;
    const active = indexes.find((ix) => ix.active) ?? null;
    if (active?.id === id) {
      if (searchScope !== "active") {
        setSearchScope("active");
        rerunSearchForScope("active");
      }
      return;
    }
    const target = indexes.find((ix) => ix.id === id);
    setIndexBusy(true);
    setIndexBusyMsg(t.indexSwitching);
    try {
      const updated = await api.switchIndex(id);
      setIndexes(updated);
      setSearchScope("active");
      resetSearchForIndexChange();
      await refreshMetadata();
      if (target) showToast(t.indexSwitchedToast(target.name));
    } catch (err) {
      showToast(String(err));
      await refreshMetadata();
    } finally {
      setIndexBusy(false);
      setIndexBusyMsg(null);
    }
  };

  const handleCreateIndex = async (name: string) => {
    if (indexBusy) throw t.indexSwitching;
    setIndexBusy(true);
    setIndexBusyMsg(t.indexSwitching);
    try {
      const updated = await api.createIndex(name);
      setIndexes(updated);
      setSearchScope("active");
      resetSearchForIndexChange();
      await refreshMetadata();
      showToast(t.indexCreatedToast(name.trim()));
    } catch (err) {
      // Hata mesajı IndexMenu içindeki oluşturma formunda gösterilir.
      await refreshMetadata().catch(() => {});
      throw String(err);
    } finally {
      setIndexBusy(false);
      setIndexBusyMsg(null);
    }
  };

  const handleDeleteActiveIndex = () => {
    if (indexBusy) return;
    const active = indexes.find((ix) => ix.active) ?? null;
    if (!active) return;
    const target = active;
    setAppConfirm({
      title: t.indexDeleteTitle(target.name),
      message: t.indexDeleteMessage(
        target.name,
        target.fileCount,
        formatBytes(target.totalBytes)
      ),
      warning: t.indexDeleteWarning,
      confirmLabel: t.indexDeleteBtn,
      onConfirm: async () => {
        setIndexBusy(true);
        setIndexBusyMsg(t.indexDeleting);
        try {
          await api.deleteIndex(target.id);
          setSearchScope("active");
          resetSearchForIndexChange();
          await refreshMetadata();
          showToast(t.indexDeletedToast(target.name));
        } catch (err) {
          showToast(String(err));
          await refreshMetadata();
        } finally {
          setIndexBusy(false);
          setIndexBusyMsg(null);
        }
      },
    });
  };

  const handleToggleOcrQuick = async () => {
    if (!settings) return;
    const next = { ...settings, ocrEnabled: !settings.ocrEnabled };
    await api.updateSettings(next);
    setSettings(next);
    await refreshMetadata();
    if (next.ocrEnabled && roots.length > 0 && !progress.running) {
      clearRollbackTracking();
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
      showToast(String(err));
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
      showToast(String(err));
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
      showToast(String(err));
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
    submitSearch(s.query, {
      useRegex: s.useRegex,
      nameOnly: s.nameOnly,
      fileCategory: s.fileCategory || "all",
      extension: s.extension || "",
      sizePreset: s.sizePreset || "all",
      datePreset: s.datePreset || "all",
      filterDir: s.filterDir || "all",
      sortBy: s.sortBy || "score_desc",
    });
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
    const visibleRecords = filterSearchRecords(
      records,
      resultFilter,
      lang === "tr" ? "tr-TR" : "en-US"
    );
    if (allSelected) {
      const visibleFids = new Set(visibleRecords.map((r) => r.fid));
      setSelectedItems((prev) =>
        prev.filter((i) => !i.fid || !visibleFids.has(i.fid))
      );
    } else {
      setSelectedItems((prev) => {
        const existingPaths = new Set(prev.map((i) => i.path));
        const additions: MergeListItem[] = visibleRecords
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
      showToast(String(err));
    }
  };

  const handleBulkMove = async () => {
    if (selectedItems.length === 0) return;
    const dest = await api.pickFolder(t.bulkMoveBtn);
    if (!dest) return;
    const paths = selectedItems.map((r) => r.path);
    const count = selectedItems.length;
    setAppConfirm({
      title: t.bulkMoveBtn,
      message: t.bulkMoveConfirm(count, dest),
      confirmLabel: t.bulkMoveBtn,
      onConfirm: async () => {
        try {
          const moved = await api.moveFilesToDir(paths, dest);
          setSelectedItems([]);
          showToast(t.bulkMovedToast(moved));
          await refreshMetadata();
          await executeSearch(query, { offset: 0, append: false });
        } catch (err) {
          showToast(String(err));
        }
      },
    });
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
      showToast(String(err));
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
      showToast(String(err));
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
      api.openFile(selectedRecord.file).catch((err) => showToast(String(err)));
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
  const filteredRecords = filterSearchRecords(records, resultFilter, localeStr);
  const resultFilterActive = resultFilter.trim().length > 0;
  const hasMore =
    searchResp !== null && records.length < searchResp.totalHits;
  const allSelected =
    filteredRecords.length > 0 &&
    filteredRecords.every((r) => selectedFidSet.has(r.fid));
  const versionStr = status?.version || __APP_VERSION__;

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
              role="combobox"
              aria-expanded={suggestionsOpen && suggestions.length > 0}
              aria-controls="search-suggestions"
              aria-autocomplete="list"
              aria-activedescendant={
                suggestionIndex >= 0
                  ? `search-suggestion-${suggestionIndex}`
                  : undefined
              }
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              onFocus={() => setSuggestionsOpen(true)}
              onBlur={() => setSuggestionsOpen(false)}
              onKeyDown={(e) => {
                if (suggestionsOpen && suggestions.length > 0) {
                  if (e.key === "ArrowDown") {
                    e.preventDefault();
                    setSuggestionIndex(
                      (i) => (i + 1) % suggestions.length
                    );
                    return;
                  }
                  if (e.key === "ArrowUp") {
                    e.preventDefault();
                    setSuggestionIndex(
                      (i) => (i - 1 + suggestions.length) % suggestions.length
                    );
                    return;
                  }
                  if (
                    e.key === "Enter" &&
                    suggestionIndex >= 0 &&
                    suggestionIndex < suggestions.length
                  ) {
                    e.preventDefault();
                    chooseSuggestion(suggestions[suggestionIndex].text);
                    return;
                  }
                }
                if (e.key === "Enter") {
                  e.preventDefault();
                  submitSearch();
                } else if (e.key === "Escape") {
                  setSuggestionsOpen(false);
                  setSuggestionIndex(-1);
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
                  setSuggestionsOpen(false);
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
            <button
              type="button"
              className="btn btn-primary btn-sm search-submit-btn"
              onClick={() => submitSearch()}
              disabled={!query.trim()}
              title={t.searchBtn}
              aria-label={t.searchBtn}
            >
              <Search size={13} /> {t.searchBtn}
            </button>
          </div>

          {suggestionsOpen && suggestions.length > 0 && (
            <div
              className="dropdown-panel suggestions-panel"
              id="search-suggestions"
              role="listbox"
              aria-label={t.suggestionsTitle}
            >
              {suggestions.map((s, idx) => (
                <button
                  key={`${s.kind}-${s.text}-${idx}`}
                  id={`search-suggestion-${idx}`}
                  type="button"
                  role="option"
                  aria-selected={idx === suggestionIndex}
                  className={`dropdown-item suggestion-item ${
                    idx === suggestionIndex ? "active" : ""
                  }`}
                  onMouseEnter={() => setSuggestionIndex(idx)}
                  onMouseDown={(e) => {
                    e.preventDefault();
                    chooseSuggestion(s.text);
                  }}
                >
                  <span className={`suggestion-kind kind-${s.kind}`}>
                    {s.kind === "smart"
                      ? t.suggestionKindSmart
                      : s.kind === "history"
                      ? t.suggestionKindHistory
                      : s.kind === "saved"
                      ? t.suggestionKindSaved
                      : t.suggestionKindFile}
                  </span>
                  <span className="suggestion-text">{s.text}</span>
                  {s.detail && (
                    <span className="suggestion-detail">{s.detail}</span>
                  )}
                </button>
              ))}
            </div>
          )}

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
                    submitSearch(p.token, { useRegex: false, nameOnly: false });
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
                      submitSearch(item.query);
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
          <IndexMenu
            indexes={indexes}
            scope={searchScope}
            activeIndex={indexes.find((ix) => ix.active) ?? null}
            busy={indexBusy}
            busyLabel={indexBusyMsg}
            t={t}
            onSelectAll={handleSelectAllIndexes}
            onSelectIndex={handleSelectIndex}
            onCreate={handleCreateIndex}
            onDelete={handleDeleteActiveIndex}
          />
          <button
            className="btn btn-primary btn-icon-only"
            onClick={handleAddFolder}
            disabled={indexBusy}
            title={t.addFolder}
            aria-label={t.addFolder}
          >
            <FolderPlus size={16} />
          </button>
          <button
            className="btn"
            disabled={progress.running || roots.length === 0 || indexBusy}
            onClick={handleStartSyncAll}
            title="F5"
          >
            <RefreshCw
              size={15}
              className={progress.running ? "spin" : ""}
            />{" "}
            {t.sync}
          </button>
          {progress.running && (
            <button
              className="btn btn-danger"
              onClick={handleCancelIndexing}
              disabled={cancelling}
              title={t.cancelIndexing}
            >
              {cancelling ? (
                <RefreshCw size={15} className="spin" />
              ) : (
                <Square size={14} />
              )}{" "}
              {cancelling ? t.cancelling : t.cancelIndexing}
            </button>
          )}
          <button
            className={`btn ${settings?.ocrEnabled ? "btn-ocr-on" : ""}`}
            onClick={handleToggleOcrQuick}
          >
            <ScanText size={15} />{" "}
            {settings?.ocrEnabled ? t.ocrOn : t.ocrOff}
          </button>
          <button
            className="btn"
            disabled={indexBusy}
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

          {searchResp && !searchResp.queryError && records.length > 0 && (
            <div className="results-filter-bar">
              <Search size={13} className="results-filter-icon" />
              <input
                ref={resultFilterRef}
                type="text"
                className="results-filter-input"
                value={resultFilter}
                onChange={(e) => setResultFilter(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === "Escape") {
                    setResultFilter("");
                    (e.target as HTMLInputElement).blur();
                  }
                }}
                placeholder={t.resultsFilterPlaceholder}
                aria-label={t.resultsFilterPlaceholder}
              />
              {resultFilter && (
                <button
                  type="button"
                  className="icon-clear"
                  onClick={() => {
                    setResultFilter("");
                    resultFilterRef.current?.focus();
                  }}
                  title={t.clear}
                  aria-label={t.clear}
                >
                  <X size={13} />
                </button>
              )}
              {resultFilterActive && (
                <span className="results-filter-count">
                  {t.resultFilterCount(
                    filteredRecords.length,
                    records.length
                  )}
                </span>
              )}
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
                  <div className="onboarding-actions">
                    <button className="btn btn-primary" onClick={handleAddFolder}>
                      <FolderPlus size={16} /> {t.addFirstFolder}
                    </button>
                    <button
                      className="btn"
                      onClick={() => setFoldersModalOpen(true)}
                    >
                      <FolderCog size={16} /> {t.indexWholePcBtn}
                    </button>
                  </div>
                )}

                <div className="example-block">
                  <div className="example-title">{t.exampleTitle}</div>
                  <div className="example-chips">
                    {EXAMPLE_QUERIES.map((ex) => (
                      <button
                        key={ex}
                        className="example-chip"
                        onClick={() => {
                          const regexFlag = ex.includes("[\\s-]");
                          setUseRegex(regexFlag);
                          setNameOnly(false);
                          applyQueryImmediate(ex);
                          submitSearch(ex, {
                            useRegex: regexFlag,
                            nameOnly: false,
                          });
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
          ) : resultFilterActive && filteredRecords.length === 0 ? (
            <div className="empty-state">
              <p>{t.resultFilterEmpty}</p>
              <button
                className="btn btn-sm"
                onClick={() => {
                  setResultFilter("");
                  resultFilterRef.current?.focus();
                }}
              >
                {t.clear}
              </button>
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
                  {filteredRecords.map((rec) => {
                    const isSelected = selectedRecord?.fid === rec.fid;
                    const checked = selectedFidSet.has(rec.fid);
                    return (
                      <tr
                        key={rec.fid}
                        className={isSelected ? "selected" : ""}
                        onClick={() => setSelectedRecord(rec)}
                        onDoubleClick={() =>
                          api.openFile(rec.file).catch((e) => showToast(String(e)))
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
                          {searchScope === "all" && rec.indexName && (
                            <span
                              className="index-source-badge"
                              title={`${t.indexMenuTitle}: ${rec.indexName}`}
                            >
                              {rec.indexName}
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
              {filteredRecords.map((rec) => {
                const isSelected = selectedRecord?.fid === rec.fid;
                const checked = selectedFidSet.has(rec.fid);
                return (
                  <div
                    key={rec.fid}
                    className={`result-card ${isSelected ? "selected" : ""}`}
                    onClick={() => setSelectedRecord(rec)}
                    onDoubleClick={() =>
                      api.openFile(rec.file).catch((e) => showToast(String(e)))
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
                        {searchScope === "all" && rec.indexName && (
                          <span
                            className="index-source-badge"
                            title={`${t.indexMenuTitle}: ${rec.indexName}`}
                          >
                            {rec.indexName}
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
              api.openFile(p).catch((e) => showToast(String(e)))
            }
            onRevealFile={(p) =>
              api.revealInExplorer(p).catch((e) => showToast(String(e)))
            }
            onReindexFile={handleReindexFile}
            reindexing={reindexingFile}
          />
        </section>
      </main>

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
            {localizeBackendMessage(progress.message, lang)}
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

      {searching && query.trim() && (
        <div
          className="search-progress-overlay"
          role="status"
          aria-live="polite"
        >
          <div className="search-progress-card">
            <div className="search-progress-title">
              <Search size={17} /> {t.searching}
            </div>
            <div
              className="search-progress-bar"
              role="progressbar"
              aria-label={t.searching}
              aria-valuemin={0}
              aria-valuemax={searchProgress?.total || undefined}
              aria-valuenow={
                searchProgress && searchProgress.total > 0
                  ? searchProgress.scanned
                  : undefined
              }
            >
              {searchProgress && searchProgress.total > 0 ? (
                <div
                  className="search-progress-bar-fill determinate"
                  style={{
                    width: `${Math.max(
                      4,
                      Math.min(
                        100,
                        Math.round(
                          (searchProgress.scanned / searchProgress.total) * 100
                        )
                      )
                    )}%`,
                  }}
                />
              ) : (
                <div className="search-progress-bar-fill" />
              )}
            </div>
            <div className="search-progress-hint">
              {searchProgress && searchProgress.total > 0
                ? t.searchingProgressDetail(
                    searchProgress.scanned,
                    searchProgress.total,
                    searchProgress.matched
                  )
                : t.searchingProgressHint}
            </div>
            <div className="search-progress-actions">
              <button
                type="button"
                className="btn btn-danger btn-sm"
                onClick={handleCancelSearch}
                disabled={searchCancelling}
              >
                <Square size={12} />{" "}
                {searchCancelling ? t.cancelling : t.cancelIndexing}
              </button>
            </div>
          </div>
        </div>
      )}

      <ConfirmDialog
        open={appConfirm !== null}
        title={appConfirm?.title ?? ""}
        message={appConfirm?.message ?? ""}
        warning={appConfirm?.warning ?? null}
        confirmLabel={appConfirm?.confirmLabel ?? ""}
        cancelLabel={t.cancel}
        icon={<HelpCircle size={20} />}
        onCancel={() => setAppConfirm(null)}
        onConfirm={async () => {
          const action = appConfirm?.onConfirm;
          setAppConfirm(null);
          if (action) await action();
        }}
      />

      <FoldersModal
        open={foldersModalOpen}
        onClose={() => setFoldersModalOpen(false)}
        roots={roots}
        dbDir={status?.dbDir ?? ""}
        dbPath={status?.dbPath ?? ""}
        dbFileBytes={status?.dbFileBytes ?? 0}
        syncRunning={progress.running}
        progressMessage={localizeBackendMessage(progress.message, lang)}
        cancelling={cancelling}
        onCancelIndexing={handleCancelIndexing}
        lang={lang}
        t={t}
        onAddFolder={handleAddFolder}
        onAddRootPath={handleAddRootPath}
        onAddAllDrives={handleAddAllDrives}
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
          api.openFolder(dir).catch((e) => showToast(String(e)))
        }
        onOpenMaintenance={() => setMaintenanceModalOpen(true)}
      />

      <IndexMaintenanceModal
        open={maintenanceModalOpen}
        onClose={() => setMaintenanceModalOpen(false)}
        roots={roots}
        syncRunning={progress.running}
        dbDir={status?.dbDir ?? ""}
        dbPath={status?.dbPath ?? ""}
        dbFileBytes={status?.dbFileBytes ?? 0}
        lang={lang}
        t={t}
        onAfterChange={refreshMetadata}
        onOpenDbDir={(dir) =>
          api.openFolder(dir).catch((e) => showToast(String(e)))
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
        onSyncNow={handleStartSyncAll}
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
        onCancelSync={handleCancelIndexing}
        cancelling={cancelling}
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
