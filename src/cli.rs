use std::io::{self, IsTerminal, Write};
use std::path::PathBuf;
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

use clap::{Args, Parser, Subcommand, ValueEnum};
use owo_colors::OwoColorize;
use serde::Serialize;

use crate::export::{CsvLogger, JsonRail, snapshot_to_json};
use crate::hardware::open_backend;
use crate::model::{
    APP_VERSION, BackendError, FanMode, HealthSeverity, PowerRail, Snapshot, TelemetryBackend,
};
use crate::parsers::{format_freq_hz, format_usb_pd_label};
use crate::signals;

const EMBEDDED_MAN_PAGE: &str = include_str!("../pivolt.1");

#[derive(Debug, Clone, Copy, ValueEnum, Default, PartialEq, Eq)]
pub enum SortOrder {
    #[default]
    Watts,
    Name,
}

#[derive(Debug, Parser)]
#[command(
    name = "pivolt",
    version = APP_VERSION,
    about = "Universal power telemetry, thermal diagnostics, and PWM fan control (with native zero-vcgencmd Raspberry Pi 5 support)",
    disable_version_flag = true
)]
pub struct Cli {
    /// Print version and exit
    #[arg(short = 'v', short_alias = 'V', long = "version", action = clap::ArgAction::Version)]
    pub version: Option<bool>,

    /// Telemetry refresh interval for TUI mode (e.g. 1s, 250ms; min 100ms)
    #[arg(long, default_value = "1s", value_parser = parse_duration)]
    pub interval: Duration,

    /// Stream telemetry to a CSV file while running the TUI
    #[arg(long)]
    pub log: Option<PathBuf>,

    /// Disable startup GitHub release update check (also respects PIVOLT_NO_UPDATE_CHECK=1)
    #[arg(long)]
    pub no_update_check: bool,

    /// Force simulated Raspberry Pi 5 telemetry
    #[arg(long, global = true)]
    pub demo: bool,

    /// Simulate 3A USB-PD PSU cap and historical throttle warnings in demo mode
    #[arg(long, global = true)]
    pub demo_warn: bool,

    /// Emit structured JSON output
    #[arg(long, global = true)]
    pub json: bool,

    /// Disable ANSI color output (also respects NO_COLOR and TERM=dumb)
    #[arg(long, global = true)]
    pub no_color: bool,

    #[command(subcommand)]
    pub command: Option<Commands>,
}

#[derive(Debug, Subcommand)]
pub enum Commands {
    /// Print a one-shot summary of power, temps, clocks, fan, and health
    Status,
    /// Show total power draw, EXT5V/USB-PD limit, or battery power
    Power(PowerArgs),
    /// Show per-rail PMIC or RAPL/hwmon power breakdown
    Rails(RailsArgs),
    /// Show CPU, PMIC, NVMe, and system temperatures
    Temp,
    /// Show CPU/GPU frequencies and active CPU scaling governor
    Clock,
    /// Decode system health / Pi throttle flags (--strict for script exit codes)
    Health(HealthArgs),
    /// Inspect or control PWM cooling fan and thermal curve
    Fan(FanArgs),
    /// Inspect or set CPU scaling governor
    #[command(visible_alias = "governor")]
    Gov(GovArgs),
    /// Stream telemetry snapshots headlessly to a CSV file
    Log(LogArgs),
    /// Display the pivolt(1) manual page
    Man(ManArgs),
    /// Print PiVOLT version and exit
    Version,
}

#[derive(Debug, Args)]
pub struct PowerArgs {
    /// Include per-rail / per-domain power breakdown
    #[arg(long)]
    pub rails: bool,

    /// Sort order for rails
    #[arg(long, value_enum, default_value_t = SortOrder::Watts)]
    pub sort: SortOrder,
}

#[derive(Debug, Args)]
pub struct RailsArgs {
    /// Sort order for rails
    #[arg(long, value_enum, default_value_t = SortOrder::Watts)]
    pub sort: SortOrder,
}

#[derive(Debug, Args)]
pub struct HealthArgs {
    /// Exit 0 if healthy, 1 on past/PSU/moderate warnings, 2 on active critical issues
    #[arg(long)]
    pub strict: bool,
}

#[derive(Debug, Args)]
pub struct FanArgs {
    #[command(subcommand)]
    pub action: Option<FanAction>,
}

#[derive(Debug, Subcommand)]
pub enum FanAction {
    /// Show current fan mode, PWM duty, and RPM
    #[command(visible_alias = "get")]
    Status,
    /// Display the active thermal fan curve
    Curve,
    /// Set fan mode to 'auto' or a manual PWM duty cycle (0..100)
    Set {
        /// 'auto' or integer percentage 0..100 (optional trailing '%')
        #[arg(allow_hyphen_values = true)]
        target: String,
    },
}

#[derive(Debug, Args)]
pub struct GovArgs {
    #[command(subcommand)]
    pub action: Option<GovAction>,
}

#[derive(Debug, Subcommand)]
pub enum GovAction {
    /// Show current and available CPU governors
    #[command(visible_aliases = ["status", "list"])]
    Get,
    /// Set the active CPU scaling governor
    Set {
        /// Governor name (e.g. ondemand, schedutil, powersave, performance)
        name: String,
    },
}

#[derive(Debug, Args)]
pub struct LogArgs {
    /// Output CSV file path
    #[arg(long, default_value = "pivolt-telemetry.csv")]
    pub out: PathBuf,

    /// Sampling interval (e.g. 1s, 500ms; min 100ms)
    #[arg(long, default_value = "1s", value_parser = parse_duration)]
    pub interval: Duration,

    /// Number of samples to record (0 = unlimited until interrupted)
    #[arg(long, default_value_t = 0)]
    pub count: u64,
}

#[derive(Debug, Args)]
pub struct ManArgs {
    /// Print raw roff manual page source to stdout
    #[arg(long)]
    pub raw: bool,
}

pub fn parse_duration(raw: &str) -> Result<Duration, String> {
    let s = raw.trim();
    if let Some(ms) = s.strip_suffix("ms") {
        let v = ms
            .parse::<u64>()
            .map_err(|_| format!("invalid millisecond duration '{raw}'"))?;
        Ok(Duration::from_millis(v))
    } else if let Some(secs) = s.strip_suffix('s') {
        let v = secs
            .parse::<f64>()
            .map_err(|_| format!("invalid second duration '{raw}'"))?;
        if !v.is_finite() || v < 0.0 {
            return Err(format!("invalid duration '{raw}'"));
        }
        Ok(Duration::from_secs_f64(v))
    } else if let Some(mins) = s.strip_suffix('m') {
        let v = mins
            .parse::<f64>()
            .map_err(|_| format!("invalid minute duration '{raw}'"))?;
        if !v.is_finite() || v < 0.0 {
            return Err(format!("invalid duration '{raw}'"));
        }
        Ok(Duration::from_secs_f64(v * 60.0))
    } else {
        Err(format!(
            "invalid duration '{raw}' (expected suffix ms, s, or m — e.g. 500ms, 1s)"
        ))
    }
}

/// Color-aware CLI helper that ALWAYS pads plain text BEFORE applying ANSI codes,
/// eliminating column misalignment on color TTYs and avoiding OSC 11 terminal probes.
#[derive(Debug, Clone, Copy)]
pub struct CliStyle {
    pub color: bool,
}

impl CliStyle {
    pub fn detect(no_color: bool, json: bool, stdout_is_tty: bool) -> Self {
        let env_no_color = std::env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty());
        let dumb_term = std::env::var("TERM").is_ok_and(|t| t == "dumb");
        Self {
            color: !no_color && !json && !env_no_color && !dumb_term && stdout_is_tty,
        }
    }

    pub fn title(&self, s: &str) -> String {
        if self.color {
            format!("{}", s.truecolor(122, 162, 247).bold())
        } else {
            s.to_string()
        }
    }

    pub fn label(&self, s: &str) -> String {
        if self.color {
            format!("{}", s.truecolor(86, 95, 137))
        } else {
            s.to_string()
        }
    }

    pub fn label_padded_left(&self, s: &str, width: usize) -> String {
        let padded = format!("{s:<width$}");
        self.label(&padded)
    }

    pub fn label_padded_right(&self, s: &str, width: usize) -> String {
        let padded = format!("{s:>width$}");
        self.label(&padded)
    }

    pub fn value(&self, s: &str) -> String {
        if self.color {
            format!("{}", s.truecolor(192, 202, 245).bold())
        } else {
            s.to_string()
        }
    }

    pub fn muted(&self, s: &str) -> String {
        if self.color {
            format!("{}", s.truecolor(86, 95, 137))
        } else {
            s.to_string()
        }
    }

    pub fn green(&self, s: &str) -> String {
        if self.color {
            format!("{}", s.truecolor(158, 206, 106).bold())
        } else {
            s.to_string()
        }
    }

    pub fn yellow(&self, s: &str) -> String {
        if self.color {
            format!("{}", s.truecolor(224, 175, 104).bold())
        } else {
            s.to_string()
        }
    }

    pub fn red(&self, s: &str) -> String {
        if self.color {
            format!("{}", s.truecolor(247, 118, 142).bold())
        } else {
            s.to_string()
        }
    }

    pub fn cyan(&self, s: &str) -> String {
        if self.color {
            format!("{}", s.truecolor(125, 207, 255))
        } else {
            s.to_string()
        }
    }

    pub fn cmd(&self, s: &str) -> String {
        if self.color {
            format!("{}", s.truecolor(187, 154, 247).bold())
        } else {
            s.to_string()
        }
    }
}

fn format_backend_error(err: &BackendError) -> String {
    if err.is_permission_denied() {
        let msg = err.to_string();
        if msg.contains("/dev/vcio") {
            format!(
                "{msg}\nHint: run with sudo, or grant 'video' group access to /dev/vcio (see README.md)."
            )
        } else {
            format!("{msg}\nHint: try running with sudo.")
        }
    } else {
        err.to_string()
    }
}

fn restore_command_hint(demo: bool, subcmd: &[&str]) -> String {
    let mut parts = Vec::new();
    if !demo {
        parts.push("sudo");
    }
    parts.push("pivolt");
    if demo {
        parts.push("--demo");
    }
    parts.extend_from_slice(subcmd);
    parts.join(" ")
}

fn write_json<W: Write, T: Serialize>(out: &mut W, payload: &T) -> i32 {
    match serde_json::to_string_pretty(payload) {
        Ok(s) => {
            let _ = writeln!(out, "{s}");
            0
        }
        Err(_) => 1,
    }
}

fn sort_rails(rails: &[PowerRail], order: SortOrder) -> Vec<PowerRail> {
    let mut out = rails.to_vec();
    match order {
        SortOrder::Name => out.sort_by(|a, b| a.name.cmp(&b.name)),
        SortOrder::Watts => out.sort_by(|a, b| {
            b.watts
                .total_cmp(&a.watts)
                .then_with(|| a.name.cmp(&b.name))
        }),
    }
    out
}

pub fn print_rails_table<W: Write>(
    out: &mut W,
    st: CliStyle,
    rails: &[PowerRail],
    total_w: f64,
    order: SortOrder,
) {
    let sorted = sort_rails(rails, order);
    let has_va = sorted.iter().any(|r| r.volts.is_some() || r.amps.is_some());

    if has_va {
        let _ = writeln!(
            out,
            "  {} {} {} {} {}",
            st.label_padded_left("RAIL", 18),
            st.label_padded_right("VOLTS", 8),
            st.label_padded_right("AMPS", 8),
            st.label_padded_right("WATTS", 9),
            st.label_padded_right("SHARE", 7),
        );
        for r in &sorted {
            let pct = if total_w > 0.0 {
                (r.watts / total_w) * 100.0
            } else {
                0.0
            };
            let v_str = r
                .volts
                .map(|v| format!("{v:.3}V"))
                .unwrap_or_else(|| "—".to_string());
            let a_str = r
                .amps
                .map(|a| format!("{a:.3}A"))
                .unwrap_or_else(|| "—".to_string());
            let display_name = if !r.label.is_empty() {
                &r.label
            } else {
                &r.name
            };
            let _ = writeln!(
                out,
                "  {:<18} {:>8} {:>8} {:>8.3}W {:>6.1}%",
                display_name, v_str, a_str, r.watts, pct
            );
        }
    } else {
        let _ = writeln!(
            out,
            "  {} {} {}",
            st.label_padded_left("DOMAIN", 20),
            st.label_padded_right("WATTS", 9),
            st.label_padded_right("SHARE", 7),
        );
        for r in &sorted {
            let pct = if total_w > 0.0 {
                (r.watts / total_w) * 100.0
            } else {
                0.0
            };
            let display_name = if !r.label.is_empty() {
                &r.label
            } else {
                &r.name
            };
            let _ = writeln!(
                out,
                "  {:<20} {:>8.3}W {:>6.1}%",
                display_name, r.watts, pct
            );
        }
    }
}

/// Runs a CLI subcommand (or root `--json` shortcut).
/// Returns `Some(exit_code)` when handled, or `None` when the TUI should launch.
pub fn run_cli_with_io<W: Write, E: Write>(
    cli: &Cli,
    stdout: &mut W,
    stderr: &mut E,
    stdout_is_tty: bool,
) -> Option<i32> {
    let st = CliStyle::detect(cli.no_color, cli.json, stdout_is_tty);

    // Root `--json` legacy shortcut (no subcommand)
    if cli.command.is_none() {
        if cli.json {
            let mut backend = match open_backend(cli.demo, cli.demo_warn) {
                Ok(b) => b,
                Err(e) => {
                    let _ = writeln!(
                        stderr,
                        "Error initializing telemetry: {}",
                        format_backend_error(&e)
                    );
                    return Some(1);
                }
            };
            return Some(emit_snapshot_json(backend.as_mut(), stdout, stderr));
        }
        return None;
    }

    let cmd = cli.command.as_ref()?;
    let code = match cmd {
        Commands::Version => {
            let _ = writeln!(stdout, "PiVOLT {APP_VERSION}");
            0
        }
        Commands::Man(args) => run_man(args, stdout, stdout_is_tty),
        Commands::Status => with_backend(cli, stderr, |b, err| {
            run_status(b, cli.json, st, stdout, err)
        }),
        Commands::Power(args) => with_backend(cli, stderr, |b, err| {
            run_power(b, args, cli.json, st, stdout, err)
        }),
        Commands::Rails(args) => with_backend(cli, stderr, |b, err| {
            run_rails(b, args, cli.json, st, stdout, err)
        }),
        Commands::Temp => {
            with_backend(cli, stderr, |b, err| run_temp(b, cli.json, st, stdout, err))
        }
        Commands::Clock => with_backend(cli, stderr, |b, err| {
            run_clock(b, cli.json, st, stdout, err)
        }),
        Commands::Health(args) => with_backend(cli, stderr, |b, err| {
            run_health(b, args, cli.json, st, stdout, err)
        }),
        Commands::Fan(args) => with_backend(cli, stderr, |b, err| {
            run_fan(b, args, cli.demo, cli.json, st, stdout, err)
        }),
        Commands::Gov(args) => with_backend(cli, stderr, |b, err| {
            run_gov(b, args, cli.demo, cli.json, st, stdout, err)
        }),
        Commands::Log(args) => with_backend(cli, stderr, |b, err| run_log(b, args, stdout, err)),
    };
    Some(code)
}

fn with_backend<E: Write, F>(cli: &Cli, stderr: &mut E, f: F) -> i32
where
    F: FnOnce(&mut dyn TelemetryBackend, &mut E) -> i32,
{
    match open_backend(cli.demo, cli.demo_warn) {
        Ok(mut backend) => f(backend.as_mut(), stderr),
        Err(e) => {
            let _ = writeln!(
                stderr,
                "Error initializing telemetry: {}",
                format_backend_error(&e)
            );
            1
        }
    }
}

fn read_snap<E: Write>(backend: &mut dyn TelemetryBackend, stderr: &mut E) -> Option<Snapshot> {
    match backend.read() {
        Ok(snap) => Some(snap),
        Err(e) => {
            let _ = writeln!(
                stderr,
                "Error reading telemetry: {}",
                format_backend_error(&e)
            );
            None
        }
    }
}

fn emit_snapshot_json<W: Write, E: Write>(
    backend: &mut dyn TelemetryBackend,
    stdout: &mut W,
    stderr: &mut E,
) -> i32 {
    let Some(snap) = read_snap(backend, stderr) else {
        return 1;
    };
    match snapshot_to_json(&snap) {
        Ok(s) => {
            let _ = writeln!(stdout, "{s}");
            0
        }
        Err(e) => {
            let _ = writeln!(stderr, "Error encoding JSON: {e}");
            1
        }
    }
}

fn run_status<W: Write, E: Write>(
    backend: &mut dyn TelemetryBackend,
    json: bool,
    st: CliStyle,
    stdout: &mut W,
    stderr: &mut E,
) -> i32 {
    if json {
        return emit_snapshot_json(backend, stdout, stderr);
    }
    let Some(snap) = read_snap(backend, stderr) else {
        return 1;
    };
    let caps = &snap.capabilities;

    let mode_tag = if snap.is_demo {
        format!(" {}", st.yellow("[DEMO]"))
    } else {
        String::new()
    };
    let _ = writeln!(
        stdout,
        "{}{}",
        st.title(&format!("{} • PiVOLT {}", snap.board_model, APP_VERSION)),
        mode_tag
    );

    if caps.total_power || snap.effective_total_watts().is_some() {
        let watts_str = snap
            .effective_total_watts()
            .map(|w| st.value(&format!("{w:.2} W")))
            .unwrap_or_else(|| st.muted("N/A"));

        let mut details = Vec::new();
        if let Some(ext5v) = snap.ext5v_volts {
            details.push(format!("EXT5V {ext5v:.3} V"));
        }
        if let Some(ma) = snap.max_current_ma {
            let pd = format_usb_pd_label(ma);
            if !pd.is_empty() {
                details.push(pd);
            }
        }
        if let Some(bat) = &snap.battery
            && let Some(pct) = bat.percent
        {
            let state = if bat.charging {
                "charging"
            } else if bat.plugged_in {
                "AC"
            } else {
                "battery"
            };
            details.push(format!("Battery {pct}% ({state})"));
        }
        if details.is_empty() {
            let _ = writeln!(
                stdout,
                "  {} {}",
                st.label_padded_left("Power:", 10),
                watts_str
            );
        } else {
            let _ = writeln!(
                stdout,
                "  {} {}  ({})",
                st.label_padded_left("Power:", 10),
                watts_str,
                details.join(", ")
            );
        }
    }

    if caps.has_any_temp() {
        let mut parts = Vec::new();
        if let Some(t) = snap.cpu_temp_c {
            parts.push(format!("CPU {t:.1}°C"));
        }
        if let Some(t) = snap.pmic_temp_c {
            parts.push(format!("PMIC {t:.1}°C"));
        }
        if let Some(t) = snap.nvme_temp_c {
            let mut s = format!("NVMe {t:.1}°C");
            if let Some(gen_s) = &snap.pcie_gen {
                s.push_str(&format!(" ({gen_s})"));
            }
            parts.push(s);
        }
        for sensor in snap.extra_temps.iter().take(3) {
            parts.push(format!("{} {:.1}°C", sensor.label, sensor.temp_c));
        }
        if !parts.is_empty() {
            let _ = writeln!(
                stdout,
                "  {} {}",
                st.label_padded_left("Temps:", 10),
                parts.join("  |  ")
            );
        }
    }

    if caps.has_any_clock() {
        let mut parts = Vec::new();
        if let Some(hz) = snap.cpu_freq_hz {
            parts.push(format!("CPU {}", format_freq_hz(hz)));
        }
        if let Some(hz) = snap.gpu_freq_hz {
            parts.push(format!("GPU {}", format_freq_hz(hz)));
        }
        if let Some(gov) = &snap.cpu_governor {
            parts.push(format!("Gov {}", st.cyan(gov)));
        }
        if !parts.is_empty() {
            let _ = writeln!(
                stdout,
                "  {} {}",
                st.label_padded_left("Clocks:", 10),
                parts.join("  |  ")
            );
        }
    }

    if caps.has_any_fan() {
        let mut detail = Vec::new();
        if let Some(pwm) = snap.fan_pwm_pct {
            detail.push(format!("{pwm}%"));
        }
        if let Some(rpm) = snap.fan_rpm {
            detail.push(format!("{rpm} RPM"));
        }
        let fan_str = if detail.is_empty() {
            snap.fan_mode.as_str().to_string()
        } else {
            format!("{} ({})", snap.fan_mode.as_str(), detail.join(", "))
        };
        let _ = writeln!(stdout, "  {} {}", st.label_padded_left("Fan:", 10), fan_str);
    }

    if let Some(health) = snap.health_status() {
        let mut text = health.summary.clone();
        if health.raw_flags != 0 {
            text.push_str(&format!(" (0x{:x})", health.raw_flags));
        }
        let styled = match health.severity {
            HealthSeverity::Healthy => st.green(&text),
            HealthSeverity::Warning => st.yellow(&text),
            HealthSeverity::Critical => st.red(&text),
        };
        let _ = writeln!(
            stdout,
            "  {} {}",
            st.label_padded_left("Health:", 10),
            styled
        );
    } else if let Some(tp) = &snap.thermal_pressure {
        let styled = if tp.starts_with("Nominal") {
            st.green(tp)
        } else if tp.starts_with("Fair") {
            st.yellow(tp)
        } else {
            st.red(tp)
        };
        let _ = writeln!(
            stdout,
            "  {} {}",
            st.label_padded_left("Thermal:", 10),
            styled
        );
    }

    0
}

fn run_power<W: Write, E: Write>(
    backend: &mut dyn TelemetryBackend,
    args: &PowerArgs,
    json: bool,
    st: CliStyle,
    stdout: &mut W,
    stderr: &mut E,
) -> i32 {
    let Some(snap) = read_snap(backend, stderr) else {
        return 1;
    };
    let total_w = snap.effective_total_watts();
    let pd_label = snap.max_current_ma.map(format_usb_pd_label);

    if json {
        #[derive(Serialize)]
        struct PowerOut<'a> {
            #[serde(skip_serializing_if = "Option::is_none")]
            total_watts: Option<f64>,
            #[serde(skip_serializing_if = "Option::is_none")]
            ext5v_volts: Option<f64>,
            #[serde(skip_serializing_if = "Option::is_none")]
            max_current_ma: Option<u32>,
            #[serde(skip_serializing_if = "Option::is_none")]
            usb_pd: Option<String>,
            #[serde(skip_serializing_if = "Option::is_none")]
            battery: Option<&'a crate::model::BatteryInfo>,
            #[serde(skip_serializing_if = "Vec::is_empty")]
            rails: Vec<JsonRail>,
        }
        let rails = if args.rails {
            sort_rails(&snap.rails, args.sort)
                .iter()
                .map(JsonRail::from)
                .collect()
        } else {
            Vec::new()
        };
        return write_json(
            stdout,
            &PowerOut {
                total_watts: total_w.map(|w| (w * 10_000.0).round() / 10_000.0),
                ext5v_volts: snap.ext5v_volts,
                max_current_ma: snap.max_current_ma,
                usb_pd: pd_label.filter(|s| !s.is_empty()),
                battery: snap.battery.as_ref(),
                rails,
            },
        );
    }

    let total_str = total_w
        .map(|w| st.value(&format!("{w:.2} W")))
        .unwrap_or_else(|| st.muted("N/A"));
    let _ = writeln!(
        stdout,
        "{} {}",
        st.label_padded_left("Total Power:", 13),
        total_str
    );
    if let Some(ext5v) = snap.ext5v_volts {
        let _ = writeln!(
            stdout,
            "{} {:.3} V",
            st.label_padded_left("EXT5V Input:", 13),
            ext5v
        );
    }
    if let Some(ma) = snap.max_current_ma {
        let pd = pd_label.unwrap_or_else(|| "unknown".to_string());
        let _ = writeln!(
            stdout,
            "{} {} ({} mA)",
            st.label_padded_left("USB-PD Cap:", 13),
            pd,
            ma
        );
    }
    if let Some(bat) = &snap.battery {
        let pct = bat
            .percent
            .map(|p| format!("{p}%"))
            .unwrap_or_else(|| "N/A".to_string());
        let state = if bat.charging {
            "Charging"
        } else if bat.plugged_in {
            "AC Power"
        } else {
            "Discharging"
        };
        let _ = writeln!(
            stdout,
            "{} {} ({})",
            st.label_padded_left("Battery:", 13),
            pct,
            state
        );
    }
    if args.rails && !snap.rails.is_empty() {
        let _ = writeln!(stdout);
        print_rails_table(stdout, st, &snap.rails, total_w.unwrap_or(0.0), args.sort);
    }
    0
}

fn run_rails<W: Write, E: Write>(
    backend: &mut dyn TelemetryBackend,
    args: &RailsArgs,
    json: bool,
    st: CliStyle,
    stdout: &mut W,
    stderr: &mut E,
) -> i32 {
    let Some(snap) = read_snap(backend, stderr) else {
        return 1;
    };
    let total_w = snap.effective_total_watts().unwrap_or(0.0);
    let sorted = sort_rails(&snap.rails, args.sort);

    if json {
        #[derive(Serialize)]
        struct RailsOut {
            total_watts: f64,
            rails: Vec<JsonRail>,
        }
        return write_json(
            stdout,
            &RailsOut {
                total_watts: (total_w * 10_000.0).round() / 10_000.0,
                rails: sorted.iter().map(JsonRail::from).collect(),
            },
        );
    }

    if sorted.is_empty() {
        let _ = writeln!(
            stdout,
            "{}",
            st.muted("No per-rail or power-domain sensors detected on this host.")
        );
        return 0;
    }

    let _ = writeln!(
        stdout,
        "{} {}",
        st.label_padded_left("Total Power:", 13),
        st.value(&format!("{total_w:.2} W"))
    );
    print_rails_table(stdout, st, &sorted, total_w, args.sort);
    0
}

fn run_temp<W: Write, E: Write>(
    backend: &mut dyn TelemetryBackend,
    json: bool,
    st: CliStyle,
    stdout: &mut W,
    stderr: &mut E,
) -> i32 {
    let Some(snap) = read_snap(backend, stderr) else {
        return 1;
    };
    if json {
        #[derive(Serialize)]
        struct TempOut<'a> {
            #[serde(skip_serializing_if = "Option::is_none")]
            cpu_temp_c: Option<f64>,
            #[serde(skip_serializing_if = "Option::is_none")]
            pmic_temp_c: Option<f64>,
            #[serde(skip_serializing_if = "Option::is_none")]
            nvme_temp_c: Option<f64>,
            #[serde(skip_serializing_if = "Option::is_none")]
            pcie_gen: Option<&'a str>,
            #[serde(skip_serializing_if = "Vec::is_empty")]
            extra_temps: &'a Vec<crate::model::ThermalSensor>,
        }
        return write_json(
            stdout,
            &TempOut {
                cpu_temp_c: snap.cpu_temp_c.map(|v| (v * 100.0).round() / 100.0),
                pmic_temp_c: snap.pmic_temp_c.map(|v| (v * 100.0).round() / 100.0),
                nvme_temp_c: snap.nvme_temp_c.map(|v| (v * 100.0).round() / 100.0),
                pcie_gen: snap.pcie_gen.as_deref(),
                extra_temps: &snap.extra_temps,
            },
        );
    }

    let mut printed = 0usize;
    if let Some(t) = snap.cpu_temp_c {
        let _ = writeln!(
            stdout,
            "{} {}",
            st.label_padded_left("CPU:", 10),
            st.value(&format!("{t:.1}°C"))
        );
        printed += 1;
    }
    if let Some(t) = snap.pmic_temp_c {
        let _ = writeln!(
            stdout,
            "{} {}",
            st.label_padded_left("PMIC:", 10),
            st.value(&format!("{t:.1}°C"))
        );
        printed += 1;
    }
    if let Some(t) = snap.nvme_temp_c {
        let mut s = st.value(&format!("{t:.1}°C"));
        if let Some(gen_s) = &snap.pcie_gen {
            s.push(' ');
            s.push_str(&st.muted(&format!("({gen_s})")));
        }
        let _ = writeln!(stdout, "{} {}", st.label_padded_left("NVMe:", 10), s);
        printed += 1;
    }
    for sensor in &snap.extra_temps {
        let _ = writeln!(
            stdout,
            "{} {}",
            st.label_padded_left(&format!("{}:", sensor.label), 10),
            st.value(&format!("{:.1}°C", sensor.temp_c))
        );
        printed += 1;
    }
    if printed == 0 {
        let _ = writeln!(
            stdout,
            "{}",
            st.muted("No thermal sensors exposed without elevated privileges on this host.")
        );
    }
    0
}

fn run_clock<W: Write, E: Write>(
    backend: &mut dyn TelemetryBackend,
    json: bool,
    st: CliStyle,
    stdout: &mut W,
    stderr: &mut E,
) -> i32 {
    let Some(snap) = read_snap(backend, stderr) else {
        return 1;
    };
    if json {
        #[derive(Serialize)]
        struct ClockOut<'a> {
            #[serde(skip_serializing_if = "Option::is_none")]
            cpu_freq_hz: Option<u64>,
            #[serde(skip_serializing_if = "Option::is_none")]
            gpu_freq_hz: Option<u64>,
            #[serde(skip_serializing_if = "Option::is_none")]
            cpu_governor: Option<&'a str>,
        }
        return write_json(
            stdout,
            &ClockOut {
                cpu_freq_hz: snap.cpu_freq_hz,
                gpu_freq_hz: snap.gpu_freq_hz,
                cpu_governor: snap.cpu_governor.as_deref(),
            },
        );
    }

    let mut printed = 0usize;
    if let Some(hz) = snap.cpu_freq_hz {
        let _ = writeln!(
            stdout,
            "{} {}",
            st.label_padded_left("CPU Freq:", 11),
            st.value(&format_freq_hz(hz))
        );
        printed += 1;
    }
    if let Some(hz) = snap.gpu_freq_hz {
        let _ = writeln!(
            stdout,
            "{} {}",
            st.label_padded_left("GPU Freq:", 11),
            st.value(&format_freq_hz(hz))
        );
        printed += 1;
    }
    if let Some(gov) = &snap.cpu_governor {
        let _ = writeln!(
            stdout,
            "{} {}",
            st.label_padded_left("Governor:", 11),
            st.cyan(gov)
        );
        printed += 1;
    }
    if printed == 0 {
        let _ = writeln!(
            stdout,
            "{}",
            st.muted("CPU/GPU clock frequency sensors are not exposed on this host.")
        );
    }
    0
}

fn run_health<W: Write, E: Write>(
    backend: &mut dyn TelemetryBackend,
    args: &HealthArgs,
    json: bool,
    st: CliStyle,
    stdout: &mut W,
    stderr: &mut E,
) -> i32 {
    let Some(snap) = read_snap(backend, stderr) else {
        return 1;
    };

    let (healthy, severity, summary) = if let Some(h) = snap.health_status() {
        let psu_cap = snap.has_psu_cap_warning();
        let sev = match (h.severity, psu_cap) {
            (HealthSeverity::Critical, _) => HealthSeverity::Critical,
            (HealthSeverity::Warning, _) | (HealthSeverity::Healthy, true) => {
                HealthSeverity::Warning
            }
            (HealthSeverity::Healthy, false) => HealthSeverity::Healthy,
        };
        let sum = if h.is_healthy() && psu_cap {
            "⚠ PSU CAP (<5A)".to_string()
        } else {
            h.summary
        };
        (sev == HealthSeverity::Healthy, sev, sum)
    } else if let Some(tp) = &snap.thermal_pressure {
        let sev = if tp.starts_with("Nominal") {
            HealthSeverity::Healthy
        } else if tp.starts_with("Fair") {
            HealthSeverity::Warning
        } else {
            HealthSeverity::Critical
        };
        (sev == HealthSeverity::Healthy, sev, tp.clone())
    } else {
        (
            true,
            HealthSeverity::Healthy,
            "No firmware throttle flags on this platform".to_string(),
        )
    };

    let exit_code = if args.strict {
        match severity {
            HealthSeverity::Healthy => 0,
            HealthSeverity::Warning => 1,
            HealthSeverity::Critical => 2,
        }
    } else {
        0
    };

    if json {
        #[derive(Serialize)]
        struct HealthOut<'a> {
            healthy: bool,
            severity: HealthSeverity,
            summary: String,
            #[serde(skip_serializing_if = "Option::is_none")]
            throttled_raw: Option<u64>,
            #[serde(skip_serializing_if = "Option::is_none")]
            throttled_hex: Option<String>,
            #[serde(skip_serializing_if = "Option::is_none")]
            ext5v_volts: Option<f64>,
            #[serde(skip_serializing_if = "Option::is_none")]
            max_current_ma: Option<u32>,
            #[serde(skip_serializing_if = "Option::is_none")]
            thermal_pressure: Option<&'a str>,
        }
        let _ = write_json(
            stdout,
            &HealthOut {
                healthy,
                severity,
                summary,
                throttled_raw: snap.throttled_raw,
                throttled_hex: snap.throttled_raw.map(|v| format!("0x{v:x}")),
                ext5v_volts: snap.ext5v_volts,
                max_current_ma: snap.max_current_ma,
                thermal_pressure: snap.thermal_pressure.as_deref(),
            },
        );
        return exit_code;
    }

    let styled = match severity {
        HealthSeverity::Healthy => st.green(&summary),
        HealthSeverity::Warning => st.yellow(&summary),
        HealthSeverity::Critical => st.red(&summary),
    };
    if let Some(raw) = snap.throttled_raw.filter(|&v| v != 0) {
        let _ = writeln!(stdout, "{} {}", styled, st.muted(&format!("(0x{raw:x})")));
    } else {
        let _ = writeln!(stdout, "{styled}");
    }
    if let Some(ma) = snap.max_current_ma {
        let pd = format_usb_pd_label(ma);
        if !pd.is_empty() {
            let ext5 = snap
                .ext5v_volts
                .map(|v| format!(" (EXT5V {v:.3} V)"))
                .unwrap_or_default();
            let _ = writeln!(stdout, "{} {}{}", st.label_padded_left("PSU:", 6), pd, ext5);
        }
    }
    exit_code
}

fn run_fan<W: Write, E: Write>(
    backend: &mut dyn TelemetryBackend,
    args: &FanArgs,
    demo: bool,
    json: bool,
    st: CliStyle,
    stdout: &mut W,
    stderr: &mut E,
) -> i32 {
    let action = args.action.as_ref().unwrap_or(&FanAction::Status);
    match action {
        FanAction::Status => {
            let Some(snap) = read_snap(backend, stderr) else {
                return 1;
            };
            if json {
                #[derive(Serialize)]
                struct FanOut {
                    available: bool,
                    fan_mode: &'static str,
                    #[serde(skip_serializing_if = "Option::is_none")]
                    fan_pwm_pct: Option<u8>,
                    #[serde(skip_serializing_if = "Option::is_none")]
                    fan_rpm: Option<u32>,
                }
                return write_json(
                    stdout,
                    &FanOut {
                        available: snap.capabilities.has_any_fan(),
                        fan_mode: snap.fan_mode.as_str(),
                        fan_pwm_pct: snap.fan_pwm_pct,
                        fan_rpm: snap.fan_rpm,
                    },
                );
            }
            if !snap.capabilities.has_any_fan() {
                let _ = writeln!(stdout, "{}", st.muted("No PWM fan detected on this host."));
                return 0;
            }
            let _ = writeln!(
                stdout,
                "{} {}",
                st.label_padded_left("Mode:", 8),
                st.value(snap.fan_mode.as_str())
            );
            if let Some(pwm) = snap.fan_pwm_pct {
                let _ = writeln!(
                    stdout,
                    "{} {}",
                    st.label_padded_left("PWM:", 8),
                    st.value(&format!("{pwm}%"))
                );
            }
            if let Some(rpm) = snap.fan_rpm {
                let _ = writeln!(
                    stdout,
                    "{} {}",
                    st.label_padded_left("RPM:", 8),
                    st.value(&rpm.to_string())
                );
            }
            0
        }
        FanAction::Curve => {
            let steps = backend.curve_steps().to_vec();
            if json {
                #[derive(Serialize)]
                struct CurveOut<'a> {
                    curve_steps: &'a [crate::model::CurveStep],
                }
                return write_json(
                    stdout,
                    &CurveOut {
                        curve_steps: &steps,
                    },
                );
            }
            if steps.is_empty() {
                let _ = writeln!(
                    stdout,
                    "{}",
                    st.muted("No thermal fan curve detected on this host.")
                );
                return 0;
            }
            let _ = writeln!(stdout, "{}", st.title("Thermal Fan Curve:"));
            for step in &steps {
                let _ = writeln!(stdout, "  {:<8} -> {:>3}%", step.label, step.duty_pct);
            }
            0
        }
        FanAction::Set { target } => {
            let cleaned = target.trim().trim_end_matches('%').to_lowercase();
            let (mode, pct) = if cleaned == "auto" {
                (FanMode::Auto, 0u8)
            } else {
                match cleaned.parse::<i32>() {
                    Ok(v) if (0..=100).contains(&v) => (FanMode::Manual, v as u8),
                    _ => {
                        let _ = writeln!(
                            stderr,
                            "Invalid fan target '{target}': expected 'auto' or an integer 0..100"
                        );
                        return 1;
                    }
                }
            };

            if let Err(e) = backend.set_fan(mode, pct) {
                let _ = writeln!(stderr, "Error setting fan: {}", format_backend_error(&e));
                return 1;
            }

            let restore_cmd = (mode == FanMode::Manual)
                .then(|| restore_command_hint(demo, &["fan", "set", "auto"]));

            if json {
                #[derive(Serialize)]
                struct FanSetOut {
                    fan_mode: &'static str,
                    fan_pwm_pct: u8,
                    #[serde(skip_serializing_if = "Option::is_none")]
                    restore_command: Option<String>,
                }
                return write_json(
                    stdout,
                    &FanSetOut {
                        fan_mode: mode.as_str(),
                        fan_pwm_pct: pct,
                        restore_command: restore_cmd,
                    },
                );
            }

            if mode == FanMode::Auto {
                let _ = writeln!(stdout, "{} Fan set to {}", st.green("✔"), st.value("AUTO"));
            } else {
                let _ = writeln!(
                    stdout,
                    "{} Fan set to {} ({pct}%)",
                    st.green("✔"),
                    st.value("MANUAL")
                );
                if let Some(cmd) = restore_cmd {
                    let _ = writeln!(
                        stdout,
                        "  {} {}",
                        st.label("Restore default:"),
                        st.cmd(&cmd)
                    );
                }
            }
            0
        }
    }
}

fn run_gov<W: Write, E: Write>(
    backend: &mut dyn TelemetryBackend,
    args: &GovArgs,
    demo: bool,
    json: bool,
    st: CliStyle,
    stdout: &mut W,
    stderr: &mut E,
) -> i32 {
    let action = args.action.as_ref().unwrap_or(&GovAction::Get);
    let avail = backend.available_governors();

    match action {
        GovAction::Get => {
            let cur = backend.current_governor();
            let def = backend.default_governor();
            if json {
                #[derive(Serialize)]
                struct GovOut {
                    available_support: bool,
                    #[serde(skip_serializing_if = "Option::is_none")]
                    current: Option<String>,
                    #[serde(skip_serializing_if = "Option::is_none")]
                    default: Option<String>,
                    available: Vec<String>,
                }
                return write_json(
                    stdout,
                    &GovOut {
                        available_support: !avail.is_empty() || cur.is_some(),
                        current: cur,
                        default: def,
                        available: avail,
                    },
                );
            }
            if cur.is_none() && avail.is_empty() {
                let _ = writeln!(
                    stdout,
                    "{}",
                    st.muted("CPU scaling governor control is not available on this host.")
                );
                return 0;
            }
            let _ = writeln!(
                stdout,
                "{} {}",
                st.label_padded_left("Current:", 11),
                st.cyan(cur.as_deref().unwrap_or("unknown"))
            );
            if let Some(d) = def {
                let _ = writeln!(stdout, "{} {}", st.label_padded_left("Default:", 11), d);
            }
            if !avail.is_empty() {
                let _ = writeln!(
                    stdout,
                    "{} {}",
                    st.label_padded_left("Available:", 11),
                    avail.join(", ")
                );
            }
            0
        }
        GovAction::Set { name } => {
            if avail.is_empty() {
                let _ = writeln!(
                    stderr,
                    "CPU scaling governor control is not available on this host."
                );
                return 1;
            }
            if !backend.has_governor(name) {
                let _ = writeln!(
                    stderr,
                    "Invalid governor '{name}' (available: {})",
                    avail.join(", ")
                );
                return 1;
            }
            if let Err(e) = backend.set_governor(name) {
                let _ = writeln!(
                    stderr,
                    "Error setting governor: {}",
                    format_backend_error(&e)
                );
                return 1;
            }
            let def = backend.default_governor();
            let restore_cmd = def
                .as_deref()
                .filter(|&d| d != name)
                .map(|d| restore_command_hint(demo, &["gov", "set", d]));

            if json {
                #[derive(Serialize)]
                struct GovSetOut {
                    governor: String,
                    #[serde(skip_serializing_if = "Option::is_none")]
                    default: Option<String>,
                    #[serde(skip_serializing_if = "Option::is_none")]
                    restore_command: Option<String>,
                }
                return write_json(
                    stdout,
                    &GovSetOut {
                        governor: name.clone(),
                        default: def,
                        restore_command: restore_cmd,
                    },
                );
            }

            let _ = writeln!(
                stdout,
                "{} CPU governor set to {}",
                st.green("✔"),
                st.cyan(name)
            );
            if let Some(cmd) = restore_cmd {
                let _ = writeln!(
                    stdout,
                    "  {} {}",
                    st.label("Restore default:"),
                    st.cmd(&cmd)
                );
            }
            0
        }
    }
}

fn run_log<W: Write, E: Write>(
    backend: &mut dyn TelemetryBackend,
    args: &LogArgs,
    stdout: &mut W,
    stderr: &mut E,
) -> i32 {
    let refresh = args.interval.max(Duration::from_millis(100));
    let mut logger = match CsvLogger::create(&args.out) {
        Ok(l) => l,
        Err(e) => {
            let _ = writeln!(
                stderr,
                "Error opening CSV log '{}': {e}",
                args.out.display()
            );
            return 1;
        }
    };

    signals::install_termination_handlers();

    if args.count > 0 {
        let _ = writeln!(
            stdout,
            "Logging telemetry to {} every {:?} ({} samples)...",
            args.out.display(),
            refresh,
            args.count
        );
    } else {
        let _ = writeln!(
            stdout,
            "Logging telemetry to {} every {:?}...",
            args.out.display(),
            refresh
        );
    }

    let mut written = 0u64;
    loop {
        if signals::is_terminated() {
            let _ = writeln!(stdout, "Stopped after {written} samples.");
            return 0;
        }
        let Some(snap) = read_snap(backend, stderr) else {
            return 1;
        };
        if let Err(e) = logger.write(&snap) {
            let _ = writeln!(stderr, "Error writing CSV: {e}");
            return 1;
        }
        written += 1;
        if args.count > 0 && written >= args.count {
            let _ = writeln!(stdout, "Done ({written} samples).");
            return 0;
        }
        let deadline = Instant::now() + refresh;
        while Instant::now() < deadline {
            if signals::is_terminated() {
                let _ = writeln!(stdout, "Stopped after {written} samples.");
                return 0;
            }
            let rem = deadline.saturating_duration_since(Instant::now());
            thread::sleep(rem.min(Duration::from_millis(50)));
        }
    }
}

fn run_man<W: Write>(args: &ManArgs, stdout: &mut W, stdout_is_tty: bool) -> i32 {
    if args.raw || !stdout_is_tty {
        let _ = write!(stdout, "{EMBEDDED_MAN_PAGE}");
        return 0;
    }

    let tmp_path = std::env::temp_dir().join(format!("pivolt-{}.1", std::process::id()));
    if std::fs::write(&tmp_path, EMBEDDED_MAN_PAGE).is_ok() {
        let status = Command::new("man").arg(&tmp_path).status();
        let _ = std::fs::remove_file(&tmp_path);
        if let Ok(st) = status
            && st.success()
        {
            return 0;
        }
    }
    let _ = write!(stdout, "{EMBEDDED_MAN_PAGE}");
    0
}

pub fn run_cli(cli: &Cli) -> Option<i32> {
    let mut out = io::stdout().lock();
    let mut err = io::stderr().lock();
    let is_tty = io::stdout().is_terminal();
    run_cli_with_io(cli, &mut out, &mut err, is_tty)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exec_cli(args: &[&str], force_tty: bool) -> (Option<i32>, String, String) {
        let mut full = vec!["pivolt"];
        full.extend_from_slice(args);
        let cli = Cli::try_parse_from(full).expect("valid cli args");
        let mut out = Vec::new();
        let mut err = Vec::new();
        let code = run_cli_with_io(&cli, &mut out, &mut err, force_tty);
        (
            code,
            String::from_utf8(out).unwrap(),
            String::from_utf8(err).unwrap(),
        )
    }

    fn strip_ansi(s: &str) -> String {
        let mut out = String::with_capacity(s.len());
        let mut chars = s.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '\x1b' && chars.peek() == Some(&'[') {
                chars.next();
                for ch in chars.by_ref() {
                    if ch.is_ascii_alphabetic() {
                        break;
                    }
                }
            } else {
                out.push(c);
            }
        }
        out
    }

    #[test]
    fn cli_fallback_to_tui_and_no_color_root() {
        for args in [
            &[][..],
            &["--demo"][..],
            &["--no-color"][..],
            &["--demo", "--interval", "250ms"][..],
        ] {
            let (code, _, _) = exec_cli(args, false);
            assert_eq!(code, None, "args {args:?} should fall through to TUI");
        }
    }

    #[test]
    fn cli_subcommands_demo_text_and_json() {
        let cases: &[(&[&str], &str)] = &[
            (&["version"], APP_VERSION),
            (&["--demo", "status"], "Health:"),
            (&["status", "--demo"], "Health:"),
            (&["--demo", "power", "--rails"], "Total Power:"),
            (&["--demo", "rails", "--sort", "name"], "WATTS"),
            (&["--demo", "temp"], "NVMe:"),
            (&["--demo", "clock"], "Governor:"),
            (&["--demo", "health"], "HEALTHY"),
            (&["--demo", "fan"], "Mode:"),
            (&["--demo", "fan", "curve"], "67.5°C"),
            (&["--demo", "gov"], "Available:"),
            (&["--demo", "governor"], "Available:"),
            (&["man", "--raw"], ".TH PIVOLT 1"),
        ];
        for (args, needle) in cases {
            let (code, out, err) = exec_cli(args, false);
            assert_eq!(code, Some(0), "args {args:?} failed: {err}");
            assert!(
                out.contains(needle),
                "args {args:?}: output {out:?} missing {needle:?}"
            );
        }

        let json_cmds: &[&[&str]] = &[
            &["--demo", "--json"],
            &["status", "--demo", "--json"],
            &["power", "--rails", "--demo", "--json"],
            &["rails", "--demo", "--json"],
            &["temp", "--demo", "--json"],
            &["clock", "--demo", "--json"],
            &["health", "--demo", "--json"],
            &["fan", "--demo", "--json"],
            &["fan", "curve", "--demo", "--json"],
            &["gov", "--demo", "--json"],
        ];
        for args in json_cmds {
            let (code, out, err) = exec_cli(args, false);
            assert_eq!(code, Some(0), "json args {args:?} failed: {err}");
            let parsed: serde_json::Value =
                serde_json::from_str(&out).expect("output should be valid JSON");
            assert!(parsed.is_object());
        }
    }

    #[test]
    fn cli_color_tty_keeps_exact_column_alignment() {
        let (code, out, _) = exec_cli(&["--demo", "rails"], true);
        assert_eq!(code, Some(0));
        let plain = strip_ansi(&out);
        let lines: Vec<&str> = plain.lines().collect();
        assert!(lines.len() >= 3);
        let header = lines[1];
        let first_row = lines[2];
        // Header column end positions must align with data row widths.
        assert_eq!(
            header.len(),
            first_row.len(),
            "header and data row widths diverged on color TTY:\n{header}\n{first_row}"
        );
    }

    #[test]
    fn fan_set_validates_negative_and_prints_restore_hint() {
        let (code, out, _) = exec_cli(&["fan", "set", "75", "--demo", "--no-color"], false);
        assert_eq!(code, Some(0));
        assert!(out.contains("MANUAL (75%)"));
        assert!(out.contains("pivolt --demo fan set auto"));

        let (code, _, err) = exec_cli(&["--demo", "fan", "set", "-5"], false);
        assert_eq!(code, Some(1));
        assert!(err.contains("Invalid fan target '-5'"));
    }

    #[test]
    fn health_strict_json_matches_exit_code_on_warn() {
        let (code, out, _) = exec_cli(
            &["--demo", "--demo-warn", "health", "--strict", "--json"],
            false,
        );
        assert_eq!(code, Some(1));
        let parsed: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(parsed["healthy"], serde_json::Value::Bool(false));
    }

    #[test]
    fn headless_csv_log_writes_requested_count() {
        let path = std::env::temp_dir().join("pivolt-cli-log-test.csv");
        let path_str = path.to_str().unwrap();
        let (code, _, err) = exec_cli(
            &[
                "--demo",
                "log",
                "--out",
                path_str,
                "--interval",
                "100ms",
                "--count",
                "2",
            ],
            false,
        );
        assert_eq!(code, Some(0), "stderr: {err}");
        let body = std::fs::read_to_string(&path).unwrap();
        assert_eq!(body.lines().count(), 3);
        let _ = std::fs::remove_file(&path);
    }
}
