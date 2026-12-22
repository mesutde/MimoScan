import React, { useEffect, useState } from "react";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import {
  ArrowDown,
  ArrowUp,
  FilePlus2,
  Files,
  FileText,
  GripVertical,
  Trash2,
  X,
} from "lucide-react";
import { api } from "../api";
import { useModalA11y } from "../hooks/useModalA11y";
import type { TDict } from "../i18n";

export interface MergeListItem {
  fid?: string;
  name: string;
  path: string;
  ext: string;
  size?: number;
}

interface CombineExportModalProps {
  open: boolean;
  onClose: () => void;
  items: MergeListItem[];
  onChangeItems: (next: MergeListItem[]) => void;
  t: TDict;
  onDoneToast: (msg: string) => void;
}

export const CombineExportModal: React.FC<CombineExportModalProps> = ({
  open,
  onClose,
  items,
  onChangeItems,
  t,
  onDoneToast,
}) => {
  const [docTitle, setDocTitle] = useState("MimoScan Birleştirilmiş Belge Paketi");
  const [busy, setBusy] = useState(false);
  const [dragIdx, setDragIdx] = useState<number | null>(null);
  const [statusError, setStatusError] = useState<string | null>(null);

  useEffect(() => {
    if (!open) return;
    setStatusError(null);
    let unlisten: (() => void) | null = null;
    getCurrentWebview()
      .onDragDropEvent((event) => {
        if (event.payload.type === "drop" && event.payload.paths.length > 0) {
          const added: MergeListItem[] = event.payload.paths
            .filter((p) => !items.some((x) => x.path.toLowerCase() === p.toLowerCase()))
            .map((p) => {
              const name = p.split(/[\\/]/).pop() || p;
              const ext = name.includes(".")
                ? name.split(".").pop()!.toLowerCase()
                : "";
              return { name, path: p, ext };
            });
          if (added.length > 0) {
            onChangeItems([...items, ...added]);
          }
        }
      })
      .then((fn) => {
        unlisten = fn;
      })
      .catch(() => {});

    return () => {
      if (unlisten) unlisten();
    };
  }, [open, items, onChangeItems]);

  const dialogRef = useModalA11y(open, onClose);
  if (!open) return null;

  const handleAddFiles = async () => {
    const picked = await api.pickFiles(t.mergeAddFilesBtn);
    if (!picked || picked.length === 0) return;
    const existing = new Set(items.map((x) => x.path.toLowerCase()));
    const added: MergeListItem[] = picked
      .filter((p) => !existing.has(p.toLowerCase()))
      .map((p) => {
        const name = p.split(/[\\/]/).pop() || p;
        const ext = name.includes(".") ? name.split(".").pop()!.toLowerCase() : "";
        return { name, path: p, ext };
      });
    if (added.length > 0) {
      onChangeItems([...items, ...added]);
    }
  };

  const moveItem = (idx: number, delta: number) => {
    const target = idx + delta;
    if (target < 0 || target >= items.length) return;
    const copy = [...items];
    const [moved] = copy.splice(idx, 1);
    copy.splice(target, 0, moved);
    onChangeItems(copy);
  };

  const removeItem = (idx: number) => {
    const copy = [...items];
    copy.splice(idx, 1);
    onChangeItems(copy);
  };

  const handleRowDrop = (dropIdx: number) => {
    if (dragIdx === null || dragIdx === dropIdx) {
      setDragIdx(null);
      return;
    }
    const copy = [...items];
    const [moved] = copy.splice(dragIdx, 1);
    copy.splice(dropIdx, 0, moved);
    onChangeItems(copy);
    setDragIdx(null);
  };

  const runExport = async (wantMd: boolean, wantPdf: boolean) => {
    if (items.length === 0) return;
    setStatusError(null);
    let mdPath: string | null = null;
    let pdfPath: string | null = null;

    if (wantMd) {
      mdPath = await api.pickExportPath("mimoscan-merged.md", "md");
      if (!mdPath) return;
    }
    if (wantPdf) {
      pdfPath = await api.pickExportPath("mimoscan-merged.pdf", "pdf");
      if (!pdfPath) return;
    }

    setBusy(true);
    try {
      const res = await api.mergeFilesToMarkdownAndPdf({
        paths: items.map((x) => x.path),
        mdPath,
        pdfPath,
        docTitle,
      });
      if (res.skippedFiles.length > 0) {
        setStatusError(
          `Atlananlar: ${res.skippedFiles.slice(0, 5).join(", ")}`
        );
      }
      onDoneToast(t.mergeDoneToast(res.mergedCount));
    } catch (err) {
      setStatusError(String(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="modal-backdrop" onClick={onClose}>
      <div
        ref={dialogRef}
        className="modal-card modal-card-wide"
        role="dialog"
        aria-modal="true"
        aria-label={t.mergeModalTitle}
        onClick={(e) => e.stopPropagation()}
      >
        <div className="modal-header">
          <div className="modal-title">
            <Files size={16} /> {t.mergeModalTitle} ({items.length})
          </div>
          <button className="btn btn-icon" onClick={onClose} title={t.close}>
            <X size={16} />
          </button>
        </div>

        <div className="modal-body merge-modal-body">
          <div className="merge-top-controls">
            <label className="inline-label" style={{ flex: 1 }}>
              {t.mergeTitleLabel}
              <input
                type="text"
                style={{ flex: 1 }}
                value={docTitle}
                onChange={(e) => setDocTitle(e.target.value)}
                placeholder={t.mergeTitlePlaceholder}
              />
            </label>
            <button
              type="button"
              className="btn btn-primary btn-sm"
              onClick={handleAddFiles}
            >
              <FilePlus2 size={14} /> {t.mergeAddFilesBtn}
            </button>
            <button
              type="button"
              className="btn btn-sm"
              disabled={items.length === 0}
              onClick={() => onChangeItems([])}
            >
              <Trash2 size={14} /> {t.mergeClearBtn}
            </button>
          </div>

          <div className="merge-drop-banner">{t.mergeDropHint}</div>

          {statusError && <div className="error-banner">{statusError}</div>}

          {items.length === 0 ? (
            <div className="empty-roots">{t.mergeEmptyMsg}</div>
          ) : (
            <div className="merge-list">
              {items.map((item, idx) => (
                <div
                  key={`${item.path}-${idx}`}
                  className={`merge-row ${dragIdx === idx ? "dragging" : ""}`}
                  draggable
                  onDragStart={() => setDragIdx(idx)}
                  onDragOver={(e) => e.preventDefault()}
                  onDrop={() => handleRowDrop(idx)}
                  onDragEnd={() => setDragIdx(null)}
                >
                  <GripVertical size={14} className="muted-text" />
                  <span className="merge-order-badge">{idx + 1}</span>
                  <FileText size={14} className="accent-icon" />
                  <div className="merge-file-info">
                    <div className="merge-file-name">{item.name}</div>
                    <div className="merge-file-path" title={item.path}>
                      {item.path}
                    </div>
                  </div>
                  <div className="merge-row-actions">
                    <button
                      type="button"
                      className="btn btn-icon btn-sm"
                      disabled={idx === 0}
                      onClick={() => moveItem(idx, -1)}
                    >
                      <ArrowUp size={13} />
                    </button>
                    <button
                      type="button"
                      className="btn btn-icon btn-sm"
                      disabled={idx === items.length - 1}
                      onClick={() => moveItem(idx, 1)}
                    >
                      <ArrowDown size={13} />
                    </button>
                    <button
                      type="button"
                      className="btn btn-icon btn-sm btn-danger"
                      onClick={() => removeItem(idx)}
                    >
                      <Trash2 size={13} />
                    </button>
                  </div>
                </div>
              ))}
            </div>
          )}

          <div className="modal-footer merge-footer">
            <button
              type="button"
              className="btn"
              disabled={busy || items.length === 0}
              onClick={() => runExport(true, false)}
            >
              {t.mergeSaveMdBtn}
            </button>
            <button
              type="button"
              className="btn"
              disabled={busy || items.length === 0}
              onClick={() => runExport(false, true)}
            >
              {t.mergeSavePdfBtn}
            </button>
            <button
              type="button"
              className="btn btn-primary"
              disabled={busy || items.length === 0}
              onClick={() => runExport(true, true)}
            >
              {t.mergeSaveBothBtn}
            </button>
          </div>
        </div>
      </div>
    </div>
  );
};
