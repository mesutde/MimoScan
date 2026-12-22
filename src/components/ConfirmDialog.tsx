import React from "react";
import { useModalA11y } from "../hooks/useModalA11y";

interface ConfirmDialogProps {
  open: boolean;
  title: string;
  message: string;
  confirmLabel: string;
  cancelLabel: string;
  warning?: string | null;
  icon?: React.ReactNode;
  /** Varsayılan: "app-confirm-backdrop" (tam ekran). Modal içi için "confirm-overlay" verilebilir. */
  overlayClassName?: string;
  busy?: boolean;
  onCancel: () => void;
  onConfirm: () => void | Promise<void>;
}

export const ConfirmDialog: React.FC<ConfirmDialogProps> = ({
  open,
  title,
  message,
  confirmLabel,
  cancelLabel,
  warning,
  icon,
  overlayClassName = "app-confirm-backdrop",
  busy = false,
  onCancel,
  onConfirm,
}) => {
  const dialogRef = useModalA11y(open, onCancel);
  if (!open) return null;
  return (
    <div
      className={overlayClassName}
      onClick={(e) => {
        e.stopPropagation();
        if (!busy) onCancel();
      }}
    >
      <div
        ref={dialogRef}
        className="confirm-card"
        role="dialog"
        aria-modal="true"
        aria-label={title}
        onClick={(e) => e.stopPropagation()}
      >
        <div className="confirm-head">
          <div className="confirm-icon">{icon}</div>
          <div className="confirm-title">{title}</div>
        </div>
        <p className="confirm-body">{message}</p>
        {warning && <div className="confirm-warning">{warning}</div>}
        <div className="confirm-actions">
          <button
            type="button"
            className="btn"
            onClick={onCancel}
            disabled={busy}
          >
            {cancelLabel}
          </button>
          <button
            type="button"
            className="btn btn-primary"
            onClick={onConfirm}
            disabled={busy}
          >
            {confirmLabel}
          </button>
        </div>
      </div>
    </div>
  );
};
