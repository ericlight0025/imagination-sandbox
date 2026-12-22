# outlook-tui

用 **Rust + Ratatui + SQLite (FTS5)** 打造的高速鍵盤流 Outlook 郵件查詢 TUI。

## 核心特色

- **數字鍵一鍵切換常用視圖（Saved Views）**
  - `0`：**全部** — 所有本地索引信件
  - `1`：**只寄給我(未讀)** — `is:unread is:direct`（自動過濾群發信與僅 CC 噪音）
  - `2`：**近 7 天附件** — `has:attachment after:7d`
  - `3`：**主管 / VIP** — `is:vip`（對照 `config.toml` 的 VIP 名單）
- **毫秒級中英文混合檢索**：ASCII 走 SQLite FTS5 前綴索引，中文關鍵字支援即時精準比對。
- **結構化查詢語法**：
  - `from:alex`、`to:me`、`subject:"Q4"`
  - `has:attachment`、`ext:pdf`、`ext:xlsx`
  - `is:unread`、`is:read`、`is:direct`、`is:vip`、`is:flagged`
  - `after:7d`、`after:24h`、`after:2026-12-01`、`before:2026-12-31`
- **閱讀去噪 (`d`)**：自動摺疊冗長歷史引用（`On ... wrote:` / `>`）與公司免責聲明。
- **CLI Pipe 模式**：不開 TUI 也能下指令查詢並輸出 JSON，方便串 `fzf` 或腳本。
- **預留 Microsoft Graph API 同步**：支援 OAuth2 Device Code Flow 登入，填入 Azure `client_id` 即可同步真實 Outlook 信件。

## 快速開始

```bash
cd outlook-tui

# 直接啟動 TUI（首次啟動會自動建立 SQLite 並匯入 10 封模擬職場信件）
cargo run

# CLI 查詢模式（測試 3 個常用視圖）
cargo run -- search "is:unread is:direct"
cargo run -- search "has:attachment after:7d"
cargo run -- search "is:vip"
cargo run -- search "預算" --json

# 重置模擬資料
cargo run -- seed
```

## 快捷鍵一覽

| 按鍵 | 功能 |
| :--- | :--- |
| `0` ~ `3` | 切換 Saved Views（可在 `config.toml` 自訂 `4`~`9`） |
| `/` | 進入即時搜尋（邊打字邊過濾，`Esc`/`Enter` 完成，`Ctrl+U` 清除） |
| `j` / `k` 或 `↓` / `↑` | 上下選擇信件 |
| `J` / `K` 或 `PgDn` / `PgUp` | 捲動右側信件預覽 |
| `u` | 切換未讀 / 已讀（同步更新視圖計數） |
| `f` | 切換待辦標記 ★ |
| `d` | 切換內文去噪（摺疊 / 展開引用與簽名檔） |
| `a` | 開啟附件清單視窗 |
| `y` | 將當前信件匯出成 Markdown 至 `exports/<id>.md` |
| `o` | 顯示原信 Outlook Web 連結 |
| `q` | 離開 |

## 連接真實 Outlook（Microsoft Graph API）

1. 複製設定檔：`cp config.example.toml config.toml`
2. 在 Azure Portal 建立一個 Public Client App Registration（開啟 Mobile and desktop / Device code flow，加上 `Mail.Read` 權限）。
3. 將 `client_id` 與你的 `user_email` 填入 `config.toml`。
4. 執行同步：

```bash
cargo run -- sync --top 100
```
