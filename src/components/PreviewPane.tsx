import React, { useEffect, useMemo, useRef, useState } from "react";
import {
  ChevronDown,
  ChevronLeft,
  ChevronRight,
  ChevronUp,
  Code2,
  Copy,
  ExternalLink,
  FileImage,
  FileText,
  FolderOpen,
  Hash,
  Image as ImageIcon,
  Maximize2,
  RefreshCw,
  Search,
  Table2,
  WrapText,
  X,
} from "lucide-react";
import { api } from "../api";
import type { Lang, TDict } from "../i18n";
import type {
  FragmentHit,
  PdfPagePreview,
  RawTextResponse,
  SearchResultRecord,
  TextWindowResponse,
} from "../types";
import {
  foldTurkish1To1,
  HighlightBySpans,
  HighlightTerms,
} from "./HighlightText";

interface PreviewPaneProps {
  record: SearchResultRecord | null;
  rawText: RawTextResponse | null;
  fragments: FragmentHit[];
  totalFragments: number;
  parsedTerms: string[];
  useRegex: boolean;
  loading: boolean;
  lang: Lang;
  t: TDict;
  onOpenFile: (path: string) => void;
  onRevealFile: (path: string) => void;
  onReindexFile?: (fid: string) => void;
  reindexing?: boolean;
}

export function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  if (bytes < 1024 * 1024 * 1024)
    return `${(bytes / (1024 * 1024)).toFixed(2)} MB`;
  return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`;
}

export function formatDate(ms: number, lang: Lang = "tr"): string {
  if (!ms) return "-";
  try {
    return new Date(ms).toLocaleString(lang === "tr" ? "tr-TR" : "en-US", {
      year: "numeric",
      month: "2-digit",
      day: "2-digit",
      hour: "2-digit",
      minute: "2-digit",
    });
  } catch {
    return "-";
  }
}

const SPREADSHEET_EXTS = new Set(["xlsx", "xls", "xlsm", "ods", "csv", "tsv", "et"]);
const CODE_EXTS = new Set([
  "rs", "ts", "tsx", "js", "jsx", "py", "go", "java", "kt", "c", "cpp", "cc",
  "h", "hpp", "cs", "php", "rb", "swift", "sql", "sh", "ps1", "bat", "cmd",
  "html", "htm", "css", "scss", "xml", "yaml", "yml", "toml", "json",
]);

const CODE_KEYWORDS = new Set([
  "fn", "pub", "let", "mut", "const", "static", "struct", "enum", "impl", "trait",
  "use", "mod", "crate", "self", "super", "async", "await", "match", "if", "else",
  "for", "while", "loop", "return", "break", "continue", "function", "export",
  "import", "from", "default", "class", "interface", "type", "extends", "implements",
  "new", "try", "catch", "finally", "throw", "def", "lambda", "with", "as", "pass",
  "true", "false", "null", "None", "Some", "Ok", "Err", "SELECT", "FROM", "WHERE",
  "INSERT", "INTO", "VALUES", "UPDATE", "DELETE", "CREATE", "TABLE", "INDEX", "JOIN",
  "AND", "OR", "NOT", "ORDER", "BY", "LIMIT",
]);

function splitCsvLine(line: string, delim: string): string[] {
  if (delim === "\t") {
    return line.split("\t");
  }
  const out: string[] = [];
  let cur = "";
  let inQuotes = false;
  for (let i = 0; i < line.length; i++) {
    const ch = line[i];
    if (ch === '"') {
      if (inQuotes && line[i + 1] === '"') {
        cur += '"';
        i++;
      } else {
        inQuotes = !inQuotes;
      }
    } else if (ch === delim && !inQuotes) {
      out.push(cur.trim());
      cur = "";
    } else {
      cur += ch;
    }
  }
  out.push(cur.trim());
  return out;
}

interface ParsedTableSection {
  title: string;
  rows: string[][];
}

function parseTabularText(text: string, ext: string): ParsedTableSection[] {
  const lines = text.split(/\r?\n/).slice(0, 600);
  const isCsv = ext.toLowerCase() === "csv";
  const isTsv = ext.toLowerCase() === "tsv";
  const sections: ParsedTableSection[] = [];
  let current: ParsedTableSection = { title: "", rows: [] };

  for (const rawLine of lines) {
    const line = rawLine.trimEnd();
    if (!line.trim()) continue;
    const sheetMatch = line.match(/^---\s*(?:Sayfa|Sheet)\s*:\s*(.+?)\s*---$/i);
    if (sheetMatch) {
      if (current.rows.length > 0 || current.title) {
        sections.push(current);
      }
      current = { title: sheetMatch[1], rows: [] };
      continue;
    }
    const delim = isTsv
      ? "\t"
      : isCsv
      ? line.includes(";") && !line.includes(",")
        ? ";"
        : ","
      : line.includes("\t")
      ? "\t"
      : line.includes("|")
      ? "|"
      : line.includes(",")
      ? ","
      : "\t";
    const cells = splitCsvLine(line, delim);
    current.rows.push(cells);
  }
  if (current.rows.length > 0 || current.title) {
    sections.push(current);
  }
  return sections;
}

const TOKEN_RE =
  /(\/\/.*$|#.*$|"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'|`(?:\\.|[^`\\])*`|\b\d+(?:\.\d+)?\b|\b[A-Za-z_][A-Za-z0-9_]*\b)/g;

function renderHighlightedCodeLine(
  line: string,
  parsedTerms: string[],
  localSearch: string,
  useRegex: boolean
) {
  const parts: React.ReactNode[] = [];
  let lastIdx = 0;
  TOKEN_RE.lastIndex = 0;
  let m: RegExpExecArray | null;
  let k = 0;
  while ((m = TOKEN_RE.exec(line)) !== null) {
    if (m.index > lastIdx) {
      const plain = line.slice(lastIdx, m.index);
      parts.push(
        <HighlightTerms
          key={`p-${k++}`}
          text={plain}
          terms={parsedTerms}
          activeLocalQuery={localSearch}
          useRegex={useRegex}
        />
      );
    }
    const tok = m[0];
    let cls = "";
    if (tok.startsWith("//") || tok.startsWith("#")) cls = "tok-comment";
    else if (tok.startsWith('"') || tok.startsWith("'") || tok.startsWith("`"))
      cls = "tok-string";
    else if (/^\d/.test(tok)) cls = "tok-number";
    else if (CODE_KEYWORDS.has(tok)) cls = "tok-keyword";

    parts.push(
      cls ? (
        <span key={`t-${k++}`} className={cls}>
          <HighlightTerms
            text={tok}
            terms={parsedTerms}
            activeLocalQuery={localSearch}
            useRegex={useRegex}
          />
        </span>
      ) : (
        <HighlightTerms
          key={`t-${k++}`}
          text={tok}
          terms={parsedTerms}
          activeLocalQuery={localSearch}
          useRegex={useRegex}
        />
      )
    );
    lastIdx = m.index + tok.length;
  }
  if (lastIdx < line.length) {
    parts.push(
      <HighlightTerms
        key={`e-${k++}`}
        text={line.slice(lastIdx)}
        terms={parsedTerms}
        activeLocalQuery={localSearch}
        useRegex={useRegex}
      />
    );
  }
  return parts;
}

export const PreviewPane: React.FC<PreviewPaneProps> = ({
  record,
  rawText,
  fragments,
  totalFragments,
  parsedTerms,
  useRegex,
  loading,
  lang,
  t,
  onOpenFile,
  onRevealFile,
  onReindexFile,
  reindexing = false,
}) => {
  const [showLineNumbers, setShowLineNumbers] = useState(true);
  const [wrapMode, setWrapMode] = useState(true);
  const [localSearch, setLocalSearch] = useState("");
  const [activeHitIdx, setActiveHitIdx] = useState(0);
  const [showHitsDrawer, setShowHitsDrawer] = useState(true);
  const [copied, setCopied] = useState(false);

  const [imageSrc, setImageSrc] = useState<string | null>(null);
  const [imageError, setImageError] = useState<string | null>(null);
  const [showImagePreview, setShowImagePreview] = useState(true);
  const [imageFullscreen, setImageFullscreen] = useState(false);

  const [tableViewMode, setTableViewMode] = useState(false);
  const [syntaxHighlight, setSyntaxHighlight] = useState(true);

  const [showPdfPreview, setShowPdfPreview] = useState(false);
  const [pdfPageIdx, setPdfPageIdx] = useState(0);
  const [pdfPreview, setPdfPreview] = useState<PdfPagePreview | null>(null);
  const [pdfLoading, setPdfLoading] = useState(false);
  const [pdfError, setPdfError] = useState<string | null>(null);

  const [windowData, setWindowData] = useState<TextWindowResponse | null>(null);

  const lineRefs = useRef<Record<number, HTMLDivElement | null>>({});

  const isSpreadsheet = Boolean(
    record && SPREADSHEET_EXTS.has(record.ext.toLowerCase())
  );
  const isPdf = Boolean(record && record.ext.toLowerCase() === "pdf");
  const isCode = Boolean(
    record &&
      (record.category === "code" || CODE_EXTS.has(record.ext.toLowerCase()))
  );

  useEffect(() => {
    setImageSrc(null);
    setImageError(null);
    setImageFullscreen(false);
    if (!record || record.category !== "image") return;
    let cancelled = false;
    api
      .readImagePreview(record.file)
      .then((dataUrl) => {
        if (!cancelled) setImageSrc(dataUrl);
      })
      .catch((err) => {
        if (!cancelled) setImageError(String(err));
      });
    return () => {
      cancelled = true;
    };
  }, [record?.fid, record?.file, record?.category]);

  useEffect(() => {
    if (!imageFullscreen) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        setImageFullscreen(false);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [imageFullscreen]);

  useEffect(() => {
    setActiveHitIdx(0);
    setLocalSearch("");
    setShowPdfPreview(false);
    setPdfPageIdx(0);
    setPdfPreview(null);
    setPdfError(null);
    setWindowData(null);
    setTableViewMode(
      Boolean(record && SPREADSHEET_EXTS.has(record.ext.toLowerCase()))
    );
  }, [record?.fid]);

  useEffect(() => {
    if (!showPdfPreview || !record || record.ext.toLowerCase() !== "pdf") {
      return;
    }
    let cancelled = false;
    setPdfLoading(true);
    setPdfError(null);
    api
      .readPdfPagePreview(record.file, pdfPageIdx)
      .then((res) => {
        if (!cancelled) setPdfPreview(res);
      })
      .catch((err) => {
        if (!cancelled) setPdfError(String(err));
      })
      .finally(() => {
        if (!cancelled) setPdfLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [showPdfPreview, record?.file, pdfPageIdx]);

  const initialLines = useMemo(() => {
    if (!rawText?.text) return [];
    return rawText.text.split("\n");
  }, [rawText]);

  const effectiveHits = useMemo(() => {
    const q = foldTurkish1To1(localSearch.trim());
    if (!q) return fragments;
    const localHits: FragmentHit[] = [];
    initialLines.forEach((line, idx) => {
      const col = foldTurkish1To1(line).indexOf(q);
      if (col !== -1 && localHits.length < 250) {
        const leadLen = line.length - line.trimStart().length;
        const selStart = Math.max(0, col - leadLen);
        localHits.push({
          hitIndex: localHits.length,
          lineNumber: idx + 1,
          column: col + 1,
          charOffset: 0,
          length: q.length,
          snippet: line.trim(),
          selection: [
            {
              start: selStart,
              end: selStart + q.length,
              term: line.slice(col, col + q.length),
            },
          ],
          matchedTerm: q,
        });
      }
    });
    return localHits;
  }, [localSearch, fragments, initialLines]);

  const activeHit = effectiveHits[activeHitIdx] ?? null;

  // On large files, automatically load the line window when jumping to a hit beyond initial 150K chars
  useEffect(() => {
    if (!record || !rawText?.truncated || !activeHit) return;
    if (activeHit.lineNumber <= initialLines.length) {
      setWindowData(null);
      return;
    }
    if (
      windowData &&
      activeHit.lineNumber >= windowData.startLine &&
      activeHit.lineNumber <= windowData.endLine
    ) {
      return;
    }
    let cancelled = false;
    api
      .getTextWindow(record.fid, Math.max(1, activeHit.lineNumber - 80), 220)
      .then((res) => {
        if (!cancelled) setWindowData(res);
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [record?.fid, rawText?.truncated, activeHit?.lineNumber, initialLines.length]);

  const displayedStartLine = windowData ? windowData.startLine : 1;
  const displayedLines = windowData ? windowData.lines : initialLines;

  const tableSections = useMemo(() => {
    if (!tableViewMode || !rawText?.text || !record) return [];
    return parseTabularText(rawText.text, record.ext);
  }, [tableViewMode, rawText?.text, record?.ext]);

  useEffect(() => {
    if (!activeHit || tableViewMode) return;
    const el = lineRefs.current[activeHit.lineNumber];
    if (el) {
      el.scrollIntoView({ behavior: "smooth", block: "center" });
    }
  }, [activeHit, rawText?.fid, tableViewMode, windowData?.startLine]);

  const jumpHit = (delta: number) => {
    if (effectiveHits.length === 0) return;
    if (tableViewMode) setTableViewMode(false);
    setActiveHitIdx(
      (prev) => (prev + delta + effectiveHits.length) % effectiveHits.length
    );
  };

  const handleCopyPath = async () => {
    if (!record) return;
    try {
      await navigator.clipboard.writeText(record.file);
      setCopied(true);
      setTimeout(() => setCopied(false), 1500);
    } catch {
      // ignore
    }
  };

  const localeStr = lang === "tr" ? "tr-TR" : "en-US";

  if (!record) {
    return (
      <div className="preview-empty">
        <FileText size={40} strokeWidth={1.4} />
        <h3>{t.previewEmptyTitle}</h3>
        <p>{t.previewEmptyBody}</p>
      </div>
    );
  }

  return (
    <div className="preview-pane">
      <div className="preview-header">
        <div className="preview-title-row">
          <div className="preview-title-block">
            <span className="ext-badge">{record.ext.toUpperCase()}</span>
            <h2 title={record.file}>{record.name}</h2>
            <span className="fid-pill" title="fid">
              fid: {record.fid}
            </span>
          </div>
          <div className="preview-actions">
            <button
              className="btn btn-sm"
              onClick={() => onOpenFile(record.file)}
            >
              <ExternalLink size={14} /> {t.openBtn}
            </button>
            <button
              className="btn btn-sm"
              onClick={() => onRevealFile(record.file)}
            >
              <FolderOpen size={14} /> {t.folderBtn}
            </button>
            <button className="btn btn-sm" onClick={handleCopyPath}>
              <Copy size={14} /> {copied ? t.copiedBtn : t.pathBtn}
            </button>
            {onReindexFile && (
              <button
                className="btn btn-sm"
                disabled={reindexing}
                onClick={() => onReindexFile(record.fid)}
                title={t.reindexFileBtn}
              >
                <RefreshCw
                  size={13}
                  className={reindexing ? "spin" : undefined}
                />{" "}
                {t.reindexFileBtn}
              </button>
            )}
          </div>
        </div>

        <div className="preview-meta">
          <span className="meta-path" title={record.file}>
            {record.file}
          </span>
          <div className="meta-chips">
            <span>{formatBytes(record.size)}</span>
            <span>
              {t.lastModifiedLabel} {formatDate(record.lastModify, lang)}
            </span>
            {rawText && (
              <>
                <span>{rawText.encoding}</span>
                <span>
                  {rawText.lineCount.toLocaleString(localeStr)} {t.linesWord}
                </span>
              </>
            )}
            <span>
              {t.scoreWord}: {record.score.toFixed(2)}
            </span>
          </div>
        </div>

        <div className="preview-toolbar">
          <div className="local-search-box">
            <Search size={14} />
            <input
              type="text"
              value={localSearch}
              onChange={(e) => {
                setLocalSearch(e.target.value);
                setActiveHitIdx(0);
              }}
              onKeyDown={(e) => {
                if (e.key === "Enter") {
                  jumpHit(e.shiftKey ? -1 : 1);
                }
              }}
              placeholder={t.localSearchPlaceholder}
            />
            {effectiveHits.length > 0 && (
              <span className="hit-counter">
                {activeHitIdx + 1} / {effectiveHits.length}
                {!localSearch && totalFragments > effectiveHits.length
                  ? ` (${totalFragments}+)`
                  : ""}
              </span>
            )}
          </div>

          <div className="toolbar-buttons">
            <button
              className="btn btn-icon"
              onClick={() => jumpHit(-1)}
              disabled={effectiveHits.length === 0}
            >
              <ChevronUp size={15} />
            </button>
            <button
              className="btn btn-icon"
              onClick={() => jumpHit(1)}
              disabled={effectiveHits.length === 0}
            >
              <ChevronDown size={15} />
            </button>
            {record.category === "image" && (
              <button
                className={`btn btn-sm ${showImagePreview ? "active" : ""}`}
                onClick={() => setShowImagePreview((v) => !v)}
              >
                <ImageIcon size={14} /> {t.imageBtn}
              </button>
            )}
            {isPdf && (
              <button
                className={`btn btn-sm ${showPdfPreview ? "active" : ""}`}
                onClick={() => setShowPdfPreview((v) => !v)}
              >
                <FileImage size={14} /> {t.pdfPageBtn}
              </button>
            )}
            {isSpreadsheet && (
              <button
                className={`btn btn-sm ${tableViewMode ? "active" : ""}`}
                onClick={() => setTableViewMode((v) => !v)}
              >
                <Table2 size={14} /> {t.tableBtn}
              </button>
            )}
            {isCode && (
              <button
                className={`btn btn-sm ${syntaxHighlight ? "active" : ""}`}
                onClick={() => setSyntaxHighlight((v) => !v)}
              >
                <Code2 size={14} /> {t.highlightBtn}
              </button>
            )}
            <button
              className={`btn btn-sm ${showLineNumbers ? "active" : ""}`}
              onClick={() => setShowLineNumbers((v) => !v)}
            >
              <Hash size={14} /> {t.lineBtn}
            </button>
            <button
              className={`btn btn-sm ${wrapMode ? "active" : ""}`}
              onClick={() => setWrapMode((v) => !v)}
            >
              <WrapText size={14} /> {t.wrapBtn}
            </button>
            <button
              className={`btn btn-sm ${showHitsDrawer ? "active" : ""}`}
              onClick={() => setShowHitsDrawer((v) => !v)}
            >
              {t.matchesBtn} ({effectiveHits.length})
            </button>
          </div>
        </div>
      </div>

      {record.category === "image" && showImagePreview && (
        <div className="image-preview-card">
          {imageSrc ? (
            <div className="image-preview-stage">
              <img
                src={imageSrc}
                alt={record.name}
                title={t.imageFullscreenHint}
                className="image-preview-img"
                onDoubleClick={() => setImageFullscreen(true)}
              />
              <button
                className="btn btn-sm image-expand-btn"
                onClick={() => setImageFullscreen(true)}
                title={t.imageFullscreenHint}
              >
                <Maximize2 size={13} />
              </button>
            </div>
          ) : imageError ? (
            <div className="muted-text">{imageError}</div>
          ) : (
            <div className="muted-text">{t.imageLoading}</div>
          )}
        </div>
      )}

      {imageFullscreen && imageSrc && (
        <div
          className="image-fullscreen-overlay"
          onClick={() => setImageFullscreen(false)}
        >
          <button
            className="btn btn-icon fullscreen-close-btn"
            onClick={() => setImageFullscreen(false)}
            title="ESC"
          >
            <X size={20} />
          </button>
          <img
            src={imageSrc}
            alt={record.name}
            className="image-fullscreen-img"
            onClick={(e) => e.stopPropagation()}
            onDoubleClick={() => setImageFullscreen(false)}
          />
          <div className="fullscreen-caption">
            <strong>{record.name}</strong> — {t.imageFullscreenHint}
          </div>
        </div>
      )}

      {isPdf && showPdfPreview && (
        <div className="pdf-preview-card">
          <div className="pdf-nav-bar">
            <button
              className="btn btn-sm"
              disabled={pdfLoading || pdfPageIdx <= 0}
              onClick={() => setPdfPageIdx((p) => Math.max(0, p - 1))}
            >
              <ChevronLeft size={14} /> {t.pdfPrevPage}
            </button>
            <span className="pdf-page-indicator">
              {pdfPageIdx + 1} / {pdfPreview?.pageCount ?? "?"}
            </span>
            <button
              className="btn btn-sm"
              disabled={
                pdfLoading ||
                (pdfPreview !== null && pdfPageIdx + 1 >= pdfPreview.pageCount)
              }
              onClick={() => setPdfPageIdx((p) => p + 1)}
            >
              {t.pdfNextPage} <ChevronRight size={14} />
            </button>
          </div>
          {pdfLoading ? (
            <div className="muted-text">{t.pdfLoading}</div>
          ) : pdfError ? (
            <div className="muted-text">{pdfError}</div>
          ) : pdfPreview ? (
            <img
              src={pdfPreview.dataUrl}
              alt={`${record.name} page ${pdfPageIdx + 1}`}
              className="image-preview-img"
              onDoubleClick={() => onOpenFile(record.file)}
            />
          ) : null}
        </div>
      )}

      {showHitsDrawer && effectiveHits.length > 0 && (
        <div className="hits-strip">
          {effectiveHits.slice(0, 60).map((hit, i) => (
            <button
              key={`${hit.lineNumber}-${hit.column}-${i}`}
              className={`hit-pill ${i === activeHitIdx ? "active" : ""}`}
              onClick={() => {
                setTableViewMode(false);
                setActiveHitIdx(i);
              }}
            >
              <span className="hit-line-tag">L{hit.lineNumber}</span>
              <span className="hit-snippet-text">
                <HighlightBySpans
                  text={hit.snippet}
                  selection={hit.selection}
                />
              </span>
            </button>
          ))}
        </div>
      )}

      <div className={`preview-body ${wrapMode ? "wrap" : "nowrap"}`}>
        {loading ? (
          <div className="preview-loading">{t.contentLoading}</div>
        ) : rawText ? (
          tableViewMode && tableSections.length > 0 ? (
            <div className="sheet-preview-wrap">
              {tableSections.map((sec, sIdx) => (
                <div key={sIdx} className="sheet-section">
                  {sec.title && (
                    <div className="sheet-title">{sec.title}</div>
                  )}
                  <div className="sheet-table-scroll">
                    <table className="sheet-table">
                      <tbody>
                        {sec.rows.map((cells, rIdx) => (
                          <tr
                            key={rIdx}
                            className={rIdx === 0 ? "sheet-header-row" : ""}
                          >
                            <td className="sheet-row-idx">{rIdx + 1}</td>
                            {cells.map((cell, cIdx) => (
                              <td key={cIdx}>
                                {cell ? (
                                  <HighlightTerms
                                    text={cell}
                                    terms={parsedTerms}
                                    activeLocalQuery={localSearch}
                                    useRegex={!localSearch && useRegex}
                                  />
                                ) : (
                                  "\u00A0"
                                )}
                              </td>
                            ))}
                          </tr>
                        ))}
                      </tbody>
                    </table>
                  </div>
                </div>
              ))}
            </div>
          ) : (
            <div className="code-lines">
              {windowData ? (
                <div className="truncated-banner window-banner">
                  <span>
                    {t.windowJumpNote(
                      windowData.startLine,
                      windowData.endLine,
                      windowData.totalLines
                    )}
                  </span>
                  <button
                    className="btn btn-sm"
                    onClick={() => setWindowData(null)}
                  >
                    {t.windowResetBtn}
                  </button>
                </div>
              ) : (
                rawText.truncated && (
                  <div className="truncated-banner">{t.truncatedNote}</div>
                )
              )}
              {displayedLines.map((line, idx) => {
                const lineNo = displayedStartLine + idx;
                const isActiveLine = activeHit?.lineNumber === lineNo;
                return (
                  <div
                    key={lineNo}
                    ref={(el) => {
                      lineRefs.current[lineNo] = el;
                    }}
                    className={`code-line ${isActiveLine ? "active-line" : ""}`}
                  >
                    {showLineNumbers && (
                      <span className="line-no">{lineNo}</span>
                    )}
                    <span className="line-text">
                      {line.length === 0 ? (
                        "\u00A0"
                      ) : isCode && syntaxHighlight ? (
                        renderHighlightedCodeLine(
                          line,
                          parsedTerms,
                          localSearch,
                          !localSearch && useRegex
                        )
                      ) : (
                        <HighlightTerms
                          text={line}
                          terms={parsedTerms}
                          activeLocalQuery={localSearch}
                          useRegex={!localSearch && useRegex}
                        />
                      )}
                    </span>
                  </div>
                );
              })}
            </div>
          )
        ) : (
          <div className="preview-loading">{t.contentError}</div>
        )}
      </div>
    </div>
  );
};
