use std::thread;
use std::time::Duration;

use anyhow::{anyhow, Context, Result};
use chrono::{DateTime, Utc};
use reqwest::blocking::Client;
use serde::Deserialize;

use crate::config::GraphConfig;
use crate::model::{Attachment, Mail};

/// Microsoft Graph API client using OAuth2 Device Code Flow (ideal for CLI/TUI apps).
pub struct GraphClient {
    http: Client,
    config: GraphConfig,
}

#[derive(Debug, Deserialize)]
struct DeviceCodeResponse {
    device_code: String,
    user_code: String,
    verification_uri: String,
    interval: Option<u64>,
    message: Option<String>,
}

#[derive(Debug, Deserialize)]
struct TokenResponse {
    access_token: Option<String>,
    error: Option<String>,
    error_description: Option<String>,
}

#[derive(Debug, Deserialize)]
struct GraphMessagesPage {
    value: Vec<GraphMessage>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GraphMessage {
    id: String,
    subject: Option<String>,
    from: Option<GraphEmailWrapper>,
    to_recipients: Option<Vec<GraphEmailWrapper>>,
    cc_recipients: Option<Vec<GraphEmailWrapper>>,
    received_date_time: Option<String>,
    body_preview: Option<String>,
    body: Option<GraphBody>,
    is_read: Option<bool>,
    flag: Option<GraphFlag>,
    web_link: Option<String>,
    has_attachments: Option<bool>,
    attachments: Option<Vec<GraphAttachment>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GraphEmailWrapper {
    email_address: GraphEmailAddress,
}

#[derive(Debug, Deserialize)]
struct GraphEmailAddress {
    name: Option<String>,
    address: Option<String>,
}

#[derive(Debug, Deserialize)]
struct GraphBody {
    content: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GraphFlag {
    flag_status: Option<String>,
}

#[derive(Debug, Deserialize)]
struct GraphAttachment {
    name: Option<String>,
    size: Option<u64>,
    #[serde(rename = "contentType")]
    content_type: Option<String>,
}

impl GraphClient {
    pub fn new(config: GraphConfig) -> Result<Self> {
        let http = Client::builder().timeout(Duration::from_secs(30)).build()?;
        Ok(Self { http, config })
    }

    /// Runs OAuth2 Device Code Flow and prints login instructions to stdout.
    pub fn authenticate_device_code(&self) -> Result<String> {
        if self.config.client_id.trim().is_empty() {
            return Err(anyhow!(
                "尚未設定 [graph].client_id。請先將 config.example.toml 複製為 config.toml 並填入 Azure App Registration 的 client_id。"
            ));
        }

        let tenant = if self.config.tenant_id.is_empty() {
            "common"
        } else {
            &self.config.tenant_id
        };

        if tenant.contains("..")
            || !tenant
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-')
        {
            return Err(anyhow!(
                "不合法的 tenant_id：{:?}（僅允許英數字與 . _ -）",
                tenant
            ));
        }

        let device_url = format!(
            "https://login.microsoftonline.com/{}/oauth2/v2.0/devicecode",
            tenant
        );
        let resp: DeviceCodeResponse = self
            .http
            .post(&device_url)
            .form(&[
                ("client_id", self.config.client_id.as_str()),
                ("scope", "Mail.Read offline_access"),
            ])
            .send()
            .context("無法連線至 Microsoft OAuth2 Device Code 端點")?
            .json()?;

        if let Some(msg) = &resp.message {
            println!("{}", msg);
        } else {
            println!(
                "請在瀏覽器開啟 {} 並輸入代碼：{}",
                resp.verification_uri, resp.user_code
            );
        }

        let token_url = format!(
            "https://login.microsoftonline.com/{}/oauth2/v2.0/token",
            tenant
        );
        let poll_secs = resp.interval.unwrap_or(5);

        loop {
            thread::sleep(Duration::from_secs(poll_secs));
            let token_resp: TokenResponse = self
                .http
                .post(&token_url)
                .form(&[
                    ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
                    ("client_id", self.config.client_id.as_str()),
                    ("device_code", resp.device_code.as_str()),
                ])
                .send()?
                .json()?;

            if let Some(access_token) = token_resp.access_token {
                return Ok(access_token);
            }

            match token_resp.error.as_deref() {
                Some("authorization_pending") | Some("slow_down") => continue,
                Some(err) => {
                    return Err(anyhow!(
                        "OAuth 登入失敗 ({}): {}",
                        err,
                        token_resp.error_description.unwrap_or_default()
                    ));
                }
                None => return Err(anyhow!("未預期的 OAuth 回應")),
            }
        }
    }

    /// Fetches the latest N messages from Microsoft Graph `/me/messages` with plain-text body preference.
    pub fn fetch_recent_messages(&self, access_token: &str, top: usize) -> Result<Vec<Mail>> {
        let url = format!(
            "https://graph.microsoft.com/v1.0/me/messages?$top={}&$orderby=receivedDateTime%20desc&$expand=attachments($select=name,size,contentType)",
            top
        );

        let page: GraphMessagesPage = self
            .http
            .get(&url)
            .bearer_auth(access_token)
            .header("Prefer", "outlook.body-content-type=\"text\"")
            .send()
            .context("呼叫 Microsoft Graph /me/messages 失敗")?
            .error_for_status()?
            .json()?;

        let user_email = self.config.user_email.to_lowercase();
        let mails = page
            .value
            .into_iter()
            .map(|gm| {
                let (from_name, from_email) = gm
                    .from
                    .map(|f| {
                        (
                            f.email_address.name.unwrap_or_default(),
                            f.email_address.address.unwrap_or_default(),
                        )
                    })
                    .unwrap_or_else(|| ("Unknown".to_string(), String::new()));

                let to_addrs: Vec<String> = gm
                    .to_recipients
                    .unwrap_or_default()
                    .into_iter()
                    .filter_map(|r| r.email_address.address)
                    .collect();

                let cc_addrs: Vec<String> = gm
                    .cc_recipients
                    .unwrap_or_default()
                    .into_iter()
                    .filter_map(|r| r.email_address.address)
                    .collect();

                // Direct mail heuristic: user is explicitly in `To` and recipient count is small (<= 3).
                let is_direct = !user_email.is_empty()
                    && to_addrs.len() <= 3
                    && to_addrs.iter().any(|a| a.to_lowercase() == user_email);

                let received_at = gm
                    .received_date_time
                    .as_deref()
                    .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
                    .map(|dt| dt.with_timezone(&Utc))
                    .unwrap_or_else(Utc::now);

                let body_text = gm
                    .body
                    .and_then(|b| b.content)
                    .filter(|s| !s.trim().is_empty())
                    .or(gm.body_preview)
                    .unwrap_or_default();

                let is_flagged = gm
                    .flag
                    .and_then(|f| f.flag_status)
                    .map(|s| s.eq_ignore_ascii_case("flagged"))
                    .unwrap_or(false);

                let attachments: Vec<Attachment> = gm
                    .attachments
                    .unwrap_or_default()
                    .into_iter()
                    .filter_map(|a| {
                        Some(Attachment {
                            name: a.name?,
                            size_bytes: a.size.unwrap_or(0),
                            content_type: a
                                .content_type
                                .unwrap_or_else(|| "application/octet-stream".to_string()),
                        })
                    })
                    .collect();

                let _ = gm.has_attachments;

                Mail {
                    id: gm.id,
                    mailbox: if self.config.user_email.is_empty() {
                        "default".to_string()
                    } else {
                        self.config.user_email.clone()
                    },
                    subject: gm.subject.unwrap_or_else(|| "(No Subject)".to_string()),
                    from_name,
                    from_email,
                    to_addrs,
                    cc_addrs,
                    received_at,
                    body_text,
                    is_unread: !gm.is_read.unwrap_or(false),
                    is_direct,
                    is_flagged,
                    folder: "inbox".to_string(),
                    web_link: gm.web_link.unwrap_or_default(),
                    attachments,
                }
            })
            .collect();

        Ok(mails)
    }
}
