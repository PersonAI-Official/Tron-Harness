/**
 * Reorder a subset of items in place while preserving the slot positions
 * occupied by those items inside the full list (e.g. pinned partition or
 * same-level directory siblings).
 */
export function reorderBySlots<T>(
  items: readonly T[],
  getId: (item: T) => string,
  orderedSubsetIds: readonly string[],
): T[] {
  if (orderedSubsetIds.length < 2) return [...items];

  const itemById = new Map<string, T>();
  for (const item of items) {
    itemById.set(getId(item), item);
  }

  const targetIds = new Set(orderedSubsetIds);
  if (targetIds.size !== orderedSubsetIds.length) return [...items];

  const slots: number[] = [];
  items.forEach((item, index) => {
    if (targetIds.has(getId(item))) {
      slots.push(index);
    }
  });

  if (slots.length !== orderedSubsetIds.length) return [...items];

  const next = [...items];
  slots.forEach((slotIndex, offset) => {
    const replacement = itemById.get(orderedSubsetIds[offset]);
    if (replacement) {
      next[slotIndex] = replacement;
    }
  });
  return next;
}

/**
 * Compute the resulting ID order when dragging `sourceId` before or after `targetId`.
 * Returns `null` when the drop is a no-op or invalid.
 */
export function computeReorderedIds(
  ids: readonly string[],
  sourceId: string,
  targetId: string,
  edge: "before" | "after",
): string[] | null {
  if (sourceId === targetId) return null;
  const fromIndex = ids.indexOf(sourceId);
  const targetIndex = ids.indexOf(targetId);
  if (fromIndex < 0 || targetIndex < 0) return null;

  const remaining = ids.filter((id) => id !== sourceId);
  const adjustedTargetIndex = remaining.indexOf(targetId);
  if (adjustedTargetIndex < 0) return null;

  const insertIndex = edge === "after" ? adjustedTargetIndex + 1 : adjustedTargetIndex;
  const next = [...remaining];
  next.splice(insertIndex, 0, sourceId);

  if (next.every((id, index) => id === ids[index])) {
    return null;
  }
  return next;
}
