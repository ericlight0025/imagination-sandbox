# outlook-tui

> 用 **Rust + Ratatui + SQLite (FTS5 trigram) + Rayon** 打造的高速鍵盤流 Outlook 郵件查詢 TUI。  
> 專治 Outlook 搜尋慢、群發噪音多、多信箱混雜與版面雜亂。

![Rust](https://img.shields.io/badge/Rust-2021-orange?logo=rust)
![Ratatui](https://img.shields.io/badge/TUI-Ratatui_0.29-blue)
![SQLite](https://img.shields.io/badge/Storage-SQLite_FTS5_Trigram-003B57?logo=sqlite)
![Rayon](https://img.shields.io/badge/Parallel-Rayon_Multi--Core-blueviolet)

---

## 介面預覽

![outlook-tui 介面預覽](./assets/preview.jpg)

---

## 使用技術（Tech Stack）

| 層級 | 技術 / Crate | 角色與設計原因 |
| :--- | :--- | :--- |
| **核心語言** | **Rust (Edition 2021)** | 編譯成零依賴單一執行檔，啟動快、記憶體佔用極低 |
| **TUI 框架** | **Ratatui 0.29** + **Crossterm 0.28** | 跨平台（Windows / macOS / Linux）終端機繪製與即時鍵盤事件 |
| **本地資料庫** | **SQLite (`rusqlite` bundled)** + **FTS5 `trigram`** | 內建編譯 SQLite 免裝環境；支援中英文 3-gram 倒排索引與 WAL 模式 |
| **多核心平行化** | **Rayon** | 將單一信箱輕量 metadata 常駐記憶體並自動分配至所有 CPU 核心平行查詢與 Multi-Query |
| **模糊搜尋引擎** | **自研零配置 Damerau-Levenshtein + 64-bit 位元遮罩** | ASCII 路徑全程使用 stack 緩衝區（零 heap alloc），同時支援英文拼錯字與中英文 fzf 跳字 |
| **Outlook 同步** | **Microsoft Graph API** + **Reqwest (`rustls-tls`)** | 純 Rust TLS、支援終端機友善的 OAuth2 Device Code Flow 登入 |
| **CLI 與設定** | **Clap v4** + **Serde** + **TOML** + **Chrono** | 同時支援互動 TUI、CLI `--json` 管線模式、`bench` 壓測與 `config.toml` 自訂 |
| **自動發佈** | **GitHub Actions** | 推送 tag 自動編譯 Windows `.exe`、macOS、Linux 執行檔並上架 GitHub Releases |

---

## 核心特色

- **嚴格指定信箱查詢（絕不混查全部信箱）**
  - 預設只鎖定單一信箱（`config.toml` 的 `default_mailbox`，預設 `work@company.com`）。
  - 在 TUI 內按 **`Tab`** 切換指定信箱（例如 `work@company.com` ↔ `personal@outlook.com`），所有視圖計數與模糊搜尋皆嚴格隔離在該信箱內。
  - CLI 模式可直接用 `-m / --mailbox <信箱>` 指定目標信箱。
- **數字鍵一鍵切換常用視圖（Saved Views）**
  - `0`：**本信箱全部**
  - `1`：**只寄給我(未讀)** — `is:unread is:direct`（自動濾掉全公司公告、郵件群組與僅 CC 噪音）
  - `2`：**近 7 天附件** — `has:attachment after:7d`
  - `3`：**主管 / VIP** — `is:vip`（對照 `config.toml` 自訂名單）
  - 可在 `config.toml` 自由擴充 `4`~`9` 自訂視圖。
- **fzf 風格模糊查詢 + 拼字容錯 + 相關度排序**
  - **拼字容錯（Damerau-Levenshtein）**：`projct` → `Project`、`budgt` → `Budget`、`alxe` → `Alex`。
  - **跳字子序列匹配**：`q4pdf` → `Q4_Budget_v3.pdf`、`預算定` → `Q4 預算審核 & Project Timeline 定案 [PDF]`。
  - **權重排序**：主旨（×3）> 附件檔名（×2.5）> 寄件者（×2）> 內文（×1）。
- **閱讀去噪 (`d`) 與 Markdown 匯出 (`y`)**
  - 自動摺疊重複引用歷史（`On ... wrote:`、`>`）與公司免責聲明。
  - 一鍵將整理後的信件匯出為 Markdown 至 `exports/<id>.md`，方便貼入 Obsidian / Notion / Jira。
- **CLI Pipe 模式**：支援 `search --json`，可直接搭配 `fzf` 或自動化腳本使用。

---

## 架構設計

```mermaid
flowchart LR
    G[Microsoft Graph API / Mock] -->|upsert| DB[(SQLite + FTS5 trigram)]
    DB -->|啟動 / Tab 載入輕量 Metadata| MEM[Rayon 多核心 MemIndex]
    MEM -->|Multi-Core 平行過濾與模糊精排| TUI[Ratatui 雙欄 TUI]
    DB -.->|右側預覽單封懶載入 get_body| TUI
```

---

## 50,000 封信效能實測

以下為 `cargo run --release -- bench --count 50000`（50,010 封信）實測結果：

| 查詢場景（50,010 封信） | SQLite 單執行緒 | **Rayon 多核心 MemIndex** |
| :--- | ---: | ---: |
| **View 1：只寄給我(未讀)** | 1.25 ms | **2.38 ms** |
| **View 2：近 7 天附件** | 0.69 ms | **1.50 ms** |
| **View 3：主管 / VIP** | 47.88 ms | **3.73 ms**（快 12.8x） |
| **精準英文 (`Project Timeline`)** | 8.14 ms | **13.75 ms** |
| **拼錯字模糊 (`projct`)** | 28.03 ms | **12.40 ms**（快 2.3x） |
| **附件跳字 (`q4pdf`)** | 27.82 ms | **10.74 ms**（快 2.6x） |
| **中文跳字 (`預算定`)** | 56.45 ms | **21.12 ms**（快 2.7x） |
| **2 字中文 (`預算`)** | 59.12 ms | **20.78 ms**（快 2.8x） |

- **4 個 Saved Views（`0`~`3`）平行一次算完**：**`4.50 ms`**
- **Multi-Query 一次並行跑全部 8 組查詢**：**`78.54 ms`**（平均 < 10 ms / 查詢）
- **右側預覽單封懶載入內文 (`get_body`)**：**`0.098 ms`**

---

## 下載執行檔（免安裝 Rust）

前往 [**GitHub Releases**](https://github.com/ericlight0025/imagination-sandbox/releases/latest) 直接下載執行檔：

### Windows 使用方式
1. 下載 `outlook-tui-windows-x64.exe`。
2. 開啟 **Windows Terminal** 或 **PowerShell**（建議使用 Windows Terminal 以完整支援 Unicode 與表情符號）：
   ```powershell
   .\outlook-tui-windows-x64.exe
   ```
   也可使用 CLI 模式或 50,000 封信壓測：
   ```powershell
   .\outlook-tui-windows-x64.exe -m work@company.com search "projct"
   .\outlook-tui-windows-x64.exe bench --count 50000
   ```

---

## 從原始碼編譯與開發

```bash
cd outlook-tui

# 直接啟動 TUI（預設鎖定 work@company.com，首次會自動匯入模擬信件）
cargo run --release

# 指定啟動某個信箱
cargo run --release -- -m personal@outlook.com

# CLI 模糊查詢 + 指定信箱
cargo run --release -- -m work@company.com search "預算定"
cargo run --release -- -m work@company.com search "is:unread is:direct" --json

# 重置模擬資料 / 壓測 / 單元測試
cargo run --release -- seed
cargo run --release -- bench --count 50000
cargo test
```

---

## 查詢語法速查表

| 語法 | 說明 | 範例 |
| :--- | :--- | :--- |
| `from:<文字>` | 篩選寄件者名稱或 Email | `from:alex` |
| `to:<文字>` | 篩選收件者 | `to:work@company.com` |
| `subject:<文字>` | 篩選主旨（含空白可用雙引號） | `subject:"Q4 預算"` |
| `has:attachment` | 僅顯示有附件的信 | `has:attachment` |
| `ext:<副檔名>` | 依附件副檔名篩選 | `ext:pdf`、`ext:xlsx` |
| `is:unread` / `is:read` | 未讀 / 已讀 | `is:unread` |
| `is:direct` | 只寄給我（非群發／非僅 CC） | `is:unread is:direct` |
| `is:vip` | 主管 / VIP 名單寄來的信 | `is:vip` |
| `is:flagged` | 已標記星號待辦的信 | `is:flagged` |
| `after:<時間>` / `before:<時間>` | 相對時間（`24h`、`7d`、`2w`）或日期（`YYYY-MM-DD`） | `after:7d`、`after:2026-12-01` |
| `folder:<名稱>` | 指定資料夾 | `folder:archive` |
| `mailbox:<信箱>` | 覆蓋單次查詢目標信箱 | `mailbox:personal@outlook.com` |
| 任意關鍵字 | 自動啟用模糊／跳字／拼錯字比對與相關度排序 | `projct`、`預算定`、`q4pdf` |

---

## 快捷鍵一覽

| 按鍵 | 功能 |
| :--- | :--- |
| `Tab` | 切換指定信箱（只查該信箱） |
| `0` ~ `3` | 切換目前信箱的 Saved Views（可在 `config.toml` 自訂 `4`~`9`） |
| `/` | 進入即時模糊搜尋（語法自動著色 + 右側提示，`Esc`/`Enter` 完成，`Ctrl+U` 清除） |
| `h` / `l` 或 `←` / `→` | 切換左欄清單 / 右欄預覽焦點（高亮焦點邊框） |
| `j` / `k` 或 `↓` / `↑` | 上下選擇信件（聚焦右欄時直接捲動信件內文） |
| `n` / `N` | 跳轉至預覽內文下一個 / 上一個命中關鍵字（標題顯示 `Match x/y`） |
| `g` / `G` | 跳到第一封 / 最後一封（或預覽頂端） |
| `J` / `K` 或 `PgDn` / `PgUp` | 快速捲動右側信件預覽 |
| `u` | 切換未讀 / 已讀（同步更新視圖計數與 SQLite） |
| `f` | 切換待辦標記 ★ |
| `d` | 切換內文去噪（摺疊 / 展開歷史引用與簽名檔） |
| `a` | 開啟附件清單視窗 |
| `y` | 安全匯出 Markdown 至 `exports/<id>.md` |
| `o` | 顯示原信 Outlook Web 連結 |
| `?` | 開啟快捷鍵與查詢語法速查彈窗 |
| `q` | 離開 |

---

## 安全性設計（Security）

- **SQL Injection 防護**：所有 SQLite 查詢條件皆採 `rusqlite` 參數化綁定（`?`），FTS5 雙引號完整跳脫。
- **路徑穿越防護（Path Traversal）**：匯出 Markdown 前透過 `sanitize_filename` 嚴格過濾信件 ID（僅保留 `[A-Za-z0-9_-]` 並限制長度），防止異常 Graph ID 寫出目標資料夾外。
- **OAuth URL 驗證**：Microsoft Graph 登入前驗證 `tenant_id` 字元白名單，避免 URL 注入。
- **本地檔案權限保護（Unix）**：SQLite 資料庫與匯出的 Markdown 檔案在 Linux / macOS 自動設為 `0600`（僅本人可讀寫）。
- **純 Rust TLS**：使用 `reqwest` + `rustls-tls`，無 OpenSSL 系統相依風險。

---

## 自訂設定與連接真實 Outlook（Microsoft Graph API）

1. 複製範例設定檔：
   ```bash
   cp config.example.toml config.toml
   ```
2. 編輯 `config.toml`，設定你的 `default_mailbox`、`mailboxes`、`vip_contacts` 與自訂 `[[views]]`。
3. 如需同步真實 Outlook / Microsoft 365 信箱：
   - 至 Azure Portal 建立一個 Public Client App Registration（開啟 *Allow public client flows*，並加入 `Mail.Read` delegated permission）。
   - 將 `client_id` 與 `user_email` 填入 `[graph]` 區塊。
   - 執行同步（會印出 Device Code 登入網址與代碼）：
     ```bash
     outlook-tui sync --top 100
     ```

---

## 專案結構

```text
outlook-tui/
├── Cargo.toml
├── config.example.toml   # 設定檔範本（信箱清單、VIP、Saved Views、Graph 設定）
├── assets/
│   └── preview.jpg       # TUI 介面預覽圖
└── src/
    ├── main.rs           # CLI 入口（tui / search / seed / sync / bench）
    ├── app.rs            # TUI 狀態管理與鍵盤事件處理
    ├── ui.rs             # Ratatui Tokyo Night 雙欄介面繪製
    ├── mem_index.rs      # Rayon 多核心記憶體索引與 Multi-Query 平行查詢
    ├── fuzzy.rs          # 零 heap 配置 ASCII + Unicode 模糊與拼字容錯引擎
    ├── db.rs             # SQLite FTS5 trigram 儲存層與單封內文懶載入
    ├── query.rs          # 結構化查詢語法解析器
    ├── config.rs         # TOML 設定與預設 Saved Views 載入
    ├── graph.rs          # Microsoft Graph OAuth2 Device Code Flow 同步模組
    ├── model.rs          # Mail / Attachment 模型、去噪與 Markdown 匯出
    └── mock.rs           # 多信箱模擬資料（work@company.com + personal@outlook.com）
```
