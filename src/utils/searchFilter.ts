export interface FilterableRecord {
  name: string;
  dir: string;
  file: string;
  snipset: string;
  ext: string;
}

/**
 * Sonuç listesi içi arama: boşlukla ayrılan her terim ad/yol/özet/uzantı
 * alanlarından herhangi birinde geçmeli (Türkçe büyük/küçük harf duyarlı).
 */
function foldForFilter(value: string, locale: string): string {
  return value
    .toLocaleLowerCase(locale)
    .replace(/\u0307/g, "")
    .replace(/[ıİI]/g, "i");
}

export function matchesResultFilter(
  rec: FilterableRecord,
  filter: string,
  locale = "tr-TR"
): boolean {
  const terms = foldForFilter(filter.trim(), locale)
    .split(/\s+/)
    .filter(Boolean);
  if (terms.length === 0) return true;
  const haystack = foldForFilter(
    [rec.name, rec.dir, rec.file, rec.snipset, rec.ext].join(" "),
    locale
  );
  return terms.every((term) => haystack.includes(term));
}

export function filterSearchRecords<T extends FilterableRecord>(
  records: T[],
  filter: string,
  locale = "tr-TR"
): T[] {
  if (!filter.trim()) return records;
  return records.filter((rec) => matchesResultFilter(rec, filter, locale));
}
