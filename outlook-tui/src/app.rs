use std::time::Duration;

use anyhow::Result;
use chrono::Utc;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::config::Config;
use crate::db::MailDb;
use crate::mem_index::MemIndex;
use crate::model::Mail;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputMode {
    Normal,
    Search,
    Attachments,
    Help,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusPane {
    Messages,
    Preview,
}

pub struct App {
    pub config: Config,
    pub db: MailDb,
    pub index: MemIndex,
    pub mode: InputMode,
    pub focus: FocusPane,
    pub active_mailbox: String,
    pub active_view_key: Option<char>,
    pub view_counts: Vec<(char, usize)>,
    pub query: String,
    pub mails: Vec<Mail>,
    pub selected: usize,
    pub preview_scroll: u16,
    pub match_lines: Vec<u16>,
    pub current_match: usize,
    pub denoise_enabled: bool,
    pub total_in_mailbox: usize,
    pub last_elapsed: Duration,
    pub fuzzy_active: bool,
    pub highlight_terms: Vec<String>,
    pub status_message: Option<String>,
    pub should_quit: bool,
}

impl App {
    pub fn new(config: Config, db: MailDb, initial_mailbox: Option<String>) -> Result<Self> {
        let active_mailbox = initial_mailbox
            .filter(|m| !m.trim().is_empty())
            .unwrap_or_else(|| config.default_mailbox.clone());
        let meta = db.load_mailbox_meta(&active_mailbox)?;
        let index = MemIndex::build(active_mailbox.clone(), meta);

        let mut app = Self {
            config,
            db,
            index,
            mode: InputMode::Normal,
            focus: FocusPane::Messages,
            active_mailbox,
            active_view_key: Some('0'),
            view_counts: Vec::new(),
            query: String::new(),
            mails: Vec::new(),
            selected: 0,
            preview_scroll: 0,
            match_lines: Vec::new(),
            current_match: 0,
            denoise_enabled: true,
            total_in_mailbox: 0,
            last_elapsed: Duration::from_micros(0),
            fuzzy_active: false,
            highlight_terms: Vec::new(),
            status_message: None,
            should_quit: false,
        };
        app.refresh_counts()?;
        app.run_search()?;
        Ok(app)
    }

    pub fn selected_mail(&self) -> Option<&Mail> {
        self.mails.get(self.selected)
    }

    pub fn cycle_mailbox(&mut self) -> Result<()> {
        if self.config.mailboxes.is_empty() {
            return Ok(());
        }
        let cur_idx = self
            .config
            .mailboxes
            .iter()
            .position(|m| m.eq_ignore_ascii_case(&self.active_mailbox))
            .unwrap_or(0);
        let next_idx = (cur_idx + 1) % self.config.mailboxes.len();
        self.active_mailbox = self.config.mailboxes[next_idx].clone();
        let meta = self.db.load_mailbox_meta(&self.active_mailbox)?;
        self.index = MemIndex::build(self.active_mailbox.clone(), meta);
        self.selected = 0;
        self.preview_scroll = 0;
        self.refresh_counts()?;
        self.run_search()?;
        self.status_message = Some(format!("已切換指定信箱 → {}", self.active_mailbox));
        Ok(())
    }

    pub fn refresh_counts(&mut self) -> Result<()> {
        let now = Utc::now();
        self.total_in_mailbox = self.index.len();
        self.view_counts = self
            .index
            .count_views(&self.config.views, &self.config.vip_contacts, now);
        Ok(())
    }

    pub fn load_selected_body(&mut self) {
        if let Some(mail) = self.mails.get_mut(self.selected) {
            if mail.body_text.is_empty() {
                if let Ok(body) = self.db.get_body(&mail.id) {
                    mail.body_text = body;
                }
            }
        }
        self.recompute_match_lines();
    }

    pub fn recompute_match_lines(&mut self) {
        self.match_lines.clear();
        self.current_match = 0;
        let Some(mail) = self.selected_mail() else {
            return;
        };
        if self.highlight_terms.is_empty() {
            return;
        }
        let terms_low: Vec<String> = self
            .highlight_terms
            .iter()
            .map(|t| t.to_lowercase())
            .filter(|t| !t.is_empty())
            .collect();
        if terms_low.is_empty() {
            return;
        }
        let (body, _) = if self.denoise_enabled {
            mail.denoised_body()
        } else {
            (mail.body_text.clone(), 0)
        };
        // Header block occupies ~6 lines above body
        let header_offset: u16 = if mail.cc_addrs.is_empty() { 5 } else { 6 };
        for (idx, line) in body.lines().enumerate() {
            let low = line.to_lowercase();
            if terms_low.iter().any(|t| low.contains(t.as_str())) {
                self.match_lines.push(header_offset.saturating_add(idx as u16));
            }
        }
    }

    pub fn run_search(&mut self) -> Result<()> {
        let now = Utc::now();
        let res = self
            .index
            .search(&self.query, &self.config.vip_contacts, now);
        self.mails = res.mails;
        self.last_elapsed = res.elapsed;
        self.fuzzy_active = res.fuzzy_active;
        self.highlight_terms = res.parsed.highlight_terms();
        if self.mails.is_empty() {
            self.selected = 0;
        } else if self.selected >= self.mails.len() {
            self.selected = self.mails.len() - 1;
        }
        self.preview_scroll = 0;
        self.load_selected_body();
        Ok(())
    }

    pub fn select_view(&mut self, key: char) -> Result<()> {
        if let Some(view) = self.config.views.iter().find(|v| v.key == key).cloned() {
            self.active_view_key = Some(view.key);
            self.query = view.query;
            self.selected = 0;
            self.status_message = Some(format!(
                "[{}] 視圖 [{}] {}",
                self.active_mailbox, view.key, view.name
            ));
            self.run_search()?;
        }
        Ok(())
    }

    pub fn handle_key(&mut self, key: KeyEvent) -> Result<()> {
        match self.mode {
            InputMode::Search => self.handle_search_key(key),
            InputMode::Attachments | InputMode::Help => self.handle_popup_key(key),
            InputMode::Normal => self.handle_normal_key(key),
        }
    }

    fn handle_search_key(&mut self, key: KeyEvent) -> Result<()> {
        match (key.code, key.modifiers) {
            (KeyCode::Esc, _) | (KeyCode::Enter, _) => {
                self.mode = InputMode::Normal;
            }
            (KeyCode::Char('u'), KeyModifiers::CONTROL) => {
                self.query.clear();
                self.active_view_key = None;
                self.run_search()?;
            }
            (KeyCode::Backspace, _) => {
                self.query.pop();
                self.active_view_key = None;
                self.run_search()?;
            }
            (KeyCode::Char(c), KeyModifiers::NONE | KeyModifiers::SHIFT) => {
                self.query.push(c);
                self.active_view_key = None;
                self.run_search()?;
            }
            _ => {}
        }
        Ok(())
    }

    fn handle_popup_key(&mut self, key: KeyEvent) -> Result<()> {
        match key.code {
            KeyCode::Esc | KeyCode::Char('a') | KeyCode::Char('?') | KeyCode::Char('q') | KeyCode::Enter => {
                self.mode = InputMode::Normal;
            }
            _ => {}
        }
        Ok(())
    }

    fn handle_normal_key(&mut self, key: KeyEvent) -> Result<()> {
        self.status_message = None;
        match key.code {
            KeyCode::Char('q') => self.should_quit = true,
            KeyCode::Char('?') => self.mode = InputMode::Help,
            KeyCode::Tab => self.cycle_mailbox()?,
            KeyCode::Char('/') => {
                self.mode = InputMode::Search;
            }
            KeyCode::Char('h') | KeyCode::Left => {
                self.focus = FocusPane::Messages;
            }
            KeyCode::Char('l') | KeyCode::Right => {
                self.focus = FocusPane::Preview;
            }
            KeyCode::Esc => {
                if self.focus == FocusPane::Preview {
                    self.focus = FocusPane::Messages;
                } else if !self.query.is_empty() {
                    self.select_view('0')?;
                }
            }
            KeyCode::Char('j') | KeyCode::Down => {
                if self.focus == FocusPane::Preview {
                    self.preview_scroll = self.preview_scroll.saturating_add(2);
                } else if !self.mails.is_empty() && self.selected + 1 < self.mails.len() {
                    self.selected += 1;
                    self.preview_scroll = 0;
                    self.load_selected_body();
                }
            }
            KeyCode::Char('k') | KeyCode::Up => {
                if self.focus == FocusPane::Preview {
                    self.preview_scroll = self.preview_scroll.saturating_sub(2);
                } else if self.selected > 0 {
                    self.selected -= 1;
                    self.preview_scroll = 0;
                    self.load_selected_body();
                }
            }
            KeyCode::Char('J') | KeyCode::PageDown => {
                self.preview_scroll = self.preview_scroll.saturating_add(4);
            }
            KeyCode::Char('K') | KeyCode::PageUp => {
                self.preview_scroll = self.preview_scroll.saturating_sub(4);
            }
            KeyCode::Char('n') => {
                if !self.match_lines.is_empty() {
                    self.current_match = (self.current_match + 1) % self.match_lines.len();
                    self.preview_scroll = self.match_lines[self.current_match].saturating_sub(2);
                    self.focus = FocusPane::Preview;
                }
            }
            KeyCode::Char('N') => {
                if !self.match_lines.is_empty() {
                    self.current_match = if self.current_match == 0 {
                        self.match_lines.len() - 1
                    } else {
                        self.current_match - 1
                    };
                    self.preview_scroll = self.match_lines[self.current_match].saturating_sub(2);
                    self.focus = FocusPane::Preview;
                }
            }
            KeyCode::Char('g') => {
                if self.focus == FocusPane::Preview {
                    self.preview_scroll = 0;
                } else {
                    self.selected = 0;
                    self.preview_scroll = 0;
                    self.load_selected_body();
                }
            }
            KeyCode::Char('G') => {
                if !self.mails.is_empty() {
                    self.selected = self.mails.len() - 1;
                    self.preview_scroll = 0;
                    self.load_selected_body();
                }
            }
            KeyCode::Char('d') => {
                self.denoise_enabled = !self.denoise_enabled;
                self.preview_scroll = 0;
                self.recompute_match_lines();
                self.status_message = Some(if self.denoise_enabled {
                    "已開啟內文去噪（摺疊引用與免責聲明）".to_string()
                } else {
                    "已顯示完整原始內文".to_string()
                });
            }
            KeyCode::Char('u') => {
                if let Some(id) = self.selected_mail().map(|m| m.id.clone()) {
                    let unread = self.db.toggle_unread(&id)?;
                    self.index.set_unread(&id, unread);
                    self.refresh_counts()?;
                    self.run_search()?;
                    self.status_message = Some(if unread {
                        "已標記為未讀".to_string()
                    } else {
                        "已標記為已讀".to_string()
                    });
                }
            }
            KeyCode::Char('f') => {
                if let Some(id) = self.selected_mail().map(|m| m.id.clone()) {
                    let flagged = self.db.toggle_flagged(&id)?;
                    self.index.set_flagged(&id, flagged);
                    self.refresh_counts()?;
                    self.run_search()?;
                    self.status_message = Some(if flagged {
                        "已加上待辦標記 ★".to_string()
                    } else {
                        "已移除待辦標記".to_string()
                    });
                }
            }
            KeyCode::Char('a') => {
                if let Some(mail) = self.selected_mail() {
                    if mail.has_attachments() {
                        self.mode = InputMode::Attachments;
                    } else {
                        self.status_message = Some("這封信沒有附件".to_string());
                    }
                }
            }
            KeyCode::Char('y') => {
                if let Some(mail) = self.selected_mail().cloned() {
                    std::fs::create_dir_all("exports")?;
                    let safe_id = sanitize_filename(&mail.id);
                    let path = format!("exports/{}.md", safe_id);
                    std::fs::write(&path, mail.to_markdown())?;
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::PermissionsExt;
                        if let Ok(meta) = std::fs::metadata(&path) {
                            let mut perms = meta.permissions();
                            perms.set_mode(0o600);
                            let _ = std::fs::set_permissions(&path, perms);
                        }
                    }
                    self.status_message = Some(format!("已安全匯出 Markdown → {}", path));
                }
            }
            KeyCode::Char('o') => {
                if let Some(mail) = self.selected_mail() {
                    self.status_message = Some(format!("Outlook 連結：{}", mail.web_link));
                }
            }
            KeyCode::Char(c) if c.is_ascii_digit() => {
                self.select_view(c)?;
            }
            _ => {}
        }
        Ok(())
    }
}

/// Sanitizes untrusted message IDs before using them as filenames to prevent path traversal.
pub fn sanitize_filename(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .take(80)
        .collect();
    let trimmed = cleaned.trim_matches('_');
    if trimmed.is_empty() {
        "mail".to_string()
    } else {
        trimmed.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_filename_blocks_path_traversal() {
        assert_eq!(sanitize_filename("../../etc/passwd"), "etc_passwd");
        assert_eq!(sanitize_filename("msg-001"), "msg-001");
        assert_eq!(sanitize_filename("AAMk/123+456=789"), "AAMk_123_456_789");
        assert_eq!(sanitize_filename("///..."), "mail");
    }
}
