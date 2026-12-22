/**
 * Windows kök yolu normalizasyonu ve iç içe kök (parent/child) tespiti.
 */
export function normalizeRootPath(path: string): string {
  const trimmed = path.trim();
  if (/^[a-zA-Z]:[\\/]$/.test(trimmed)) {
    return `${trimmed.slice(0, 2)}\\`;
  }
  return trimmed.replace(/[\\/]+$/, "");
}

function comparable(path: string): string {
  return normalizeRootPath(path).toLowerCase().replace(/\//g, "\\");
}

export function isSameRoot(a: string, b: string): boolean {
  return comparable(a) === comparable(b);
}

/** `child`, `parent` klasörünün (veya sürücüsünün) altında mı? */
export function isParentPath(parent: string, child: string): boolean {
  const p = comparable(parent).replace(/\\+$/, "");
  const c = comparable(child).replace(/\\+$/, "");
  if (!p || !c || p === c) return false;
  return c.startsWith(`${p}\\`);
}

export interface RootOverlap {
  /** Yeni yolun altında kalan mevcut kökler */
  children: string[];
  /** Yeni yolu kapsayan mevcut üst kökler */
  parents: string[];
}

export function findOverlappingRoots(
  newPath: string,
  roots: { path: string }[]
): RootOverlap {
  const children: string[] = [];
  const parents: string[] = [];
  for (const r of roots) {
    if (isSameRoot(r.path, newPath)) continue;
    if (isParentPath(r.path, newPath)) {
      parents.push(r.path);
    } else if (isParentPath(newPath, r.path)) {
      children.push(r.path);
    }
  }
  return { children, parents };
}
