use std::collections::{HashMap, HashSet};

/// Sparse integer spacing for sidebar ordering (Trello-style 2^16 step).
/// Most drag-and-drop reorder operations update only a single row via midpoint.
pub(crate) const SORT_ORDER_STEP: i64 = 65_536;

/// Compute the minimal `(code, new_sort_order)` updates for a reorder request.
///
/// `current` must list all active items in the scope in their effective current order.
/// `submitted` may be a subset (e.g. pinned partition, unpinned partition, or same-level siblings).
/// Returns `None` if `submitted` contains an unknown or duplicate code.
pub(crate) fn compute_sort_order_updates(
    current: &[(String, Option<i64>)],
    submitted: &[String],
) -> Option<Vec<(String, i64)>> {
    if submitted.is_empty() {
        return Some(Vec::new());
    }

    let mut seen = HashSet::with_capacity(submitted.len());
    for code in submitted {
        if !seen.insert(code.as_str()) {
            return None;
        }
    }

    let current_map: HashMap<&str, Option<i64>> = current
        .iter()
        .map(|(code, order)| (code.as_str(), *order))
        .collect();

    let mut slots = Vec::with_capacity(submitted.len());
    for (idx, (code, _)) in current.iter().enumerate() {
        if seen.contains(code.as_str()) {
            slots.push(idx);
        }
    }
    if slots.len() != submitted.len() {
        return None;
    }

    let current_codes: Vec<&str> = current.iter().map(|(code, _)| code.as_str()).collect();
    let mut reordered_codes = current_codes.clone();
    for (offset, &slot) in slots.iter().enumerate() {
        reordered_codes[slot] = submitted[offset].as_str();
    }

    if reordered_codes == current_codes {
        return Some(Vec::new());
    }

    if let Some((moved_code, target_idx)) = detect_single_move(&current_codes, &reordered_codes) {
        let left = target_idx
            .checked_sub(1)
            .and_then(|idx| current_map.get(reordered_codes[idx]).copied());
        let right = reordered_codes
            .get(target_idx + 1)
            .and_then(|code| current_map.get(code).copied());

        if let Some(new_order) = compute_midpoint_order(left, right) {
            return Some(vec![(moved_code.to_owned(), new_order)]);
        }
    }

    let updates = reordered_codes
        .iter()
        .enumerate()
        .filter_map(|(idx, &code)| {
            let target = (idx as i64).saturating_mul(SORT_ORDER_STEP);
            let existing = current_map.get(code).copied().flatten();
            (existing != Some(target)).then(|| (code.to_owned(), target))
        })
        .collect();
    Some(updates)
}

fn detect_single_move<'a>(current: &[&'a str], reordered: &[&'a str]) -> Option<(&'a str, usize)> {
    let first = (0..current.len()).find(|&idx| current[idx] != reordered[idx])?;
    let last = (0..current.len())
        .rev()
        .find(|&idx| current[idx] != reordered[idx])?;

    // Moved earlier: item at `last` in `current` is now at `first` in `reordered`.
    if reordered[first] == current[last] && reordered[first + 1..=last] == current[first..last] {
        return Some((reordered[first], first));
    }

    // Moved later: item at `first` in `current` is now at `last` in `reordered`.
    if reordered[last] == current[first] && reordered[first..last] == current[first + 1..=last] {
        return Some((reordered[last], last));
    }

    None
}

fn compute_midpoint_order(left: Option<Option<i64>>, right: Option<Option<i64>>) -> Option<i64> {
    match (left, right) {
        // Placing at index 0.
        (None, None) => Some(0),
        (None, Some(None)) => Some(0),
        (None, Some(Some(r))) => r.checked_sub(SORT_ORDER_STEP),
        // Placing after a `None` item would invert `Some < None`, so rebalance instead.
        (Some(None), _) => None,
        // Placing after a ranked item at the end (or before `None` items).
        (Some(Some(l)), None) | (Some(Some(l)), Some(None)) => l.checked_add(SORT_ORDER_STEP),
        // Placing strictly between two ranked items.
        (Some(Some(l)), Some(Some(r))) => {
            if r > l && (r as i128 - l as i128) > 1 {
                let mid = l as i128 + (r as i128 - l as i128) / 2;
                i64::try_from(mid).ok()
            } else {
                None
            }
        }
    }
}
