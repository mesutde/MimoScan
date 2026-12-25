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
  /** "Tüm indexlerde ara" kapsamında kaydın geldiği index */
  indexId?: string | null;
  indexName?: string | null;
}

export type SearchMode = "exact_first" | "exact_only" | "broad";

export interface IndexInfo {
  id: string;
  name: string;
  active: boolean;
  fileCount: number;
  totalBytes: number;
  createdAt: number;
  lastUsedAt: number;
}

export type SearchScope = "active" | "all";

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
  indexScope?: SearchScope;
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
  cancelled?: boolean;
  categoryCounts: Record<string, number>;
}

export interface RuleTestResult {
  path: string;
  included: boolean;
  matchedRule: string;
  reason: string;
  ext: string;
  category?: string | null;
}

export interface SearchProgressEvent {
  sessionId: string;
  requestId: number;
  scanned: number;
  total: number;
  matched: number;
  cancelled: boolean;
  done: boolean;
}

export interface IntegrityReport {
  ok: boolean;
  messages: string[];
  dbBytes: number;
  indexedFiles: number;
  ftsFiles: number;
  rawFiles: number;
  missingFts: number;
  missingRaw: number;
  orphanFts: number;
}

export interface OptimizeResult {
  beforeBytes: number;
  afterBytes: number;
  freedBytes: number;
  durationMs: number;
}

export interface BackupResult {
  path: string;
  bytes: number;
  durationMs: number;
}

export interface BackupInfo {
  valid: boolean;
  fileBytes: number;
  indexedFiles: number;
  rootCount: number;
  message: string;
}

export interface RestoreResult {
  restoredFiles: number;
  restoredRoots: number;
  safetyBackupPath?: string | null;
  durationMs: number;
}

export interface RebuildResult {
  clearedFiles: number;
  safetyBackupPath?: string | null;
  syncStarted: boolean;
  durationMs: number;
}

export interface SearchSuggestion {
  text: string;
  kind: "history" | "saved" | "smart" | "file" | string;
  detail?: string | null;
}

export interface SkipReasonCount {
  reason: string;
  count: number;
}

export interface RootPreviewSummary {
  root: string;
  scanned: number;
  newCount: number;
  modifiedCount: number;
  unchangedCount: number;
  deletedCount: number;
  skippedCount: number;
}

export interface ScanPreviewReport {
  totalRoots: number;
  totalSeen: number;
  newCount: number;
  modifiedCount: number;
  unchangedCount: number;
  deletedCount: number;
  skippedCount: number;
  newBytes: number;
  sampleNew: string[];
  sampleModified: string[];
  sampleDeleted: string[];
  skipReasons: SkipReasonCount[];
  roots: RootPreviewSummary[];
  durationMs: number;
  cancelled: boolean;
}

export interface ScanPreviewProgress {
  root: string;
  scanned: number;
  totalRoots: number;
  currentFile: string;
  running: boolean;
  message: string;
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

export interface RollbackResult {
  cancelled: boolean;
  removedRoots: number;
  removedFiles: number;
}

export interface DriveInfo {
  letter: string;
  path: string;
  label: string;
  driveType: string;
  totalBytes: number;
  freeBytes: number;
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
  skipSystemDirs: boolean;
  exclusionProfile: string;
  autoSyncOnStartup: boolean;
  ocrEnabled: boolean;
  ocrEngine: string;
  ocrLanguage: string;
  ocrPdfMaxPages: number;
  ocrPdfPriority: boolean;
  skipScannedPdfOcr: boolean;
  uiLanguage: string;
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
