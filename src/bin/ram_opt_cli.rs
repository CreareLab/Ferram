use clap::Parser;
use ferram::cli::{execute_command, Cli, Commands};

fn main() {
    ferram::memory::winapi::harden_dll_search_path();
    let cli = Cli::parse();
    let cmd = cli.command.unwrap_or(Commands::Status { json: false });
    let code = execute_command(cmd, cli.lang);
    std::process::exit(code);
}
