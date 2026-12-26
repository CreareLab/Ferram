use clap::Parser;
use ferram::cli::{execute_command, Cli, Commands};

fn main() {
    let cli = Cli::parse();
    let cmd = cli.command.unwrap_or(Commands::Status { json: false });
    let code = execute_command(cmd, cli.lang);
    std::process::exit(code);
}
