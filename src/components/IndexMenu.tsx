import React, { useEffect, useRef, useState } from "react";
import {
  Check,
  ChevronDown,
  Globe,
  Layers,
  Plus,
  RefreshCw,
  Trash2,
} from "lucide-react";
import type { TDict } from "../i18n";
import type { IndexInfo, SearchScope } from "../types";
import { formatBytes } from "./PreviewPane";

interface IndexMenuProps {
  indexes: IndexInfo[];
  scope: SearchScope;
  activeIndex: IndexInfo | null;
  busy: boolean;
  busyLabel: string | null;
  t: TDict;
  onSelectAll: () => void;
  onSelectIndex: (id: string) => void;
  onCreate: (name: string) => Promise<void>;
  onDelete: () => void;
}

export const IndexMenu: React.FC<IndexMenuProps> = ({
  indexes,
  scope,
  activeIndex,
  busy,
  busyLabel,
  t,
  onSelectAll,
  onSelectIndex,
  onCreate,
  onDelete,
}) => {
  const [open, setOpen] = useState(false);
  const [creating, setCreating] = useState(false);
  const [newName, setNewName] = useState("");
  const [createError, setCreateError] = useState<string | null>(null);
  const [submitting, setSubmitting] = useState(false);
  const rootRef = useRef<HTMLDivElement | null>(null);
  const inputRef = useRef<HTMLInputElement | null>(null);

  useEffect(() => {
    if (!open) return;
    const onDocMouseDown = (e: MouseEvent) => {
      if (rootRef.current && !rootRef.current.contains(e.target as Node)) {
        setOpen(false);
      }
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") setOpen(false);
    };
    document.addEventListener("mousedown", onDocMouseDown);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("mousedown", onDocMouseDown);
      document.removeEventListener("keydown", onKey);
    };
  }, [open]);

  useEffect(() => {
    if (creating) {
      const timer = window.setTimeout(() => inputRef.current?.focus(), 0);
      return () => window.clearTimeout(timer);
    }
  }, [creating]);

  useEffect(() => {
    if (!open) {
      setCreating(false);
      setNewName("");
      setCreateError(null);
    }
  }, [open]);

  const label =
    scope === "all" ? t.indexAllScope : activeIndex?.name ?? "Genel";

  const submitCreate = async (e: React.FormEvent) => {
    e.preventDefault();
    const trimmed = newName.trim();
    if (!trimmed || submitting || busy) return;
    setSubmitting(true);
    setCreateError(null);
    try {
      await onCreate(trimmed);
      setOpen(false);
    } catch (err) {
      setCreateError(String(err));
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <div className="index-switcher" ref={rootRef}>
      <button
        type="button"
        className={`btn index-select-btn ${scope === "all" ? "scope-all" : ""}`}
        onClick={() => setOpen((v) => !v)}
        disabled={busy}
        title={
          busy && busyLabel
            ? busyLabel
            : activeIndex
            ? `${t.indexSwitcherTitle} — ${t.indexActiveLabel(activeIndex.name)}`
            : t.indexSwitcherTitle
        }
        aria-haspopup="listbox"
        aria-expanded={open}
      >
        {busy ? (
          <RefreshCw size={15} className="spin" />
        ) : scope === "all" ? (
          <Globe size={15} />
        ) : (
          <Layers size={15} />
        )}
        <span className="index-select-label">
          {busy && busyLabel ? busyLabel : label}
        </span>
        <ChevronDown size={13} />
      </button>
      <button
        type="button"
        className="btn btn-icon-only index-delete-btn"
        onClick={onDelete}
        disabled={busy || !activeIndex}
        title={
          activeIndex
            ? t.indexDeleteTooltip(activeIndex.name)
            : t.indexDeleteBtn
        }
        aria-label={t.indexDeleteBtn}
      >
        <Trash2 size={15} />
      </button>

      {open && (
        <div className="dropdown-panel index-menu-panel" role="listbox">
          <div className="dropdown-header">
            <span>{t.indexMenuTitle}</span>
            <button
              type="button"
              className="link-btn"
              onClick={() => setOpen(false)}
            >
              {t.close}
            </button>
          </div>

          <button
            type="button"
            role="option"
            aria-selected={scope === "all"}
            className={`dropdown-item index-menu-item ${
              scope === "all" ? "scope-selected" : ""
            }`}
            onClick={() => {
              setOpen(false);
              onSelectAll();
            }}
          >
            <Globe size={15} />
            <span className="index-item-main">
              <span className="index-item-name">{t.indexAllScope}</span>
              <span className="index-item-sub">{t.indexAllHint}</span>
            </span>
            {scope === "all" && <Check size={15} className="index-check" />}
          </button>

          <div className="index-menu-sep" />

          <div className="index-menu-list">
            {indexes.map((ix) => {
              const isActive = ix.id === activeIndex?.id;
              const isCurrent = scope === "active" && isActive;
              return (
                <button
                  key={ix.id}
                  type="button"
                  role="option"
                  aria-selected={isCurrent}
                  className={`dropdown-item index-menu-item ${
                    isCurrent ? "selected" : ""
                  }`}
                  onClick={() => {
                    setOpen(false);
                    onSelectIndex(ix.id);
                  }}
                >
                  <Layers size={15} />
                  <span className="index-item-main">
                    <span className="index-item-name">
                      <span className="index-item-title-text">{ix.name}</span>
                      {isActive && (
                        <span className="index-active-badge">
                          {t.indexActiveBadge}
                        </span>
                      )}
                    </span>
                    <span className="index-item-sub">
                      {t.indexMeta(ix.fileCount, formatBytes(ix.totalBytes))}
                    </span>
                  </span>
                  {isCurrent && <Check size={15} className="index-check" />}
                </button>
              );
            })}
          </div>

          <div className="index-menu-sep" />

          {creating ? (
            <form className="index-create-form" onSubmit={submitCreate}>
              <input
                ref={inputRef}
                type="text"
                value={newName}
                onChange={(e) => {
                  setNewName(e.target.value);
                  setCreateError(null);
                }}
                placeholder={t.indexNamePlaceholder}
                maxLength={40}
                disabled={submitting}
              />
              <div className="index-suggest-chips">
                {t.indexNameSuggestions.map((s) => (
                  <button
                    key={s}
                    type="button"
                    className={`pill ${
                      newName.trim().toLowerCase() === s.toLowerCase()
                        ? "active"
                        : ""
                    }`}
                    onClick={() => {
                      setNewName(s);
                      setCreateError(null);
                      inputRef.current?.focus();
                    }}
                  >
                    {s}
                  </button>
                ))}
              </div>
              {createError && (
                <div className="index-create-error">{createError}</div>
              )}
              <div className="index-create-actions">
                <button
                  type="button"
                  className="btn btn-sm"
                  onClick={() => setCreating(false)}
                  disabled={submitting}
                >
                  {t.cancel}
                </button>
                <button
                  type="submit"
                  className="btn btn-primary btn-sm"
                  disabled={!newName.trim() || submitting || busy}
                >
                  {submitting ? (
                    <RefreshCw size={13} className="spin" />
                  ) : (
                    <Plus size={13} />
                  )}{" "}
                  {t.indexCreateBtn}
                </button>
              </div>
            </form>
          ) : (
            <button
              type="button"
              className="dropdown-item index-new-btn"
              onClick={() => setCreating(true)}
              disabled={busy}
            >
              <Plus size={15} /> {t.indexNewBtn}
            </button>
          )}
        </div>
      )}
    </div>
  );
};
