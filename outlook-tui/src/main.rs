mod app;
mod config;
mod db;
mod fuzzy;
mod graph;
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
                    "[Mailbox: {}] Found {} mails in {:.2}ms ({} · query: {:?})\n",
                    target_mailbox,
                    res.mails.len(),
                    res.elapsed.as_secs_f64() * 1000.0,
                    mode,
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
