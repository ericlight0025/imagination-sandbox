use chrono::{DateTime, Duration, NaiveDate, Utc};

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ParsedQuery {
    pub mailbox: Option<String>,
    pub from: Vec<String>,
    pub to: Vec<String>,
    pub subject: Vec<String>,
    pub ext: Vec<String>,
    pub folder: Option<String>,
    pub has_attachment: Option<bool>,
    pub is_unread: Option<bool>,
    pub is_direct: Option<bool>,
    pub is_vip: Option<bool>,
    pub is_flagged: Option<bool>,
    pub after: Option<DateTime<Utc>>,
    pub before: Option<DateTime<Utc>>,
    pub keywords: Vec<String>,
}

impl ParsedQuery {
    pub fn parse(input: &str, now: DateTime<Utc>) -> Self {
        let mut parsed = ParsedQuery::default();
        for token in tokenize(input) {
            if let Some((key, val)) = token.split_once(':') {
                let key_low = key.to_lowercase();
                let val_trimmed = val.trim_matches('"');
                if val_trimmed.is_empty() {
                    continue;
                }
                match key_low.as_str() {
                    "mailbox" | "account" => parsed.mailbox = Some(val_trimmed.to_lowercase()),
                    "from" => parsed.from.push(val_trimmed.to_string()),
                    "to" => parsed.to.push(val_trimmed.to_string()),
                    "subject" => parsed.subject.push(val_trimmed.to_string()),
                    "ext" => parsed
                        .ext
                        .push(val_trimmed.trim_start_matches('.').to_lowercase()),
                    "folder" => parsed.folder = Some(val_trimmed.to_lowercase()),
                    "has" => {
                        if val_trimmed.eq_ignore_ascii_case("attachment")
                            || val_trimmed.eq_ignore_ascii_case("attachments")
                        {
                            parsed.has_attachment = Some(true);
                        }
                    }
                    "is" => match val_trimmed.to_lowercase().as_str() {
                        "unread" => parsed.is_unread = Some(true),
                        "read" => parsed.is_unread = Some(false),
                        "direct" => parsed.is_direct = Some(true),
                        "broadcast" | "group" => parsed.is_direct = Some(false),
                        "vip" | "boss" => parsed.is_vip = Some(true),
                        "flagged" | "starred" => parsed.is_flagged = Some(true),
                        _ => parsed.keywords.push(token),
                    },
                    "after" => {
                        if let Some(dt) = parse_date_expr(val_trimmed, now) {
                            parsed.after = Some(dt);
                        }
                    }
                    "before" => {
                        if let Some(dt) = parse_date_expr(val_trimmed, now) {
                            parsed.before = Some(dt);
                        }
                    }
                    _ => parsed.keywords.push(token),
                }
            } else {
                let kw = token.trim_matches('"').to_string();
                if !kw.is_empty() {
                    parsed.keywords.push(kw);
                }
            }
        }
        parsed
    }

    pub fn highlight_terms(&self) -> Vec<String> {
        let mut terms = self.keywords.clone();
        terms.extend(self.subject.iter().cloned());
        terms.extend(self.from.iter().cloned());
        terms
    }
}

/// Splits input by whitespace while respecting quoted phrases like `subject:"Q4 Budget"`.
fn tokenize(input: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;

    for ch in input.chars() {
        match ch {
            '"' => {
                in_quotes = !in_quotes;
                current.push(ch);
            }
            c if c.is_whitespace() && !in_quotes => {
                if !current.is_empty() {
                    tokens.push(std::mem::take(&mut current));
                }
            }
            _ => current.push(ch),
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}

/// Parses relative durations like `7d`, `24h`, `2w` or ISO dates like `2026-12-01`.
fn parse_date_expr(expr: &str, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
    let lower = expr.to_lowercase();
    if let Some(num) = lower.strip_suffix('d') {
        if let Ok(days) = num.parse::<i64>() {
            return Some(now - Duration::days(days));
        }
    }
    if let Some(num) = lower.strip_suffix('h') {
        if let Ok(hours) = num.parse::<i64>() {
            return Some(now - Duration::hours(hours));
        }
    }
    if let Some(num) = lower.strip_suffix('w') {
        if let Ok(weeks) = num.parse::<i64>() {
            return Some(now - Duration::weeks(weeks));
        }
    }
    if let Ok(date) = NaiveDate::parse_from_str(expr, "%Y-%m-%d") {
        return date.and_hms_opt(0, 0, 0).map(|ndt| ndt.and_utc());
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn parses_saved_view_and_structured_queries() {
        let now = Utc.with_ymd_and_hms(2026, 12, 22, 5, 0, 0).unwrap();
        let q = ParsedQuery::parse("from:alex is:unread is:direct has:attachment after:7d 預算", now);

        assert_eq!(q.from, vec!["alex"]);
        assert_eq!(q.is_unread, Some(true));
        assert_eq!(q.is_direct, Some(true));
        assert_eq!(q.has_attachment, Some(true));
        assert_eq!(q.after, Some(now - Duration::days(7)));
        assert_eq!(q.keywords, vec!["預算"]);
    }

    #[test]
    fn parses_ext_and_vip_and_quoted_phrase() {
        let now = Utc.with_ymd_and_hms(2026, 12, 22, 5, 0, 0).unwrap();
        let q = ParsedQuery::parse("is:vip ext:.pdf subject:\"Q4 Budget\"", now);

        assert_eq!(q.is_vip, Some(true));
        assert_eq!(q.ext, vec!["pdf"]);
        assert_eq!(q.subject, vec!["Q4 Budget"]);
    }
}
