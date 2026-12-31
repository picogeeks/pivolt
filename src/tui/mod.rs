pub mod render;

use std::collections::VecDeque;
use std::io::{self, Write};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;

use crate::export::CsvLogger;
use crate::model::{FanMode, PIVOLT_INSTALL_CMD, Snapshot, TelemetryBackend};
use crate::signals;
use crate::stress::StressRunner;
use crate::theme::{THEMES, Theme};
use crate::update::{UpdateInfo, copy_to_clipboard, open_in_browser, spawn_update_check};

pub const MIN_DASHBOARD_W: u16 = 80;
pub const MIN_DASHBOARD_H: u16 = 24;
const MAX_TREND_HISTORY: usize = 512;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActiveModal {
    None,
    Help,
    QuitConfirm,
    Update,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastKind {
    Info,
    Success,
    Warning,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GovExitMode {
    Restore,
    Ondemand,
    Keep,
}

#[derive(Debug, Clone)]
pub struct TimedSample {
    pub timestamp: DateTime<Utc>,
    pub watts: f64,
}

pub struct App {
    pub backend: Box<dyn TelemetryBackend>,
    pub stress: StressRunner,
    pub logger: Option<CsvLogger>,
    pub interval: Duration,
    pub snap: Option<Snapshot>,
    pub err: Option<String>,
    pub samples_60s: VecDeque<TimedSample>,
    pub trend_history: VecDeque<f64>,
    pub session_peak_w: f64,
    pub session_sum_w: f64,
    pub session_samples: u64,
    pub session_energy_wh: f64,
    pub session_start: Instant,
    pub sort_by_watts: bool,
    pub show_rail_va: bool,
    pub paused: bool,
    was_paused: bool,
    pub theme_idx: usize,
    pub toast: Option<(String, ToastKind, Instant)>,
    pub fan_err: Option<(String, Instant)>,
    pub modal: ActiveModal,
    pub update_rx: Option<Receiver<Option<UpdateInfo>>>,
    pub update_info: Option<UpdateInfo>,
    pub update_dismissed: bool,
    pub update_copied: bool,
    pub pending_osc52: Option<String>,
    pub tick_count: u64,
    pub keep_manual_on_exit: bool,
    pub gov_exit_mode: GovExitMode,
    pub should_quit: bool,
}

impl App {
    pub fn new(
        backend: Box<dyn TelemetryBackend>,
        interval: Duration,
        logger: Option<CsvLogger>,
        no_update_check: bool,
    ) -> Self {
        let is_demo = backend.capabilities().platform == crate::model::PlatformKind::Demo;
        let caps = backend.capabilities();
        let (startup_fan_mode, startup_fan_pwm) = backend.fan_state();
        let mut app = Self {
            backend,
            stress: StressRunner::new(is_demo),
            logger,
            interval: interval.max(Duration::from_millis(100)),
            snap: None,
            err: None,
            samples_60s: VecDeque::new(),
            trend_history: VecDeque::new(),
            session_peak_w: 0.0,
            session_sum_w: 0.0,
            session_samples: 0,
            session_energy_wh: 0.0,
            session_start: Instant::now(),
            sort_by_watts: true,
            show_rail_va: false,
            paused: false,
            was_paused: false,
            theme_idx: 0,
            toast: None,
            fan_err: None,
            modal: ActiveModal::None,
            update_rx: spawn_update_check(no_update_check),
            update_info: None,
            update_dismissed: false,
            update_copied: false,
            pending_osc52: None,
            tick_count: 0,
            keep_manual_on_exit: false,
            gov_exit_mode: GovExitMode::Restore,
            should_quit: false,
        };
        if startup_fan_mode == FanMode::Manual && !caps.fan_pwm_write {
            app.set_fan_err(format!(
                "Fan locked MANUAL ({startup_fan_pwm}%) — run sudo pivolt to restore"
            ));
        }
        app
    }

    pub fn theme(&self) -> &'static Theme {
        &THEMES[self.theme_idx]
    }

    pub fn set_toast(&mut self, msg: impl Into<String>, kind: ToastKind) {
        self.toast = Some((msg.into(), kind, Instant::now() + Duration::from_secs(3)));
    }

    pub fn active_toast(&self) -> Option<(&str, ToastKind)> {
        self.toast.as_ref().and_then(|(msg, kind, exp)| {
            if Instant::now() < *exp {
                Some((msg.as_str(), *kind))
            } else {
                None
            }
        })
    }

    pub fn set_fan_err(&mut self, msg: impl Into<String>) {
        let s = msg.into();
        self.fan_err = Some((s.clone(), Instant::now() + Duration::from_secs(4)));
        self.set_toast(s, ToastKind::Warning);
    }

    pub fn active_fan_err(&self) -> Option<&str> {
        self.fan_err.as_ref().and_then(|(msg, exp)| {
            if Instant::now() < *exp {
                Some(msg.as_str())
            } else {
                None
            }
        })
    }

    pub fn has_visible_update(&self) -> bool {
        self.update_info.is_some() && !self.update_dismissed
    }

    pub fn poll_update_channel(&mut self) {
        if let Some(rx) = &self.update_rx
            && let Ok(res) = rx.try_recv()
        {
            if let Some(info) = res {
                self.update_info = Some(info);
            }
            self.update_rx = None;
        }
    }

    pub fn poll_snapshot(&mut self) {
        self.tick_count = self.tick_count.wrapping_add(1);
        if self.paused {
            return;
        }
        match self.backend.read() {
            Ok(new_snap) => {
                self.err = None;
                self.record_snapshot(new_snap);
            }
            Err(e) => {
                self.err = Some(e.to_string());
            }
        }
    }

    pub fn record_snapshot(&mut self, new_snap: Snapshot) {
        let watts = new_snap.effective_total_watts();
        if let (Some(w), Some(prev)) = (watts, self.snap.as_ref())
            && !self.was_paused
        {
            let dt_secs = (new_snap.timestamp - prev.timestamp)
                .num_milliseconds()
                .max(0) as f64
                / 1000.0;
            let dt_hours = dt_secs / 3600.0;
            if dt_hours > 0.0 && dt_hours < 1.0 {
                self.session_energy_wh += w * dt_hours;
            }
        }
        self.was_paused = false;

        if let Some(w) = watts {
            self.samples_60s.push_back(TimedSample {
                timestamp: new_snap.timestamp,
                watts: w,
            });
            let cutoff = new_snap.timestamp - chrono::Duration::seconds(60);
            while self
                .samples_60s
                .front()
                .is_some_and(|s| s.timestamp < cutoff)
            {
                self.samples_60s.pop_front();
            }

            self.trend_history.push_back(w);
            while self.trend_history.len() > MAX_TREND_HISTORY {
                self.trend_history.pop_front();
            }

            if w > self.session_peak_w {
                self.session_peak_w = w;
            }
            self.session_sum_w += w;
            self.session_samples += 1;
        }

        if let Some(logger) = self.logger.as_mut()
            && let Err(e) = logger.write(&new_snap)
        {
            self.set_toast(format!("CSV log error: {e}"), ToastKind::Error);
        }

        self.snap = Some(new_snap);
    }

    pub fn calc_60s_stats(&self) -> (f64, f64, f64) {
        if self.samples_60s.is_empty() {
            return (0.0, 0.0, 0.0);
        }
        let mut sum = 0.0f64;
        let mut peak = self.samples_60s[0].watts;
        let mut energy_wh = 0.0f64;
        let mut prev_ts: Option<DateTime<Utc>> = None;

        for s in &self.samples_60s {
            sum += s.watts;
            if s.watts > peak {
                peak = s.watts;
            }
            if let Some(prev) = prev_ts {
                let dt_secs = (s.timestamp - prev).num_milliseconds().max(0) as f64 / 1000.0;
                // Ignore large pause gaps (> 5x polling interval and > 10s) so pause doesn't inflate 60s energy.
                let gap_limit = (self.interval.as_secs_f64() * 5.0).max(10.0);
                if dt_secs > 0.0 && dt_secs <= gap_limit {
                    energy_wh += s.watts * (dt_secs / 3600.0);
                }
            }
            prev_ts = Some(s.timestamp);
        }
        let avg = sum / self.samples_60s.len() as f64;
        (peak, avg, energy_wh)
    }

    pub fn needs_quit_confirm(&self) -> bool {
        if self.err.is_some() || self.snap.is_none() {
            return false;
        }
        let caps = self.backend.capabilities();
        let (fan_mode, _) = self.backend.fan_state();
        let fan_manual =
            (caps.fan_pwm_write || self.backend.fan_touched()) && fan_mode == FanMode::Manual;
        let (gov_mod, _, _) = self.backend.governor_modified();
        fan_manual || gov_mod
    }

    pub fn handle_key(&mut self, key: KeyEvent, term_w: u16, term_h: u16) {
        if key.kind != KeyEventKind::Press {
            return;
        }

        // Ctrl+C always exits cleanly and restores hardware defaults.
        if key.modifiers.contains(KeyModifiers::CONTROL)
            && matches!(key.code, KeyCode::Char('c') | KeyCode::Char('C'))
        {
            self.stress.stop();
            self.backend.set_stress_active(false);
            self.keep_manual_on_exit = false;
            self.gov_exit_mode = GovExitMode::Restore;
            self.should_quit = true;
            return;
        }

        // Guard: when terminal is too small, only allow Quit.
        if term_w < MIN_DASHBOARD_W || term_h < MIN_DASHBOARD_H {
            if matches!(key.code, KeyCode::Char('q') | KeyCode::Char('Q')) {
                self.stress.stop();
                self.backend.set_stress_active(false);
                self.should_quit = true;
            }
            return;
        }

        // Guard: when on Telemetry Error screen, only allow Quit or Retry.
        if self.err.is_some() {
            match key.code {
                KeyCode::Char('q') | KeyCode::Char('Q') => {
                    self.stress.stop();
                    self.backend.set_stress_active(false);
                    self.should_quit = true;
                }
                KeyCode::Char('r') | KeyCode::Char('R') => {
                    self.poll_snapshot();
                }
                _ => {}
            }
            return;
        }

        match self.modal {
            ActiveModal::Help => match key.code {
                KeyCode::Esc | KeyCode::Enter | KeyCode::Char('?') | KeyCode::Char(' ') => {
                    self.modal = ActiveModal::None;
                }
                KeyCode::Char('q') | KeyCode::Char('Q') => {
                    self.modal = ActiveModal::None;
                    self.request_quit();
                }
                _ => {}
            },
            ActiveModal::QuitConfirm => match key.code {
                KeyCode::Char('a') | KeyCode::Char('A') | KeyCode::Enter => {
                    self.stress.stop();
                    self.backend.set_stress_active(false);
                    self.keep_manual_on_exit = false;
                    self.gov_exit_mode = GovExitMode::Restore;
                    self.should_quit = true;
                }
                KeyCode::Char('o') | KeyCode::Char('O') => {
                    if self.backend.has_governor("ondemand") {
                        self.stress.stop();
                        self.backend.set_stress_active(false);
                        self.keep_manual_on_exit = false;
                        self.gov_exit_mode = GovExitMode::Ondemand;
                        self.should_quit = true;
                    }
                }
                KeyCode::Char('k')
                | KeyCode::Char('K')
                | KeyCode::Char('m')
                | KeyCode::Char('M') => {
                    self.stress.stop();
                    self.backend.set_stress_active(false);
                    self.keep_manual_on_exit = true;
                    self.gov_exit_mode = GovExitMode::Keep;
                    self.should_quit = true;
                }
                KeyCode::Esc | KeyCode::Char('c') | KeyCode::Char('C') => {
                    self.modal = ActiveModal::None;
                }
                _ => {}
            },
            ActiveModal::Update => match key.code {
                KeyCode::Esc
                | KeyCode::Enter
                | KeyCode::Char(' ')
                | KeyCode::Char('u')
                | KeyCode::Char('U') => {
                    self.modal = ActiveModal::None;
                    self.update_copied = false;
                }
                KeyCode::Char('d') | KeyCode::Char('D') => {
                    self.modal = ActiveModal::None;
                    self.update_copied = false;
                    self.update_dismissed = true;
                }
                KeyCode::Char('c') | KeyCode::Char('C') => {
                    let osc52 = copy_to_clipboard(PIVOLT_INSTALL_CMD);
                    self.pending_osc52 = Some(osc52);
                    self.update_copied = true;
                }
                KeyCode::Char('o') | KeyCode::Char('O') => {
                    if let Some(info) = &self.update_info {
                        open_in_browser(&info.release_url);
                    }
                }
                KeyCode::Char('q') | KeyCode::Char('Q') => {
                    self.modal = ActiveModal::None;
                    self.update_copied = false;
                    self.request_quit();
                }
                _ => {}
            },
            ActiveModal::None => self.handle_dashboard_key(key),
        }
    }

    fn request_quit(&mut self) {
        if self.needs_quit_confirm() {
            self.modal = ActiveModal::QuitConfirm;
        } else {
            self.stress.stop();
            self.backend.set_stress_active(false);
            self.should_quit = true;
        }
    }

    fn handle_dashboard_key(&mut self, key: KeyEvent) {
        let caps = self.backend.capabilities();
        match key.code {
            KeyCode::Char('q') | KeyCode::Char('Q') => self.request_quit(),
            KeyCode::Char('?') => self.modal = ActiveModal::Help,
            KeyCode::Char('u') | KeyCode::Char('U') => {
                if self.has_visible_update() {
                    self.update_copied = false;
                    self.modal = ActiveModal::Update;
                }
            }
            KeyCode::Char('b') | KeyCode::Char('B') => {
                let active = self.stress.toggle();
                self.backend.set_stress_active(active);
                if active {
                    self.set_toast("Stress test started", ToastKind::Warning);
                } else {
                    self.set_toast("Stress test stopped", ToastKind::Info);
                }
            }
            KeyCode::Char('p') | KeyCode::Char('P') => {
                self.paused = !self.paused;
                if self.paused {
                    self.was_paused = true;
                }
            }
            KeyCode::Char('t') | KeyCode::Char('T') => {
                self.theme_idx = (self.theme_idx + 1) % THEMES.len();
                self.set_toast(format!("Theme: {}", self.theme().name), ToastKind::Info);
            }
            KeyCode::Char('s') | KeyCode::Char('S') => {
                if self.snap.as_ref().is_some_and(|s| !s.rails.is_empty()) {
                    self.sort_by_watts = !self.sort_by_watts;
                }
            }
            KeyCode::Char('v') | KeyCode::Char('V') => {
                if caps.rail_va {
                    self.show_rail_va = !self.show_rail_va;
                }
            }
            KeyCode::Char('r') | KeyCode::Char('R') => {
                self.session_peak_w = 0.0;
                self.session_sum_w = 0.0;
                self.session_samples = 0;
                self.session_energy_wh = 0.0;
                self.samples_60s.clear();
                self.trend_history.clear();
                self.session_start = Instant::now();
                self.set_toast("Session stats reset", ToastKind::Info);
            }
            KeyCode::Char('g') | KeyCode::Char('G') => {
                if !caps.cpu_governor {
                    return;
                }
                match self.backend.cycle_governor() {
                    Ok(gov) => {
                        if let Some(snap) = self.snap.as_mut() {
                            snap.cpu_governor = Some(gov.clone());
                        }
                        self.set_toast(format!("GOV: {gov}"), ToastKind::Success);
                    }
                    Err(e) => {
                        let msg = if e.is_permission_denied() {
                            "Gov write denied (run with sudo)".to_string()
                        } else {
                            e.to_string()
                        };
                        self.set_toast(msg, ToastKind::Error);
                    }
                }
            }
            KeyCode::Char('m') | KeyCode::Char('M') => {
                if !caps.has_any_fan() {
                    return;
                }
                if !caps.fan_pwm_read && !caps.fan_pwm_write {
                    self.set_fan_err("No PWM Fan detected");
                    return;
                }
                let (cur_mode, cur_pwm) = self.backend.fan_state();
                let next_mode = if cur_mode == FanMode::Manual {
                    FanMode::Auto
                } else {
                    FanMode::Manual
                };
                match self.backend.set_fan(next_mode, cur_pwm) {
                    Ok(()) => {
                        self.fan_err = None;
                        if let Some(snap) = self.snap.as_mut() {
                            snap.fan_mode = next_mode;
                            if next_mode == FanMode::Manual {
                                snap.fan_pwm_pct = Some(cur_pwm);
                            }
                        }
                        // Immediately refresh telemetry when returning to AUTO so the restored
                        // curve PWM% and RPM show right away instead of lagging by one tick.
                        if next_mode == FanMode::Auto && !self.paused {
                            self.poll_snapshot();
                        }
                        self.set_toast(format!("Fan: {}", next_mode.as_str()), ToastKind::Success);
                    }
                    Err(e) => {
                        let msg = if e.is_permission_denied() {
                            "Fan write denied (run with sudo)".to_string()
                        } else {
                            e.to_string()
                        };
                        self.set_fan_err(msg);
                    }
                }
            }
            KeyCode::Char('+') | KeyCode::Char('=') => {
                self.adjust_fan_pwm(5);
            }
            KeyCode::Char('-') | KeyCode::Char('_') => {
                self.adjust_fan_pwm(-5);
            }
            _ => {}
        }
    }

    fn adjust_fan_pwm(&mut self, delta: i16) {
        let caps = self.backend.capabilities();
        if !caps.has_any_fan() {
            return;
        }
        let (mode, pwm) = self.backend.fan_state();
        if mode != FanMode::Manual {
            self.set_fan_err("Switch to MANUAL [M] to adjust PWM");
            return;
        }
        let target = (pwm as i16 + delta).clamp(0, 100) as u8;
        match self.backend.set_fan(FanMode::Manual, target) {
            Ok(()) => {
                self.fan_err = None;
                if let Some(snap) = self.snap.as_mut() {
                    snap.fan_mode = FanMode::Manual;
                    snap.fan_pwm_pct = Some(target);
                }
            }
            Err(e) => {
                let msg = if e.is_permission_denied() {
                    "Fan write denied (run with sudo)".to_string()
                } else {
                    e.to_string()
                };
                self.set_fan_err(msg);
            }
        }
    }

    /// Restores fan and CPU governor after the terminal has already exited alt-screen.
    pub fn restore_hardware_on_exit(&mut self) -> Vec<String> {
        let mut warnings = Vec::new();
        self.stress.stop();
        self.backend.set_stress_active(false);

        let caps = self.backend.capabilities();
        let (fan_mode, manual_pwm) = self.backend.fan_state();
        let can_write_fan = caps.fan_pwm_write || self.backend.fan_touched();
        if can_write_fan
            && (self.backend.fan_touched() || fan_mode == FanMode::Manual)
            && !self.keep_manual_on_exit
            && let Err(e) = self.backend.set_fan(FanMode::Auto, 0)
        {
            warnings.push(format!("Warning: failed to restore AUTO fan mode: {e}"));
        } else if !can_write_fan && fan_mode == FanMode::Manual {
            warnings.push(format!(
                "Note: fan is still locked in MANUAL ({manual_pwm}%). Run 'sudo pivolt fan set auto' to restore automatic control."
            ));
        }

        match self.gov_exit_mode {
            GovExitMode::Keep => {}
            GovExitMode::Ondemand => {
                if caps.cpu_governor_write
                    && let Err(e) = self.backend.set_governor("ondemand")
                {
                    warnings.push(format!("Warning: failed to set ondemand governor: {e}"));
                }
            }
            GovExitMode::Restore => {
                let (gov_mod, init_gov, cur_gov) = self.backend.governor_modified();
                if caps.cpu_governor_write && gov_mod {
                    if init_gov.is_some() && init_gov != cur_gov {
                        if let Err(e) = self.backend.restore_governor() {
                            warnings.push(format!("Warning: failed to restore governor: {e}"));
                        }
                    } else if let Some(def) = self.backend.default_governor()
                        && let Err(e) = self.backend.set_governor(&def)
                    {
                        warnings.push(format!("Warning: failed to reset {def} governor: {e}"));
                    }
                } else if !caps.cpu_governor_write
                    && let (Some(cur), Some(def)) = (
                        self.backend.current_governor(),
                        self.backend.default_governor(),
                    )
                    && cur != def
                {
                    warnings.push(format!(
                        "Note: CPU governor is '{cur}' (default '{def}'). Run 'sudo pivolt gov set {def}' to restore."
                    ));
                }
            }
        }
        warnings
    }
}

struct TerminalGuard;

impl TerminalGuard {
    fn enter() -> io::Result<Self> {
        enable_raw_mode()?;
        let mut stdout = io::stdout();
        execute!(stdout, EnterAlternateScreen)?;
        Ok(Self)
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
        let _ = execute!(io::stdout(), LeaveAlternateScreen);
    }
}

pub fn run_tui(
    backend: Box<dyn TelemetryBackend>,
    interval: Duration,
    logger: Option<CsvLogger>,
    no_update_check: bool,
) -> io::Result<()> {
    signals::install_termination_handlers();
    let mut app = App::new(backend, interval, logger, no_update_check);
    app.poll_snapshot();

    let warnings = {
        let _guard = TerminalGuard::enter()?;
        let backend_tty = CrosstermBackend::new(io::stdout());
        let mut terminal = Terminal::new(backend_tty)?;
        terminal.clear()?;

        let mut last_tick = Instant::now();
        while !app.should_quit {
            if signals::is_terminated() {
                app.keep_manual_on_exit = false;
                app.gov_exit_mode = GovExitMode::Restore;
                app.should_quit = true;
                break;
            }
            app.poll_update_channel();

            if let Some(osc52) = app.pending_osc52.take() {
                let _ = write!(terminal.backend_mut(), "{osc52}");
                let _ = terminal.backend_mut().flush();
            }

            terminal.draw(|frame| render::draw(frame, &app))?;

            let timeout = app
                .interval
                .checked_sub(last_tick.elapsed())
                .unwrap_or(Duration::ZERO)
                .min(Duration::from_millis(100));

            if event::poll(timeout)?
                && let Event::Key(key) = event::read()?
            {
                let sz = terminal.size()?;
                app.handle_key(key, sz.width, sz.height);
            }

            if last_tick.elapsed() >= app.interval {
                app.poll_snapshot();
                last_tick = Instant::now();
            }
        }

        drop(terminal);
        drop(_guard);
        app.restore_hardware_on_exit()
    };

    for w in warnings {
        eprintln!("{w}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Capabilities, PlatformKind, PowerRail};
    use crate::sim::DemoBackend;
    use ratatui::backend::TestBackend;

    fn demo_app() -> App {
        let backend = Box::new(DemoBackend::new(false));
        let mut app = App::new(backend, Duration::from_millis(500), None, true);
        for _ in 0..10 {
            app.poll_snapshot();
        }
        app
    }

    struct MinimalHostBackend;

    impl TelemetryBackend for MinimalHostBackend {
        fn capabilities(&self) -> Capabilities {
            Capabilities {
                platform: PlatformKind::MacOs,
                total_power: true,
                power_rails: false,
                rail_va: false,
                battery: true,
                thermal_pressure: true,
                ..Default::default()
            }
        }

        fn read(&mut self) -> Result<Snapshot, crate::model::BackendError> {
            Ok(Snapshot {
                timestamp: Utc::now(),
                board_model: "Apple M5 (Mac17,3)".to_string(),
                is_demo: false,
                capabilities: self.capabilities(),
                total_watts: Some(11.4),
                rails: Vec::new(),
                ext5v_volts: None,
                max_current_ma: None,
                cpu_freq_hz: None,
                gpu_freq_hz: None,
                cpu_governor: None,
                cpu_temp_c: None,
                pmic_temp_c: None,
                nvme_temp_c: None,
                extra_temps: Vec::new(),
                pcie_gen: None,
                throttled_raw: None,
                thermal_pressure: Some("Nominal (100%)".to_string()),
                fan_rpm: None,
                fan_pwm_pct: None,
                fan_mode: FanMode::Unavailable,
                curve_steps: Vec::new(),
                battery: Some(crate::model::BatteryInfo {
                    percent: Some(82),
                    watts: Some(11.4),
                    volts: Some(12.5),
                    amps: Some(0.9),
                    charging: false,
                    plugged_in: true,
                }),
            })
        }
    }

    fn render_to_string(app: &App, w: u16, h: u16) -> String {
        let backend = TestBackend::new(w, h);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal.draw(|f| render::draw(f, app)).unwrap();
        let buf = terminal.backend().buffer();
        let mut out = String::new();
        for y in 0..h {
            for x in 0..w {
                out.push_str(buf[(x, y)].symbol());
            }
            out.push('\n');
        }
        out
    }

    #[test]
    fn renders_cleanly_across_sizes_and_all_themes() {
        let mut app = demo_app();
        for theme_idx in 0..THEMES.len() {
            app.theme_idx = theme_idx;
            for (w, h) in [
                (80, 24),
                (90, 30),
                (100, 24),
                (120, 40),
                (160, 50),
                (220, 60),
            ] {
                let text = render_to_string(&app, w, h);
                assert!(text.contains("POWER"), "{w}x{h} missing POWER panel");
                assert!(text.contains("RAILS"), "{w}x{h} missing RAILS panel");
                assert!(text.contains("FAN"), "{w}x{h} missing FAN panel");
                assert!(text.contains("Quit"), "{w}x{h} missing footer");
                if w >= 120 {
                    assert!(
                        text.contains("______ __ ___"),
                        "{w}x{h} missing ASCII PiVOLT wordmark"
                    );
                    assert!(text.contains("LAST 60s"), "{w}x{h} missing metrics table");
                    assert!(text.contains("CURVE"), "{w}x{h} missing fan curve");
                }
            }
        }
    }

    #[test]
    fn non_pi_minimal_host_hides_unavailable_panels_and_keys() {
        let mut app = App::new(
            Box::new(MinimalHostBackend),
            Duration::from_secs(1),
            None,
            true,
        );
        app.poll_snapshot();

        for (w, h) in [(80, 24), (120, 36)] {
            let text = render_to_string(&app, w, h);
            assert!(text.contains("Apple M5"));
            assert!(text.contains("POWER"));
            assert!(
                !text.contains("FAN CONTROL"),
                "should hide fan panel on fanless host"
            );
            assert!(
                !text.contains("POWER RAILS"),
                "should hide rails panel when no rails exist"
            );
            assert!(
                !text.contains("[M]"),
                "should hide fan keybind on fanless host"
            );
            assert!(
                !text.contains("[G]"),
                "should hide gov keybind when unavailable"
            );
        }
    }

    #[test]
    fn pause_resume_does_not_inflate_session_energy() {
        let mut app = demo_app();
        let t0 = Utc::now();
        let make_snap = |ts: DateTime<Utc>, watts: f64| Snapshot {
            timestamp: ts,
            board_model: "Test".to_string(),
            is_demo: true,
            capabilities: Capabilities::default(),
            total_watts: Some(watts),
            rails: vec![PowerRail::from_watts("SYS", "System", watts)],
            ext5v_volts: None,
            max_current_ma: None,
            cpu_freq_hz: None,
            gpu_freq_hz: None,
            cpu_governor: None,
            cpu_temp_c: None,
            pmic_temp_c: None,
            nvme_temp_c: None,
            extra_temps: Vec::new(),
            pcie_gen: None,
            throttled_raw: None,
            thermal_pressure: None,
            fan_rpm: None,
            fan_pwm_pct: None,
            fan_mode: FanMode::Unavailable,
            curve_steps: Vec::new(),
            battery: None,
        };

        app.session_energy_wh = 0.0;
        app.snap = None;
        app.record_snapshot(make_snap(t0, 10.0));
        // Pause, wait 10 minutes, unpause: energy must NOT jump by 10W * (10/60)h!
        app.handle_key(KeyEvent::from(KeyCode::Char('p')), 120, 40);
        assert!(app.paused);
        app.handle_key(KeyEvent::from(KeyCode::Char('p')), 120, 40);
        assert!(!app.paused);
        app.record_snapshot(make_snap(t0 + chrono::Duration::minutes(10), 10.0));
        assert!(
            app.session_energy_wh.abs() < 1e-9,
            "pause gap should not inflate energy, got {}",
            app.session_energy_wh
        );
    }

    #[test]
    fn keybindings_guarded_on_error_and_small_terminal() {
        let mut app = demo_app();
        // Too-small screen ignores stress toggle 'b'
        app.handle_key(KeyEvent::from(KeyCode::Char('b')), 79, 24);
        assert!(!app.stress.is_active());

        // Error screen ignores 'b' but allows 'q'
        app.err = Some("test error".to_string());
        app.handle_key(KeyEvent::from(KeyCode::Char('b')), 120, 40);
        assert!(!app.stress.is_active());
        app.handle_key(KeyEvent::from(KeyCode::Char('q')), 120, 40);
        assert!(app.should_quit);
    }

    #[test]
    fn modals_render_cleanly_including_help_quit_and_update() {
        let mut app = demo_app();
        app.handle_key(KeyEvent::from(KeyCode::Char('?')), 80, 24);
        assert_eq!(app.modal, ActiveModal::Help);
        let help_txt = render_to_string(&app, 80, 24);
        assert!(help_txt.contains("Keybindings"));

        app.modal = ActiveModal::None;
        app.update_info = Some(UpdateInfo {
            latest_version: "v0.8.0".to_string(),
            release_url: "https://github.com/picogeeks/pivolt/releases/tag/v0.8.0".to_string(),
        });
        app.handle_key(KeyEvent::from(KeyCode::Char('u')), 80, 24);
        assert_eq!(app.modal, ActiveModal::Update);
        let upd_txt = render_to_string(&app, 80, 24);
        assert!(upd_txt.contains("v0.8.0"));

        app.modal = ActiveModal::None;
        app.backend.set_fan(FanMode::Manual, 75).unwrap();
        app.handle_key(KeyEvent::from(KeyCode::Char('q')), 100, 30);
        assert_eq!(app.modal, ActiveModal::QuitConfirm);
        let quit_txt = render_to_string(&app, 100, 30);
        assert!(quit_txt.contains("75% PWM"));
    }

    #[test]
    fn wide_and_stacked_visual_parity_checks() {
        let app = demo_app();

        let wide = render_to_string(&app, 140, 34);
        for needle in [
            "______ __ ___",
            "BOARD",
            "TEMP",
            "FREQ",
            "5V IN",
            "STATUS",
            "FAN CONTROL",
            "MODE",
            "SPEED",
            "DUTY",
            "CURVE",
            "LIVE DRAW:",
            "LAST 60s",
            "Peak Draw",
            "PMIC POWER RAILS",
            "VDD_CORE",
            "[M] Fan Mode",
        ] {
            assert!(wide.contains(needle), "140x34 missing {needle:?}:\n{wide}");
        }

        let stacked = render_to_string(&app, 80, 24);
        for needle in [
            "PiVOLT",
            "BOARD",
            "HEALTHY",
            "FAN CONTROL",
            "CURVE",
            "LIVE DRAW:",
            "PMIC POWER RAILS",
            "[Q] Quit",
            "[?] Help",
        ] {
            assert!(
                stacked.contains(needle),
                "80x24 missing {needle:?}:\n{stacked}"
            );
        }
    }

    #[test]
    fn exit_safety_handles_manual_fan_gov_and_readonly_reminders() {
        // 1. Writable MANUAL fan + modified governor triggers QuitConfirm and restores on 'a'.
        let mut app = demo_app();
        app.handle_key(KeyEvent::from(KeyCode::Char('m')), 120, 40);
        app.handle_key(KeyEvent::from(KeyCode::Char('+')), 120, 40);
        app.handle_key(KeyEvent::from(KeyCode::Char('g')), 120, 40);
        assert!(app.needs_quit_confirm());
        app.handle_key(KeyEvent::from(KeyCode::Char('q')), 120, 40);
        assert_eq!(app.modal, ActiveModal::QuitConfirm);
        app.handle_key(KeyEvent::from(KeyCode::Char('a')), 120, 40);
        assert!(app.should_quit);
        let warns = app.restore_hardware_on_exit();
        assert!(warns.is_empty());
        assert_eq!(app.backend.fan_state().0, FanMode::Auto);
        assert_eq!(app.backend.current_governor().as_deref(), Some("schedutil"));

        // 2. Read-only MANUAL fan shows startup warning and prints restore reminder on exit.
        struct ReadOnlyManualFanBackend;
        impl TelemetryBackend for ReadOnlyManualFanBackend {
            fn capabilities(&self) -> Capabilities {
                Capabilities {
                    platform: PlatformKind::RaspberryPi5,
                    fan_pwm_read: true,
                    fan_pwm_write: false,
                    cpu_governor: true,
                    cpu_governor_write: false,
                    ..Default::default()
                }
            }
            fn read(&mut self) -> Result<Snapshot, crate::model::BackendError> {
                Ok(Snapshot {
                    timestamp: Utc::now(),
                    board_model: "Raspberry Pi 5".to_string(),
                    is_demo: false,
                    capabilities: self.capabilities(),
                    total_watts: Some(5.0),
                    rails: Vec::new(),
                    ext5v_volts: None,
                    max_current_ma: None,
                    cpu_freq_hz: None,
                    gpu_freq_hz: None,
                    cpu_governor: Some("performance".to_string()),
                    cpu_temp_c: Some(45.0),
                    pmic_temp_c: None,
                    nvme_temp_c: None,
                    extra_temps: Vec::new(),
                    pcie_gen: None,
                    throttled_raw: Some(0),
                    thermal_pressure: None,
                    fan_rpm: Some(4000),
                    fan_pwm_pct: Some(100),
                    fan_mode: FanMode::Manual,
                    curve_steps: Vec::new(),
                    battery: None,
                })
            }
            fn fan_state(&self) -> (FanMode, u8) {
                (FanMode::Manual, 100)
            }
            fn current_governor(&self) -> Option<String> {
                Some("performance".to_string())
            }
            fn default_governor(&self) -> Option<String> {
                Some("ondemand".to_string())
            }
        }

        let mut ro_app = App::new(
            Box::new(ReadOnlyManualFanBackend),
            Duration::from_secs(1),
            None,
            true,
        );
        assert!(
            ro_app
                .active_fan_err()
                .is_some_and(|s| s.contains("MANUAL (100%)"))
        );
        ro_app.poll_snapshot();
        let ro_warns = ro_app.restore_hardware_on_exit();
        assert!(
            ro_warns
                .iter()
                .any(|w| w.contains("sudo pivolt fan set auto"))
        );
        assert!(
            ro_warns
                .iter()
                .any(|w| w.contains("sudo pivolt gov set ondemand"))
        );
    }
}
