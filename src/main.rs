use anyhow::Result;
use clap::{Parser, Subcommand};
use tracing_subscriber::EnvFilter;

mod repo;
mod push;
mod objects;
mod refs;
mod index;
mod pktline;
mod pack;

#[derive(Parser)]
#[command(name = "rgit", version, about = "A minimal Git implemented in Rust (libgit2-powered)")]
struct Cli {
    /// Enable verbose logs
    #[arg(long, global = true)]
    verbose: bool,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Initialize a new repository in current directory
    Init,
    /// Add path to staging (index)
    Add { path: String },
    /// Commit staged changes with a message
    Commit { #[arg(short, long)] message: String },
    /// Show working tree status
    Status,
    /// Show commit log for HEAD
    Log,
    /// Create a new branch from HEAD
    Branch { name: String },
    /// Checkout an existing branch
    Checkout { name: String },
    /// Add a remote
    RemoteAdd { name: String, url: String },
    /// Push current branch to remote
    Push { remote: String, branch: String },
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let filter = if cli.verbose { EnvFilter::new("rgit=debug") } else { EnvFilter::new("rgit=info") };
    tracing_subscriber::fmt().with_env_filter(filter).init();

    match cli.command {
        Commands::Init => repo::init(".")?,
        Commands::Add { path } => repo::add(".", &path)?,
        Commands::Commit { message } => repo::commit(".", &message)?,
        Commands::Status => repo::status(".")?,
        Commands::Log => repo::log(".")?,
        Commands::Branch { name } => repo::branch(".", &name)?,
        Commands::Checkout { name } => repo::checkout(".", &name)?,
        Commands::RemoteAdd { name, url } => repo::remote_add(".", &name, &url)?,
        Commands::Push { remote, branch } => push::push_current_branch(".", &remote, &branch)?,
    }
    Ok(())
}