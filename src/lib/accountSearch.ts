type SearchRow = { phone: string; name: string; username: string };

export function indexAccounts(rows: SearchRow[]) {
  return rows.map(a => [a.phone, a.name, a.username].join("\u0000").toLowerCase());
}

export function searchTerm(search: string) {
  return search.toLowerCase().replace(/^\+/, "");
}

export function retainSelection(previous: Set<string>, rows: { id: string }[]) {
  if (!previous.size) return previous;
  const available = new Set(rows.map(a => a.id));
  const next = new Set([...previous].filter(id => available.has(id)));
  return next.size === previous.size ? previous : next;
}

export function hasSelectionConflict(groups: string[][], selected: Set<string>) {
  return groups.some(group => {
    let count = 0;
    return group.some(id => selected.has(id) && ++count > 1);
  });
}
