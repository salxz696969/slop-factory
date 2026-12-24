export const RECENT_THREAD_LIMIT = 10;

const GROUP_THREAD_LIMIT = 30;

/** A sidebar group's threads: the visited ones first, most recent on top, then the rest in order. */
export function recentGroupThreads(
  visits: readonly string[],
  groupKeys: readonly string[],
  visibleKeys: ReadonlySet<string>,
): readonly string[] {
  const group = new Set(groupKeys.filter((key) => visibleKeys.has(key)));
  return [...new Set([...visits.filter((key) => group.has(key)), ...group])].slice(
    0,
    GROUP_THREAD_LIMIT,
  );
}

interface RecentThreadFillCandidate {
  readonly key: string;
  readonly recentUse: number;
}

/** Visits come first and are never cut; fill candidates top the list up to the limit. */
export function recentThreadList(
  visits: readonly string[],
  visibleKeys: ReadonlySet<string>,
  fill: readonly RecentThreadFillCandidate[] | (() => readonly RecentThreadFillCandidate[]),
): { readonly keys: readonly string[]; readonly ownCount: number } {
  const keys = visits.filter((key) => visibleKeys.has(key));
  const ownCount = keys.length;
  if (ownCount >= RECENT_THREAD_LIMIT) return { keys, ownCount };
  const candidates = typeof fill === "function" ? fill() : fill;
  const seen = new Set(keys);
  for (const candidate of candidates.toSorted((a, b) => b.recentUse - a.recentUse)) {
    if (keys.length >= RECENT_THREAD_LIMIT) break;
    if (seen.has(candidate.key) || !visibleKeys.has(candidate.key)) continue;
    seen.add(candidate.key);
    keys.push(candidate.key);
  }
  return { keys, ownCount };
}
