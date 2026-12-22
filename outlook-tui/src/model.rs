use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Attachment {
    pub name: String,
    pub size_bytes: u64,
    pub content_type: String,
}

impl Attachment {
    pub fn human_size(&self) -> String {
        const KB: f64 = 1024.0;
        const MB: f64 = 1024.0 * 1024.0;
        let bytes = self.size_bytes as f64;
        if bytes >= MB {
            format!("{:.1} MB", bytes / MB)
        } else if bytes >= KB {
            format!("{:.0} KB", bytes / KB)
        } else {
            format!("{} B", self.size_bytes)
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Mail {
    pub id: String,
    pub mailbox: String,
    pub subject: String,
    pub from_name: String,
    pub from_email: String,
    pub to_addrs: Vec<String>,
    pub cc_addrs: Vec<String>,
    pub received_at: DateTime<Utc>,
    pub body_text: String,
    pub is_unread: bool,
    /// True when the email is addressed directly to the user (not a mailing list / CC-only broadcast).
    pub is_direct: bool,
    pub is_flagged: bool,
    pub folder: String,
    pub web_link: String,
    pub attachments: Vec<Attachment>,
}

impl Mail {
    pub fn is_vip(&self, vip_list: &[String]) -> bool {
        let sender = self.from_email.to_lowercase();
        let name = self.from_name.to_lowercase();
        vip_list.iter().any(|v| {
            let v_low = v.to_lowercase();
            sender.contains(&v_low) || name.contains(&v_low)
        })
    }

    pub fn has_attachments(&self) -> bool {
        !self.attachments.is_empty()
    }

    /// Returns a cleaned body with quoted history and boilerplate disclaimers collapsed.
    pub fn denoised_body(&self) -> (String, usize) {
        let mut kept = Vec::new();
        let mut hidden_lines = 0usize;
        let mut in_collapsed_tail = false;

        for line in self.body_text.lines() {
            let trimmed = line.trim();

            if !in_collapsed_tail {
                let is_quote_header = (trimmed.starts_with("On ") && trimmed.ends_with("wrote:"))
                    || trimmed.starts_with("-----Original Message-----")
                    || trimmed.starts_with("________________________________")
                    || trimmed.starts_with("CONFIDENTIALITY NOTICE:")
                    || trimmed.starts_with("本郵件及其附件可能包含機密資訊")
                    || trimmed == "--";

                if is_quote_header {
                    in_collapsed_tail = true;
                    hidden_lines += 1;
                    continue;
                }

                if trimmed.starts_with('>') {
                    hidden_lines += 1;
                    continue;
                }

                kept.push(line);
            } else {
                hidden_lines += 1;
            }
        }

        let cleaned = kept.join("\n").trim_end().to_string();
        (cleaned, hidden_lines)
    }

    /// Formats the mail as clean Markdown for copying into Obsidian / Notion / Jira.
    pub fn to_markdown(&self) -> String {
        let (body, _) = self.denoised_body();
        let mut md = format!(
            "## {}\n\n- **From:** {} <{}>\n- **To:** {}\n- **Date:** {}\n",
            self.subject,
            self.from_name,
            self.from_email,
            self.to_addrs.join(", "),
            self.received_at.format("%Y-%m-%d %H:%M UTC")
        );
        if !self.web_link.is_empty() {
            md.push_str(&format!("- **Outlook:** {}\n", self.web_link));
        }
        md.push_str("\n");
        md.push_str(&body);
        if !self.attachments.is_empty() {
            md.push_str("\n\n### Attachments\n");
            for att in &self.attachments {
                md.push_str(&format!("- {} ({})\n", att.name, att.human_size()));
            }
        }
        md
    }
}
