use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use rayon::prelude::*;

use crate::config::SavedView;
use crate::db::SearchResult;
use crate::fuzzy::score_prelowercased;
use crate::model::Mail;
use crate::query::ParsedQuery;

const RETURN_LIMIT: usize = 200;

struct IndexedEntry {
    mail: Mail,
    received_ts: i64,
    subject_low: String,
    from_name_low: String,
    from_email_low: String,
    to_low: String,
    att_names_low: String,
    folder_low: String,
    has_attachment: bool,
}

impl IndexedEntry {
    fn from_mail(mail: Mail) -> Self {
        let received_ts = mail.received_at.timestamp();
        let subject_low = mail.subject.to_lowercase();
        let from_name_low = mail.from_name.to_lowercase();
        let from_email_low = mail.from_email.to_lowercase();
        let to_low = mail.to_addrs.join(" ").to_lowercase();
        let att_names_low = mail
            .attachments
            .iter()
            .map(|a| a.name.to_lowercase())
            .collect::<Vec<_>>()
            .join(" ");
        let folder_low = mail.folder.to_lowercase();
        let has_attachment = !mail.attachments.is_empty();

        Self {
            mail,
            received_ts,
            subject_low,
            from_name_low,
            from_email_low,
            to_low,
            att_names_low,
            folder_low,
            has_attachment,
        }
    }
}

/// Multi-core in-memory metadata index for a single locked mailbox.
/// Keeps ~15 MB for 50,000 emails (zero `body_text`), enabling sub-10ms parallel
/// fuzzy/typo/subsequence search and parallel multi-query execution via Rayon.
pub struct MemIndex {
    #[allow(dead_code)]
    pub mailbox: String,
    entries: Vec<IndexedEntry>,
}

impl MemIndex {
    pub fn build(mailbox: String, mails: Vec<Mail>) -> Self {
        let entries: Vec<IndexedEntry> = mails
            .into_par_iter()
            .map(IndexedEntry::from_mail)
            .collect();
        Self { mailbox, entries }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn set_unread(&mut self, id: &str, unread: bool) {
        if let Some(e) = self.entries.iter_mut().find(|e| e.mail.id == id) {
            e.mail.is_unread = unread;
        }
    }

    pub fn set_flagged(&mut self, id: &str, flagged: bool) {
        if let Some(e) = self.entries.iter_mut().find(|e| e.mail.id == id) {
            e.mail.is_flagged = flagged;
        }
    }

    /// Parallel multi-core search over all entries in this mailbox.
    pub fn search(&self, raw_query: &str, vip_list: &[String], now: DateTime<Utc>) -> SearchResult {
        let start = Instant::now();
        let parsed = ParsedQuery::parse(raw_query, now);

        let from_lows: Vec<String> = parsed.from.iter().map(|s| s.to_lowercase()).collect();
        let to_lows: Vec<String> = parsed.to.iter().map(|s| s.to_lowercase()).collect();
        let subj_lows: Vec<String> = parsed.subject.iter().map(|s| s.to_lowercase()).collect();
        let ext_lows: Vec<String> = parsed.ext.iter().map(|s| format!(".{}", s.to_lowercase())).collect();
        let vip_lows: Vec<String> = vip_list.iter().map(|s| s.to_lowercase()).collect();
        let kw_lows: Vec<String> = parsed.keywords.iter().map(|s| s.to_lowercase()).collect();
        let after_ts = parsed.after.map(|d| d.timestamp());
        let before_ts = parsed.before.map(|d| d.timestamp());

        let fuzzy_active = !kw_lows.is_empty();

        if !fuzzy_active {
            // Fast structured-only parallel filter (entries are already sorted by received_ts DESC)
            let matched: Vec<Mail> = self
                .entries
                .par_iter()
                .filter(|e| {
                    matches_structured(
                        e,
                        &parsed,
                        &from_lows,
                        &to_lows,
                        &subj_lows,
                        &ext_lows,
                        &vip_lows,
                        after_ts,
                        before_ts,
                    )
                })
                .map(|e| e.mail.clone())
                .collect();

            let total_matched = matched.len();
            let mails = matched.into_iter().take(RETURN_LIMIT).collect();
            return SearchResult {
                mails,
                elapsed: start.elapsed(),
                parsed,
                fuzzy_active: false,
                candidates_recalled: total_matched,
            };
        }

        // Parallel structured filter + fuzzy/typo/subsequence scoring across all CPU cores
        let mut scored: Vec<(i64, i64, usize)> = self
            .entries
            .par_iter()
            .enumerate()
            .filter_map(|(idx, e)| {
                if !matches_structured(
                    e,
                    &parsed,
                    &from_lows,
                    &to_lows,
                    &subj_lows,
                    &ext_lows,
                    &vip_lows,
                    after_ts,
                    before_ts,
                ) {
                    return None;
                }
                let score = score_prelowercased(
                    &e.subject_low,
                    &e.att_names_low,
                    &e.from_name_low,
                    &e.from_email_low,
                    &kw_lows,
                )?;
                Some((score, e.received_ts, idx))
            })
            .collect();

        let candidates_recalled = scored.len();
        scored.par_sort_unstable_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));

        let mails: Vec<Mail> = scored
            .into_iter()
            .take(RETURN_LIMIT)
            .map(|(_, _, idx)| self.entries[idx].mail.clone())
            .collect();

        SearchResult {
            mails,
            elapsed: start.elapsed(),
            parsed,
            fuzzy_active: true,
            candidates_recalled,
        }
    }

    /// Executes a batch of multiple queries simultaneously across CPU cores.
    pub fn search_multi(
        &self,
        queries: &[&str],
        vip_list: &[String],
        now: DateTime<Utc>,
    ) -> (Vec<SearchResult>, Duration) {
        let start = Instant::now();
        let results: Vec<SearchResult> = queries
            .par_iter()
            .map(|q| self.search(q, vip_list, now))
            .collect();
        (results, start.elapsed())
    }

    /// Computes badge counts for all Saved Views in parallel.
    pub fn count_views(
        &self,
        views: &[SavedView],
        vip_list: &[String],
        now: DateTime<Utc>,
    ) -> Vec<(char, usize)> {
        let vip_lows: Vec<String> = vip_list.iter().map(|s| s.to_lowercase()).collect();
        views
            .par_iter()
            .map(|v| {
                let parsed = ParsedQuery::parse(&v.query, now);
                let from_lows: Vec<String> = parsed.from.iter().map(|s| s.to_lowercase()).collect();
                let to_lows: Vec<String> = parsed.to.iter().map(|s| s.to_lowercase()).collect();
                let subj_lows: Vec<String> = parsed.subject.iter().map(|s| s.to_lowercase()).collect();
                let ext_lows: Vec<String> = parsed.ext.iter().map(|s| format!(".{}", s.to_lowercase())).collect();
                let after_ts = parsed.after.map(|d| d.timestamp());
                let before_ts = parsed.before.map(|d| d.timestamp());

                let cnt = self
                    .entries
                    .par_iter()
                    .filter(|e| {
                        matches_structured(
                            e,
                            &parsed,
                            &from_lows,
                            &to_lows,
                            &subj_lows,
                            &ext_lows,
                            &vip_lows,
                            after_ts,
                            before_ts,
                        )
                    })
                    .count();
                (v.key, cnt)
            })
            .collect()
    }
}

#[allow(clippy::too_many_arguments)]
#[inline]
fn matches_structured(
    e: &IndexedEntry,
    parsed: &ParsedQuery,
    from_lows: &[String],
    to_lows: &[String],
    subj_lows: &[String],
    ext_lows: &[String],
    vip_lows: &[String],
    after_ts: Option<i64>,
    before_ts: Option<i64>,
) -> bool {
    if let Some(u) = parsed.is_unread {
        if e.mail.is_unread != u {
            return false;
        }
    }
    if let Some(d) = parsed.is_direct {
        if e.mail.is_direct != d {
            return false;
        }
    }
    if let Some(f) = parsed.is_flagged {
        if e.mail.is_flagged != f {
            return false;
        }
    }
    if let Some(ha) = parsed.has_attachment {
        if e.has_attachment != ha {
            return false;
        }
    }
    if let Some(after) = after_ts {
        if e.received_ts < after {
            return false;
        }
    }
    if let Some(before) = before_ts {
        if e.received_ts > before {
            return false;
        }
    }
    if let Some(folder) = &parsed.folder {
        if &e.folder_low != folder {
            return false;
        }
    }
    if parsed.is_vip == Some(true) {
        let hit = vip_lows
            .iter()
            .any(|v| e.from_email_low.contains(v) || e.from_name_low.contains(v));
        if !hit {
            return false;
        }
    }
    for f in from_lows {
        if !e.from_name_low.contains(f) && !e.from_email_low.contains(f) {
            return false;
        }
    }
    for t in to_lows {
        if !e.to_low.contains(t) {
            return false;
        }
    }
    for s in subj_lows {
        if !e.subject_low.contains(s) {
            return false;
        }
    }
    for ext in ext_lows {
        if !e.att_names_low.contains(ext) {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::default_saved_views;
    use crate::mock::sample_mails;

    #[test]
    fn mem_index_search_multi_and_count_views_work() {
        let now = Utc::now();
        let work_mails: Vec<Mail> = sample_mails(now)
            .into_iter()
            .filter(|m| m.mailbox == "work@company.com")
            .collect();
        let index = MemIndex::build("work@company.com".to_string(), work_mails);
        let vips = vec![
            "vp.lin@company.com".to_string(),
            "alex.chen@company.com".to_string(),
            "director.wu@company.com".to_string(),
        ];

        // Parallel Saved Views counts
        let views = default_saved_views();
        let counts = index.count_views(&views, &vips, now);
        assert_eq!(counts[0], ('0', 10));
        assert_eq!(counts[1].0, '1');
        assert!(counts[1].1 >= 3);
        assert_eq!(counts[3], ('3', 4));

        // Parallel Multi-Query batch
        let queries = ["is:unread is:direct", "projct", "預算定", "q4pdf", "信用卡"];
        let (results, _elapsed) = index.search_multi(&queries, &vips, now);
        assert_eq!(results.len(), 5);
        assert!(!results[0].mails.is_empty());
        assert_eq!(results[1].mails.len(), 1); // typo "projct"
        assert_eq!(results[2].mails.len(), 1); // Chinese subsequence "預算定"
        assert_eq!(results[3].mails.len(), 1); // attachment subsequence "q4pdf"
        assert!(results[4].mails.is_empty());  // strict mailbox isolation ("信用卡" is personal)
    }
}

