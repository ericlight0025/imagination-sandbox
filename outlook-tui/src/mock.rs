use chrono::{DateTime, Duration, Utc};

use crate::model::{Attachment, Mail};

/// Generates a realistic mix of Taiwanese/English workplace emails covering:
/// - Direct unread emails (View 1)
/// - Recent emails with attachments within 7 days (View 2)
/// - Boss / VIP emails (View 3)
/// - Broadcasts, newsletters, CC-only noise, and older attachments to test filtering & denoising.
pub fn sample_mails(now: DateTime<Utc>) -> Vec<Mail> {
    vec![
        Mail {
            id: "msg-001".to_string(),
            subject: "Q4 預算審核 & Project Timeline 定案 [PDF]".to_string(),
            from_name: "Alex Chen (工程主管)".to_string(),
            from_email: "alex.chen@company.com".to_string(),
            to_addrs: vec!["me@company.com".to_string()],
            cc_addrs: vec!["finance-ops@company.com".to_string()],
            received_at: now - Duration::hours(2),
            body_text: concat!(
                "Hi,\n\n",
                "附上 Q4 預算最終版與更新後的 Project Timeline，請在週五前幫我確認核心基礎設施的人力配置。\n\n",
                "重點更新：\n",
                "- Core Infra 預算調增 15%，優先處理 Search Index 效能瓶頸\n",
                "- Phase 2 里程碑往後微調一週，對齊外部廠商交付\n",
                "- 附件的 Sheet 3 已整合財務部最新報價\n\n",
                "有任何問題直接回我或明天早會對一下。\n\n",
                "Best,\nAlex\n\n",
                "On Mon, Dec 21, 2026 at 10:15 AM Me <me@company.com> wrote:\n",
                "> Alex, 請問 Q4 預算的最終數字財務簽核了嗎？\n",
                "> 我們這邊需要確認後才能開採購單。\n\n",
                "CONFIDENTIALITY NOTICE: This email and any attachments are confidential."
            )
            .to_string(),
            is_unread: true,
            is_direct: true,
            is_flagged: true,
            folder: "inbox".to_string(),
            web_link: "https://outlook.office.com/mail/id/msg-001".to_string(),
            attachments: vec![
                Attachment {
                    name: "Q4_Budget_v3.pdf".to_string(),
                    size_bytes: 1_468_006,
                    content_type: "application/pdf".to_string(),
                },
                Attachment {
                    name: "Timeline_2026.xlsx".to_string(),
                    size_bytes: 327_680,
                    content_type: "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet".to_string(),
                },
            ],
        },
        Mail {
            id: "msg-002".to_string(),
            subject: "Re: 明天 10:00 系統架構 Review 確認".to_string(),
            from_name: "VP Lin (林副總)".to_string(),
            from_email: "vp.lin@company.com".to_string(),
            to_addrs: vec!["me@company.com".to_string()],
            cc_addrs: vec![],
            received_at: now - Duration::hours(5),
            body_text: concat!(
                "明天 10:00 的 Architecture Review 我會參加前 30 分鐘。\n\n",
                "請準備兩件事：\n",
                "1. 新版搜尋服務的壓測數據（P99 latency）\n",
                "2. 切換上線的 Rollback 方案\n\n",
                "簡報不用太華麗，重點講清楚就好。\n\n",
                "--\n",
                "VP Lin | Engineering\n",
                "本郵件及其附件可能包含機密資訊，若您非收件人請立即刪除。"
            )
            .to_string(),
            is_unread: true,
            is_direct: true,
            is_flagged: true,
            folder: "inbox".to_string(),
            web_link: "https://outlook.office.com/mail/id/msg-002".to_string(),
            attachments: vec![],
        },
        Mail {
            id: "msg-003".to_string(),
            subject: "[全公司公告] 2027 年春節連假與尾牙抽獎報名通知".to_string(),
            from_name: "HR & Admin".to_string(),
            from_email: "hr-announce@company.com".to_string(),
            to_addrs: vec!["all-staff@company.com".to_string()],
            cc_addrs: vec![],
            received_at: now - Duration::hours(6),
            body_text: concat!(
                "各位同仁大家好：\n\n",
                "2027 年春節連假安排與年度尾牙報名表單已經開放，請於 12/31 前完成填寫。\n",
                "- 尾牙日期：2027/01/22 (五) 18:30\n",
                "- 地點：台北南港展覽館 4F\n\n",
                "如有素食或特殊飲食需求請在表單備註。"
            )
            .to_string(),
            is_unread: true,
            is_direct: false,
            is_flagged: false,
            folder: "inbox".to_string(),
            web_link: "https://outlook.office.com/mail/id/msg-003".to_string(),
            attachments: vec![Attachment {
                name: "2027_YearEndParty_Map.pdf".to_string(),
                size_bytes: 842_000,
                content_type: "application/pdf".to_string(),
            }],
        },
        Mail {
            id: "msg-004".to_string(),
            subject: "廠商報價單更新：AWS / GCP 雲端年度合約".to_string(),
            from_name: "Mina Tsai (採購部)".to_string(),
            from_email: "mina.tsai@company.com".to_string(),
            to_addrs: vec!["me@company.com".to_string()],
            cc_addrs: vec!["alex.chen@company.com".to_string()],
            received_at: now - Duration::days(1) - Duration::hours(3),
            body_text: concat!(
                "Hi,\n\n",
                "廠商剛寄來更新後的年度雲端折扣報價單，比上一版多給了 4% 的 Committed Use 折扣。\n",
                "請幫忙確認規格表裡的 GPU / Compute 預估用量是否正確，確認後我這邊就能送簽核。\n\n",
                "謝謝！\nMina"
            )
            .to_string(),
            is_unread: true,
            is_direct: true,
            is_flagged: false,
            folder: "inbox".to_string(),
            web_link: "https://outlook.office.com/mail/id/msg-004".to_string(),
            attachments: vec![
                Attachment {
                    name: "Cloud_Quote_2027_v2.xlsx".to_string(),
                    size_bytes: 215_040,
                    content_type: "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet".to_string(),
                },
                Attachment {
                    name: "SLA_Addendum.pdf".to_string(),
                    size_bytes: 512_000,
                    content_type: "application/pdf".to_string(),
                },
            ],
        },
        Mail {
            id: "msg-005".to_string(),
            subject: "[GitHub] [core-api] PR #482 merged: Fix token refresh race condition".to_string(),
            from_name: "GitHub Notifications".to_string(),
            from_email: "notifications@github.com".to_string(),
            to_addrs: vec!["eng-alerts@company.com".to_string()],
            cc_addrs: vec!["me@company.com".to_string()],
            received_at: now - Duration::days(1) - Duration::hours(8),
            body_text: concat!(
                "Merged #482 into main.\n\n",
                "Changes:\n",
                "- Added mutex around OAuth token refresh\n",
                "- Added regression test for concurrent 401 retries\n"
            )
            .to_string(),
            is_unread: true,
            is_direct: false,
            is_flagged: false,
            folder: "inbox".to_string(),
            web_link: "https://outlook.office.com/mail/id/msg-005".to_string(),
            attachments: vec![],
        },
        Mail {
            id: "msg-006".to_string(),
            subject: "客戶端 API 串接規格書 v1.4 (含錯誤碼對照)".to_string(),
            from_name: "Kevin Huang (Partner Tech)".to_string(),
            from_email: "kevin.huang@partner-tech.io".to_string(),
            to_addrs: vec!["me@company.com".to_string()],
            cc_addrs: vec!["pm-team@company.com".to_string()],
            received_at: now - Duration::days(3),
            body_text: concat!(
                "您好，\n\n",
                "附件是最新版的 API 串接規格書 v1.4，主要補充了 Webhook 簽章驗證範例與重試機制說明。\n",
                "另外附上 Postman Collection，方便貴司工程團隊直接匯入測試。\n\n",
                "Best regards,\nKevin"
            )
            .to_string(),
            is_unread: false,
            is_direct: true,
            is_flagged: false,
            folder: "inbox".to_string(),
            web_link: "https://outlook.office.com/mail/id/msg-006".to_string(),
            attachments: vec![
                Attachment {
                    name: "Partner_API_Spec_v1.4.pdf".to_string(),
                    size_bytes: 2_304_000,
                    content_type: "application/pdf".to_string(),
                },
                Attachment {
                    name: "partner_webhook.postman_collection.json".to_string(),
                    size_bytes: 48_120,
                    content_type: "application/json".to_string(),
                },
            ],
        },
        Mail {
            id: "msg-007".to_string(),
            subject: "1-on-1 紀錄與明年 Q1 職涯目標討論".to_string(),
            from_name: "Director Wu (吳總監)".to_string(),
            from_email: "director.wu@company.com".to_string(),
            to_addrs: vec!["me@company.com".to_string()],
            cc_addrs: vec![],
            received_at: now - Duration::days(4),
            body_text: concat!(
                "今天聊得很愉快，幫你整理幾個 Q1 可以衝刺的方向：\n\n",
                "1. 主導內部開發者工具鏈（像是你提到的高速搜尋 CLI/TUI）\n",
                "2. 協助帶一位新進工程師熟悉系統架構\n",
                "3. 整理一份年度效能優化案例在 Tech Sharing 分享\n\n",
                "下個月 1-on-1 再一起檢視進度！"
            )
            .to_string(),
            is_unread: false,
            is_direct: true,
            is_flagged: true,
            folder: "inbox".to_string(),
            web_link: "https://outlook.office.com/mail/id/msg-007".to_string(),
            attachments: vec![],
        },
        Mail {
            id: "msg-008".to_string(),
            subject: "Weekly IT Security Digest — 12月資安提醒".to_string(),
            from_name: "InfoSec Team".to_string(),
            from_email: "infosec@company.com".to_string(),
            to_addrs: vec!["all-staff@company.com".to_string()],
            cc_addrs: vec![],
            received_at: now - Duration::days(5),
            body_text: concat!(
                "本月資安提醒：\n",
                "- 請勿在未授權網站輸入公司 Microsoft 365 帳密\n",
                "- 收到不明附件請先確認寄件者網域\n",
                "- 本週五凌晨 02:00 將進行 VPN 例行維護"
            )
            .to_string(),
            is_unread: false,
            is_direct: false,
            is_flagged: false,
            folder: "inbox".to_string(),
            web_link: "https://outlook.office.com/mail/id/msg-008".to_string(),
            attachments: vec![],
        },
        Mail {
            id: "msg-009".to_string(),
            subject: "Q3 專案結案報告與財務請款單（歷史歸檔）".to_string(),
            from_name: "Alex Chen (工程主管)".to_string(),
            from_email: "alex.chen@company.com".to_string(),
            to_addrs: vec!["me@company.com".to_string()],
            cc_addrs: vec!["finance-ops@company.com".to_string()],
            received_at: now - Duration::days(18),
            body_text: concat!(
                "Q3 專案已經正式結案，附上結案報告與請款單備查。\n",
                "（這封信超過 7 天，用來測試 `after:7d` 與歷史附件搜尋！）"
            )
            .to_string(),
            is_unread: false,
            is_direct: true,
            is_flagged: false,
            folder: "archive".to_string(),
            web_link: "https://outlook.office.com/mail/id/msg-009".to_string(),
            attachments: vec![Attachment {
                name: "Q3_Closeout_Report.pdf".to_string(),
                size_bytes: 3_145_728,
                content_type: "application/pdf".to_string(),
            }],
        },
        Mail {
            id: "msg-010".to_string(),
            subject: "請協助確認：下週三客戶 Demo 環境帳號權限".to_string(),
            from_name: "Sophie Wang (PM)".to_string(),
            from_email: "sophie.wang@company.com".to_string(),
            to_addrs: vec!["me@company.com".to_string()],
            cc_addrs: vec![],
            received_at: now - Duration::hours(1),
            body_text: concat!(
                "Hi,\n\n",
                "下週三下午要對大客戶做 Live Demo，想確認 staging 環境的測試帳號權限開好了嗎？\n",
                "客戶名單與預演腳本我放在附件裡，再麻煩抽空瞄一下！\n\n",
                "Thanks,\nSophie"
            )
            .to_string(),
            is_unread: true,
            is_direct: true,
            is_flagged: false,
            folder: "inbox".to_string(),
            web_link: "https://outlook.office.com/mail/id/msg-010".to_string(),
            attachments: vec![Attachment {
                name: "Demo_Script_Dec.docx".to_string(),
                size_bytes: 94_208,
                content_type: "application/vnd.openxmlformats-officedocument.wordprocessingml.document".to_string(),
            }],
        },
    ]
}
