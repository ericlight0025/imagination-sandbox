use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::Result;
use chrono::{DateTime, Utc};
use rusqlite::{params_from_iter, types::Value, Connection};

use crate::fuzzy::score_mail;
use crate::model::{Attachment, Mail};
use crate::query::ParsedQuery;

pub struct MailDb {
    conn: Connection,
}

#[derive(Debug, Clone)]
pub struct SearchResult {
    pub mails: Vec<Mail>,
    pub elapsed: Duration,
    pub parsed: ParsedQuery,
    pub fuzzy_active: bool,
}

impl MailDb {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let conn = Connection::open(path)?;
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

        self.conn.execute_batch(
            r#"
            CREATE INDEX IF NOT EXISTS idx_messages_mailbox_ts ON messages(mailbox, received_ts DESC);
            CREATE INDEX IF NOT EXISTS idx_messages_unread_direct ON messages(mailbox, is_unread, is_direct);

            CREATE VIRTUAL TABLE IF NOT EXISTS messages_fts USING fts5(
                subject,
                from_name,
                from_email,
                body_text,
                attachment_names,
                content='messages',
                content_rowid='rowid'
            );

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
            "SELECT COUNT(*) FROM messages WHERE LOWER(mailbox) = LOWER(?1)",
            [mailbox],
            |row| row.get(0),
        )?;
        Ok(count as usize)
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
                    mail.mailbox,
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

    /// Searches strictly within `active_mailbox` (unless overridden by `mailbox:<addr>` in the query).
    /// Structured filters run in SQLite; free-text keywords use fzf-style + typo-tolerant fuzzy ranking.
    pub fn search(
        &self,
        active_mailbox: &str,
        raw_query: &str,
        vip_list: &[String],
        now: DateTime<Utc>,
    ) -> Result<SearchResult> {
        let start = Instant::now();
        let parsed = ParsedQuery::parse(raw_query, now);
        let target_mailbox = parsed
            .mailbox
            .as_deref()
            .unwrap_or(active_mailbox)
            .to_lowercase();

        let mut sql = String::from(
            r#"
            SELECT
                m.id, m.mailbox, m.subject, m.from_name, m.from_email,
                m.to_addrs_json, m.cc_addrs_json,
                m.received_at, m.body_text,
                m.is_unread, m.is_direct, m.is_flagged,
                m.folder, m.web_link, m.attachments_json
            FROM messages m
            WHERE LOWER(m.mailbox) = ?
            "#,
        );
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
                let clauses: Vec<&str> = vip_list
                    .iter()
                    .map(|_| "(LOWER(m.from_email) LIKE ? OR LOWER(m.from_name) LIKE ?)")
                    .collect();
                sql.push_str(&format!(" AND ({})", clauses.join(" OR ")));
                for vip in vip_list {
                    let pat = format!("%{}%", vip.to_lowercase());
                    params.push(Value::Text(pat.clone()));
                    params.push(Value::Text(pat));
                }
            }
        }

        sql.push_str(" ORDER BY m.received_ts DESC");
        if parsed.keywords.is_empty() {
            sql.push_str(" LIMIT 200");
        }

        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(params_from_iter(params.iter()), |row| {
            let to_json: String = row.get(5)?;
            let cc_json: String = row.get(6)?;
            let received_str: String = row.get(7)?;
            let att_json: String = row.get(14)?;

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
                body_text: row.get(8)?,
                is_unread: row.get::<_, i64>(9)? == 1,
                is_direct: row.get::<_, i64>(10)? == 1,
                is_flagged: row.get::<_, i64>(11)? == 1,
                folder: row.get(12)?,
                web_link: row.get(13)?,
                attachments,
            })
        })?;

        let mut candidates = Vec::new();
        for mail in rows {
            candidates.push(mail?);
        }

        let fuzzy_active = !parsed.keywords.is_empty();
        let mails = if fuzzy_active {
            let mut scored: Vec<(i64, Mail)> = candidates
                .into_iter()
                .filter_map(|m| score_mail(&m, &parsed.keywords).map(|s| (s, m)))
                .collect();
            scored.sort_by(|(sa, ma), (sb, mb)| {
                sb.cmp(sa).then_with(|| mb.received_at.cmp(&ma.received_at))
            });
            scored.into_iter().take(200).map(|(_, m)| m).collect()
        } else {
            candidates
        };

        Ok(SearchResult {
            mails,
            elapsed: start.elapsed(),
            parsed,
            fuzzy_active,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock::sample_mails;

    #[test]
    fn mailbox_isolation_and_fuzzy_search_work() {
        let now = Utc::now();
        let mut db = MailDb::open_in_memory().unwrap();
        let mails = sample_mails(now);
        db.upsert_many(&mails).unwrap();

        let vips = vec!["vp.lin@company.com".to_string(), "alex.chen@company.com".to_string()];

        // Strictly scoped to work@company.com — must never leak personal@outlook.com
        let work_all = db.search("work@company.com", "", &vips, now).unwrap();
        assert!(!work_all.mails.is_empty());
        assert!(work_all.mails.iter().all(|m| m.mailbox == "work@company.com"));

        // Strictly scoped to personal@outlook.com
        let personal_all = db.search("personal@outlook.com", "", &vips, now).unwrap();
        assert!(!personal_all.mails.is_empty());
        assert!(personal_all.mails.iter().all(|m| m.mailbox == "personal@outlook.com"));

        // View 1 in work mailbox
        let v1 = db.search("work@company.com", "is:unread is:direct", &vips, now).unwrap();
        assert!(!v1.mails.is_empty());
        assert!(v1.mails.iter().all(|m| m.is_unread && m.is_direct && m.mailbox == "work@company.com"));

        // Fuzzy typo & Chinese subsequence search inside work mailbox
        let typo = db.search("work@company.com", "projct", &vips, now).unwrap();
        assert!(!typo.mails.is_empty());
        assert!(typo.fuzzy_active);

        let zh_fuzzy = db.search("work@company.com", "預算定", &vips, now).unwrap();
        assert!(!zh_fuzzy.mails.is_empty());

        // Searching "信用卡" in work mailbox must return 0 (it belongs to personal@outlook.com)
        let cross_leak = db.search("work@company.com", "信用卡", &vips, now).unwrap();
        assert!(cross_leak.mails.is_empty());

        // Searching "信用卡" in personal mailbox finds it
        let personal_hit = db.search("personal@outlook.com", "信用卡", &vips, now).unwrap();
        assert_eq!(personal_hit.mails.len(), 1);
    }
}
