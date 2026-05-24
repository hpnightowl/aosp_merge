mod checkpoint;
mod git;
mod parser;
mod utils;

use clap::Parser;
use colored::Colorize;
use std::path::Path;
use std::process::{self, Command};

use crate::checkpoint::Checkpoint;
use crate::git::GitResult;
use crate::utils::handle_err;

const SEPARATOR: &str = "─────────────────────────────────────────────────────────";

#[derive(Parser)]
#[command(
    name = "aospmerge",
    about = "Merge AOSP tags into forked repos — no manifest changes needed",
    version = "1.0"
)]
struct Cli {
    /// AOSP tag to merge, e.g. android-16.0.0_r4
    #[arg(short, long)]
    tag: Option<String>,

    /// Fork manifest XML (default: .repo/manifests/custom/404.xml)
    #[arg(short, long, default_value = ".repo/manifests/custom/404.xml")]
    manifest: String,

    /// AOSP base manifest for fetch URL (default: .repo/manifests/default.xml)
    #[arg(short, long, default_value = ".repo/manifests/default.xml")]
    base: String,

    /// Synced source root (default: current dir)
    #[arg(short, long, default_value = ".")]
    workspace: String,

    /// Remote name of fork repos to process
    #[arg(short, long, default_value = "p404")]
    remote: String,

    /// Only process this one repo path (single-repo test mode)
    #[arg(short, long)]
    filter: Option<String>,

    /// Print plan, make no git changes
    #[arg(long)]
    dry_run: bool,

    /// Re-merge repos already checkpointed as MERGED
    #[arg(long)]
    force: bool,

    /// List repos with unresolved conflicts, no merging
    #[arg(short = 'c', long)]
    show_conflicts: bool,

    /// Run repo init before sync
    #[arg(long)]
    init: bool,

    /// Manifest URL for repo init
    #[arg(long)]
    init_url: Option<String>,

    /// Manifest branch for repo init
    #[arg(long)]
    init_branch: Option<String>,

    /// Run repo sync before merging
    #[arg(long)]
    sync: bool,
}

fn run_repo_init(url: &str, branch: &str) {
    println!("{}", "Running repo init...".cyan().bold());
    let status = Command::new("repo")
        .args(["init", "-u", url, "-b", branch])
        .status();

    match status {
        Ok(s) if s.success() => println!("{}", "repo init completed.\n".green()),
        Ok(s) => {
            eprintln!(
                "{}: repo init exited with code {}",
                "ERR".red(),
                s.code().unwrap_or(-1)
            );
            process::exit(1);
        }
        Err(e) => {
            eprintln!("{}: failed to run repo init: {}", "ERR".red(), e);
            process::exit(1);
        }
    }
}

fn run_repo_sync() {
    println!("{}", "Running repo sync...".cyan().bold());
    let nproc = num_cpus();
    let status = Command::new("repo")
        .args([
            "sync",
            "-c",
            "--force-sync",
            "--optimized-fetch",
            "--no-tags",
            "--no-clone-bundle",
            "--prune",
            &format!("-j{}", nproc),
        ])
        .status();

    match status {
        Ok(s) if s.success() => println!("{}", "repo sync completed.\n".green()),
        Ok(s) => {
            eprintln!(
                "{}: repo sync exited with code {}",
                "ERR".red(),
                s.code().unwrap_or(-1)
            );
            process::exit(1);
        }
        Err(e) => {
            eprintln!("{}: failed to run repo sync: {}", "ERR".red(), e);
            process::exit(1);
        }
    }
}

fn num_cpus() -> usize {
    std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
}

fn main() {
    let cli = Cli::parse();

    // Validate: --tag is required unless --show-conflicts or --dry-run
    if cli.tag.is_none() && !cli.show_conflicts && !cli.dry_run {
        utils::log_err("--tag is required (e.g. --tag android-16.0.0_r4)");
        process::exit(1);
    }

    // repo init
    if cli.init {
        let url = cli.init_url.as_deref().unwrap_or_else(|| {
            utils::log_err("--init-url is required when using --init");
            process::exit(1);
        });
        let branch = cli.init_branch.as_deref().unwrap_or("main");
        run_repo_init(url, branch);
    }

    // repo sync
    if cli.sync {
        run_repo_sync();
    }

    let workspace = Path::new(&cli.workspace);

    // Parse AOSP fetch base URL from default.xml
    let aosp_base = match parser::parse_aosp_fetch_url(&cli.base) {
        Ok(url) => url,
        Err(e) => {
            handle_err(&e);
            process::exit(1);
        }
    };

    // Parse fork manifest for merge targets
    let mut items = match parser::parse_fork_manifest(&cli.manifest, &cli.remote) {
        Ok(items) => items,
        Err(e) => {
            handle_err(&e);
            process::exit(1);
        }
    };

    // Apply --filter
    if let Some(ref filter_path) = cli.filter {
        items.retain(|item| &item.fs_path == filter_path);
        if items.is_empty() {
            utils::log_err(&format!(
                "no merge target found for path '{}' in manifest",
                filter_path
            ));
            process::exit(1);
        }
    }

    let total = items.len();

    if total == 0 {
        utils::log_err(&format!(
            "no merge targets found — make sure '{}' has <remove-project> + <project remote=\"{}\"> pairs",
            cli.manifest, cli.remote
        ));
        process::exit(1);
    }

    // --show-conflicts mode
    if cli.show_conflicts {
        println!("{}", SEPARATOR.dimmed());
        println!(
            " {} — checking for unresolved conflicts",
            "aospmerge".bold().yellow()
        );
        println!("{}\n", SEPARATOR.dimmed());

        let mut conflicted = 0usize;
        for item in &items {
            let full_path = workspace.join(&item.fs_path);
            let path_str = full_path.to_string_lossy();

            if !full_path.is_dir() {
                continue;
            }

            match git::is_conflicted(path_str.as_ref()) {
                Ok(GitResult::Conflicted { conflicted_files }) => {
                    conflicted += 1;
                    println!(
                        "{} {}: {} conflict(s)",
                        format!("[{}]", conflicted).dimmed(),
                        item.fs_path,
                        format!("{}", conflicted_files).red()
                    );
                }
                Err(e) => {
                    print!("{}: ", item.fs_path);
                    handle_err(&e);
                }
                _ => {}
            }
        }

        println!(
            "\n{} repo(s) have unresolved conflicts",
            format!("{}", conflicted).red().bold()
        );
        return;
    }

    // Normal merge mode
    let tag = cli.tag.as_deref().unwrap();
    let checkpoint = Checkpoint::load(workspace);

    println!("{}", SEPARATOR.dimmed());
    println!(
        " {}  tag: {}  repos: {}",
        "aospmerge".bold().yellow(),
        tag.cyan().bold(),
        format!("{}", total).bold()
    );
    println!("{}\n", SEPARATOR.dimmed());

    let mut merged = 0usize;
    let mut conflicts = 0usize;
    let mut failed = 0usize;
    let mut skipped = 0usize;

    for (ind, item) in items.iter().enumerate() {
        print!(
            "{} merging into {}... ",
            format!("[{}/{}]", ind + 1, total).bold().dimmed(),
            item.fs_path.bold()
        );

        // Check checkpoint
        if !cli.force && checkpoint.is_merged(&item.fs_path, tag) {
            println!("{}", "Skipped (already merged)".yellow());
            skipped += 1;
            continue;
        }

        // Dry-run
        if cli.dry_run {
            let aosp_url = format!("{}{}", aosp_base, item.aosp_path);
            println!(
                "{} would fetch from {}",
                "[DRY-RUN]".cyan(),
                aosp_url.underline()
            );
            continue;
        }

        let full_path = workspace.join(&item.fs_path);
        let path_str = full_path.to_string_lossy().to_string();

        if !full_path.exists() {
            println!();
            utils::log_warn(&format!("cannot access {}: no such directory", item.fs_path));
            failed += 1;
            checkpoint.record(&item.fs_path, tag, "FAILED");
            continue;
        }

        if !full_path.is_dir() {
            println!();
            utils::log_warn(&format!("cannot use {}: not a directory", item.fs_path));
            failed += 1;
            checkpoint.record(&item.fs_path, tag, "FAILED");
            continue;
        }

        println!();

        let aosp_url = format!("{}{}", aosp_base, item.aosp_path);
        let res = git::pull(&path_str, &aosp_url, tag);

        match res {
            Ok(GitResult::Clean) => {
                println!("{}\n", "Merged clean".green());
                merged += 1;
                checkpoint.record(&item.fs_path, tag, "MERGED");
            }
            Ok(GitResult::Conflicted { conflicted_files }) => {
                println!(
                    "{}\n",
                    format!(
                        "{} conflict(s) found — resolve manually then re-run",
                        conflicted_files
                    )
                    .red()
                );
                conflicts += 1;
                checkpoint.record(&item.fs_path, tag, "CONFLICT");
            }
            Ok(GitResult::NothingToDo) => {
                println!("{}\n", "Nothing to do".yellow());
                skipped += 1;
            }
            Err(e) => {
                handle_err(&e);
                println!();
                failed += 1;
                checkpoint.record(&item.fs_path, tag, "FAILED");
            }
        }
    }

    println!("{}", SEPARATOR.dimmed());
    println!(
        " Merged: {}   Conflicts: {}   Failed: {}   Skipped: {}",
        format!("{}", merged).green().bold(),
        format!("{}", conflicts).red().bold(),
        format!("{}", failed).red().bold(),
        format!("{}", skipped).yellow().bold(),
    );
    if !cli.dry_run {
        println!(
            " State:  {}",
            workspace
                .join(".aospmerge_state")
                .to_string_lossy()
                .dimmed()
        );
    }
    println!("{}", SEPARATOR.dimmed());
}
