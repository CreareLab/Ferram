use std::time::{Duration, Instant};

use clap::{Parser, Subcommand, ValueEnum};

use crate::autostart::{self, AutoStartMode, StartupMigrationNotice};
use crate::config::{
    append_history, take_config_corrupt_warning, AppConfig, CleanHistoryEntry, COOLDOWN_MIN_SECS,
    THRESHOLD_MAX, THRESHOLD_MIN,
};
use crate::i18n::{self, Language};
use crate::memory::cleaner::{
    run_clean, trim_process_by_pid, trim_processes_by_name, CleanOptions,
};
use crate::memory::processes::{group_processes, list_processes};
use crate::memory::stats::MemoryStats;
use crate::memory::winapi::{is_elevated, relaunch_as_admin};
use crate::memory::{format_bytes, format_bytes_signed};

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum CliLang {
    Vi,
    En,
    Zh,
    Ru,
}

impl From<CliLang> for Language {
    fn from(v: CliLang) -> Self {
        match v {
            CliLang::Vi => Language::Vi,
            CliLang::En => Language::En,
            CliLang::Zh => Language::Zh,
            CliLang::Ru => Language::Ru,
        }
    }
}

#[derive(Debug, Parser)]
#[command(
    name = "ferram",
    version,
    about = "Ferram — Ultra-lightweight native Rust RAM optimizer & memory cleaner for Windows (GUI + System Tray + CLI)"
)]
pub struct Cli {
    #[arg(long)]
    pub minimized: bool,

    #[arg(long, value_enum, global = true)]
    pub lang: Option<CliLang>,

    #[command(subcommand)]
    pub command: Option<Commands>,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum Preset {
    Balanced,
    Gentle,
    Deep,
}

#[derive(Debug, Subcommand)]
pub enum Commands {
    Status {
        #[arg(long)]
        json: bool,
    },

    Clean {
        #[arg(long, value_enum)]
        preset: Option<Preset>,
        #[arg(long)]
        working_sets: bool,
        #[arg(long)]
        kernel_ws: bool,
        #[arg(long)]
        standby: bool,
        #[arg(long)]
        standby_low: bool,
        #[arg(long)]
        modified: bool,
        #[arg(long)]
        cache: bool,
        #[arg(long)]
        combine: bool,
        #[arg(long)]
        registry: bool,
        #[arg(long)]
        json: bool,
    },

    Top {
        #[arg(short, long, default_value_t = 15)]
        limit: usize,
        #[arg(short, long)]
        group: bool,
        #[arg(short, long)]
        filter: Option<String>,
        #[arg(long)]
        json: bool,
    },

    Trim {
        #[arg(long)]
        pid: Option<u32>,
        #[arg(long)]
        name: Option<String>,
    },

    Watch {
        #[arg(long, default_value_t = 80)]
        threshold: u8,
        #[arg(long, default_value_t = 0)]
        interval_mins: u64,
        #[arg(long, default_value_t = 60)]
        cooldown: u64,
        #[arg(long, value_enum, default_value_t = Preset::Balanced)]
        preset: Preset,
    },

    Exclusions {
        #[command(subcommand)]
        action: ExclusionAction,
    },

    Autostart {
        #[command(subcommand)]
        action: AutostartAction,
    },

    Elevate,
}

#[derive(Debug, Subcommand)]
pub enum ExclusionAction {
    List,
    Add { name: String },
    Remove { name: String },
}

#[derive(Debug, Subcommand)]
pub enum AutostartAction {
    Status,
    Enable,
    Disable,
}

pub fn execute_command(cmd: Commands, lang_override: Option<CliLang>) -> i32 {
    let mut config = AppConfig::load();
    if let Some(l) = lang_override {
        i18n::set_active_language(l.into());
    }
    let s = i18n::current();
    if take_config_corrupt_warning() {
        eprintln!("{}: {}", s.err_prefix, s.msg_config_corrupt);
    }

    match cmd {
        Commands::Status { json } => cmd_status(json),
        Commands::Clean {
            preset,
            working_sets,
            kernel_ws,
            standby,
            standby_low,
            modified,
            cache,
            combine,
            registry,
            json,
        } => {
            let explicit_flags = working_sets
                || kernel_ws
                || standby
                || standby_low
                || modified
                || cache
                || combine
                || registry;
            let opts = if explicit_flags {
                CleanOptions {
                    working_sets,
                    system_file_cache: cache,
                    modified_page_list: modified,
                    standby_list: standby,
                    standby_list_low_priority: standby_low,
                    combine_memory_lists: combine,
                    registry_cache: registry,
                    kernel_working_set_purge: kernel_ws,
                }
            } else if let Some(p) = preset {
                match p {
                    Preset::Balanced => CleanOptions::default(),
                    Preset::Gentle => CleanOptions::gentle(),
                    Preset::Deep => CleanOptions::deep(),
                }
            } else {
                config.clean_options.clone()
            };
            cmd_clean(&opts, &config.exclusions, json)
        }
        Commands::Top {
            limit,
            group,
            filter,
            json,
        } => cmd_top(limit, group, filter.as_deref(), &config.exclusions, json),
        Commands::Trim { pid, name } => cmd_trim(pid, name.as_deref()),
        Commands::Watch {
            threshold,
            interval_mins,
            cooldown,
            preset,
        } => cmd_watch(threshold, interval_mins, cooldown, preset, &config.exclusions),
        Commands::Exclusions { action } => match action {
            ExclusionAction::List => {
                println!("{} ({}):", s.cli_excl_list_header, config.exclusions.len());
                for item in &config.exclusions {
                    println!("  - {}", item);
                }
                0
            }
            ExclusionAction::Add { name } => {
                if config.add_exclusion(&name) {
                    if let Err(e) = config.save() {
                        eprintln!("{}: {}", s.err_prefix, e);
                        return 1;
                    }
                    println!("{}: '{}'", s.cli_excl_added, name);
                } else {
                    println!("{}: '{}'", s.cli_excl_exists, name);
                }
                0
            }
            ExclusionAction::Remove { name } => {
                if config.remove_exclusion(&name) {
                    if let Err(e) = config.save() {
                        eprintln!("{}: {}", s.err_prefix, e);
                        return 1;
                    }
                    println!("{}: '{}'", s.cli_excl_removed, name);
                } else {
                    println!("{}: '{}'", s.cli_excl_not_found, name);
                }
                0
            }
        },
        Commands::Autostart { action } => match action {
            AutostartAction::Status => {
                let (mode, notice) = autostart::reconcile_on_startup();
                println!("{}: {}", s.opt_autostart, mode.label());
                if let Some(n) = notice {
                    match n {
                        StartupMigrationNotice::MigratedUnsafeTaskToRegistry => {
                            println!("  {}", s.msg_autostart_migrated_reg);
                        }
                        StartupMigrationNotice::LegacyTaskNeedsAdminUpgrade => {
                            println!("  {}", s.msg_autostart_legacy_upgrade);
                        }
                    }
                }
                0
            }
            AutostartAction::Enable => match autostart::enable() {
                Ok(mode) => {
                    println!("{}: {}", s.msg_autostart_on, mode.label());
                    if is_elevated()
                        && mode == AutoStartMode::RegistryCurrentUser
                        && !autostart::is_current_exe_in_protected_dir()
                    {
                        println!("  {}", s.msg_autostart_portable_note);
                    }
                    0
                }
                Err(e) => {
                    eprintln!("{}: {}", s.err_prefix, e);
                    1
                }
            },
            AutostartAction::Disable => match autostart::disable() {
                Ok(()) => {
                    println!("{}", s.msg_autostart_off);
                    0
                }
                Err(e) => {
                    eprintln!("{}: {}", s.err_prefix, e);
                    1
                }
            },
        },
        Commands::Elevate => {
            if is_elevated() {
                println!("{}", s.cli_elevate_already);
                return 0;
            }
            let mut extra = Vec::new();
            if let Some(l) = lang_override {
                let code = match l {
                    CliLang::Vi => "vi",
                    CliLang::En => "en",
                    CliLang::Zh => "zh",
                    CliLang::Ru => "ru",
                };
                extra.push("--lang".to_string());
                extra.push(code.to_string());
            }
            match relaunch_as_admin(&extra) {
                Ok(()) => {
                    println!("{}", s.cli_elevate_sent);
                    0
                }
                Err(e) => {
                    eprintln!("{}: {}", s.err_prefix, e);
                    1
                }
            }
        }
    }
}

fn cmd_status(json: bool) -> i32 {
    let s = i18n::current();
    let stats = match MemoryStats::collect() {
        Ok(st) => st,
        Err(e) => {
            eprintln!("{}: {}", s.err_prefix, e);
            return 1;
        }
    };

    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&stats).unwrap_or_else(|_| "{}".to_string())
        );
        return 0;
    }

    let admin_str = if is_elevated() {
        s.cli_priv_admin
    } else {
        s.cli_priv_standard
    };

    println!("============================================================");
    println!("  {}", s.cli_status_title);
    println!("============================================================");
    println!("  {:<18}: {}", s.cli_priv_label, admin_str);
    println!(
        "  {:<18}: {} / {} ({:.1}%)",
        s.cli_physical_ram,
        format_bytes(stats.physical_used),
        format_bytes(stats.physical_total),
        stats.physical_percent
    );
    println!(
        "  {:<18}: {}",
        s.cli_available_ram,
        format_bytes(stats.physical_available)
    );
    println!(
        "  {:<18}: {} / {} ({:.1}%)",
        s.cli_commit_ram,
        format_bytes(stats.commit_total),
        format_bytes(stats.commit_limit),
        stats.commit_percent
    );
    println!(
        "  {:<18}: {}",
        s.cli_system_cache,
        format_bytes(stats.system_cache_bytes)
    );
    println!(
        "  {:<18}: Paged {} | Non-Paged {}",
        s.cli_kernel_pools,
        format_bytes(stats.kernel_paged_bytes),
        format_bytes(stats.kernel_nonpaged_bytes)
    );

    if let Some(sb) = stats.standby_list_bytes {
        let low = stats.standby_low_priority_bytes.unwrap_or(0);
        println!(
            "  {:<18}: {} ({}: {})",
            s.cli_standby_list,
            format_bytes(sb),
            s.cli_low_priority,
            format_bytes(low)
        );
    } else {
        println!("  {:<18}: {}", s.cli_standby_list, s.cli_admin_needed_read);
    }

    if let Some(md) = stats.modified_list_bytes {
        println!("  {:<18}: {}", s.cli_modified_list, format_bytes(md));
    }
    if let Some(fz) = stats.free_and_zero_bytes {
        println!("  {:<18}: {}", s.cli_free_zero, format_bytes(fz));
    }

    println!(
        "  {:<18}: {} {} | {} {} | {} handles",
        s.cli_system_counts,
        stats.process_count,
        s.stat_procs,
        stats.thread_count,
        s.cli_threads,
        stats.handle_count
    );
    println!("============================================================");
    0
}

fn cmd_clean(opts: &CleanOptions, exclusions: &[String], json: bool) -> i32 {
    let s = i18n::current();
    let report = match run_clean(opts, exclusions, "CLI") {
        Ok(r) => r,
        Err(e) => {
            eprintln!("{}: {}", s.err_prefix, e);
            return 1;
        }
    };

    let _ = append_history(CleanHistoryEntry::from(&report));

    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&report).unwrap_or_else(|_| "{}".to_string())
        );
        return 0;
    }

    println!("============================================================");
    println!("  {} ({} ms)", s.cli_clean_title, report.duration_ms);
    println!("============================================================");
    println!(
        "  {:<18}: {} / {} ({:.1}%)",
        s.cli_before,
        format_bytes(report.before.physical_used),
        format_bytes(report.before.physical_total),
        report.before.physical_percent
    );
    println!(
        "  {:<18}: {} / {} ({:.1}%)",
        s.cli_after,
        format_bytes(report.after.physical_used),
        format_bytes(report.after.physical_total),
        report.after.physical_percent
    );
    println!(
        "  {:<18}: {}",
        s.cli_reclaimed_ram,
        format_bytes_signed(report.physical_freed_bytes)
    );
    if let Some(sb_freed) = report.standby_freed_bytes {
        println!(
            "  {:<18}: {}",
            s.cli_reclaimed_standby,
            format_bytes_signed(sb_freed)
        );
    }
    println!("------------------------------------------------------------");
    for step in &report.steps {
        let mark = if step.success { "[OK]  " } else { "[SKIP]" };
        println!("  {} {:<28} {}", mark, step.name, step.detail);
    }
    if !report.is_admin {
        println!("------------------------------------------------------------");
        println!("  {}", s.cli_admin_tip);
    }
    println!("============================================================");
    0
}

fn cmd_top(
    limit: usize,
    group: bool,
    filter: Option<&str>,
    exclusions: &[String],
    json: bool,
) -> i32 {
    let s = i18n::current();
    let mut procs = list_processes(exclusions);
    if let Some(q) = filter {
        let ql = q.to_lowercase();
        procs.retain(|p| p.name.to_lowercase().contains(&ql));
    }

    if group {
        let mut groups = group_processes(&procs);
        groups.truncate(limit);
        if json {
            println!(
                "{}",
                serde_json::to_string_pretty(&groups).unwrap_or_else(|_| "[]".to_string())
            );
            return 0;
        }
        println!(
            "{:<30} {:>6} {:>12} {:>12} {:>10}",
            s.cli_col_app_group, s.cli_col_count, "WORKING SET", "PRIVATE", s.cli_col_excluded
        );
        println!("{}", "-".repeat(74));
        for g in &groups {
            println!(
                "{:<30} {:>6} {:>12} {:>12} {:>10}",
                truncate_str(&g.name, 29),
                g.process_count,
                format_bytes(g.total_working_set_bytes),
                format_bytes(g.total_private_bytes),
                if g.is_excluded { s.cli_yes } else { "-" }
            );
        }
    } else {
        procs.truncate(limit);
        if json {
            println!(
                "{}",
                serde_json::to_string_pretty(&procs).unwrap_or_else(|_| "[]".to_string())
            );
            return 0;
        }
        println!(
            "{:>7}  {:<28} {:>12} {:>12} {:>10}",
            "PID", s.cli_col_process, "WORKING SET", "PRIVATE", s.cli_col_excluded
        );
        println!("{}", "-".repeat(74));
        for p in &procs {
            println!(
                "{:>7}  {:<28} {:>12} {:>12} {:>10}",
                p.pid,
                truncate_str(&p.name, 27),
                format_bytes(p.working_set_bytes),
                format_bytes(p.private_bytes),
                if p.is_excluded { s.cli_yes } else { "-" }
            );
        }
    }
    0
}

fn cmd_trim(pid: Option<u32>, name: Option<&str>) -> i32 {
    let s = i18n::current();
    if let Some(p) = pid {
        match trim_process_by_pid(p) {
            Ok(()) => {
                println!("{} {}", s.cli_trim_pid_ok, p);
                0
            }
            Err(e) => {
                eprintln!("{}: {}", s.err_prefix, e);
                1
            }
        }
    } else if let Some(n) = name {
        let (ok, fail) = trim_processes_by_name(n);
        println!("{} '{}': {} OK, {} skip", s.cli_trim_group_result, n, ok, fail);
        if ok > 0 { 0 } else { 1 }
    } else {
        eprintln!("{}", s.cli_trim_missing_arg);
        1
    }
}

fn cmd_watch(
    threshold: u8,
    interval_mins: u64,
    cooldown: u64,
    preset: Preset,
    exclusions: &[String],
) -> i32 {
    let s = i18n::current();
    let opts = match preset {
        Preset::Balanced => CleanOptions::default(),
        Preset::Gentle => CleanOptions::gentle(),
        Preset::Deep => CleanOptions::deep(),
    };
    let threshold = threshold.clamp(THRESHOLD_MIN, THRESHOLD_MAX);
    let base_cooldown_secs = cooldown.max(COOLDOWN_MIN_SECS);
    let max_backoff_secs = base_cooldown_secs.max(3600);
    let interval_dur = if interval_mins > 0 {
        Some(Duration::from_secs(interval_mins.saturating_mul(60)))
    } else {
        None
    };

    println!(
        "{} ({}: {}%, {}: {} {}, {}: {} {})",
        s.cli_watch_started,
        s.lbl_threshold,
        threshold,
        s.lbl_interval,
        interval_mins,
        s.unit_min,
        s.lbl_cooldown,
        base_cooldown_secs,
        s.unit_sec
    );

    let mut last_clean: Option<Instant> = None;
    let mut last_interval = Instant::now();
    let mut threshold_rearmed = true;
    let mut backoff_level = 0u32;
    let rearm_line = threshold as f32 - 3.0;

    loop {
        if let Ok(stats) = MemoryStats::collect() {
            if stats.physical_percent <= rearm_line {
                threshold_rearmed = true;
                backoff_level = 0;
            }

            let now = Instant::now();
            let effective_cooldown = if threshold_rearmed {
                Duration::from_secs(base_cooldown_secs)
            } else {
                let mult = 1u64 << backoff_level.min(5);
                Duration::from_secs(
                    base_cooldown_secs
                        .max(60)
                        .saturating_mul(mult)
                        .min(max_backoff_secs),
                )
            };
            let cooldown_ready = last_clean
                .map(|t| now.duration_since(t) >= effective_cooldown)
                .unwrap_or(true);
            let trigger_threshold = stats.physical_percent >= threshold as f32 && cooldown_ready;
            let trigger_interval = interval_dur
                .map(|d| now.duration_since(last_interval) >= d)
                .unwrap_or(false);

            if trigger_threshold || trigger_interval {
                let reason = if trigger_threshold {
                    format!("CLI {} (≥{}%)", s.auto_badge, threshold)
                } else {
                    format!("CLI {} ({} {})", s.auto_badge, interval_mins, s.unit_min)
                };
                if let Ok(report) = run_clean(&opts, exclusions, &reason) {
                    if trigger_threshold {
                        if report.after.physical_percent <= rearm_line {
                            threshold_rearmed = true;
                            backoff_level = 0;
                        } else {
                            threshold_rearmed = false;
                            backoff_level = (backoff_level + 1).min(5);
                        }
                    }
                    let _ = append_history(CleanHistoryEntry::from(&report));
                    println!(
                        "[{}] {} -> {:.1}% => {:.1}% ({}: {})",
                        report.timestamp,
                        reason,
                        report.before.physical_percent,
                        report.after.physical_percent,
                        s.msg_reclaimed,
                        format_bytes_signed(report.physical_freed_bytes)
                    );
                } else if trigger_threshold {
                    threshold_rearmed = false;
                    backoff_level = (backoff_level + 1).min(5);
                }
                let finished = Instant::now();
                last_clean = Some(finished);
                last_interval = finished;
            }
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}

fn truncate_str(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}
