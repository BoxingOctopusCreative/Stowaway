//! Fuzzy matching for Quick Search.

use crate::model::MenuItem;

/// Scores `needle` against `hay`, ignoring case. Returns `None` when the
/// characters don't all appear in order. Higher is better: prefix and
/// word-start matches and consecutive runs score more, gaps score less.
pub fn score(needle: &str, hay: &str) -> Option<i64> {
    let n: Vec<char> = needle
        .to_lowercase()
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    if n.is_empty() {
        return Some(0);
    }
    let h: Vec<char> = hay.to_lowercase().chars().collect();
    let mut score = 0i64;
    let mut hi = 0usize;
    let mut last: Option<usize> = None;
    for (k, &c) in n.iter().enumerate() {
        let found = (hi..h.len()).find(|&i| h[i] == c)?;
        let word_start = found == 0 || !h[found - 1].is_alphanumeric();
        score += 10;
        if found == 0 && k == 0 {
            score += 25;
        } else if word_start {
            score += 15;
        }
        if let Some(l) = last {
            if found == l + 1 {
                score += 12;
            } else {
                score -= (found - l - 1).min(10) as i64;
            }
        }
        last = Some(found);
        hi = found + 1;
    }
    score -= (h.len() as i64 - n.len() as i64).max(0) / 4;
    Some(score)
}

/// Ranks items for a query by their name, subtitle and owning app.
pub fn rank<'a>(query: &str, items: &'a [MenuItem]) -> Vec<&'a MenuItem> {
    let mut scored: Vec<(i64, &MenuItem)> = items
        .iter()
        .filter_map(|it| {
            let best = [
                score(query, &it.name).map(|s| s + 5),
                score(query, &it.subtitle),
                score(query, &it.bundle_id).map(|s| s - 10),
            ]
            .into_iter()
            .flatten()
            .max()?;
            Some((best, it))
        })
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.name.cmp(&b.1.name)));
    scored.into_iter().map(|(_, it)| it).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordering() {
        assert!(score("bt", "Bluetooth").is_some());
        assert!(score("zz", "Bluetooth").is_none());
        assert!(score("blu", "Bluetooth").unwrap() > score("blu", "Big Lunar Unit").unwrap());
        assert!(score("dr", "Dropbox").unwrap() > score("dr", "Hard drive").unwrap());
    }
}
