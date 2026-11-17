import { ObjectRow } from './object-row';

export type SortField = 'name' | 'lastModified' | 'size';
export type SortDirection = 'asc' | 'desc';

export interface SortState {
  readonly field: SortField;
  readonly direction: SortDirection;
}

export interface ListFilter {
  readonly search: string;
  readonly showDeleted: boolean;
}

export function filterRows(
  rows: readonly ObjectRow[],
  filter: ListFilter,
): ObjectRow[] {
  const needle = filter.search.trim().toLowerCase();
  return rows.filter(
    (row) =>
      (filter.showDeleted || !row.deleted) &&
      (needle === '' || row.key.toLowerCase().includes(needle)),
  );
}

function compareField(a: ObjectRow, b: ObjectRow, field: SortField): number {
  if (field === 'size') {
    return a.size - b.size;
  }
  if (field === 'lastModified') {
    return a.lastModified.localeCompare(b.lastModified);
  }
  return a.key.localeCompare(b.key, undefined, {
    numeric: true,
    sensitivity: 'base',
  });
}

/** Folders always come first; ties fall back to the name, then the version listing order. */
export function sortRows(
  rows: readonly ObjectRow[],
  sort: SortState,
): ObjectRow[] {
  const sign = sort.direction === 'asc' ? 1 : -1;
  return [...rows].sort((a, b) => {
    if (a.folder !== b.folder) {
      return a.folder ? -1 : 1;
    }
    return compareField(a, b, sort.field) * sign || compareField(a, b, 'name');
  });
}
