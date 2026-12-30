use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Padding, Paragraph, Wrap};

use crate::model::{
    APP_VERSION, FanMode, HealthSeverity, PIVOLT_INSTALL_CMD, PlatformKind, PowerRail, Snapshot,
};
use crate::parsers::{
    active_curve_step, format_duration_hms, format_energy_mwh, format_freq_hz, format_usb_pd_label,
};
use crate::theme::{BRAND_GREEN, BRAND_PINK, Theme};
use crate::tui::{ActiveModal, App, MIN_DASHBOARD_H, MIN_DASHBOARD_W, ToastKind};

pub fn draw(frame: &mut Frame, app: &App) {
    let area = frame.area();
    let th = app.theme();

    if area.width < MIN_DASHBOARD_W || area.height < MIN_DASHBOARD_H {
        draw_size_notice(frame, area, th);
        return;
    }

    if let Some(err) = &app.err {
        draw_error_screen(frame, area, err, th);
        return;
    }

    let Some(snap) = app.snap.as_ref() else {
        let msg = Paragraph::new("Initializing PiVOLT telemetry...")
            .alignment(Alignment::Center)
            .style(Style::default().fg(th.cyan).add_modifier(Modifier::BOLD));
        frame.render_widget(msg, centered_rect(50, 3, area));
        return;
    };

    if area.width >= 100 {
        draw_wide(frame, area, app, snap, th);
    } else {
        draw_stacked(frame, area, app, snap, th);
    }

    match app.modal {
        ActiveModal::None => {}
        ActiveModal::Help => draw_help_modal(frame, area, app, snap, th),
        ActiveModal::QuitConfirm => draw_quit_confirm_modal(frame, area, app, snap, th),
        ActiveModal::Update => draw_update_modal(frame, area, app, th),
    }
}

fn border_color(app: &App, normal: Color, th: &Theme) -> Color {
    if app.stress.is_active() {
        th.red
    } else {
        normal
    }
}

fn panel_block<'a>(title: &'a str, border: Color, title_color: Color) -> Block<'a> {
    Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(border))
        .padding(Padding::horizontal(1))
        .title(Span::styled(
            format!(" {title} "),
            Style::default()
                .fg(title_color)
                .add_modifier(Modifier::BOLD),
        ))
}

fn draw_wide(frame: &mut Frame, area: Rect, app: &App, snap: &Snapshot, th: &Theme) {
    let caps = &snap.capabilities;
    let show_fan = caps.has_any_fan();
    let show_rails = !snap.rails.is_empty();

    let top_h = if area.height >= 28 { 8 } else { 7 };
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(top_h),
            Constraint::Min(10),
            Constraint::Length(1),
        ])
        .split(area);

    if show_fan {
        let top_cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(57), Constraint::Percentage(43)])
            .split(rows[0]);
        draw_header_panel(frame, top_cols[0], app, snap, th, true);
        draw_fan_panel(frame, top_cols[1], app, snap, th);
    } else {
        draw_header_panel(frame, rows[0], app, snap, th, true);
    }

    if show_rails {
        let bot_cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(52), Constraint::Percentage(48)])
            .split(rows[1]);
        draw_power_panel(frame, bot_cols[0], app, snap, th);
        draw_rails_panel(frame, bot_cols[1], app, snap, th);
    } else {
        draw_power_panel(frame, rows[1], app, snap, th);
    }

    draw_footer(frame, rows[2], app, snap, th);
}

fn draw_stacked(frame: &mut Frame, area: Rect, app: &App, snap: &Snapshot, th: &Theme) {
    let caps = &snap.capabilities;
    let show_fan = caps.has_any_fan();
    let show_rails = !snap.rails.is_empty();

    let mut constraints = vec![Constraint::Length(5)]; // Header
    if show_fan {
        constraints.push(Constraint::Length(5));
    }
    if show_rails {
        constraints.push(Constraint::Percentage(48));
        constraints.push(Constraint::Min(7));
    } else {
        constraints.push(Constraint::Min(10));
    }
    constraints.push(Constraint::Length(1)); // Footer

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints(constraints)
        .split(area);

    let mut idx = 0;
    draw_header_panel(frame, chunks[idx], app, snap, th, false);
    idx += 1;

    if show_fan {
        draw_fan_panel(frame, chunks[idx], app, snap, th);
        idx += 1;
    }

    draw_power_panel(frame, chunks[idx], app, snap, th);
    idx += 1;

    if show_rails {
        draw_rails_panel(frame, chunks[idx], app, snap, th);
        idx += 1;
    }

    draw_footer(frame, chunks[idx], app, snap, th);
}

fn build_badges<'a>(app: &App, snap: &Snapshot, th: &Theme) -> Vec<Span<'a>> {
    let mut spans = Vec::new();
    if snap.is_demo {
        spans.push(Span::styled(
            " DEMO ",
            Style::default()
                .bg(th.yellow)
                .fg(th.bg)
                .add_modifier(Modifier::BOLD),
        ));
        spans.push(Span::raw(" "));
    }
    if app.stress.is_active() {
        let style = if app.tick_count.is_multiple_of(2) {
            Style::default()
                .bg(th.red)
                .fg(th.bg)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default()
                .bg(th.surface)
                .fg(th.red)
                .add_modifier(Modifier::BOLD)
        };
        spans.push(Span::styled(" 🔥 STRESS ", style));
        spans.push(Span::raw(" "));
    }
    if app.paused {
        spans.push(Span::styled(
            " PAUSED ",
            Style::default()
                .bg(th.red)
                .fg(th.bg)
                .add_modifier(Modifier::BOLD),
        ));
        spans.push(Span::raw(" "));
    }
    if let Some((msg, kind)) = app.active_toast() {
        let bg = match kind {
            ToastKind::Info => th.accent,
            ToastKind::Success => th.green,
            ToastKind::Warning => th.yellow,
            ToastKind::Error => th.red,
        };
        spans.push(Span::styled(
            format!(" {msg} "),
            Style::default()
                .bg(bg)
                .fg(th.bg)
                .add_modifier(Modifier::BOLD),
        ));
        spans.push(Span::raw(" "));
    }
    if let Some(info) = &app.update_info
        && !app.update_dismissed
    {
        spans.push(Span::styled(
            format!(" ⬆ {} ", info.latest_version),
            Style::default()
                .bg(th.green)
                .fg(th.bg)
                .add_modifier(Modifier::BOLD),
        ));
        spans.push(Span::raw(" "));
    }
    spans
}

fn draw_header_panel(
    frame: &mut Frame,
    area: Rect,
    app: &App,
    snap: &Snapshot,
    th: &Theme,
    wide: bool,
) {
    let i_color = if app.tick_count.is_multiple_of(2) {
        BRAND_PINK
    } else {
        BRAND_GREEN
    };
    let brand_title = Line::from(vec![
        Span::raw(" "),
        Span::styled(
            "P",
            Style::default().fg(BRAND_PINK).add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            "i",
            Style::default().fg(i_color).add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            "VOLT",
            Style::default()
                .fg(BRAND_GREEN)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(format!(" {APP_VERSION} "), Style::default().fg(th.muted)),
    ]);

    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(border_color(app, th.border, th)))
        .padding(Padding::horizontal(1))
        .title(brand_title)
        .title_bottom(
            Line::from(vec![Span::styled(
                " picogeeks.com ",
                Style::default().fg(th.muted),
            )])
            .alignment(Alignment::Right),
        );

    let inner = block.inner(area);
    frame.render_widget(block, area);

    let mut lines: Vec<Line> = Vec::new();

    // Row 1: Host model (+ PCIe gen) + status badges
    let mut host_spans = vec![
        Span::styled(format!("{:<7}", "HOST"), Style::default().fg(th.muted)),
        Span::styled(
            snap.board_model.clone(),
            Style::default().fg(th.text).add_modifier(Modifier::BOLD),
        ),
    ];
    if let Some(pcie) = &snap.pcie_gen {
        host_spans.push(Span::styled(
            format!(" (PCIe {pcie})"),
            Style::default().fg(th.muted),
        ));
    }
    let badges = build_badges(app, snap, th);
    if !badges.is_empty() && wide {
        host_spans.push(Span::raw("  "));
        host_spans.extend(badges.clone());
    }
    lines.push(Line::from(host_spans));

    // Row 2: Temps (capability-driven: only show sensors that exist)
    if snap.capabilities.has_any_temp() {
        let mut temp_spans = vec![Span::styled(
            format!("{:<7}", "TEMP"),
            Style::default().fg(th.muted),
        )];
        let mut first = true;
        let push_sep = |v: &mut Vec<Span>, first: &mut bool| {
            if !*first {
                v.push(Span::styled(" • ", Style::default().fg(th.muted)));
            }
            *first = false;
        };
        if let Some(c) = snap.cpu_temp_c {
            push_sep(&mut temp_spans, &mut first);
            temp_spans.push(Span::styled("CPU ", Style::default().fg(th.muted)));
            temp_spans.push(Span::styled(
                format!("{c:.1}°C"),
                Style::default()
                    .fg(th.cpu_temp_color(c))
                    .add_modifier(Modifier::BOLD),
            ));
        }
        if let Some(c) = snap.pmic_temp_c {
            push_sep(&mut temp_spans, &mut first);
            temp_spans.push(Span::styled("PMIC ", Style::default().fg(th.muted)));
            temp_spans.push(Span::styled(
                format!("{c:.1}°C"),
                Style::default().fg(th.cyan).add_modifier(Modifier::BOLD),
            ));
        }
        if let Some(c) = snap.nvme_temp_c {
            push_sep(&mut temp_spans, &mut first);
            temp_spans.push(Span::styled("NVMe ", Style::default().fg(th.muted)));
            temp_spans.push(Span::styled(
                format!("{c:.1}°C"),
                Style::default()
                    .fg(th.nvme_temp_color(c))
                    .add_modifier(Modifier::BOLD),
            ));
        }
        for sensor in snap.extra_temps.iter().take(2) {
            push_sep(&mut temp_spans, &mut first);
            temp_spans.push(Span::styled(
                format!("{} ", sensor.label),
                Style::default().fg(th.muted),
            ));
            temp_spans.push(Span::styled(
                format!("{:.1}°C", sensor.temp_c),
                Style::default().fg(th.cyan).add_modifier(Modifier::BOLD),
            ));
        }
        if !first {
            lines.push(Line::from(temp_spans));
        }
    }

    // Row 3: Clocks & Governor (only if available)
    if snap.capabilities.has_any_clock() {
        let mut clk_spans = vec![Span::styled(
            format!("{:<7}", "CLOCK"),
            Style::default().fg(th.muted),
        )];
        let mut first = true;
        if let Some(hz) = snap.cpu_freq_hz {
            clk_spans.push(Span::styled("CPU ", Style::default().fg(th.muted)));
            clk_spans.push(Span::styled(
                format_freq_hz(hz),
                Style::default().fg(th.text).add_modifier(Modifier::BOLD),
            ));
            first = false;
        }
        if let Some(hz) = snap.gpu_freq_hz {
            if !first {
                clk_spans.push(Span::styled(" • ", Style::default().fg(th.muted)));
            }
            clk_spans.push(Span::styled("GPU ", Style::default().fg(th.muted)));
            clk_spans.push(Span::styled(
                format_freq_hz(hz),
                Style::default().fg(th.cyan).add_modifier(Modifier::BOLD),
            ));
            first = false;
        }
        if let Some(gov) = &snap.cpu_governor {
            if !first {
                clk_spans.push(Span::styled(" • ", Style::default().fg(th.muted)));
            }
            clk_spans.push(Span::styled("GOV ", Style::default().fg(th.muted)));
            clk_spans.push(Span::styled(
                gov.clone(),
                Style::default()
                    .fg(th.governor_color(gov))
                    .add_modifier(Modifier::BOLD),
            ));
            first = false;
        }
        if !first {
            lines.push(Line::from(clk_spans));
        }
    }

    // Row 4: Power Input (Pi 5 EXT5V + USB-PD OR Laptop/macOS Battery)
    if let Some(ext5v) = snap.ext5v_volts {
        let mut pwr_spans = vec![
            Span::styled(format!("{:<7}", "5V IN"), Style::default().fg(th.muted)),
            Span::styled(
                format!("{ext5v:.2}V"),
                Style::default()
                    .fg(th.ext5v_color(ext5v))
                    .add_modifier(Modifier::BOLD),
            ),
        ];
        if let Some(ma) = snap.max_current_ma {
            let pd = format_usb_pd_label(ma);
            if !pd.is_empty() {
                let pd_c = if ma < 5000 { th.yellow } else { th.muted };
                pwr_spans.push(Span::styled(format!(" ({pd})"), Style::default().fg(pd_c)));
            }
        }
        lines.push(Line::from(pwr_spans));
    } else if let Some(bat) = &snap.battery {
        let mut bat_spans = vec![Span::styled(
            format!("{:<7}", "POWER"),
            Style::default().fg(th.muted),
        )];
        if let Some(pct) = bat.percent {
            let c = if pct <= 15 {
                th.red
            } else if pct <= 30 {
                th.yellow
            } else {
                th.green
            };
            bat_spans.push(Span::styled(
                format!("{pct}%"),
                Style::default().fg(c).add_modifier(Modifier::BOLD),
            ));
        }
        let state = if bat.charging {
            " Charging"
        } else if bat.plugged_in {
            " AC Power"
        } else {
            " Battery"
        };
        bat_spans.push(Span::styled(state, Style::default().fg(th.muted)));
        if let Some(v) = bat.volts {
            bat_spans.push(Span::styled(
                format!(" • {v:.2}V"),
                Style::default().fg(th.cyan),
            ));
        }
        lines.push(Line::from(bat_spans));
    }

    // Row 5: Health / Thermal Pressure
    if let Some(health) = snap.health_status() {
        let hc = match health.severity {
            HealthSeverity::Healthy => th.green,
            HealthSeverity::Warning => th.yellow,
            HealthSeverity::Critical => th.red,
        };
        let mut h_spans = vec![
            Span::styled(format!("{:<7}", "STATUS"), Style::default().fg(th.muted)),
            Span::styled(
                health.summary,
                Style::default().fg(hc).add_modifier(Modifier::BOLD),
            ),
        ];
        if health.raw_flags != 0 {
            h_spans.push(Span::styled(
                format!(" (0x{:x})", health.raw_flags),
                Style::default().fg(th.muted),
            ));
        }
        lines.push(Line::from(h_spans));
    } else if let Some(tp) = &snap.thermal_pressure {
        let tc = if tp.starts_with("Nominal") {
            th.green
        } else if tp.starts_with("Fair") {
            th.yellow
        } else {
            th.red
        };
        lines.push(Line::from(vec![
            Span::styled(format!("{:<7}", "STATUS"), Style::default().fg(th.muted)),
            Span::styled(
                format!("Thermal: {tp}"),
                Style::default().fg(tc).add_modifier(Modifier::BOLD),
            ),
        ]));
    }

    // Compact stacked mode: show badges on bottom line if room permits.
    if !wide && !badges.is_empty() && lines.len() < inner.height as usize {
        lines.push(Line::from(badges));
    }

    frame.render_widget(Paragraph::new(lines), inner);
}

fn draw_fan_panel(frame: &mut Frame, area: Rect, app: &App, snap: &Snapshot, th: &Theme) {
    let block = panel_block("FAN CONTROL (PWM)", border_color(app, th.cyan, th), th.cyan);
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let mut lines: Vec<Line> = Vec::new();

    let (mode_bg, mode_txt) = match snap.fan_mode {
        FanMode::Auto => (th.green, " AUTO "),
        FanMode::Manual => (th.peach, " MANUAL "),
        FanMode::Unavailable => (th.yellow, " NO FAN "),
    };

    let mut row1 = vec![
        Span::styled("MODE ", Style::default().fg(th.muted)),
        Span::styled(
            mode_txt,
            Style::default()
                .bg(mode_bg)
                .fg(th.bg)
                .add_modifier(Modifier::BOLD),
        ),
    ];
    if let Some(rpm) = snap.fan_rpm {
        row1.push(Span::styled("  SPEED ", Style::default().fg(th.muted)));
        row1.push(Span::styled(
            format!("{rpm} RPM"),
            Style::default().fg(th.green).add_modifier(Modifier::BOLD),
        ));
    }
    if let Some(pwm) = snap.fan_pwm_pct {
        row1.push(Span::styled("  DUTY ", Style::default().fg(th.muted)));
        row1.push(Span::styled(
            format!("{pwm}%"),
            Style::default().fg(th.cyan).add_modifier(Modifier::BOLD),
        ));
    }
    lines.push(Line::from(row1));

    // Duty bar row
    if let Some(pwm) = snap.fan_pwm_pct {
        let bar_w = inner.width.saturating_sub(2) as usize;
        if bar_w >= 6 {
            let ratio = (pwm as f64 / 100.0).clamp(0.0, 1.0);
            let filled = (bar_w as f64 * ratio).round() as usize;
            let empty = bar_w.saturating_sub(filled);
            lines.push(Line::from(vec![
                Span::styled(
                    "━".repeat(filled),
                    Style::default().fg(th.cyan).add_modifier(Modifier::BOLD),
                ),
                Span::styled("─".repeat(empty), Style::default().fg(th.border)),
            ]));
        }
    }

    // Thermal curve pills (when available, e.g. Pi 5)
    if !snap.curve_steps.is_empty() {
        let active_idx = active_curve_step(
            snap.fan_mode,
            snap.capabilities.fan_pwm_read,
            snap.is_demo,
            snap.fan_pwm_pct,
            snap.cpu_temp_c,
            &snap.curve_steps,
        );
        let mut curve_spans = vec![Span::styled("CURVE ", Style::default().fg(th.muted))];
        for (i, step) in snap.curve_steps.iter().enumerate() {
            let is_active = snap.fan_mode == FanMode::Auto && active_idx == Some(i);
            let st = if is_active {
                Style::default()
                    .bg(th.cyan)
                    .fg(th.bg)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().bg(th.surface).fg(th.muted)
            };
            let compact_label = if inner.width < 46 {
                step.label.replace("°C", "")
            } else {
                step.label.clone()
            };
            curve_spans.push(Span::styled(
                format!("{compact_label}:{}%", step.duty_pct),
                st,
            ));
            curve_spans.push(Span::raw(" "));
        }
        if inner.height >= 4 {
            lines.push(Line::raw(""));
        }
        lines.push(Line::from(curve_spans));
    }

    frame.render_widget(Paragraph::new(lines), inner);
}

fn draw_power_panel(frame: &mut Frame, area: Rect, app: &App, snap: &Snapshot, th: &Theme) {
    let is_pi_scale = matches!(
        snap.capabilities.platform,
        PlatformKind::RaspberryPi5 | PlatformKind::Demo
    );
    let watts = snap.effective_total_watts();

    // If this host exposes no power sensors at all, render a clean Sensors summary instead.
    if watts.is_none() && app.trend_history.is_empty() {
        let block = panel_block(
            "SYSTEM TELEMETRY",
            border_color(app, th.accent, th),
            th.accent,
        );
        let inner = block.inner(area);
        frame.render_widget(block, area);
        let mut lines = vec![
            Line::from(Span::styled(
                "No live power counters exposed without root on this host.",
                Style::default().fg(th.muted),
            )),
            Line::raw(""),
        ];
        if let Some(c) = snap.cpu_temp_c {
            lines.push(Line::from(vec![
                Span::styled("CPU Temp: ", Style::default().fg(th.muted)),
                Span::styled(
                    format!("{c:.1}°C"),
                    Style::default()
                        .fg(th.cpu_temp_color(c))
                        .add_modifier(Modifier::BOLD),
                ),
            ]));
        }
        for s in &snap.extra_temps {
            lines.push(Line::from(vec![
                Span::styled(format!("{}: ", s.label), Style::default().fg(th.muted)),
                Span::styled(
                    format!("{:.1}°C", s.temp_c),
                    Style::default().fg(th.cyan).add_modifier(Modifier::BOLD),
                ),
            ]));
        }
        frame.render_widget(Paragraph::new(lines), inner);
        return;
    }

    let live_w = watts.unwrap_or(0.0);
    let pwr_c = th.power_color(live_w, is_pi_scale);
    let title_right = Line::from(vec![
        Span::styled(" LIVE ", Style::default().fg(th.muted)),
        Span::styled(
            format!("{live_w:.2} W "),
            Style::default().fg(pwr_c).add_modifier(Modifier::BOLD),
        ),
    ])
    .alignment(Alignment::Right);

    let block = panel_block(
        "POWER CONSUMPTION",
        border_color(app, th.accent, th),
        th.accent,
    )
    .title(title_right);
    let inner = block.inner(area);
    frame.render_widget(block, area);

    if inner.height < 2 || inner.width < 10 {
        return;
    }

    let stats_h: u16 = if inner.height >= 9 { 5 } else { 3 };
    let spark_h = inner.height.saturating_sub(stats_h);

    let sections = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(spark_h), Constraint::Length(stats_h)])
        .split(inner);

    if spark_h > 0 {
        let hist: Vec<f64> = app.trend_history.iter().copied().collect();
        let spark_lines = render_braille_sparkline(
            &hist,
            sections[0].width as usize,
            spark_h as usize,
            is_pi_scale,
            th,
        );
        frame.render_widget(Paragraph::new(spark_lines), sections[0]);
    }

    let (peak60, avg60, energy60_wh) = app.calc_60s_stats();
    let sess_avg = if app.session_samples > 0 {
        app.session_sum_w / app.session_samples as f64
    } else {
        live_w
    };
    let elapsed = format_duration_hms(app.session_start.elapsed().as_secs());

    let w = sections[1].width as usize;
    let c1 = 10usize.min(w / 3);
    let rest = w.saturating_sub(c1);
    let c2 = rest / 2;
    let c3 = rest.saturating_sub(c2);

    let mut stat_lines = Vec::new();
    if stats_h >= 5 {
        stat_lines.push(Line::from(Span::styled(
            "─".repeat(w),
            Style::default().fg(th.border),
        )));
        stat_lines.push(Line::from(vec![
            Span::styled(
                format!("{:<c1$}", "METRIC"),
                Style::default().fg(th.muted).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!("{:>c2$}", "LAST 60s"),
                Style::default().fg(th.cyan).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!("{:>c3$}", format!("SESSION {elapsed}")),
                Style::default().fg(th.accent).add_modifier(Modifier::BOLD),
            ),
        ]));
    }
    stat_lines.push(Line::from(vec![
        Span::styled(
            format!("{:<c1$}", "Peak Draw"),
            Style::default().fg(th.text),
        ),
        Span::styled(
            format!("{:>c2$}", format!("{peak60:.2} W")),
            Style::default().fg(th.red).add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!("{:>c3$}", format!("{:.2} W", app.session_peak_w)),
            Style::default().fg(th.red).add_modifier(Modifier::BOLD),
        ),
    ]));
    stat_lines.push(Line::from(vec![
        Span::styled(format!("{:<c1$}", "Avg Draw"), Style::default().fg(th.text)),
        Span::styled(
            format!("{:>c2$}", format!("{avg60:.2} W")),
            Style::default().fg(th.text).add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!("{:>c3$}", format!("{sess_avg:.2} W")),
            Style::default().fg(th.text).add_modifier(Modifier::BOLD),
        ),
    ]));
    stat_lines.push(Line::from(vec![
        Span::styled(format!("{:<c1$}", "Energy"), Style::default().fg(th.text)),
        Span::styled(
            format!("{:>c2$}", format_energy_mwh(energy60_wh * 1000.0)),
            Style::default().fg(th.yellow).add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!("{:>c3$}", format_energy_mwh(app.session_energy_wh * 1000.0)),
            Style::default().fg(th.yellow).add_modifier(Modifier::BOLD),
        ),
    ]));

    frame.render_widget(Paragraph::new(stat_lines), sections[1]);
}

/// High-resolution Braille area sparkline with accurate `lo .. lo + span` Y-axis labels
/// and clean per-column fill without right-smearing on drops.
fn render_braille_sparkline<'a>(
    history: &[f64],
    width: usize,
    height: usize,
    is_pi_scale: bool,
    th: &Theme,
) -> Vec<Line<'a>> {
    if width == 0 || height == 0 {
        return Vec::new();
    }

    let show_axis = width >= 20 && height >= 2;
    let axis_w = if show_axis { 8 } else { 0 };
    let plot_w = width.saturating_sub(axis_w).max(1);

    if history.is_empty() {
        return (0..height)
            .map(|r| {
                let mut spans = Vec::new();
                if show_axis {
                    let lbl = if r == height - 1 {
                        "  0.0W ┤"
                    } else {
                        "       │"
                    };
                    spans.push(Span::styled(lbl, Style::default().fg(th.muted)));
                }
                if r == height - 1 {
                    spans.push(Span::styled(
                        "─".repeat(plot_w),
                        Style::default().fg(th.muted),
                    ));
                }
                Line::from(spans)
            })
            .collect();
    }

    let dot_w = plot_w * 2;
    let dot_h = height * 4;
    let slice = if history.len() > dot_w {
        &history[history.len() - dot_w..]
    } else {
        history
    };

    let mut lo = slice[0];
    let mut hi = slice[0];
    for &v in slice {
        if v < lo {
            lo = v;
        }
        if v > hi {
            hi = v;
        }
    }
    let span = (hi - lo).max(0.4);
    let hi_axis = lo + span;

    let start_x = dot_w - slice.len();
    let braille_bits: [[u8; 2]; 4] = [[0x01, 0x08], [0x02, 0x10], [0x04, 0x20], [0x40, 0x80]];

    let mut cells = vec![vec![0u8; plot_w]; height];
    for (i, &val) in slice.iter().enumerate() {
        let norm = ((val - lo) / span).clamp(0.0, 1.0);
        let y_top = (norm * (dot_h - 1) as f64).round() as usize;
        let x = start_x + i;
        let cell_col = x / 2;
        let sub_col = x % 2;
        for y_from_bottom in 0..=y_top {
            let y_from_top = dot_h - 1 - y_from_bottom;
            let cell_row = y_from_top / 4;
            let sub_row = y_from_top % 4;
            cells[cell_row][cell_col] |= braille_bits[sub_row][sub_col];
        }
    }

    let row_color = |r: usize| -> Color {
        if height == 1 {
            return th.power_color(*slice.last().unwrap_or(&0.0), is_pi_scale);
        }
        let frac = (height - 1 - r) as f64 / (height - 1) as f64;
        let row_w = lo + span * frac;
        let (warn, high) = if is_pi_scale {
            (5.5, 9.0)
        } else {
            (20.0, 45.0)
        };
        if row_w >= high || frac >= 0.85 {
            th.red
        } else if row_w >= warn || frac >= 0.55 {
            th.yellow
        } else if frac >= 0.25 {
            th.green
        } else {
            th.cyan
        }
    };

    (0..height)
        .map(|r| {
            let mut spans = Vec::new();
            if show_axis {
                let axis = if r == 0 {
                    format!("{hi_axis:5.1}W ┤")
                } else if r == height - 1 {
                    format!("{lo:5.1}W ┤")
                } else {
                    "       │".to_string()
                };
                spans.push(Span::styled(axis, Style::default().fg(th.muted)));
            }
            let mut row_str = String::with_capacity(plot_w * 3);
            for &mask in &cells[r] {
                if mask == 0 {
                    row_str.push(' ');
                } else {
                    row_str.push(char::from_u32(0x2800 + mask as u32).unwrap_or(' '));
                }
            }
            spans.push(Span::styled(row_str, Style::default().fg(row_color(r))));
            Line::from(spans)
        })
        .collect()
}

fn sorted_rails(snap: &Snapshot, by_watts: bool) -> Vec<PowerRail> {
    let mut rails = snap.rails.clone();
    if by_watts {
        rails.sort_by(|a, b| {
            b.watts
                .total_cmp(&a.watts)
                .then_with(|| a.name.cmp(&b.name))
        });
    } else {
        rails.sort_by(|a, b| a.label.cmp(&b.label));
    }
    rails
}

fn draw_rails_panel(frame: &mut Frame, area: Rect, app: &App, snap: &Snapshot, th: &Theme) {
    let rails = sorted_rails(snap, app.sort_by_watts);
    let total = snap.effective_total_watts().unwrap_or(0.0);
    let title = if matches!(
        snap.capabilities.platform,
        PlatformKind::RaspberryPi5 | PlatformKind::Demo
    ) {
        "PMIC POWER RAILS"
    } else {
        "POWER RAILS / DOMAINS"
    };

    let block = panel_block(title, border_color(app, th.primary, th), th.primary);
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let w = inner.width as usize;
    let h = inner.height as usize;
    if w < 16 || h == 0 {
        return;
    }

    let has_va = rails.iter().any(|r| r.volts.is_some() || r.amps.is_some());
    let show_both = has_va && w >= 60;
    let show_va_only = has_va && !show_both && app.show_rail_va;
    let rail_colors = th.rail_colors();

    let mut lines: Vec<Line> = Vec::new();
    let show_header = h >= rails.len().min(6) + 2;
    let label_w = if show_both {
        18
    } else if w >= 42 {
        20
    } else {
        14
    };

    if show_header {
        let hdr = if show_both {
            format!(
                "{:<label_w$} {:>6} {:>6} {:>6} {:>6}  {}",
                "SUBSYSTEM", "WATTS", "SHARE", "VOLTS", "AMPS", "LOAD"
            )
        } else if show_va_only {
            format!(
                "{:<label_w$} {:>6} {:>6}  {}",
                "SUBSYSTEM", "VOLTS", "AMPS", "LOAD"
            )
        } else {
            format!(
                "{:<label_w$} {:>6} {:>6}  {}",
                "SUBSYSTEM", "WATTS", "SHARE", "LOAD"
            )
        };
        lines.push(Line::from(Span::styled(
            hdr,
            Style::default().fg(th.muted).add_modifier(Modifier::BOLD),
        )));
    }

    let cap = h.saturating_sub(usize::from(show_header));
    let visible = rails.len().min(cap);
    let metric_cols = if show_both { 29 } else { 15 };
    let bar_w = w.saturating_sub(label_w + metric_cols + 2).min(18);

    for (i, r) in rails.iter().take(visible).enumerate() {
        let c = rail_colors[i % rail_colors.len()];
        let share = if total > 0.0 {
            (r.watts / total).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let mut lbl = r.label.clone();
        if lbl.chars().count() > label_w {
            lbl = lbl
                .chars()
                .take(label_w.saturating_sub(1))
                .collect::<String>()
                + "…";
        }

        let mut spans = vec![Span::styled(
            format!("{lbl:<label_w$}"),
            Style::default().fg(c).add_modifier(Modifier::BOLD),
        )];

        if show_both {
            let v_s = r
                .volts
                .map(|v| format!("{v:.2}V"))
                .unwrap_or_else(|| "  —  ".to_string());
            let a_s = r
                .amps
                .map(|a| format!("{a:.2}A"))
                .unwrap_or_else(|| "  —  ".to_string());
            spans.push(Span::styled(
                format!(" {:>5.2}W", r.watts),
                Style::default().fg(th.text).add_modifier(Modifier::BOLD),
            ));
            spans.push(Span::styled(
                format!(" {:>5.1}%", share * 100.0),
                Style::default().fg(th.muted),
            ));
            spans.push(Span::styled(
                format!(" {v_s:>6}"),
                Style::default().fg(th.cyan),
            ));
            spans.push(Span::styled(
                format!(" {a_s:>6}"),
                Style::default().fg(th.yellow),
            ));
        } else if show_va_only {
            let v_s = r
                .volts
                .map(|v| format!("{v:.2}V"))
                .unwrap_or_else(|| "  —  ".to_string());
            let a_s = r
                .amps
                .map(|a| format!("{a:.2}A"))
                .unwrap_or_else(|| "  —  ".to_string());
            spans.push(Span::styled(
                format!(" {v_s:>6}"),
                Style::default().fg(th.cyan).add_modifier(Modifier::BOLD),
            ));
            spans.push(Span::styled(
                format!(" {a_s:>6}"),
                Style::default().fg(th.yellow).add_modifier(Modifier::BOLD),
            ));
        } else {
            spans.push(Span::styled(
                format!(" {:>5.2}W", r.watts),
                Style::default().fg(th.text).add_modifier(Modifier::BOLD),
            ));
            spans.push(Span::styled(
                format!(" {:>5.1}%", share * 100.0),
                Style::default().fg(th.muted),
            ));
        }

        if bar_w >= 3 {
            let filled = (bar_w as f64 * share).round() as usize;
            let empty = bar_w.saturating_sub(filled);
            spans.push(Span::raw("  "));
            spans.push(Span::styled(
                "━".repeat(filled),
                Style::default().fg(c).add_modifier(Modifier::BOLD),
            ));
            spans.push(Span::styled(
                "─".repeat(empty),
                Style::default().fg(th.border),
            ));
        }

        lines.push(Line::from(spans));
    }

    frame.render_widget(Paragraph::new(lines), inner);
}

fn draw_footer(frame: &mut Frame, area: Rect, app: &App, snap: &Snapshot, th: &Theme) {
    let caps = &snap.capabilities;
    let mut items: Vec<(&str, String, Color)> = vec![("Q", "Quit".to_string(), th.red)];

    if caps.fan_pwm_write {
        items.push(("M", "Fan".to_string(), th.green));
        items.push(("+/-", "PWM".to_string(), th.peach));
    }
    items.push(("B", "Stress".to_string(), th.peach));
    if caps.cpu_governor {
        let g = snap.cpu_governor.as_deref().unwrap_or("Gov");
        items.push(("G", format!("Gov:{g}"), th.governor_color(g)));
    }
    if !snap.rails.is_empty() {
        let sort_lbl = if app.sort_by_watts { "W" } else { "Name" };
        items.push(("S", format!("Sort:{sort_lbl}"), th.primary));
    }
    if caps.rail_va {
        items.push(("V", "V/A".to_string(), th.cyan));
    }
    items.push(("T", "Theme".to_string(), th.accent));
    items.push(("P", "Pause".to_string(), th.yellow));
    items.push(("R", "Reset".to_string(), th.cyan));
    if app.has_visible_update() {
        items.push(("U", "Update".to_string(), th.green));
    }
    items.push(("?", "Help".to_string(), th.muted));

    let max_w = area.width as usize;
    let mut used = 1usize;
    let mut spans = vec![Span::raw(" ")];

    for (key, desc, color) in items {
        let need = key.len() + 2 + 1 + desc.len() + 2;
        if used + need > max_w {
            continue;
        }
        spans.push(Span::styled(
            format!("[{key}]"),
            Style::default().fg(color).add_modifier(Modifier::BOLD),
        ));
        spans.push(Span::styled(
            format!(" {desc}  "),
            Style::default().fg(th.text),
        ));
        used += need;
    }

    frame.render_widget(Paragraph::new(Line::from(spans)), area);
}

fn draw_size_notice(frame: &mut Frame, area: Rect, th: &Theme) {
    let w_c = if area.width < MIN_DASHBOARD_W {
        th.red
    } else {
        th.green
    };
    let h_c = if area.height < MIN_DASHBOARD_H {
        th.red
    } else {
        th.green
    };
    let lines = vec![
        Line::from(Span::styled(
            "Terminal size too small:",
            Style::default().fg(th.text).add_modifier(Modifier::BOLD),
        )),
        Line::from(vec![
            Span::styled("Width = ", Style::default().fg(th.text)),
            Span::styled(
                area.width.to_string(),
                Style::default().fg(w_c).add_modifier(Modifier::BOLD),
            ),
            Span::styled("  Height = ", Style::default().fg(th.text)),
            Span::styled(
                area.height.to_string(),
                Style::default().fg(h_c).add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::raw(""),
        Line::from(Span::styled(
            format!("Needed: Width = {MIN_DASHBOARD_W}  Height = {MIN_DASHBOARD_H}"),
            Style::default().fg(th.muted),
        )),
    ];
    let p = Paragraph::new(lines).alignment(Alignment::Center);
    frame.render_widget(p, centered_rect(area.width.min(50), 5, area));
}

fn draw_error_screen(frame: &mut Frame, area: Rect, err: &str, th: &Theme) {
    let modal = centered_rect(area.width.saturating_sub(6).min(72), 9, area);
    frame.render_widget(Clear, modal);
    let block = panel_block("TELEMETRY ERROR", th.red, th.red);
    let inner = block.inner(modal);
    frame.render_widget(block, modal);

    let lines = vec![
        Line::from(Span::styled(
            err.to_string(),
            Style::default().fg(th.red).add_modifier(Modifier::BOLD),
        )),
        Line::raw(""),
        Line::from(Span::styled(
            "On Raspberry Pi 5, ensure your user is in the 'video' group (access to /dev/vcio) or run with sudo.",
            Style::default().fg(th.text),
        )),
        Line::raw(""),
        Line::from(vec![
            Span::styled(
                "[R] Retry   ",
                Style::default().fg(th.cyan).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                "[Q] Quit",
                Style::default().fg(th.red).add_modifier(Modifier::BOLD),
            ),
        ]),
    ];
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: true }), inner);
}

fn draw_help_modal(frame: &mut Frame, area: Rect, app: &App, snap: &Snapshot, th: &Theme) {
    let caps = &snap.capabilities;
    let mut rows: Vec<(&str, &str)> = vec![
        ("Q / Ctrl+C", "Quit (prompts if fan/governor modified)"),
        ("B", "Toggle built-in CPU stress test"),
        ("T", "Cycle color theme (6 built-in themes)"),
        ("P", "Pause / resume telemetry polling"),
        ("R", "Reset session peak, average, energy & graph"),
    ];
    if caps.fan_pwm_write {
        rows.push(("M", "Toggle fan control between AUTO and MANUAL"));
        rows.push(("+ / -", "Adjust manual fan PWM duty by ±5%"));
    }
    if caps.cpu_governor {
        rows.push(("G", "Cycle CPU scaling governor"));
    }
    if !snap.rails.is_empty() {
        rows.push(("S", "Toggle power rail sort order (Watts / Name)"));
    }
    if caps.rail_va {
        rows.push(("V", "Toggle rails view between W/% and V/A"));
    }
    if app.has_visible_update() {
        rows.push(("U", "Open PiVOLT update dialog"));
    }
    rows.push(("? / Esc", "Close this help dialog"));

    let h = (rows.len() as u16 + 5).min(area.height.saturating_sub(2));
    let w = area.width.saturating_sub(6).min(64);
    let modal = centered_rect(w, h, area);
    frame.render_widget(Clear, modal);

    let block = panel_block("PiVOLT Keybindings", th.primary, th.primary);
    let inner = block.inner(modal);
    frame.render_widget(block, modal);

    let mut lines = vec![Line::from(Span::styled(
        format!(
            "Platform: {}  •  {}",
            caps.platform.display_name(),
            APP_VERSION
        ),
        Style::default().fg(th.muted),
    ))];
    lines.push(Line::raw(""));
    for (k, desc) in rows {
        lines.push(Line::from(vec![
            Span::styled(
                format!("{k:<12}"),
                Style::default().fg(th.cyan).add_modifier(Modifier::BOLD),
            ),
            Span::styled(desc, Style::default().fg(th.text)),
        ]));
    }
    frame.render_widget(Paragraph::new(lines), inner);
}

fn draw_quit_confirm_modal(frame: &mut Frame, area: Rect, app: &App, snap: &Snapshot, th: &Theme) {
    let (fan_mode, manual_pwm) = app.backend.fan_state();
    let fan_manual = snap.capabilities.fan_pwm_write && fan_mode == FanMode::Manual;
    let (gov_mod, init_gov, cur_gov) = app.backend.governor_modified();
    let def_gov = app.backend.default_governor();
    let cur_g = cur_gov.as_deref().unwrap_or("current");
    let restore_gov_target = if init_gov.is_some() && init_gov != cur_gov {
        init_gov.as_deref().unwrap_or("default")
    } else {
        def_gov.as_deref().unwrap_or("default")
    };

    let (title, body, restore_lbl, keep_lbl) = match (fan_manual, gov_mod) {
        (true, true) => (
            "⚠ Manual Fan & CPU Governor Active",
            format!(
                "Fan is locked in MANUAL at {manual_pwm}% PWM.\nCPU Governor is '{cur_g}'.\n\nHow would you like to exit?"
            ),
            format!(
                "[A]/[Enter]  Restore AUTO fan & {restore_gov_target} governor & quit (Recommended)"
            ),
            format!("[K]/[M]      Keep MANUAL ({manual_pwm}%) & {cur_g} governor & quit"),
        ),
        (false, true) => (
            "⚠ Non-Default CPU Governor Active",
            format!(
                "CPU Governor is '{cur_g}'. Keeping it will persist after PiVOLT exits.\n\nHow would you like to exit?"
            ),
            format!("[A]/[Enter]  Restore {restore_gov_target} governor & quit (Recommended)"),
            format!("[K]/[M]      Keep current ({cur_g}) governor & quit"),
        ),
        _ => (
            "⚠ Manual Fan Mode Active",
            format!(
                "Fan is locked in MANUAL at {manual_pwm}% PWM.\nLeaving MANUAL active disables automatic thermal control after exit.\n\nHow would you like to exit?"
            ),
            "[A]/[Enter]  Restore AUTO thermal curve & quit (Recommended)".to_string(),
            format!("[M]/[K]      Keep MANUAL ({manual_pwm}% PWM) & quit"),
        ),
    };

    let modal = centered_rect(area.width.saturating_sub(4).min(74), 13, area);
    frame.render_widget(Clear, modal);
    let block = panel_block(title, th.peach, th.peach);
    let inner = block.inner(modal);
    frame.render_widget(block, modal);

    let mut lines: Vec<Line> = body
        .lines()
        .map(|l| Line::from(Span::styled(l.to_string(), Style::default().fg(th.text))))
        .collect();
    lines.push(Line::raw(""));
    lines.push(Line::from(Span::styled(
        restore_lbl,
        Style::default().fg(th.green).add_modifier(Modifier::BOLD),
    )));
    if gov_mod && app.backend.has_governor("ondemand") && restore_gov_target != "ondemand" {
        lines.push(Line::from(Span::styled(
            "[O]          Reset to ondemand (Pi default) & quit",
            Style::default().fg(th.cyan).add_modifier(Modifier::BOLD),
        )));
    }
    lines.push(Line::from(Span::styled(
        keep_lbl,
        Style::default().fg(th.peach).add_modifier(Modifier::BOLD),
    )));
    lines.push(Line::from(Span::styled(
        "[Esc]        Cancel and return to dashboard",
        Style::default().fg(th.muted),
    )));

    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: true }), inner);
}

fn draw_update_modal(frame: &mut Frame, area: Rect, app: &App, th: &Theme) {
    let Some(info) = app.update_info.as_ref() else {
        return;
    };
    let w = area.width.saturating_sub(4).min(84);
    let h = if app.update_copied { 13 } else { 12 };
    let modal = centered_rect(w, h, area);
    frame.render_widget(Clear, modal);

    let block = panel_block("⬆ PiVOLT Update Available", th.green, th.green);
    let inner = block.inner(modal);
    frame.render_widget(block, modal);

    let mut lines = vec![
        Line::from(vec![
            Span::styled("Current: ", Style::default().fg(th.muted)),
            Span::styled(
                APP_VERSION,
                Style::default().fg(th.text).add_modifier(Modifier::BOLD),
            ),
            Span::styled("  →  Latest: ", Style::default().fg(th.muted)),
            Span::styled(
                info.latest_version.clone(),
                Style::default().fg(th.green).add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::raw(""),
        Line::from(Span::styled(
            "Update using the installer:",
            Style::default().fg(th.text),
        )),
        Line::from(Span::styled(
            PIVOLT_INSTALL_CMD,
            Style::default().fg(th.cyan).add_modifier(Modifier::BOLD),
        )),
    ];
    if app.update_copied {
        lines.push(Line::from(Span::styled(
            "✓ Copied command to clipboard",
            Style::default().fg(th.green).add_modifier(Modifier::BOLD),
        )));
    }
    lines.push(Line::raw(""));
    lines.push(Line::from(Span::styled(
        "Release notes:",
        Style::default().fg(th.text),
    )));
    lines.push(Line::from(Span::styled(
        info.release_url.clone(),
        Style::default()
            .fg(th.accent)
            .add_modifier(Modifier::UNDERLINED),
    )));
    lines.push(Line::raw(""));
    lines.push(Line::from(vec![
        Span::styled(
            "[C] Copy  ",
            Style::default().fg(th.green).add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            "[O] Open  ",
            Style::default().fg(th.cyan).add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            "[D] Dismiss  ",
            Style::default().fg(th.yellow).add_modifier(Modifier::BOLD),
        ),
        Span::styled("[Esc] Close", Style::default().fg(th.muted)),
    ]));

    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), inner);
}

fn centered_rect(width: u16, height: u16, area: Rect) -> Rect {
    let w = width.min(area.width);
    let h = height.min(area.height);
    let x = area.x + (area.width.saturating_sub(w)) / 2;
    let y = area.y + (area.height.saturating_sub(h)) / 2;
    Rect::new(x, y, w, h)
}
