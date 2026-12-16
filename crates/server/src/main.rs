//! Scopeboard server binary.
//!
//! Besides serving the application, the binary answers Git credential
//! prompts (askpass mode), checks the health of a running instance and
//! manages accounts from the command line.

#[cfg(test)]
mod http_tests;
mod rest;
mod web;

use std::io::{BufRead, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::process::ExitCode;
use std::time::Duration;

use clap::{Parser, Subcommand};
use scopeboard_core::model::{AccessEvent, Role};
use scopeboard_store::StoreConfig;
use scopeboard_store::auth;
use scopeboard_store::db::Db;
use scopeboard_store::git::{ASKPASS_MARKER, askpass_reply};

#[derive(Parser)]
#[command(name = "scopeboard", version, about = "Versionierte Projektpläne für dich und deine KI")]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Starts the web server (default).
    Serve,
    /// Checks `/healthz` of the local instance; for container health checks.
    Healthcheck {
        /// Checks `/readyz` instead: repository and database are usable.
        #[arg(long)]
        ready: bool,
    },
    /// Manages accounts directly in the database.
    #[command(subcommand)]
    User(UserCommand),
}

#[derive(Subcommand)]
enum UserCommand {
    /// Creates an account. The password is read from standard input.
    Add {
        username: String,
        #[arg(long, default_value = "editor", value_parser = ["viewer", "editor", "admin"])]
        role: String,
        #[arg(long, default_value = "")]
        display_name: String,
        #[arg(long, default_value = "")]
        email: String,
    },
    /// Sets a new password, read from standard input, and ends all sessions.
    SetPassword { username: String },
}

fn main() -> ExitCode {
    // Git calls the binary as GIT_ASKPASS with the prompt as only argument.
    if std::env::var_os(ASKPASS_MARKER).is_some() {
        let prompt = std::env::args().nth(1).unwrap_or_default();
        println!("{}", askpass_reply(&prompt, |name| std::env::var(name).ok()));
        return ExitCode::SUCCESS;
    }

    let cli = Cli::parse();
    match cli.command.unwrap_or(Command::Serve) {
        Command::Serve => run(serve()),
        Command::Healthcheck { ready } => healthcheck(if ready { "/readyz" } else { "/healthz" }),
        Command::User(command) => run(user(command)),
    }
}

fn run(future: impl Future<Output = Result<(), String>>) -> ExitCode {
    let runtime = match tokio::runtime::Builder::new_multi_thread().enable_all().build() {
        Ok(runtime) => runtime,
        Err(err) => {
            eprintln!("Laufzeit konnte nicht starten: {err}");
            return ExitCode::FAILURE;
        }
    };
    match runtime.block_on(future) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("Fehler: {err}");
            ExitCode::FAILURE
        }
    }
}

fn init_tracing() {
    use tracing_subscriber::EnvFilter;
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    // Colours only on a terminal, so container logs (Loki, `docker logs | grep`) stay plain.
    let ansi = std::io::IsTerminal::is_terminal(&std::io::stdout());
    tracing_subscriber::fmt().with_env_filter(filter).with_target(false).with_ansi(ansi).init();
}

async fn serve() -> Result<(), String> {
    init_tracing();
    let config = StoreConfig::from_env()?;
    tracing::info!(?config, "Konfiguration geladen");
    let askpass = std::env::current_exe().ok();
    let service = scopeboard_store::Scopeboard::start(config, askpass).await?;
    tokio::spawn(service.clone().run_sync_loop());
    tokio::spawn(service.clone().run_maintenance_loop());
    web::serve(service).await
}

/// Reads one line from standard input without its line break.
fn read_secret(prompt: &str) -> Result<String, String> {
    eprint!("{prompt}");
    let _ = std::io::stderr().flush();
    let mut line = String::new();
    std::io::stdin().lock().read_line(&mut line).map_err(|e| e.to_string())?;
    Ok(line.trim_end_matches(['\r', '\n']).to_string())
}

async fn user(command: UserCommand) -> Result<(), String> {
    let config = StoreConfig::from_env()?;
    let db = Db::connect(&config.database_url, config.database_schema.as_deref()).map_err(|e| e.to_string())?;
    db.migrate().await.map_err(|e| e.to_string())?;
    match command {
        UserCommand::Add { username, role, display_name, email } => {
            let role = Role::parse(&role).ok_or("Unbekannte Rolle.")?;
            auth::check_username(&username)?;
            if db.user_by_name(username.clone()).await.map_err(|e| e.to_string())?.is_some() {
                return Err(format!("Das Konto `{username}` existiert bereits."));
            }
            let password = read_secret("Passwort: ")?;
            auth::check_password_policy(&password, &username)?;
            let hash = auth::hash_password(&password)?;
            let display_name = if display_name.trim().is_empty() { username.clone() } else { display_name };
            db.create_user(username.clone(), display_name, email, hash, role).await.map_err(|e| e.to_string())?;
            log_cli(&db, AccessEvent::AccountCreated, &username, role.as_str()).await;
            eprintln!("Konto `{username}` angelegt.");
        }
        UserCommand::SetPassword { username } => {
            let user = db
                .user_by_name(username.clone())
                .await
                .map_err(|e| e.to_string())?
                .ok_or_else(|| format!("Das Konto `{username}` existiert nicht."))?;
            let password = read_secret("Neues Passwort: ")?;
            auth::check_password_policy(&password, &user.info.username)?;
            let hash = auth::hash_password(&password)?;
            db.set_password(user.info.id, hash).await.map_err(|e| e.to_string())?;
            db.delete_sessions_of(user.info.id, None).await.map_err(|e| e.to_string())?;
            log_cli(&db, AccessEvent::PasswordReset, &user.info.username, "").await;
            eprintln!("Passwort von `{username}` gesetzt, Sitzungen beendet.");
        }
    }
    Ok(())
}

/// Records an account command of the command line in the access log.
async fn log_cli(db: &Db, event: AccessEvent, username: &str, detail: &str) {
    if let Err(err) = db.log_access(event, username, Some("cli"), "cli", detail).await {
        eprintln!("Hinweis: Zugriffsprotokoll konnte nicht geschrieben werden: {err}");
    }
}

/// Plain HTTP request against `path`, without extra dependencies.
fn healthcheck(path: &str) -> ExitCode {
    let listen = std::env::var("SCOPEBOARD_LISTEN").unwrap_or_else(|_| "0.0.0.0:8080".into());
    let port = listen.parse::<SocketAddr>().map(|a| a.port()).unwrap_or(8080);
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let check = || -> std::io::Result<bool> {
        let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(3))?;
        stream.set_read_timeout(Some(Duration::from_secs(5)))?;
        stream.write_all(format!("GET {path} HTTP/1.0\r\nHost: localhost\r\n\r\n").as_bytes())?;
        let mut response = String::new();
        stream.take(4096).read_to_string(&mut response)?;
        Ok(response.starts_with("HTTP/1.0 200") || response.starts_with("HTTP/1.1 200"))
    };
    match check() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => {
            eprintln!("{path} meldet einen Fehler");
            ExitCode::FAILURE
        }
        Err(err) => {
            eprintln!("{path} nicht erreichbar: {err}");
            ExitCode::FAILURE
        }
    }
}
