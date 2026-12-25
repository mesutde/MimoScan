import { invoke } from "@tauri-apps/api/core";
import { open, save } from "@tauri-apps/plugin-dialog";
import type {
  AppSettings,
  BackupInfo,
  BackupResult,
  DriveInfo,
  EngineStatus,
  GetFragmentResponse,
  IntegrityReport,
  OptimizeResult,
  IndexInfo,
  IndexLogEntry,
  IndexRoot,
  IndexStatsReport,
  MergeExportResult,
  PdfPagePreview,
  RawTextResponse,
  RebuildResult,
  RestoreResult,
  RollbackResult,
  RuleTestResult,
  SavedSearch,
  ScanPreviewReport,
  SearchHistoryItem,
  SearchSuggestion,
  SearchRequest,
  SearchResponse,
  SearchResultRecord,
  TextWindowResponse,
} from "./types";

export const api = {
  isSearchEngineStarted: () =>
    invoke<EngineStatus>("is_search_engine_started"),

  search: (request: SearchRequest) =>
    invoke<SearchResponse>("search", { request }),

  getResult: (request: SearchRequest) =>
    invoke<SearchResponse>("get_result", { request }),

  cancelSearch: () => invoke<void>("cancel_search"),

  checkIndexIntegrity: () =>
    invoke<IntegrityReport>("check_index_integrity"),

  optimizeIndex: () => invoke<OptimizeResult>("optimize_index"),

  backupIndexTo: (path: string) =>
    invoke<BackupResult>("backup_index_to", { path }),

  validateIndexBackup: (path: string) =>
    invoke<BackupInfo>("validate_index_backup", { path }),

  restoreIndexFrom: (path: string) =>
    invoke<RestoreResult>("restore_index_from", { path }),

  rebuildIndex: () => invoke<RebuildResult>("rebuild_index"),

  previewIndexScan: (targetRoot?: string | null) =>
    invoke<ScanPreviewReport>("preview_index_scan", {
      targetRoot: targetRoot ?? null,
    }),

  cancelScanPreview: () => invoke<void>("cancel_scan_preview"),

  pickBackupToRestore: async () => {
    const selected = await open({
      directory: false,
      multiple: false,
      title: "Geri yüklenecek MimoScan yedeğini seçin",
      filters: [{ name: "MimoScan Backup", extensions: ["db"] }],
    });
    return typeof selected === "string" ? selected : null;
  },

  pickBackupPath: async (defaultName = "mimoscan-backup.db") => {
    const path = await save({
      defaultPath: defaultName,
      filters: [{ name: "MimoScan Backup", extensions: ["db"] }],
    });
    return path ?? null;
  },

  getFragment: (fid: string, query: string, limit = 5, useRegex = false) =>
    invoke<GetFragmentResponse>("get_fragment", {
      fid,
      query,
      limit,
      useRegex,
    }),

  getFragmentAll: (
    fid: string,
    query: string,
    limit = 150,
    useRegex = false
  ) =>
    invoke<GetFragmentResponse>("get_fragment_all", {
      fid,
      query,
      limit,
      useRegex,
    }),

  getRawTextByFid: (fid: string) =>
    invoke<RawTextResponse>("get_raw_text_by_fid", { fid }),

  getTextWindow: (fid: string, startLine: number, lineCount = 220) =>
    invoke<TextWindowResponse>("get_text_window", {
      fid,
      startLine,
      lineCount,
    }),

  reindexSingleFile: (fid: string) =>
    invoke<boolean>("reindex_single_file", { fid }),

  syncIndex: (targetRoot?: string | null) =>
    invoke<boolean>("sync_index", { targetRoot: targetRoot ?? null }),

  cancelSync: () => invoke<void>("cancel_sync"),

  cancelSyncAndRollback: (addedRoots: string[], preservedRoots: string[]) =>
    invoke<RollbackResult>("cancel_sync_and_rollback", {
      addedRoots,
      preservedRoots,
    }),

  getIndexLogs: () => invoke<IndexLogEntry[]>("get_index_logs"),

  clearIndexLogs: () => invoke<void>("clear_index_logs"),

  listIndexes: () => invoke<IndexInfo[]>("list_indexes"),

  switchIndex: (id: string) => invoke<IndexInfo[]>("switch_index", { id }),

  createIndex: (name: string) => invoke<IndexInfo[]>("create_index", { name }),

  deleteIndex: (id: string) => invoke<IndexInfo[]>("delete_index", { id }),

  listIndexRoots: () => invoke<IndexRoot[]>("list_index_roots"),

  listSystemDrives: () => invoke<DriveInfo[]>("list_system_drives"),

  addIndexRoot: (path: string, syncNow = true) =>
    invoke<IndexRoot>("add_index_root", { path, syncNow }),

  removeIndexRoot: (id: number) =>
    invoke<number>("remove_index_root", { id }),

  toggleIndexRoot: (id: number, enabled: boolean) =>
    invoke<void>("toggle_index_root", { id, enabled }),

  getSearchHistory: (limit = 20) =>
    invoke<SearchHistoryItem[]>("get_search_history", { limit }),

  getSearchSuggestions: (prefix: string, limit = 8) =>
    invoke<SearchSuggestion[]>("get_search_suggestions", { prefix, limit }),

  clearSearchHistory: () => invoke<void>("clear_search_history"),

  listSavedSearches: () => invoke<SavedSearch[]>("list_saved_searches"),

  saveSearch: (item: SavedSearch) =>
    invoke<SavedSearch>("save_search", { item }),

  deleteSavedSearch: (id: number) =>
    invoke<void>("delete_saved_search", { id }),

  getSettings: () => invoke<AppSettings>("get_settings"),

  updateSettings: (settings: AppSettings) =>
    invoke<void>("update_settings", { settings }),

  setUiLanguage: (lang: string) =>
    invoke<void>("set_ui_language", { lang }),

  testExclusionRule: (path: string, settings: AppSettings) =>
    invoke<RuleTestResult>("test_exclusion_rule", { path, settings }),

  getIndexStatsReport: (
    statusFilter?: string,
    searchFilter?: string,
    limit = 600
  ) =>
    invoke<IndexStatsReport>("get_index_stats_report", {
      statusFilter: statusFilter && statusFilter !== "all" ? statusFilter : null,
      searchFilter: searchFilter?.trim() ? searchFilter.trim() : null,
      limit,
    }),

  openFirewallPort: (port: number) =>
    invoke<string>("open_firewall_port", { port }),

  exportResults: (
    path: string,
    query: string,
    records: SearchResultRecord[],
    format: "txt" | "csv" | "json"
  ) => invoke<number>("export_results", { path, query, records, format }),

  exportMatchingSnippets: (
    path: string,
    fids: string[],
    query: string,
    useRegex = false
  ) =>
    invoke<number>("export_matching_snippets", {
      path,
      fids,
      query,
      useRegex,
    }),

  exportHashesCsv: (path: string, paths: string[]) =>
    invoke<number>("export_hashes_csv", { path, paths }),

  mergeFilesToMarkdownAndPdf: (params: {
    paths: string[];
    mdPath?: string | null;
    pdfPath?: string | null;
    docTitle?: string;
  }) =>
    invoke<MergeExportResult>("merge_files_to_markdown_and_pdf", {
      paths: params.paths,
      mdPath: params.mdPath ?? null,
      pdfPath: params.pdfPath ?? null,
      docTitle: params.docTitle ?? null,
    }),

  copyFilesToDir: (paths: string[], destDir: string) =>
    invoke<number>("copy_files_to_dir", { paths, destDir }),

  moveFilesToDir: (paths: string[], destDir: string) =>
    invoke<number>("move_files_to_dir", { paths, destDir }),

  createDesktopShortcut: () => invoke<string>("create_desktop_shortcut"),

  readPdfPagePreview: (path: string, pageIndex: number) =>
    invoke<PdfPagePreview>("read_pdf_page_preview", { path, pageIndex }),

  pickFolder: async (title = "Klasör Seçin") => {
    const selected = await open({
      directory: true,
      multiple: false,
      title,
    });
    return typeof selected === "string" ? selected : null;
  },

  pickFiles: async (title = "Dosyaları Seçin") => {
    const selected = await open({
      directory: false,
      multiple: true,
      title,
    });
    if (Array.isArray(selected)) return selected;
    if (typeof selected === "string") return [selected];
    return [];
  },

  pickExportPath: async (
    defaultName: string,
    format: "txt" | "csv" | "json" | "md" | "pdf"
  ) => {
    const path = await save({
      defaultPath: defaultName,
      filters: [{ name: format.toUpperCase(), extensions: [format] }],
    });
    return path ?? null;
  },

  openFile: (path: string) => invoke<void>("open_file_native", { path }),
  revealInExplorer: (path: string) =>
    invoke<void>("reveal_in_explorer_native", { path }),
  openFolder: (path: string) => invoke<void>("open_folder_native", { path }),
  readImagePreview: (path: string) =>
    invoke<string>("read_image_preview", { path }),
};
