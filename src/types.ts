export interface SelectionSpan {
  start: number;
  end: number;
  term: string;
}

export interface SearchResultRecord {
  fid: string;
  lastModify: number;
  createdAt?: number;
  size: number;
  file: string;
  score: number;
  snipset: string;
  selection: SelectionSpan[];
  name: string;
  dir: string;
  ext: string;
  category: string;
  lineCount: number;
  exactMatch?: boolean;
}

export type SearchMode = "exact_first" | "exact_only" | "broad";

export interface SearchRequest {
  query: string;
  limit?: number;
  offset?: number;
  fileCategory?: string;
  extension?: string;
  sizePreset?: string;
  datePreset?: string;
  filterDir?: string;
  sortBy?: string;
  sessionId?: string;
  requestId?: number;
  recordHistory?: boolean;
  useRegex?: boolean;
  nameOnly?: boolean;
  searchMode?: SearchMode;
}

export interface MergeExportResult {
  mergedCount: number;
  skippedFiles: string[];
  mdPath?: string | null;
  pdfPath?: string | null;
}

export interface SearchResponse {
  sessionId: string;
  requestId: number;
  totalHits: number;
  elapsedMs: number;
  records: SearchResultRecord[];
  ftsQuery: string;
  parsedTerms: string[];
  queryError?: string | null;
  categoryCounts: Record<string, number>;
}

export interface FragmentHit {
  hitIndex: number;
  lineNumber: number;
  column: number;
  charOffset: number;
  length: number;
  snippet: string;
  selection: SelectionSpan[];
  matchedTerm: string;
}

export interface GetFragmentResponse {
  fid: string;
  file: string;
  hits: FragmentHit[];
  totalHits: number;
}

export interface RawTextResponse {
  fid: string;
  file: string;
  lastModify: number;
  size: number;
  ext: string;
  encoding: string;
  lineCount: number;
  text: string;
  truncated: boolean;
  fromIndex: boolean;
}

export interface TextWindowResponse {
  fid: string;
  startLine: number;
  endLine: number;
  totalLines: number;
  lines: string[];
}

export interface PdfPagePreview {
  dataUrl: string;
  pageIndex: number;
  pageCount: number;
}

export interface IndexRoot {
  id: number;
  path: string;
  enabled: boolean;
  lastSync?: number | null;
  fileCount: number;
  totalBytes: number;
}

export type IndexPhase = "Idle" | "ScanFile" | "ParseFile" | "TextIndex" | "SyncIndex";

export interface IndexProgressEvent {
  phase: IndexPhase;
  rootPath: string;
  currentFile: string;
  scannedCount: number;
  indexedCount: number;
  skippedCount: number;
  removedCount: number;
  processedCount: number;
  totalEstimated: number;
  running: boolean;
  message: string;
}

export interface IndexLogEntry {
  timestamp: number;
  level: "info" | "warn" | "error" | string;
  phase: string;
  file: string;
  message: string;
}

export interface OcrEngineInfo {
  id: string;
  name: string;
  available: boolean;
  offline: boolean;
  languages: string[];
  description: string;
}

export interface EngineStatus {
  started: boolean;
  version: string;
  dbPath: string;
  dbDir: string;
  indexedFiles: number;
  totalBytes: number;
  dbFileBytes: number;
  rootCount: number;
  watcherActive: boolean;
  ocrEnabled: boolean;
  ocrEngine: string;
  httpApiRunning: boolean;
  httpApiUrl: string;
  httpLanUrl: string;
  detectedLanIp?: string;
  detectedLanIps?: string[];
  availableOcrEngines: OcrEngineInfo[];
  progress: IndexProgressEvent;
}

export interface AppSettings {
  maxFileSizeMb: number;
  watchEnabled: boolean;
  autoSyncOnStartup: boolean;
  ocrEnabled: boolean;
  ocrEngine: string;
  indexArchives: boolean;
  scheduleMode: "off" | "interval_hours" | "daily_time" | string;
  scheduleIntervalHours: number;
  scheduleDailyTime: string;
  httpApiEnabled: boolean;
  httpApiPort: number;
  httpBindAll: boolean;
  httpAccessToken: string;
  comprehensiveSearch: boolean;
  launchOnWindowsStartup: boolean;
  globalHotkeyEnabled: boolean;
  excludedDirs: string[];
  excludedExts: string[];
}

export interface SearchHistoryItem {
  query: string;
  usedAt: number;
}

export interface SavedSearch {
  id: number;
  name: string;
  query: string;
  useRegex: boolean;
  nameOnly: boolean;
  fileCategory: string;
  extension: string;
  sizePreset: string;
  datePreset: string;
  filterDir: string;
  sortBy: string;
  createdAt: number;
}

export interface FileAuditEntry {
  path: string;
  name: string;
  ext: string;
  category: string;
  size: number;
  lastModify: number;
  ocrUsed: boolean;
  status: "indexed" | "skipped" | "error" | string;
  reason: string;
  updatedAt: number;
}

export interface ReasonCount {
  reason: string;
  status: string;
  count: number;
}

export interface CategoryCount {
  category: string;
  count: number;
  totalBytes: number;
}

export interface IndexStatsReport {
  totalAudited: number;
  indexedCount: number;
  skippedCount: number;
  errorCount: number;
  totalIndexedBytes: number;
  reasonCounts: ReasonCount[];
  categoryCounts: CategoryCount[];
  entries: FileAuditEntry[];
}
