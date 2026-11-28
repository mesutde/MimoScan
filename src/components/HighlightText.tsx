import React from "react";
import type { SelectionSpan } from "../types";

export function foldTurkish1To1(input: string): string {
  let out = "";
  for (let i = 0; i < input.length; i++) {
    const ch = input[i];
    if (ch === "\u0307") {
      out += " ";
      continue;
    }
    switch (ch) {
      case "İ":
      case "I":
      case "ı":
      case "i":
        out += "i";
        break;
      case "Ş":
      case "ş":
        out += "s";
        break;
      case "Ğ":
      case "ğ":
        out += "g";
        break;
      case "Ü":
      case "ü":
        out += "u";
        break;
      case "Ö":
      case "ö":
        out += "o";
        break;
      case "Ç":
      case "ç":
        out += "c";
        break;
      default:
        out += ch.toLowerCase();
    }
  }
  return out;
}

interface HighlightBySpansProps {
  text: string;
  selection: SelectionSpan[];
}

export const HighlightBySpans: React.FC<HighlightBySpansProps> = ({
  text,
  selection,
}) => {
  if (!selection || selection.length === 0) {
    return <>{text}</>;
  }

  const sorted = [...selection]
    .filter((s) => s.end > s.start && s.start >= 0 && s.start < text.length)
    .sort((a, b) => a.start - b.start);

  if (sorted.length === 0) {
    return <>{text}</>;
  }

  const parts: React.ReactNode[] = [];
  let cursor = 0;

  sorted.forEach((span, idx) => {
    const start = Math.max(span.start, cursor);
    const end = Math.min(span.end, text.length);
    if (start > cursor) {
      parts.push(<span key={`t-${idx}`}>{text.slice(cursor, start)}</span>);
    }
    if (end > start) {
      parts.push(
        <mark key={`m-${idx}`} className="hit-mark">
          {text.slice(start, end)}
        </mark>
      );
      cursor = end;
    }
  });

  if (cursor < text.length) {
    parts.push(<span key="tail">{text.slice(cursor)}</span>);
  }

  return <>{parts}</>;
};

interface HighlightTermsProps {
  text: string;
  terms: string[];
  activeLocalQuery?: string;
  useRegex?: boolean;
}

export const HighlightTerms: React.FC<HighlightTermsProps> = ({
  text,
  terms,
  activeLocalQuery,
  useRegex,
}) => {
  const regexRanges = React.useMemo(() => {
    if (!useRegex || !text || terms.length === 0) return null;
    const pat = terms[0]?.trim();
    if (!pat) return null;
    try {
      const re = new RegExp(pat, "gi");
      const ranges: { start: number; end: number; isLocal: boolean }[] = [];
      let m: RegExpExecArray | null;
      let guard = 0;
      while ((m = re.exec(text)) !== null && guard < 200) {
        guard++;
        if (m[0].length === 0) {
          re.lastIndex++;
          continue;
        }
        ranges.push({
          start: m.index,
          end: m.index + m[0].length,
          isLocal: false,
        });
      }
      return ranges;
    } catch {
      return null;
    }
  }, [text, terms, useRegex]);

  const foldedNeedles = React.useMemo(() => {
    const items: { folded: string; isLocal: boolean }[] = [];
    const seen = new Set<string>();
    const local = activeLocalQuery?.trim()
      ? foldTurkish1To1(activeLocalQuery.trim())
      : "";
    if (local) {
      seen.add(local);
      items.push({ folded: local, isLocal: true });
    }
    if (!useRegex) {
      for (const t of terms) {
        const f = foldTurkish1To1(t.trim());
        if (f && !seen.has(f)) {
          seen.add(f);
          items.push({ folded: f, isLocal: false });
        }
      }
    }
    return items.sort((a, b) => b.folded.length - a.folded.length);
  }, [terms, activeLocalQuery, useRegex]);

  if (!text) return <>{text}</>;

  const ranges: { start: number; end: number; isLocal: boolean }[] =
    regexRanges ? [...regexRanges] : [];

  if (!useRegex || activeLocalQuery?.trim()) {
    const foldedLine = foldTurkish1To1(text);
    for (const needle of foldedNeedles) {
      let pos = 0;
      while (pos <= foldedLine.length - needle.folded.length) {
        const idx = foldedLine.indexOf(needle.folded, pos);
        if (idx === -1) break;
        ranges.push({
          start: idx,
          end: idx + needle.folded.length,
          isLocal: needle.isLocal,
        });
        pos = idx + needle.folded.length;
      }
    }
  }

  if (ranges.length === 0) {
    return <>{text}</>;
  }

  ranges.sort((a, b) => a.start - b.start || (a.isLocal ? -1 : 1));
  const parts: React.ReactNode[] = [];
  let cursor = 0;

  ranges.forEach((r, i) => {
    if (r.start < cursor) return;
    if (r.start > cursor) {
      parts.push(
        <React.Fragment key={`p-${i}`}>
          {text.slice(cursor, r.start)}
        </React.Fragment>
      );
    }
    parts.push(
      <mark
        key={`m-${i}`}
        className={r.isLocal ? "hit-mark hit-mark-local" : "hit-mark"}
      >
        {text.slice(r.start, r.end)}
      </mark>
    );
    cursor = r.end;
  });

  if (cursor < text.length) {
    parts.push(
      <React.Fragment key="tail">{text.slice(cursor)}</React.Fragment>
    );
  }

  return <>{parts}</>;
};
