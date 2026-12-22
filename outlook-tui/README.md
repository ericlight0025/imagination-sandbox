# outlook-tui

用 **Rust + Ratatui + SQLite + 模糊檢索** 打造的高速鍵盤流 Outlook 郵件查詢 TUI。

## 核心特色

- **嚴格指定信箱查詢（絕不混查全部信箱）**
  - 預設只鎖定單一信箱（`config.toml` 的 `default_mailbox`，預設 `work@company.com`）。
  - 在 TUI 內按 `Tab` 切換指定信箱（例如 `work@company.com` ↔ `personal@outlook.com`），所有視圖與搜尋都只針對該信箱生效。
  - CLI 模式可直接用 `-m / --mailbox <信箱>` 指定查詢目標。
- **fzf 風格模糊查詢 + 拼字容錯 + 相關度排序**
  - **跳字匹配**：`q4pdf` → 命中 `Q4_Budget_v3.pdf`、`預算定` → 命中 `Q4 預算審核 & Project Timeline 定案 [PDF]`。
  - **拼字容錯（Damerau-Levenshtein）**：`projct` → `Project`、`budgt` → `Budget`、`alxe` → `Alex`。
  - **權重排序**：主旨 > 附件檔名 > 寄件者 > 內文，最貼近的信自動排最前面。
- **數字鍵一鍵切換常用視圖（Saved Views）**
  - `0`：**本信箱全部**
  - `1`：**只寄給我(未讀)** — `is:unread is:direct`（自動過濾群發信與僅 CC 噪音）
  - `2`：**近 7 天附件** — `has:attachment after:7d`
  - `3`：**主管 / VIP** — `is:vip`（對照 `config.toml` 的 VIP 名單）
- **結構化查詢語法**：支援 `from:`、`to:`、`subject:`、`ext:`、`has:attachment`、`is:unread`、`is:direct`、`is:vip`、`is:flagged`、`after:7d`、`before:`、`mailbox:`。
- **閱讀去噪 (`d`)**：自動摺疊冗長歷史引用與公司免責聲明。
- **預留 Microsoft Graph API 同步**：支援 OAuth2 Device Code Flow 登入，填入 Azure `client_id` 即可同步真實 Outlook 信件。

## 快速開始

```bash
cd outlook-tui

# 啟動 TUI（預設鎖定 work@company.com）
cargo run

# 指定啟動哪個信箱
cargo run -- -m personal@outlook.com

# CLI 模糊查詢 + 指定信箱
cargo run -- -m work@company.com search "projct"
cargo run -- -m work@company.com search "預算定"
cargo run -- -m personal@outlook.com search "信用卡"

# 重置模擬資料（含 work@company.com 與 personal@outlook.com）
cargo run -- seed
```

## 快捷鍵一覽

| 按鍵 | 功能 |
| :--- | :--- |
| `Tab` | 切換指定信箱（只查該信箱） |
| `0` ~ `3` | 切換目前信箱的 Saved Views（可在 `config.toml` 自訂 `4`~`9`） |
| `/` | 進入即時模糊搜尋（`Esc`/`Enter` 完成，`Ctrl+U` 清除） |
| `j` / `k` 或 `↓` / `↑` | 上下選擇信件 |
| `J` / `K` 或 `PgDn` / `PgUp` | 捲動右側信件預覽 |
| `u` | 切換未讀 / 已讀 |
| `f` | 切換待辦標記 ★ |
| `d` | 切換內文去噪（摺疊 / 展開引用與簽名檔） |
| `a` | 開啟附件清單視窗 |
| `y` | 匯出 Markdown 至 `exports/<id>.md` |
| `o` | 顯示原信 Outlook Web 連結 |
| `q` | 離開 |

## 效能架構與 50,000 封信壓測

- **Rayon 多核心記憶體索引（`MemIndex`）**：將單一信箱輕量 metadata 常駐記憶體（5 萬封約 15 MB），搭配零 heap 配置的 stack Damerau-Levenshtein 與字母位元遮罩預篩。
- **單封內文懶載入（Lazy Body）**：列表查詢完全不讀 `body_text`，右側預覽時才向 SQLite 單筆撈取（`< 0.1ms`）。
- **Multi-Query 平行查詢**：支援一次並行計算全部 Saved Views 計數或多組查詢。

```bash
# 自行執行 50,000 封信壓測（SQLite vs Rayon 多核心記憶體索引 + Multi-Query）
cargo run --release -- bench --count 50000
```

