mod app;
mod config;
mod db;
mod fuzzy;
mod graph;
mod mem_index;
mod mock;
mod model;
mod query;
mod ui;

use std::io;
use std::path::PathBuf;
use std::time::Duration;

use anyhow::Result;
use chrono::Utc;
use clap::{Parser, Subcommand};
use crossterm::{
    event::{self, Event, KeyEventKind},
    execute,
    terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
};
use ratatui::{backend::CrosstermBackend, Terminal};

use crate::app::App;
use crate::config::Config;
use crate::db::MailDb;
use crate::graph::GraphClient;
use crate::mock::sample_mails;

#[derive(Parser)]
#[command(
    name = "outlook-tui",
    version,
    about = "Fast keyboard-driven Outlook Mail TUI powered by Rust, Ratatui, SQLite, and Fuzzy Search"
)]
struct Cli {
    /// Path to config.toml (optional; defaults to ./config.toml if present)
    #[arg(short, long)]
    config: Option<PathBuf>,

    /// Target mailbox to query (scoped strictly to this mailbox; defaults to config.default_mailbox)
    #[arg(short, long, global = true)]
    mailbox: Option<String>,

    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Subcommand)]
enum Commands {
    /// Launch interactive TUI (default)
    Tui,
    /// Query indexed emails inside the specified mailbox (supports fuzzy & typo-tolerant search)
    Search {
        /// Structured/fuzzy query, e.g. "is:unread is:direct", "projct", "預算定"
        #[arg(default_value = "")]
        query: String,
        /// Output results as JSON
        #[arg(long)]
        json: bool,
    },
    /// Reset local SQLite database and seed realistic multi-mailbox mock emails
    Seed,
    /// Sync recent emails from Outlook via Microsoft Graph API (Device Code Flow)
    Sync {
        /// Number of recent messages to fetch
        #[arg(long, default_value_t = 50)]
        top: usize,
    },
    /// Benchmark search latency against N synthetic emails (default: 50,000)
    Bench {
        /// Number of emails to generate into a temporary benchmark DB
        #[arg(long, default_value_t = 50_000)]
        count: usize,
    },
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let cfg = Config::load(cli.config.as_deref())?;
    let mut db = MailDb::open(&cfg.db_path)?;
    let target_mailbox = cli
        .mailbox
        .clone()
        .unwrap_or_else(|| cfg.default_mailbox.clone());

    match cli.command.unwrap_or(Commands::Tui) {
        Commands::Bench { count } => {
            run_benchmark(count, &cfg.vip_contacts)?;
        }
        Commands::Seed => {
            db.clear()?;
            let samples = sample_mails(Utc::now());
            db.upsert_many(&samples)?;
            println!(
                "已重置並匯入 {} 封模擬信件（含 work@company.com 與 personal@outlook.com）至 {:?}",
                samples.len(),
                cfg.db_path
            );
        }
        Commands::Sync { top } => {
            let mut graph_cfg = cfg.graph.clone();
            if cli.mailbox.is_some() {
                graph_cfg.user_email = target_mailbox.clone();
            }
            let client = GraphClient::new(graph_cfg)?;
            let token = client.authenticate_device_code()?;
            let mails = client.fetch_recent_messages(&token, top)?;
            let count = mails.len();
            db.upsert_many(&mails)?;
            println!(
                "成功從 Microsoft Graph 同步 {} 封信件至信箱 {} ({:?})",
                count, target_mailbox, cfg.db_path
            );
        }
        Commands::Search { query, json } => {
            if db.count_all()? == 0 {
                db.upsert_many(&sample_mails(Utc::now()))?;
            }
            let res = db.search(&target_mailbox, &query, &cfg.vip_contacts, Utc::now())?;
            if json {
                println!("{}", serde_json::to_string_pretty(&res.mails)?);
            } else {
                let mode = if res.fuzzy_active { "Fuzzy" } else { "Exact" };
                println!(
                    "[Mailbox: {}] Found {} mails in {:.2}ms ({} · recalled {} · query: {:?})\n",
                    target_mailbox,
                    res.mails.len(),
                    res.elapsed.as_secs_f64() * 1000.0,
                    mode,
                    res.candidates_recalled,
                    query
                );
                for mail in res.mails {
                    let unread = if mail.is_unread { "●" } else { " " };
                    let vip = if mail.is_vip(&cfg.vip_contacts) { "[VIP]" } else { "     " };
                    let att = if mail.has_attachments() { "📎" } else { "  " };
                    println!(
                        "{} {} {} {:<24} | {} | {}",
                        unread,
                        vip,
                        att,
                        mail.from_name,
                        mail.received_at.format("%Y-%m-%d %H:%M"),
                        mail.subject
                    );
                }
            }
        }
        Commands::Tui => {
            if db.count_all()? == 0 {
                db.upsert_many(&sample_mails(Utc::now()))?;
            }
            run_tui(cfg, db, Some(target_mailbox))?;
        }
    }

    Ok(())
}

fn run_benchmark(count: usize, vip_contacts: &[String]) -> Result<()> {
    use std::time::Instant;
    use chrono::Duration as ChronoDuration;
    use crate::model::{Attachment, Mail};

    let bench_path = std::env::temp_dir().join("outlook_tui_bench_50k.db");
    let _ = std::fs::remove_file(&bench_path);
    let mut db = MailDb::open(&bench_path)?;
    let now = Utc::now();

    println!("Generating & indexing {} emails into {:?} ...", count, bench_path);
    let t_insert = Instant::now();

    let senders = [
        ("Alice Lin", "alice.lin@company.com"),
        ("Bob Chang", "bob.chang@company.com"),
        ("HR Announce", "hr-announce@company.com"),
        ("GitHub Bot", "notifications@github.com"),
        ("Finance Ops", "finance-ops@company.com"),
        ("Jira Alerts", "jira@company.com"),
    ];
    let subjects = [
        "Weekly Sync Notes & Sprint Backlog",
        "部署排程通知：Production Release Window",
        "客戶回饋整理與下一版需求評估",
        "每月例行系統監控與資安掃描報告",
        "CI/CD Pipeline Build Summary",
        "採購單與發票核銷進度追蹤",
    ];

    let mut batch = Vec::with_capacity(5000);
    // Seed the realistic golden samples first
    batch.extend(sample_mails(now));

    for i in 0..count {
        let (sname, semail) = senders[i % senders.len()];
        let subj = format!("{} #{}", subjects[i % subjects.len()], i);
        let is_direct = i % 10 == 0;
        let is_unread = i % 25 == 0;
        let has_att = i % 8 == 0;
        let days_ago = (i % 365) as i64;
        batch.push(Mail {
            id: format!("bench-{:06}", i),
            mailbox: "work@company.com".to_string(),
            subject: subj,
            from_name: sname.to_string(),
            from_email: semail.to_string(),
            to_addrs: vec![if is_direct { "work@company.com" } else { "all-staff@company.com" }.to_string()],
            cc_addrs: vec![],
            received_at: now - ChronoDuration::days(days_ago) - ChronoDuration::minutes((i % 1440) as i64),
            body_text: format!(
                "Message #{}: routine enterprise email body with status updates, ticket references, and meeting notes for team review.",
                i
            ),
            is_unread,
            is_direct,
            is_flagged: i % 100 == 0,
            folder: "inbox".to_string(),
            web_link: format!("https://outlook.office.com/mail/id/bench-{:06}", i),
            attachments: if has_att {
                vec![Attachment {
                    name: format!("report_{:05}.pdf", i),
                    size_bytes: 256_000,
                    content_type: "application/pdf".to_string(),
                }]
            } else {
                vec![]
            },
        });
        if batch.len() >= 5000 {
            db.upsert_many(&batch)?;
            batch.clear();
        }
    }
    if !batch.is_empty() {
        db.upsert_many(&batch)?;
    }

    let insert_secs = t_insert.elapsed().as_secs_f64();
    let total = db.count_mailbox("work@company.com")?;
    println!("Indexed {} emails in {:.2}s\n", total, insert_secs);

    let cases = [
        ("View 1: 只寄給我(未讀)", "is:unread is:direct"),
        ("View 2: 近7天附件", "has:attachment after:7d"),
        ("View 3: 主管 / VIP", "is:vip"),
        ("精準英文 (FTS5 trigram)", "Project Timeline"),
        ("拼錯字模糊 (3-gram OR)", "projct"),
        ("中文跳字模糊 (LIKE)", "預算定"),
        ("2字中文 (LIKE)", "預算"),
        ("附件跳字 (LIKE)", "q4pdf"),
    ];

    println!("{:<28} | {:>10} | {:>10} | {:>8}", "Query (50,010 mails)", "SQLite", "Rayon Mem", "Returned");
    println!("{}", "-".repeat(66));

    let t_load = Instant::now();
    let meta = db.load_mailbox_meta("work@company.com")?;
    let mem = crate::mem_index::MemIndex::build("work@company.com".to_string(), meta);
    let load_ms = t_load.elapsed().as_secs_f64() * 1000.0;

    for (label, q) in cases {
        let sql_res = db.search("work@company.com", q, vip_contacts, now)?;
        let mem_res = mem.search(q, vip_contacts, now);
        println!(
            "{:<28} | {:>8.2}ms | {:>8.2}ms | {:>8}",
            label,
            sql_res.elapsed.as_secs_f64() * 1000.0,
            mem_res.elapsed.as_secs_f64() * 1000.0,
            mem_res.mails.len()
        );
    }

    // Parallel Multi-Query batch (all 8 queries executed simultaneously across CPU cores)
    let raw_queries: Vec<&str> = cases.iter().map(|(_, q)| *q).collect();
    let (batch_res, batch_elapsed) = mem.search_multi(&raw_queries, vip_contacts, now);
    println!(
        "\nMulti-Query Parallel Batch (8 queries at once): {:.2}ms total ({} queries done)",
        batch_elapsed.as_secs_f64() * 1000.0,
        batch_res.len()
    );

    // Parallel Saved Views count (all 4 views at once)
    let views = crate::config::default_saved_views();
    let t_views = Instant::now();
    let counts = mem.count_views(&views, vip_contacts, now);
    println!(
        "Parallel Saved Views Count (0-3 all at once):   {:.2}ms ({:?})",
        t_views.elapsed().as_secs_f64() * 1000.0,
        counts
    );
    println!("One-time MemIndex load (50k metadata):          {:.2}ms", load_ms);

    let t_body = Instant::now();
    let body = db.get_body("msg-001")?;
    println!(
        "Lazy preview get_body(\"msg-001\"):               {:.3}ms ({} bytes)",
        t_body.elapsed().as_secs_f64() * 1000.0,
        body.len()
    );

    let _ = std::fs::remove_file(&bench_path);
    Ok(())
}

fn run_tui(cfg: Config, db: MailDb, initial_mailbox: Option<String>) -> Result<()> {
    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;

    let mut app = App::new(cfg, db, initial_mailbox)?;
    let res = event_loop(&mut terminal, &mut app);

    disable_raw_mode()?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen)?;
    terminal.show_cursor()?;

    res
}

fn event_loop(terminal: &mut Terminal<CrosstermBackend<io::Stdout>>, app: &mut App) -> Result<()> {
    loop {
        terminal.draw(|f| ui::render(f, app))?;

        if app.should_quit {
            break;
        }

        if event::poll(Duration::from_millis(100))? {
            if let Event::Key(key) = event::read()? {
                if key.kind == KeyEventKind::Press {
                    app.handle_key(key)?;
                }
            }
        }
    }
    Ok(())
}
