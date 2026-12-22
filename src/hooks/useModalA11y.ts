import { useEffect, useRef } from "react";

const modalStack: symbol[] = [];

function isTopModal(id: symbol): boolean {
  return modalStack[modalStack.length - 1] === id;
}

/**
 * Modal erişilebilirliği: rol/odak tuzağı, Esc ile kapatma (yalnızca en üstteki modal),
 * açılışta ilk odaklanabilir öğeye odaklanma ve kapanışta odak iadesi.
 */
export function useModalA11y(open: boolean, onClose: () => void) {
  const containerRef = useRef<HTMLDivElement | null>(null);
  const onCloseRef = useRef(onClose);
  onCloseRef.current = onClose;
  const idRef = useRef<symbol>(Symbol("modal"));

  useEffect(() => {
    if (!open) return;
    const id = idRef.current;
    const previous = document.activeElement as HTMLElement | null;
    modalStack.push(id);
    const node = containerRef.current;

    const getFocusable = () =>
      Array.from(
        node?.querySelectorAll<HTMLElement>(
          'button:not([disabled]), [href], input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])'
        ) ?? []
      ).filter((el) => el.offsetParent !== null || el === document.activeElement);

    const focusTimer = window.setTimeout(() => {
      if (isTopModal(id)) {
        const first = getFocusable()[0];
        if (first) first.focus();
      }
    }, 0);

    const handler = (e: KeyboardEvent) => {
      if (!isTopModal(id)) return;
      if (e.key === "Escape") {
        e.stopPropagation();
        onCloseRef.current();
        return;
      }
      if (e.key !== "Tab" || !node) return;
      const items = getFocusable();
      if (items.length === 0) {
        e.preventDefault();
        return;
      }
      const firstEl = items[0];
      const lastEl = items[items.length - 1];
      const active = document.activeElement as HTMLElement | null;
      if (e.shiftKey) {
        if (active === firstEl || !node.contains(active)) {
          e.preventDefault();
          lastEl.focus();
        }
      } else if (active === lastEl || !node.contains(active)) {
        e.preventDefault();
        firstEl.focus();
      }
    };

    document.addEventListener("keydown", handler);
    return () => {
      window.clearTimeout(focusTimer);
      document.removeEventListener("keydown", handler);
      const idx = modalStack.indexOf(id);
      if (idx >= 0) modalStack.splice(idx, 1);
      previous?.focus?.();
    };
  }, [open]);

  return containerRef;
}
