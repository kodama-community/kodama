// Copyright (c) 2025 Kodama Project. All rights reserved.
// Released under the GPL-3.0 license as described in the file LICENSE.
// Authors: Kokic (@kokic)

mod assets_sync;
mod atomic_text;
mod cli;
mod compiler;
mod config;
mod entry;
mod environment;
mod footer_sort;
mod html;
mod line_index;
mod markdown;
mod ordered_map;
mod panic_report;
mod path_utils;
mod slug;
#[cfg(test)]
mod test_io;
mod typst;

use std::{io::Write, process::ExitCode};

use clap::{
    builder::{
        styling::{AnsiColor, Effects},
        Styles,
    },
    Parser,
};

use crate::cli::{
    build::BuildCommand,
    check::CheckCommand,
    init::InitCommand,
    new::{NewCommand, NewCommandCli},
    serve::ServeCommand,
    snip::SnipCommand,
    upgrade::UpgradeCommand,
};

#[rustfmt::skip]
const AFTER_HELP: &str = color_print::cstr!("\
<s><u>Resources:</></>
  <s>Tutorial:</>   https://kodama-community.github.io/docs/tutorials/
  <s>Reference:</>  https://kodama-community.github.io/docs/references/
  <s>Themes:</>     https://github.com/kodama-community/themes
  <s>Forum:</>      https://discord.gg/mbeF8J6rXX
");

const STYLES: Styles = Styles::styled()
    .literal(AnsiColor::Cyan.on_default().effects(Effects::BOLD))
    .placeholder(AnsiColor::Blue.on_default());

#[derive(Parser)]
#[command(version, about, long_about = None, after_help = AFTER_HELP, styles=STYLES)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(clap::Subcommand)]
enum Command {
    /// Create a new kodama site / config / post.
    #[command(visible_alias = "n")]
    New(NewCommandCli),

    /// Create a new kodama site in an existing directory.
    #[command(visible_alias = "i")]
    Init(InitCommand),

    /// Compile current workspace dir to HTMLs.
    ///
    /// Emits "kodama.json" and "kodama.graph.json" by default (override with output flags).
    #[command(visible_alias = "b")]
    Build(BuildCommand),

    /// Validate sections and graph without generating build artifacts.
    #[command(visible_alias = "c")]
    Check(CheckCommand),

    /// Serve a forest at http://localhost:<port>, and rebuilds it on changes.
    ///
    /// Does not emit "kodama.json" / "kodama.graph.json" by default.
    ///
    /// Uses a built-in HTTP server by default (port from `[serve].port`, or
    /// the first free port from 8080); set `[serve].command` to run an
    /// external server such as miniserve instead.
    /// Also see the configuration file (e.g., "Kodama.toml").
    #[command(visible_alias = "s")]
    Serve(ServeCommand),

    /// Generate VSCode style snippets file.
    #[command()]
    Snip(SnipCommand),

    /// Upgrade config & Typst library files.
    #[command(visible_alias = "u")]
    Upgrade(UpgradeCommand),
}

fn main() -> ExitCode {
    panic_report::install();
    match std::panic::catch_unwind(run) {
        Ok(Ok(())) => ExitCode::SUCCESS,
        Ok(Err(err)) => {
            let _ = writeln!(std::io::stderr().lock(), "Error: {err:?}");
            ExitCode::FAILURE
        }
        Err(_) => ExitCode::FAILURE, // The panic hook already reported the bug.
    }
}

fn run() -> eyre::Result<()> {
    let cli = Cli::parse();
    match &cli.command {
        Command::New(NewCommandCli { command }) => match command {
            NewCommand::Site(command) => crate::cli::new::new_site(command)?,
            NewCommand::Post(command) => crate::cli::new::new_section(command)?,
            NewCommand::Config(command) => crate::cli::new::new_config(command)?,
        },
        Command::Init(command) => crate::cli::init::init(command)?,
        Command::Serve(command) => crate::cli::serve::serve(command)?,
        Command::Build(command) => crate::cli::build::build(command)?,
        Command::Check(command) => crate::cli::check::check(command)?,
        Command::Snip(command) => crate::cli::snip::snip(command)?,
        Command::Upgrade(command) => crate::cli::upgrade::upgrade(command)?,
    };
    Ok(())
}
