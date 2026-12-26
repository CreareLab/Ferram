#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use clap::Parser;
use ferram::cli::{execute_command, Cli};
use ferram::gui::launch_gui_with_options;

fn attach_parent_console_if_needed() {
    #[cfg(target_os = "windows")]
    {
        use windows_sys::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
        unsafe {
            let _ = AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }
}

fn main() {
    ferram::memory::winapi::harden_dll_search_path();

    let raw_args: Vec<String> = std::env::args().collect();
    let is_pure_gui_launch =
        raw_args.len() == 1 || (raw_args.len() == 2 && raw_args[1] == "--minimized");

    if !is_pure_gui_launch {
        attach_parent_console_if_needed();
    }

    let cli = Cli::parse();

    if let Some(cmd) = cli.command {
        let code = execute_command(cmd, cli.lang);
        std::process::exit(code);
    }

    let lang_override = cli.lang.map(Into::into);
    if let Some(l) = lang_override {
        ferram::i18n::set_active_language(l);
    }

    if let Err(err) = launch_gui_with_options(cli.minimized, lang_override) {
        attach_parent_console_if_needed();
        eprintln!("{}: {}", ferram::i18n::current().err_prefix, err);
        std::process::exit(1);
    }
}
