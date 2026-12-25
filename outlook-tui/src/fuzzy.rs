use crate::model::Mail;

/// Scores a single mail against all free-text keywords (AND semantics).
/// Returns `Some(total_score)` if every keyword matches via exact substring,
/// fzf-style subsequence, or typo-tolerant word matching.
pub fn score_mail(mail: &Mail, keywords: &[String]) -> Option<i64> {
    if keywords.is_empty() {
        return Some(0);
    }

    let att_names = mail
        .attachments
        .iter()
        .map(|a| a.name.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    let sender = format!("{} {}", mail.from_name, mail.from_email);

    let mut total = 0i64;
    for kw in keywords {
        let q = kw.trim();
        if q.is_empty() {
            continue;
        }
        let mut best_for_kw: Option<i64> = None;

        if let Some(s) = score_field(&mail.subject, q, false) {
            best_for_kw = Some(best_for_kw.map_or(s * 3, |cur| cur.max(s * 3)));
        }
        if !att_names.is_empty() {
            if let Some(s) = score_field(&att_names, q, false) {
                let weighted = (s * 5) / 2;
                best_for_kw = Some(best_for_kw.map_or(weighted, |cur| cur.max(weighted)));
            }
        }
        if let Some(s) = score_field(&sender, q, false) {
            best_for_kw = Some(best_for_kw.map_or(s * 2, |cur| cur.max(s * 2)));
        }
        if !mail.body_text.is_empty() {
            if let Some(s) = score_field(&mail.body_text, q, true) {
                best_for_kw = Some(best_for_kw.map_or(s, |cur| cur.max(s)));
            }
        }

        total += best_for_kw?;
    }

    Some(total)
}

/// Fast-path scorer for pre-lowercased metadata fields (avoids repeated `.to_lowercase()` allocations
/// when scanning tens of thousands of emails in parallel across CPU cores).
pub fn score_prelowercased(
    subject_low: &str,
    att_low: &str,
    from_name_low: &str,
    from_email_low: &str,
    keywords_low: &[String],
) -> Option<i64> {
    if keywords_low.is_empty() {
        return Some(0);
    }

    let mut total = 0i64;
    for ql in keywords_low {
        if ql.is_empty() {
            continue;
        }
        let mut best: Option<i64> = None;

        if let Some(s) = score_field_low(subject_low, ql) {
            best = Some(best.map_or(s * 3, |cur| cur.max(s * 3)));
        }
        if !att_low.is_empty() {
            if let Some(s) = score_field_low(att_low, ql) {
                let w = (s * 5) / 2;
                best = Some(best.map_or(w, |cur| cur.max(w)));
            }
        }
        if let Some(s) = score_field_low(from_name_low, ql) {
            best = Some(best.map_or(s * 2, |cur| cur.max(s * 2)));
        }
        if let Some(s) = score_field_low(from_email_low, ql) {
            best = Some(best.map_or(s * 2, |cur| cur.max(s * 2)));
        }

        total += best?;
    }
    Some(total)
}

fn score_field_low(t_low: &str, q_low: &str) -> Option<i64> {
    if let Some(pos) = t_low.find(q_low) {
        return Some(550 - (pos.min(200) as i64 / 4));
    }

    if q_low.len() < 2 {
        return None;
    }

    // Fast ASCII zero-allocation path (handles 99% of English emails/attachments without any Vec alloc)
    if q_low.is_ascii() {
        let qb = q_low.as_bytes();
        let tb = t_low.as_bytes();
        let mut best = subsequence_score_ascii(tb, qb);

        if qb.len() >= 4 && qb.len() <= 32 {
            let max_dist = if qb.len() >= 7 { 2 } else { 1 };
            let q_mask = ascii_letter_mask(qb);

            for word in tb.split(|b| !b.is_ascii_alphanumeric()) {
                if word.len() < 3 || word.len() > 48 {
                    continue;
                }
                if word.len().abs_diff(qb.len()) > max_dist {
                    continue;
                }
                // Bitmask quick reject: if more than `max_dist` distinct query letters are missing, impossible!
                let missing = (q_mask & !ascii_letter_mask(word)).count_ones() as usize;
                if missing > max_dist {
                    continue;
                }
                let dist = damerau_levenshtein_bytes_stack(qb, word);
                if dist <= max_dist {
                    let score = 300 - (dist as i64 * 90);
                    best = Some(best.map_or(score, |cur| cur.max(score)));
                }
            }
        }
        return best;
    }

    // Unicode / CJK path
    let q_chars: Vec<char> = q_low.chars().collect();
    if q_chars.len() < 2 {
        return None;
    }
    subsequence_score(t_low, &q_chars, None)
}

#[inline]
fn ascii_letter_mask(bytes: &[u8]) -> u64 {
    let mut mask = 0u64;
    for &b in bytes {
        if b.is_ascii_lowercase() {
            mask |= 1u64 << (b - b'a');
        } else if b.is_ascii_digit() {
            mask |= 1u64 << (26 + (b - b'0'));
        }
    }
    mask
}

#[inline]
fn subsequence_score_ascii(tb: &[u8], qb: &[u8]) -> Option<i64> {
    if qb.len() > tb.len() {
        return None;
    }
    let mut qi = 0usize;
    let mut prev_idx: Option<usize> = None;
    let mut score = 200i64;

    for (ti, &tc) in tb.iter().enumerate() {
        if tc == qb[qi] {
            if let Some(prev) = prev_idx {
                if ti == prev + 1 {
                    score += 25;
                } else {
                    let gap = (ti - prev - 1) as i64;
                    score -= gap.min(20) * 3;
                }
            }
            if ti == 0 || !tb[ti - 1].is_ascii_alphanumeric() {
                score += 18;
            }
            prev_idx = Some(ti);
            qi += 1;
            if qi == qb.len() {
                return Some(score.max(10));
            }
        }
    }
    None
}

/// Zero-allocation stack-allocated Damerau-Levenshtein for ASCII words (len <= 48).
#[inline]
fn damerau_levenshtein_bytes_stack(a: &[u8], b: &[u8]) -> usize {
    let m = a.len();
    let n = b.len();
    let mut prev2 = [0usize; 50];
    let mut prev1 = [0usize; 50];
    let mut curr = [0usize; 50];

    for (j, slot) in prev1.iter_mut().enumerate().take(n + 1) {
        *slot = j;
    }

    for i in 1..=m {
        curr[0] = i;
        let ai = a[i - 1];
        for j in 1..=n {
            let cost = usize::from(ai != b[j - 1]);
            let mut val = (prev1[j] + 1)
                .min(curr[j - 1] + 1)
                .min(prev1[j - 1] + cost);
            if i > 1 && j > 1 && ai == b[j - 2] && a[i - 2] == b[j - 1] {
                val = val.min(prev2[j - 2] + 1);
            }
            curr[j] = val;
        }
        prev2[..=n].copy_from_slice(&prev1[..=n]);
        prev1[..=n].copy_from_slice(&curr[..=n]);
    }
    prev1[n]
}

/// Scores a single text field against one query token.
/// When `tight_window` is true (used for long email bodies), subsequence matches
/// must occur within a compact span to avoid noisy false positives across paragraphs.
pub fn score_field(text: &str, query: &str, tight_window: bool) -> Option<i64> {
    let q_low = query.to_lowercase();
    let t_low = text.to_lowercase();

    // 1. Exact substring match (highest relevance)
    if let Some(pos) = t_low.find(&q_low) {
        let boundary_bonus = if pos == 0
            || t_low[..pos]
                .chars()
                .next_back()
                .map(|c| !c.is_alphanumeric())
                .unwrap_or(true)
        {
            80
        } else {
            0
        };
        return Some(500 + boundary_bonus - (pos.min(200) as i64 / 4));
    }

    let q_chars: Vec<char> = q_low.chars().collect();
    if q_chars.len() < 2 {
        return None;
    }

    let mut best: Option<i64> = None;

    // 2. fzf-style subsequence match (great for "q4pdf", "預算定", etc.)
    if tight_window {
        // Check line-by-line on long bodies with a tight span limit
        let max_span = q_chars.len() * 3 + 6;
        for line in t_low.lines() {
            if let Some(s) = subsequence_score(line, &q_chars, Some(max_span)) {
                best = Some(best.map_or(s, |cur| cur.max(s)));
            }
        }
    } else if let Some(s) = subsequence_score(&t_low, &q_chars, None) {
        best = Some(best.map_or(s, |cur| cur.max(s)));
    }

    // 3. Typo-tolerant word match via Damerau-Levenshtein (for ASCII words len >= 4)
    if q_low.is_ascii() && q_chars.len() >= 4 {
        let max_dist = if q_chars.len() >= 7 { 2 } else { 1 };
        for word in t_low.split(|c: char| !c.is_alphanumeric()) {
            if word.len() < 3 {
                continue;
            }
            let w_chars: Vec<char> = word.chars().collect();
            if w_chars.len().abs_diff(q_chars.len()) > max_dist {
                continue;
            }
            let dist = damerau_levenshtein(&q_chars, &w_chars);
            if dist <= max_dist {
                let score = 300 - (dist as i64 * 90);
                best = Some(best.map_or(score, |cur| cur.max(score)));
            }
        }
    }

    best
}

/// Computes an fzf-like subsequence score.
/// Rewards consecutive runs and word-boundary hits, penalizes large gaps.
fn subsequence_score(text: &str, q_chars: &[char], max_span: Option<usize>) -> Option<i64> {
    let t_chars: Vec<char> = text.chars().collect();
    if q_chars.len() > t_chars.len() {
        return None;
    }

    let mut qi = 0usize;
    let mut first_idx = None;
    let mut last_idx = 0usize;
    let mut prev_idx: Option<usize> = None;
    let mut score = 200i64;

    for (ti, &tc) in t_chars.iter().enumerate() {
        if tc == q_chars[qi] {
            if first_idx.is_none() {
                first_idx = Some(ti);
            }
            // Consecutive match bonus
            if let Some(prev) = prev_idx {
                if ti == prev + 1 {
                    score += 25;
                } else {
                    let gap = (ti - prev - 1) as i64;
                    score -= gap.min(20) * 3;
                }
            }
            // Word boundary bonus
            if ti == 0 || !t_chars[ti - 1].is_alphanumeric() {
                score += 18;
            }
            prev_idx = Some(ti);
            last_idx = ti;
            qi += 1;
            if qi == q_chars.len() {
                break;
            }
        }
    }

    if qi != q_chars.len() {
        return None;
    }

    let span = last_idx - first_idx.unwrap_or(0) + 1;
    if let Some(limit) = max_span {
        if span > limit {
            return None;
        }
    }

    Some(score.max(10))
}

/// Optimal String Alignment (Damerau-Levenshtein) distance supporting
/// insertions, deletions, substitutions, and adjacent transpositions.
fn damerau_levenshtein(a: &[char], b: &[char]) -> usize {
    let m = a.len();
    let n = b.len();
    let mut dp = vec![vec![0usize; n + 1]; m + 1];

    for (i, row) in dp.iter_mut().enumerate().take(m + 1) {
        row[0] = i;
    }
    for (j, cell) in dp[0].iter_mut().enumerate().take(n + 1) {
        *cell = j;
    }

    for i in 1..=m {
        for j in 1..=n {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            let mut val = (dp[i - 1][j] + 1)
                .min(dp[i][j - 1] + 1)
                .min(dp[i - 1][j - 1] + cost);

            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                val = val.min(dp[i - 2][j - 2] + 1);
            }
            dp[i][j] = val;
        }
    }

    dp[m][n]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock::sample_mails;
    use chrono::Utc;

    #[test]
    fn matches_typos_and_fzf_subsequences() {
        let mails = sample_mails(Utc::now());
        let budget_mail = &mails[0]; // "Q4 預算審核 & Project Timeline 定案 [PDF]"

        // Typo tolerance: "projct" -> "Project", "budgt" -> "Budget", "timline" -> "Timeline"
        assert!(score_mail(budget_mail, &["projct".to_string()]).is_some());
        assert!(score_mail(budget_mail, &["budgt".to_string()]).is_some());
        assert!(score_mail(budget_mail, &["timline".to_string()]).is_some());

        // Transposition typo: "alxe" -> "Alex"
        assert!(score_mail(budget_mail, &["alxe".to_string()]).is_some());

        // fzf subsequence: English & Traditional Chinese
        assert!(score_mail(budget_mail, &["q4pdf".to_string()]).is_some());
        assert!(score_mail(budget_mail, &["預算定".to_string()]).is_some());

        // Unrelated query should not match
        assert!(score_mail(budget_mail, &["kubernetes".to_string()]).is_none());
    }
}
