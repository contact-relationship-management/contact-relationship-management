/** Import mappings refer to trimmed header text, so identical headers cannot be selected by position. */
export function importColumns(columns: readonly string[]) {
  const seen = new Set<string>();
  const repeated = new Set<string>();
  for (const column of columns) {
    if (seen.has(column)) repeated.add(column);
    seen.add(column);
  }
  return {
    repeated,
    selectable: columns.filter(
      (column) => column !== "" && !repeated.has(column),
    ),
  };
}
