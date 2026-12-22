use std::collections::HashSet;
use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::Result;
use chrono::{DateTime, Utc};
use rusqlite::{params_from_iter, types::Value, Connection};

use crate::fuzzy::score_mail;
use crate::model::{Attachment, Mail};
use crate::query::ParsedQuery;

const RECALL_LIMIT: usize = 500;
const RETURN_LIMIT: usize = 200;

pub struct MailDb {
    conn: Connection,
}

#[derive(Debug, Clone)]
pub struct SearchResult {
    pub mails: Vec<Mail>,
    pub elapsed: Duration,
    pub parsed: ParsedQuery,
    pub fuzzy_active: bool,
    pub candidates_recalled: usize,
}

impl MailDb {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let conn = Connection::open(path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if let Ok(meta) = std::fs::metadata(path) {
                let mut perms = meta.permissions();
                perms.set_mode(0o600);
                let _ = std::fs::set_permissions(path, perms);
            }
        }
        let db = Self { conn };
        db.init_schema()?;
        Ok(db)
    }

    #[cfg(test)]
    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        let db = Self { conn };
        db.init_schema()?;
        Ok(db)
    }

    fn init_schema(&self) -> Result<()> {
        self.conn.execute_batch(
            r#"
            PRAGMA journal_mode = WAL;
            PRAGMA synchronous = NORMAL;
            PRAGMA cache_size = -32000;
            PRAGMA temp_store = MEMORY;

            CREATE TABLE IF NOT EXISTS messages (
                rowid INTEGER PRIMARY KEY AUTOINCREMENT,
                id TEXT NOT NULL UNIQUE,
                mailbox TEXT NOT NULL DEFAULT 'work@company.com',
                subject TEXT NOT NULL,
                from_name TEXT NOT NULL,
                from_email TEXT NOT NULL,
                to_addrs_json TEXT NOT NULL,
                cc_addrs_json TEXT NOT NULL,
                received_at TEXT NOT NULL,
                received_ts INTEGER NOT NULL,
                body_text TEXT NOT NULL,
                is_unread INTEGER NOT NULL,
                is_direct INTEGER NOT NULL,
                is_flagged INTEGER NOT NULL,
                folder TEXT NOT NULL,
                web_link TEXT NOT NULL,
                attachments_json TEXT NOT NULL,
                attachment_names TEXT NOT NULL,
                has_attachment INTEGER NOT NULL
            );
            "#,
        )?;

        // Migrate older local DBs that didn't have the `mailbox` column yet
        let has_mailbox_col: bool = self
            .conn
            .prepare("PRAGMA table_info(messages)")?
            .query_map([], |row| row.get::<_, String>(1))?
            .filter_map(|r| r.ok())
            .any(|name| name == "mailbox");
        if !has_mailbox_col {
            self.conn.execute(
                "ALTER TABLE messages ADD COLUMN mailbox TEXT NOT NULL DEFAULT 'work@company.com'",
                [],
            )?;
        }

        // Upgrade legacy unicode61 FTS table to FTS5 trigram if needed
        let fts_sql: Option<String> = self
            .conn
            .query_row(
                "SELECT sql FROM sqlite_master WHERE type = 'table' AND name = 'messages_fts'",
                [],
                |row| row.get(0),
            )
            .ok();
        let needs_fts_rebuild = match fts_sql {
            Some(sql) => !sql.to_lowercase().contains("trigram"),
            None => true,
        };

        if needs_fts_rebuild {
            self.conn.execute_batch(
                r#"
                DROP TRIGGER IF EXISTS messages_ai;
                DROP TRIGGER IF EXISTS messages_ad;
                DROP TRIGGER IF EXISTS messages_au;
                DROP TABLE IF EXISTS messages_fts;

                CREATE VIRTUAL TABLE messages_fts USING fts5(
                    subject,
                    from_name,
                    from_email,
                    body_text,
                    attachment_names,
                    content='messages',
                    content_rowid='rowid',
                    tokenize='trigram'
                );

                INSERT INTO messages_fts(messages_fts) VALUES('rebuild');
                "#,
            )?;
        }

        self.conn.execute_batch(
            r#"
            CREATE INDEX IF NOT EXISTS idx_messages_mailbox_ts ON messages(mailbox, received_ts DESC);
            CREATE INDEX IF NOT EXISTS idx_messages_unread_direct ON messages(mailbox, is_unread, is_direct, received_ts DESC);
            CREATE INDEX IF NOT EXISTS idx_messages_has_att ON messages(mailbox, has_attachment, received_ts DESC);
            CREATE INDEX IF NOT EXISTS idx_messages_mailbox_from ON messages(mailbox, from_email COLLATE NOCASE, received_ts DESC);

            CREATE TRIGGER IF NOT EXISTS messages_ai AFTER INSERT ON messages BEGIN
                INSERT INTO messages_fts(rowid, subject, from_name, from_email, body_text, attachment_names)
                VALUES (new.rowid, new.subject, new.from_name, new.from_email, new.body_text, new.attachment_names);
            END;

            CREATE TRIGGER IF NOT EXISTS messages_ad AFTER DELETE ON messages BEGIN
                INSERT INTO messages_fts(messages_fts, rowid, subject, from_name, from_email, body_text, attachment_names)
                VALUES('delete', old.rowid, old.subject, old.from_name, old.from_email, old.body_text, old.attachment_names);
            END;

            CREATE TRIGGER IF NOT EXISTS messages_au AFTER UPDATE ON messages BEGIN
                INSERT INTO messages_fts(messages_fts, rowid, subject, from_name, from_email, body_text, attachment_names)
                VALUES('delete', old.rowid, old.subject, old.from_name, old.from_email, old.body_text, old.attachment_names);
                INSERT INTO messages_fts(rowid, subject, from_name, from_email, body_text, attachment_names)
                VALUES (new.rowid, new.subject, new.from_name, new.from_email, new.body_text, new.attachment_names);
            END;
            "#,
        )?;
        Ok(())
    }

    pub fn count_all(&self) -> Result<usize> {
        let count: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM messages", [], |row| row.get(0))?;
        Ok(count as usize)
    }

    pub fn count_mailbox(&self, mailbox: &str) -> Result<usize> {
        let count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM messages WHERE mailbox = ?1",
            [mailbox.to_lowercase()],
            |row| row.get(0),
        )?;
        Ok(count as usize)
    }

    /// Lazy-loads `body_text` for a single message (used by the right-hand Preview pane).
    pub fn get_body(&self, id: &str) -> Result<String> {
        let body: String = self.conn.query_row(
            "SELECT body_text FROM messages WHERE id = ?1",
            [id],
            |row| row.get(0),
        )?;
        Ok(body)
    }

    /// Streams all lightweight metadata rows (zero `body_text` I/O) for one mailbox
    /// to build the in-memory parallel `MemIndex`.
    pub fn load_mailbox_meta(&self, mailbox: &str) -> Result<Vec<Mail>> {
        let sql = format!(
            "{} WHERE m.mailbox = ? ORDER BY m.received_ts DESC",
            SELECT_META_COLS
        );
        self.query_meta_rows(&sql, &[Value::Text(mailbox.to_lowercase())])
    }

    pub fn clear(&self) -> Result<()> {
        self.conn.execute("DELETE FROM messages", [])?;
        Ok(())
    }

    pub fn upsert_many(&mut self, mails: &[Mail]) -> Result<()> {
        let tx = self.conn.transaction()?;
        {
            let mut stmt = tx.prepare(
                r#"
                INSERT INTO messages (
                    id, mailbox, subject, from_name, from_email,
                    to_addrs_json, cc_addrs_json,
                    received_at, received_ts, body_text,
                    is_unread, is_direct, is_flagged,
                    folder, web_link,
                    attachments_json, attachment_names, has_attachment
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18)
                ON CONFLICT(id) DO UPDATE SET
                    mailbox = excluded.mailbox,
                    subject = excluded.subject,
                    from_name = excluded.from_name,
                    from_email = excluded.from_email,
                    to_addrs_json = excluded.to_addrs_json,
                    cc_addrs_json = excluded.cc_addrs_json,
                    received_at = excluded.received_at,
                    received_ts = excluded.received_ts,
                    body_text = excluded.body_text,
                    is_unread = excluded.is_unread,
                    is_direct = excluded.is_direct,
                    is_flagged = excluded.is_flagged,
                    folder = excluded.folder,
                    web_link = excluded.web_link,
                    attachments_json = excluded.attachments_json,
                    attachment_names = excluded.attachment_names,
                    has_attachment = excluded.has_attachment
                "#,
            )?;

            for mail in mails {
                let to_json = serde_json::to_string(&mail.to_addrs)?;
                let cc_json = serde_json::to_string(&mail.cc_addrs)?;
                let att_json = serde_json::to_string(&mail.attachments)?;
                let att_names = mail
                    .attachments
                    .iter()
                    .map(|a| a.name.as_str())
                    .collect::<Vec<_>>()
                    .join(" ");
                let has_att = if mail.attachments.is_empty() { 0i64 } else { 1i64 };

                stmt.execute(rusqlite::params![
                    mail.id,
                    mail.mailbox.to_lowercase(),
                    mail.subject,
                    mail.from_name,
                    mail.from_email,
                    to_json,
                    cc_json,
                    mail.received_at.to_rfc3339(),
                    mail.received_at.timestamp(),
                    mail.body_text,
                    mail.is_unread as i64,
                    mail.is_direct as i64,
                    mail.is_flagged as i64,
                    mail.folder,
                    mail.web_link,
                    att_json,
                    att_names,
                    has_att,
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn toggle_unread(&self, id: &str) -> Result<bool> {
        self.conn.execute(
            "UPDATE messages SET is_unread = CASE WHEN is_unread = 1 THEN 0 ELSE 1 END WHERE id = ?1",
            [id],
        )?;
        let unread: i64 = self.conn.query_row(
            "SELECT is_unread FROM messages WHERE id = ?1",
            [id],
            |row| row.get(0),
        )?;
        Ok(unread == 1)
    }

    pub fn toggle_flagged(&self, id: &str) -> Result<bool> {
        self.conn.execute(
            "UPDATE messages SET is_flagged = CASE WHEN is_flagged = 1 THEN 0 ELSE 1 END WHERE id = ?1",
            [id],
        )?;
        let flagged: i64 = self.conn.query_row(
            "SELECT is_flagged FROM messages WHERE id = ?1",
            [id],
            |row| row.get(0),
        )?;
        Ok(flagged == 1)
    }

    /// Counts how many messages match a structured Saved View query inside `active_mailbox`
    /// using pure SQL `COUNT(*)` (instant even with 100k+ messages).
    #[allow(dead_code)]
    pub fn count_view(
        &self,
        active_mailbox: &str,
        raw_query: &str,
        vip_list: &[String],
        now: DateTime<Utc>,
    ) -> Result<usize> {
        let parsed = ParsedQuery::parse(raw_query, now);
        let (where_sql, params) = build_structured_where(active_mailbox, &parsed, vip_list);
        let sql = format!("SELECT COUNT(*) FROM messages m WHERE {}", where_sql);
        let count: i64 = self
            .conn
            .query_row(&sql, params_from_iter(params.iter()), |row| row.get(0))?;
        Ok(count as usize)
    }

    /// Two-stage search strictly scoped to `active_mailbox` (zero `body_text` I/O on list fetch):
    /// - No keywords: pure indexed SQLite query (`LIMIT 200`).
    /// - With keywords:
    ///   Stage 1A: SQLite FTS5 trigram recall (handles exact substrings + typos via 3-gram OR).
    ///   Stage 1B: If recall < 50, SQLite C-level subsequence LIKE on metadata columns (`subject`, `from_name`, `attachment_names`)
    ///   handles fzf jumps (e.g. `q4pdf`, `預算定`) & 2-char CJK words without loading `body_text`.
    ///   Stage 2:  Rust fuzzy rerank on at most `RECALL_LIMIT` candidates.
    pub fn search(
        &self,
        active_mailbox: &str,
        raw_query: &str,
        vip_list: &[String],
        now: DateTime<Utc>,
    ) -> Result<SearchResult> {
        let start = Instant::now();
        let parsed = ParsedQuery::parse(raw_query, now);
        let (base_where, base_params) = build_structured_where(active_mailbox, &parsed, vip_list);

        if parsed.keywords.is_empty() {
            let sql = format!(
                "{} WHERE {} ORDER BY m.received_ts DESC LIMIT {}",
                SELECT_META_COLS, base_where, RETURN_LIMIT
            );
            let mails = self.query_meta_rows(&sql, &base_params)?;
            let count = mails.len();
            return Ok(SearchResult {
                mails,
                elapsed: start.elapsed(),
                parsed,
                fuzzy_active: false,
                candidates_recalled: count,
            });
        }

        // --- Stage 1A: FTS5 trigram inverted-index recall ---
        let mut recalled: Vec<Mail> = Vec::new();
        let mut seen_ids: HashSet<String> = HashSet::new();

        if let Some(fts_expr) = build_trigram_fts_expr(&parsed.keywords) {
            let mut params = base_params.clone();
            params.push(Value::Text(fts_expr));
            let sql = format!(
                "{} WHERE {} AND m.rowid IN (SELECT rowid FROM messages_fts WHERE messages_fts MATCH ? LIMIT {}) ORDER BY m.received_ts DESC LIMIT {}",
                SELECT_META_COLS, base_where, RECALL_LIMIT * 2, RECALL_LIMIT
            );
            if let Ok(rows) = self.query_meta_rows(&sql, &params) {
                for m in rows {
                    if seen_ids.insert(m.id.clone()) {
                        recalled.push(m);
                    }
                }
            }
        }

        // --- Stage 1B: Typo / subsequence / short-word recall (only when Stage 1A found 0 hits) ---
        if recalled.is_empty() {
            let remaining = RECALL_LIMIT;
            // 1B-i: FTS5 trigram OR-of-3grams for typo tolerance (e.g. "projct" -> "pro" OR "roj" OR "ojc" OR "jct")
            if let Some(typo_fts) = build_typo_trigram_fts_expr(&parsed.keywords) {
                let mut params = base_params.clone();
                params.push(Value::Text(typo_fts));
                let sql = format!(
                    "{} WHERE {} AND m.rowid IN (SELECT rowid FROM messages_fts WHERE messages_fts MATCH ? LIMIT {}) ORDER BY m.received_ts DESC LIMIT {}",
                    SELECT_META_COLS, base_where, RECALL_LIMIT * 2, remaining
                );
                if let Ok(rows) = self.query_meta_rows(&sql, &params) {
                    for m in rows {
                        if seen_ids.insert(m.id.clone()) {
                            recalled.push(m);
                        }
                    }
                }
            }

            // 1B-ii: SQLite C-level subsequence LIKE on lightweight metadata columns
            // (handles fzf jumps like `q4pdf`, `預算定`, and 2-char CJK like `預算`)
            if recalled.is_empty() {
                let remaining = RECALL_LIMIT.saturating_sub(recalled.len());
                let mut like_where = base_where.clone();
                let mut params = base_params.clone();

                for kw in &parsed.keywords {
                    let sub_pat = build_subsequence_like_pattern(kw);
                    like_where.push_str(
                        " AND (m.subject LIKE ? OR m.from_name LIKE ? OR m.from_email LIKE ? OR m.attachment_names LIKE ?)",
                    );
                    for _ in 0..4 {
                        params.push(Value::Text(sub_pat.clone()));
                    }
                }

                let sql = format!(
                    "{} WHERE {} ORDER BY m.received_ts DESC LIMIT {}",
                    SELECT_META_COLS, like_where, remaining
                );
                if let Ok(rows) = self.query_meta_rows(&sql, &params) {
                    for m in rows {
                        if seen_ids.insert(m.id.clone()) {
                            recalled.push(m);
                        }
                    }
                }
            }
        }

        let candidates_recalled = recalled.len();

        // --- Stage 2: Rust fuzzy rerank on recalled candidates only ---
        let mut scored: Vec<(i64, Mail)> = recalled
            .into_iter()
            .filter_map(|m| {
                // If it came from FTS5 body match, metadata score may be None; give a baseline body-match score.
                let meta_score = score_mail(&m, &parsed.keywords);
                match meta_score {
                    Some(s) => Some((s, m)),
                    None => {
                        // Verify against body_text only when metadata didn't match (rare FTS body-only hit)
                        if let Ok(body) = self.get_body(&m.id) {
                            let mut with_body = m;
                            with_body.body_text = body;
                            let s = score_mail(&with_body, &parsed.keywords)?;
                            with_body.body_text.clear();
                            Some((s, with_body))
                        } else {
                            None
                        }
                    }
                }
            })
            .collect();

        scored.sort_by(|(sa, ma), (sb, mb)| {
            sb.cmp(sa).then_with(|| mb.received_at.cmp(&ma.received_at))
        });

        let mails: Vec<Mail> = scored
            .into_iter()
            .take(RETURN_LIMIT)
            .map(|(_, m)| m)
            .collect();

        Ok(SearchResult {
            mails,
            elapsed: start.elapsed(),
            parsed,
            fuzzy_active: true,
            candidates_recalled,
        })
    }

    fn query_meta_rows(&self, sql: &str, params: &[Value]) -> Result<Vec<Mail>> {
        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt.query_map(params_from_iter(params.iter()), |row| {
            let to_json: String = row.get(5)?;
            let cc_json: String = row.get(6)?;
            let received_str: String = row.get(7)?;
            let att_json: String = row.get(13)?;

            let to_addrs: Vec<String> = serde_json::from_str(&to_json).unwrap_or_default();
            let cc_addrs: Vec<String> = serde_json::from_str(&cc_json).unwrap_or_default();
            let attachments: Vec<Attachment> = serde_json::from_str(&att_json).unwrap_or_default();
            let received_at = DateTime::parse_from_rfc3339(&received_str)
                .map(|dt| dt.with_timezone(&Utc))
                .unwrap_or_else(|_| Utc::now());

            Ok(Mail {
                id: row.get(0)?,
                mailbox: row.get(1)?,
                subject: row.get(2)?,
                from_name: row.get(3)?,
                from_email: row.get(4)?,
                to_addrs,
                cc_addrs,
                received_at,
                // Intentionally empty: lazy-loaded via `get_body()` only for the previewed email!
                body_text: String::new(),
                is_unread: row.get::<_, i64>(8)? == 1,
                is_direct: row.get::<_, i64>(9)? == 1,
                is_flagged: row.get::<_, i64>(10)? == 1,
                folder: row.get(11)?,
                web_link: row.get(12)?,
                attachments,
            })
        })?;

        let mut out = Vec::new();
        for mail in rows {
            out.push(mail?);
        }
        Ok(out)
    }
}

const SELECT_META_COLS: &str = r#"
    SELECT
        m.id, m.mailbox, m.subject, m.from_name, m.from_email,
        m.to_addrs_json, m.cc_addrs_json,
        m.received_at,
        m.is_unread, m.is_direct, m.is_flagged,
        m.folder, m.web_link, m.attachments_json
    FROM messages m
"#;

fn build_structured_where(
    active_mailbox: &str,
    parsed: &ParsedQuery,
    vip_list: &[String],
) -> (String, Vec<Value>) {
    let target_mailbox = parsed
        .mailbox
        .as_deref()
        .unwrap_or(active_mailbox)
        .to_lowercase();

    let mut sql = String::from("m.mailbox = ?");
    let mut params: Vec<Value> = vec![Value::Text(target_mailbox)];

    for sender in &parsed.from {
        sql.push_str(" AND (LOWER(m.from_name) LIKE ? OR LOWER(m.from_email) LIKE ?)");
        let pat = format!("%{}%", sender.to_lowercase());
        params.push(Value::Text(pat.clone()));
        params.push(Value::Text(pat));
    }

    for recipient in &parsed.to {
        sql.push_str(" AND LOWER(m.to_addrs_json) LIKE ?");
        params.push(Value::Text(format!("%{}%", recipient.to_lowercase())));
    }

    for subj in &parsed.subject {
        sql.push_str(" AND LOWER(m.subject) LIKE ?");
        params.push(Value::Text(format!("%{}%", subj.to_lowercase())));
    }

    for ext in &parsed.ext {
        sql.push_str(" AND LOWER(m.attachment_names) LIKE ?");
        params.push(Value::Text(format!("%.{}%", ext.to_lowercase())));
    }

    if let Some(folder) = &parsed.folder {
        sql.push_str(" AND LOWER(m.folder) = ?");
        params.push(Value::Text(folder.clone()));
    }

    if let Some(has_att) = parsed.has_attachment {
        sql.push_str(" AND m.has_attachment = ?");
        params.push(Value::Integer(if has_att { 1 } else { 0 }));
    }

    if let Some(unread) = parsed.is_unread {
        sql.push_str(" AND m.is_unread = ?");
        params.push(Value::Integer(if unread { 1 } else { 0 }));
    }

    if let Some(direct) = parsed.is_direct {
        sql.push_str(" AND m.is_direct = ?");
        params.push(Value::Integer(if direct { 1 } else { 0 }));
    }

    if let Some(flagged) = parsed.is_flagged {
        sql.push_str(" AND m.is_flagged = ?");
        params.push(Value::Integer(if flagged { 1 } else { 0 }));
    }

    if let Some(after) = parsed.after {
        sql.push_str(" AND m.received_ts >= ?");
        params.push(Value::Integer(after.timestamp()));
    }

    if let Some(before) = parsed.before {
        sql.push_str(" AND m.received_ts <= ?");
        params.push(Value::Integer(before.timestamp()));
    }

    if parsed.is_vip == Some(true) {
        if vip_list.is_empty() {
            sql.push_str(" AND 0 = 1");
        } else {
            let mut clauses = Vec::new();
            for vip in vip_list {
                if vip.contains('@') {
                    clauses.push("m.from_email = ? COLLATE NOCASE");
                    params.push(Value::Text(vip.to_lowercase()));
                } else {
                    clauses.push("(LOWER(m.from_email) LIKE ? OR LOWER(m.from_name) LIKE ?)");
                    let pat = format!("%{}%", vip.to_lowercase());
                    params.push(Value::Text(pat.clone()));
                    params.push(Value::Text(pat));
                }
            }
            sql.push_str(&format!(" AND ({})", clauses.join(" OR ")));
        }
    }

    (sql, params)
}

fn escape_fts_phrase(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\"\""))
}

/// Builds an FTS5 trigram AND expression for all keywords with >= 3 chars.
fn build_trigram_fts_expr(keywords: &[String]) -> Option<String> {
    let parts: Vec<String> = keywords
        .iter()
        .filter(|kw| kw.chars().count() >= 3)
        .map(|kw| escape_fts_phrase(kw))
        .collect();
    if parts.is_empty() {
        None
    } else {
        Some(parts.join(" AND "))
    }
}

/// Builds a typo-tolerant FTS5 trigram expression by splitting each >= 4 char keyword
/// into overlapping 3-grams joined with OR (e.g. "projct" -> ("pro" OR "roj" OR "ojc" OR "jct")).
fn build_typo_trigram_fts_expr(keywords: &[String]) -> Option<String> {
    let mut kw_groups = Vec::new();
    for kw in keywords {
        let chars: Vec<char> = kw.chars().collect();
        if chars.len() < 4 {
            continue;
        }
        let mut trigrams: Vec<String> = Vec::new();
        for w in chars.windows(3) {
            let tg: String = w.iter().collect();
            let escaped = escape_fts_phrase(&tg);
            if !trigrams.contains(&escaped) {
                trigrams.push(escaped);
            }
        }
        if !trigrams.is_empty() {
            kw_groups.push(format!("({})", trigrams.join(" OR ")));
        }
    }
    if kw_groups.is_empty() {
        None
    } else {
        Some(kw_groups.join(" AND "))
    }
}

/// Converts "q4pdf" -> "%q%4%p%d%f%" or "預算定" -> "%預%算%定%" for SQLite LIKE subsequence recall.
fn build_subsequence_like_pattern(kw: &str) -> String {
    let mut pat = String::with_capacity(kw.len() * 2 + 1);
    pat.push('%');
    for ch in kw.chars() {
        if ch == '%' || ch == '_' {
            continue;
        }
        pat.push(ch);
        pat.push('%');
    }
    pat
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock::sample_mails;

    #[test]
    fn mailbox_isolation_and_two_stage_fuzzy_work() {
        let now = Utc::now();
        let mut db = MailDb::open_in_memory().unwrap();
        let mails = sample_mails(now);
        db.upsert_many(&mails).unwrap();

        let vips = vec!["vp.lin@company.com".to_string(), "alex.chen@company.com".to_string()];

        // Strictly scoped to work@company.com
        let work_all = db.search("work@company.com", "", &vips, now).unwrap();
        assert!(!work_all.mails.is_empty());
        assert!(work_all.mails.iter().all(|m| m.mailbox == "work@company.com"));
        // Lazy body: list query does not load body_text
        assert!(work_all.mails[0].body_text.is_empty());
        assert!(!db.get_body(&work_all.mails[0].id).unwrap().is_empty());

        // Typo tolerance via FTS5 trigram OR recall ("projct" -> Project)
        let typo = db.search("work@company.com", "projct", &vips, now).unwrap();
        assert!(!typo.mails.is_empty());
        assert!(typo.fuzzy_active);

        // Chinese subsequence via C-level LIKE recall ("預算定")
        let zh_fuzzy = db.search("work@company.com", "預算定", &vips, now).unwrap();
        assert!(!zh_fuzzy.mails.is_empty());

        // 2-char Chinese ("預算")
        let zh2 = db.search("work@company.com", "預算", &vips, now).unwrap();
        assert!(!zh2.mails.is_empty());

        // Strict isolation: "信用卡" belongs to personal@outlook.com only
        let cross_leak = db.search("work@company.com", "信用卡", &vips, now).unwrap();
        assert!(cross_leak.mails.is_empty());

        let personal_hit = db.search("personal@outlook.com", "信用卡", &vips, now).unwrap();
        assert_eq!(personal_hit.mails.len(), 1);
    }
}
