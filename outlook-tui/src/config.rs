use std::path::{Path, PathBuf};

use anyhow::Result;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedView {
    pub key: char,
    pub name: String,
    pub query: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct GraphConfig {
    /// Azure App Registration Client ID (for personal Outlook.com or Microsoft 365).
    #[serde(default)]
    pub client_id: String,
    /// Use "common" for both personal & work accounts, or your company's tenant ID.
    #[serde(default = "default_tenant_id")]
    pub tenant_id: String,
    /// Your own email address, used to detect `is:direct` (addressed directly to you).
    #[serde(default = "default_user_email")]
    pub user_email: String,
}

fn default_tenant_id() -> String {
    "common".to_string()
}

fn default_user_email() -> String {
    "work@company.com".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    #[serde(default = "default_db_path")]
    pub db_path: PathBuf,
    /// Default mailbox to query on startup (scoped to a single mailbox, never all mixed).
    #[serde(default = "default_mailbox")]
    pub default_mailbox: String,
    /// Configured mailboxes you can switch between with Tab in the TUI.
    #[serde(default = "default_mailboxes")]
    pub mailboxes: Vec<String>,
    #[serde(default = "default_vips")]
    pub vip_contacts: Vec<String>,
    #[serde(default = "default_saved_views")]
    pub views: Vec<SavedView>,
    #[serde(default)]
    pub graph: GraphConfig,
}

fn default_db_path() -> PathBuf {
    PathBuf::from("outlook_tui.db")
}

fn default_mailbox() -> String {
    "work@company.com".to_string()
}

fn default_mailboxes() -> Vec<String> {
    vec![
        "work@company.com".to_string(),
        "personal@outlook.com".to_string(),
    ]
}

fn default_vips() -> Vec<String> {
    vec![
        "vp.lin@company.com".to_string(),
        "alex.chen@company.com".to_string(),
        "director.wu@company.com".to_string(),
    ]
}

pub fn default_saved_views() -> Vec<SavedView> {
    vec![
        SavedView {
            key: '0',
            name: "本信箱全部".to_string(),
            query: "".to_string(),
        },
        SavedView {
            key: '1',
            name: "只寄給我(未讀)".to_string(),
            query: "is:unread is:direct".to_string(),
        },
        SavedView {
            key: '2',
            name: "近7天附件".to_string(),
            query: "has:attachment after:7d".to_string(),
        },
        SavedView {
            key: '3',
            name: "主管 / VIP".to_string(),
            query: "is:vip".to_string(),
        },
    ]
}

impl Default for Config {
    fn default() -> Self {
        Self {
            db_path: default_db_path(),
            default_mailbox: default_mailbox(),
            mailboxes: default_mailboxes(),
            vip_contacts: default_vips(),
            views: default_saved_views(),
            graph: GraphConfig {
                client_id: String::new(),
                tenant_id: default_tenant_id(),
                user_email: default_user_email(),
            },
        }
    }
}

impl Config {
    pub fn load(path: Option<&Path>) -> Result<Self> {
        let candidate = path
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("config.toml"));
        if candidate.exists() {
            let content = std::fs::read_to_string(&candidate)?;
            let cfg: Config = toml::from_str(&content)?;
            Ok(cfg)
        } else {
            Ok(Self::default())
        }
    }
}
