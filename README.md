# imagination-sandbox

天馬行空專案實驗室 — 紀錄各種為了解決日常痛點而動手打造的 CLI / TUI 與實驗性工具。

## Projects

### 📬 [`outlook-tui`](./outlook-tui)

> 因為 Outlook 太難用，所以用 **Rust + Ratatui + SQLite (FTS5 trigram) + Rayon** 打造的高速鍵盤流郵件查詢 TUI。

![outlook-tui 介面預覽](./outlook-tui/assets/preview.jpg)

#### 核心亮點
- **嚴格指定信箱隔離**：預設只鎖定單一信箱查詢（按 `Tab` 切換），絕不把工作與個人信箱混在一起。
- **數字鍵一鍵切換常用視圖（Saved Views）**：
  - `[0]` 本信箱全部
  - `[1]` 只寄給我（未讀）— 自動過濾全公司群發與僅 CC 噪音
  - `[2]` 近 7 天附件
  - `[3]` 主管 / VIP
- **fzf 風格模糊查詢 + 拼字容錯**：支援英文拼錯字（`projct` → `Project`）、中英文跳字（`預算定`、`q4pdf`）與權重排序。
- **50,000 封信實測毫秒級回應**：Rayon 多核心記憶體索引 + 單封內文懶載入（`< 0.1ms`），4 個視圖一次算完僅 **4.5ms**。

#### 使用技術（Tech Stack）

| 類別 | 技術 / 套件 | 用途 |
| :--- | :--- | :--- |
| 程式語言 | **Rust (2021 Edition)** | 單一執行檔、極致效能與低記憶體 |
| 終端機介面 | **Ratatui 0.29 + Crossterm** | 雙欄深色 TUI、快捷鍵與彈出視窗 |
| 本地儲存與全文索引 | **SQLite (`rusqlite` bundled) + FTS5 `trigram`** | 免裝外部 DB、支援中英文 3-gram 倒排索引與單封內文懶載入 |
| 多核心平行搜尋 | **Rayon** | 5 萬封輕量 metadata 常駐記憶體、多核心平行過濾與 Multi-Query |
| 模糊與拼字容錯 | **自研零配置 Damerau-Levenshtein + 64-bit 位元遮罩** | 零 heap 配置的拼錯字容錯與 fzf 跳字排序 |
| Outlook 串接 | **Microsoft Graph API + Reqwest (`rustls-tls`)** | OAuth2 Device Code Flow 登入與 `/me/messages` 同步 |
| CLI 與設定 | **Clap v4 + Serde + TOML + Chrono** | 支援 TUI / CLI JSON Pipe / 50k 壓測與 `config.toml` 自訂 |

👉 查看完整說明、查詢語法與壓測數據：[**`outlook-tui/README.md`**](./outlook-tui/README.md)

## 下載執行檔（免安裝 Rust）

直接到 [**GitHub Releases**](https://github.com/ericlight0025/imagination-sandbox/releases/latest) 下載對應作業系統的單一執行檔：
- **Windows**：`outlook-tui-windows-x64.exe`（在 PowerShell / Windows Terminal 直接執行）
- **macOS (Apple Silicon)**：`outlook-tui-macos-arm64`
- **Linux (x64)**：`outlook-tui-linux-x64`
