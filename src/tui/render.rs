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

const LOGO_WIDTH: usize = 42;
const LOGO_ART: [&str; 4] = [
    r" ______ __ ___ ___ _______ _____  _______ ",
    r"|   __ \__|   |   |       |     ||_     _|",
    r"|    __/  |   |   |   -   |       ||   |  ",
    r"|___|  |__|\_____/|_______|_______||___|  ",
];
const LOGO_SPANS: [usize; 7] = [0, 8, 11, 19, 27, 35, 42];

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

fn plain_panel_block(border: Color) -> Block<'static> {
    Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(border))
        .padding(Padding::horizontal(1))
}

fn modal_block<'a>(title: &'a str, border: Color, title_color: Color) -> Block<'a> {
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
    // Sleek outer dashboard frame (matching v0.6.1 wide aesthetic).
    let outer = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(border_color(app, th.border, th)))
        .padding(Padding::horizontal(1));
    let usable = outer.inner(area);
    frame.render_widget(outer, area);

    let caps = &snap.capabilities;
    let show_fan = caps.has_any_fan();
    let show_rails = !snap.rails.is_empty();

    let left_w = ((usable.width as usize * 55) / 100)
        .max(46)
        .min(usable.width.saturating_sub(41) as usize) as u16;
    let header_w = if show_fan { left_w } else { usable.width };
    let header_inner_w = header_w.saturating_sub(4) as usize;

    // 7 outer rows = 5 inner rows (4-line ASCII wordmark + meta/badges row beside 5 vitals rows).
    // If side-by-side vitals don't fit next to the logo, allow 8 outer rows so inline vitals fit below.
    let top_want: u16 = if header_inner_w >= LOGO_WIDTH + 3 + 18 {
        7
    } else if header_inner_w >= LOGO_WIDTH {
        8
    } else {
        6
    };
    let gap: u16 = if usable.height >= top_want + 10 { 1 } else { 0 };
    let top_h = top_want.min(usable.height.saturating_sub(8 + gap)).max(5);

    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(top_h),
            Constraint::Min(7),
            Constraint::Length(gap),
            Constraint::Length(1),
        ])
        .split(usable);

    if show_fan {
        let top_cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([
                Constraint::Length(left_w),
                Constraint::Length(1),
                Constraint::Min(38),
            ])
            .split(rows[0]);
        draw_header_panel(frame, top_cols[0], app, snap, th);
        draw_fan_panel(frame, top_cols[2], app, snap, th, false);
    } else {
        draw_header_panel(frame, rows[0], app, snap, th);
    }

    if show_rails {
        let bot_cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([
                Constraint::Length(left_w),
                Constraint::Length(1),
                Constraint::Min(38),
            ])
            .split(rows[1]);
        draw_power_panel(frame, bot_cols[0], app, snap, th, false);
        draw_rails_panel(frame, bot_cols[2], app, snap, th, false);
    } else {
        draw_power_panel(frame, rows[1], app, snap, th, false);
    }

    draw_footer(frame, rows[3], app, snap, th, 0);
}

fn draw_stacked(frame: &mut Frame, area: Rect, app: &App, snap: &Snapshot, th: &Theme) {
    let caps = &snap.capabilities;
    let show_fan = caps.has_any_fan();
    let show_rails = !snap.rails.is_empty();

    let mut constraints = vec![Constraint::Length(5)]; // Compact header (3 inner lines: brand, vitals, board)
    if show_fan {
        constraints.push(Constraint::Length(5)); // Fan (3 inner lines: title, mode/rpm/bar, curve)
    }
    if show_rails {
        constraints.push(Constraint::Percentage(46));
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
    draw_header_panel(frame, chunks[idx], app, snap, th);
    idx += 1;

    if show_fan {
        draw_fan_panel(frame, chunks[idx], app, snap, th, true);
        idx += 1;
    }

    draw_power_panel(frame, chunks[idx], app, snap, th, true);
    idx += 1;

    if show_rails {
        draw_rails_panel(frame, chunks[idx], app, snap, th, true);
        idx += 1;
    }

    draw_footer(frame, chunks[idx], app, snap, th, 2);
}

fn build_logo_lines(tick_count: u64) -> Vec<Line<'static>> {
    let i_color = if tick_count.is_multiple_of(2) {
        BRAND_PINK
    } else {
        BRAND_GREEN
    };
    let pi_st = Style::default().fg(BRAND_PINK).add_modifier(Modifier::BOLD);
    let i_st = Style::default().fg(i_color).add_modifier(Modifier::BOLD);
    let volt_st = Style::default()
        .fg(BRAND_GREEN)
        .add_modifier(Modifier::BOLD);
    let styles = [pi_st, i_st, volt_st, volt_st, volt_st, volt_st];

    LOGO_ART
        .iter()
        .map(|row| {
            let mut spans = Vec::with_capacity(6);
            for (idx, st) in styles.iter().enumerate() {
                spans.push(Span::styled(
                    &row[LOGO_SPANS[idx]..LOGO_SPANS[idx + 1]],
                    *st,
                ));
            }
            Line::from(spans)
        })
        .collect()
}

fn build_badge_spans(app: &App, snap: &Snapshot, th: &Theme) -> (Vec<Span<'static>>, usize) {
    let mut spans = Vec::new();
    let mut width = 0usize;
    let push_pill =
        |spans: &mut Vec<Span<'static>>, width: &mut usize, text: String, bg: Color, fg: Color| {
            if !spans.is_empty() {
                spans.push(Span::raw(" "));
                *width += 1;
            }
            let padded = format!(" {text} ");
            *width += display_width(&padded);
            spans.push(Span::styled(
                padded,
                Style::default().bg(bg).fg(fg).add_modifier(Modifier::BOLD),
            ));
        };

    if snap.is_demo {
        push_pill(&mut spans, &mut width, "DEMO".to_string(), th.yellow, th.bg);
    }
    if app.stress.is_active() {
        let (bg, fg) = if app.tick_count.is_multiple_of(2) {
            (th.red, th.bg)
        } else {
            (th.surface, th.red)
        };
        push_pill(&mut spans, &mut width, "🔥 STRESS TEST".to_string(), bg, fg);
    }
    if app.paused {
        push_pill(&mut spans, &mut width, "PAUSED".to_string(), th.red, th.bg);
    }
    if let Some((msg, kind)) = app.active_toast() {
        let bg = match kind {
            ToastKind::Info => th.accent,
            ToastKind::Success => th.green,
            ToastKind::Warning => th.yellow,
            ToastKind::Error => th.red,
        };
        push_pill(&mut spans, &mut width, msg.to_string(), bg, th.bg);
    }
    if let Some(info) = &app.update_info
        && !app.update_dismissed
    {
        push_pill(
            &mut spans,
            &mut width,
            format!("⬆ {}", info.latest_version),
            th.green,
            th.bg,
        );
    }
    (spans, width)
}

fn build_meta_or_badge_row(
    app: &App,
    snap: &Snapshot,
    target_w: usize,
    th: &Theme,
) -> Line<'static> {
    let ver_span = Span::styled(
        APP_VERSION,
        Style::default().fg(th.muted).add_modifier(Modifier::BOLD),
    );
    let ver_w = APP_VERSION.len();

    let (badges, badge_w) = build_badge_spans(app, snap, th);
    if !badges.is_empty() {
        let mut spans = badges;
        if badge_w + 1 + ver_w <= target_w {
            spans.push(Span::raw(" ".repeat(target_w - badge_w - ver_w)));
            spans.push(ver_span);
        }
        return Line::from(spans);
    }

    // Default attribution line aligned under the 42-col wordmark.
    let attr_w = "Made with ♡ by picogeeks.com".chars().count();
    let gap = target_w.saturating_sub(attr_w + ver_w).max(1);
    Line::from(vec![
        Span::styled("Made with ", Style::default().fg(th.muted)),
        Span::styled(
            "♡",
            Style::default().fg(BRAND_PINK).add_modifier(Modifier::BOLD),
        ),
        Span::styled(" by ", Style::default().fg(th.muted)),
        Span::styled(
            "picogeeks.com",
            Style::default().fg(th.text).add_modifier(Modifier::BOLD),
        ),
        Span::raw(" ".repeat(gap)),
        ver_span,
    ])
}

fn build_vitals_column(snap: &Snapshot, col_w: usize, th: &Theme) -> Vec<Line<'static>> {
    let label_w: usize = if col_w < 18 { 6 } else { 7 };
    let val_w = col_w.saturating_sub(label_w).max(1);
    let mut rows: Vec<Line<'static>> = Vec::new();

    // 1. BOARD (+ PCIe Gen)
    let mut board_spans = vec![Span::styled(
        format!("{:<label_w$}", "BOARD"),
        Style::default().fg(th.muted),
    )];
    if let Some(pcie) = &snap.pcie_gen {
        let tag = if val_w < 34 {
            format!(" ({pcie})")
        } else {
            format!(" (PCIe {pcie})")
        };
        let max_name = val_w.saturating_sub(tag.len()).max(4);
        board_spans.push(Span::styled(
            truncate_chars(&snap.board_model, max_name),
            Style::default().fg(th.text).add_modifier(Modifier::BOLD),
        ));
        board_spans.push(Span::styled(tag, Style::default().fg(th.muted)));
    } else {
        board_spans.push(Span::styled(
            truncate_chars(&snap.board_model, val_w),
            Style::default().fg(th.text).add_modifier(Modifier::BOLD),
        ));
    }
    rows.push(Line::from(board_spans));

    // 2. TEMP (only sensors available on this host)
    if snap.capabilities.has_any_temp() {
        let mut spans = vec![Span::styled(
            format!("{:<label_w$}", "TEMP"),
            Style::default().fg(th.muted),
        )];
        if snap.cpu_temp_c.is_some()
            && snap.pmic_temp_c.is_some()
            && snap.nvme_temp_c.is_some()
            && val_w < 34
        {
            let c = snap.cpu_temp_c.unwrap_or(0.0);
            let p = snap.pmic_temp_c.unwrap_or(0.0);
            let n = snap.nvme_temp_c.unwrap_or(0.0);
            if val_w < 22 {
                spans.push(Span::styled("C", Style::default().fg(th.muted)));
                spans.push(Span::styled(
                    format!("{c:.0}°"),
                    Style::default()
                        .fg(th.cpu_temp_color(c))
                        .add_modifier(Modifier::BOLD),
                ));
                spans.push(Span::styled(" P", Style::default().fg(th.muted)));
                spans.push(Span::styled(
                    format!("{p:.0}°"),
                    Style::default().fg(th.cyan).add_modifier(Modifier::BOLD),
                ));
                spans.push(Span::styled(" N", Style::default().fg(th.muted)));
                spans.push(Span::styled(
                    format!("{n:.0}°"),
                    Style::default()
                        .fg(th.nvme_temp_color(n))
                        .add_modifier(Modifier::BOLD),
                ));
            } else {
                spans.push(Span::styled(
                    format!("{c:.0}°"),
                    Style::default()
                        .fg(th.cpu_temp_color(c))
                        .add_modifier(Modifier::BOLD),
                ));
                spans.push(Span::styled("/", Style::default().fg(th.muted)));
                spans.push(Span::styled(
                    format!("{p:.0}°"),
                    Style::default().fg(th.cyan).add_modifier(Modifier::BOLD),
                ));
                spans.push(Span::styled(" • NVMe ", Style::default().fg(th.muted)));
                spans.push(Span::styled(
                    format!("{n:.0}°C"),
                    Style::default()
                        .fg(th.nvme_temp_color(n))
                        .add_modifier(Modifier::BOLD),
                ));
            }
            rows.push(Line::from(spans));
        } else {
            let mut any = false;
            let sep = |spans: &mut Vec<Span<'static>>, any: &mut bool| {
                if *any {
                    spans.push(Span::styled(" • ", Style::default().fg(th.muted)));
                }
                *any = true;
            };
            if let Some(c) = snap.cpu_temp_c {
                sep(&mut spans, &mut any);
                if val_w >= 24 {
                    spans.push(Span::styled("CPU ", Style::default().fg(th.muted)));
                }
                spans.push(Span::styled(
                    format!("{c:.1}°C"),
                    Style::default()
                        .fg(th.cpu_temp_color(c))
                        .add_modifier(Modifier::BOLD),
                ));
            }
            if let Some(p) = snap.pmic_temp_c {
                sep(&mut spans, &mut any);
                spans.push(Span::styled("PMIC ", Style::default().fg(th.muted)));
                spans.push(Span::styled(
                    format!("{p:.1}°C"),
                    Style::default().fg(th.cyan).add_modifier(Modifier::BOLD),
                ));
            }
            if let Some(n) = snap.nvme_temp_c {
                sep(&mut spans, &mut any);
                spans.push(Span::styled("NVMe ", Style::default().fg(th.muted)));
                spans.push(Span::styled(
                    format!("{n:.1}°C"),
                    Style::default()
                        .fg(th.nvme_temp_color(n))
                        .add_modifier(Modifier::BOLD),
                ));
            }
            for sensor in snap.extra_temps.iter().take(2) {
                sep(&mut spans, &mut any);
                spans.push(Span::styled(
                    format!("{} ", sensor.label),
                    Style::default().fg(th.muted),
                ));
                spans.push(Span::styled(
                    format!("{:.1}°C", sensor.temp_c),
                    Style::default().fg(th.cyan).add_modifier(Modifier::BOLD),
                ));
            }
            if any {
                rows.push(Line::from(spans));
            }
        }
    }

    // 3. FREQ (only clocks available on this host)
    if snap.cpu_freq_hz.is_some() || snap.gpu_freq_hz.is_some() {
        let mut spans = vec![Span::styled(
            format!("{:<label_w$}", "FREQ"),
            Style::default().fg(th.muted),
        )];
        let compact_freq = |hz: u64| -> String {
            let s = format_freq_hz(hz).replace(' ', "");
            if val_w < 26 {
                s.trim_end_matches("Hz").to_string()
            } else {
                s
            }
        };
        let show_prefixes = val_w >= 22;
        let mut any = false;
        if let Some(hz) = snap.cpu_freq_hz {
            if show_prefixes {
                spans.push(Span::styled("CPU ", Style::default().fg(th.muted)));
            }
            spans.push(Span::styled(
                compact_freq(hz),
                Style::default().fg(th.text).add_modifier(Modifier::BOLD),
            ));
            if val_w >= 36
                && matches!(
                    snap.capabilities.platform,
                    PlatformKind::RaspberryPi5 | PlatformKind::Demo
                )
            {
                spans.push(Span::styled(" (ARM)", Style::default().fg(th.muted)));
            }
            any = true;
        }
        if let Some(hz) = snap.gpu_freq_hz {
            if any {
                spans.push(Span::styled(" • ", Style::default().fg(th.muted)));
            }
            if show_prefixes {
                spans.push(Span::styled("GPU ", Style::default().fg(th.muted)));
            }
            spans.push(Span::styled(
                compact_freq(hz),
                Style::default().fg(th.cyan).add_modifier(Modifier::BOLD),
            ));
            if val_w >= 36
                && matches!(
                    snap.capabilities.platform,
                    PlatformKind::RaspberryPi5 | PlatformKind::Demo
                )
            {
                spans.push(Span::styled(" (V3D)", Style::default().fg(th.muted)));
            }
        }
        rows.push(Line::from(spans));
    }

    // 4. 5V IN (Pi 5) or POWER/BATTERY (laptop/macOS)
    if let Some(ext5v) = snap.ext5v_volts {
        let mut spans = vec![
            Span::styled(
                format!("{:<label_w$}", "5V IN"),
                Style::default().fg(th.muted),
            ),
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
                spans.push(Span::styled(format!(" ({pd})"), Style::default().fg(pd_c)));
            }
        }
        rows.push(Line::from(spans));
    } else if let Some(bat) = &snap.battery {
        let mut spans = vec![Span::styled(
            format!("{:<label_w$}", "POWER"),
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
            spans.push(Span::styled(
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
        spans.push(Span::styled(state, Style::default().fg(th.muted)));
        if let Some(v) = bat.volts {
            spans.push(Span::styled(
                format!(" • {v:.2}V"),
                Style::default().fg(th.cyan),
            ));
        }
        rows.push(Line::from(spans));
    }

    // 5. STATUS (Pi throttle health OR macOS thermal pressure)
    if let Some(health) = snap.health_status() {
        let hc = match health.severity {
            HealthSeverity::Healthy => th.green,
            HealthSeverity::Warning => th.yellow,
            HealthSeverity::Critical => th.red,
        };
        let mut spans = vec![
            Span::styled(
                format!("{:<label_w$}", "STATUS"),
                Style::default().fg(th.muted),
            ),
            Span::styled(
                health.summary,
                Style::default().fg(hc).add_modifier(Modifier::BOLD),
            ),
        ];
        if health.raw_flags != 0 {
            spans.push(Span::styled(
                format!(" (0x{:x})", health.raw_flags),
                Style::default().fg(th.muted),
            ));
        }
        rows.push(Line::from(spans));
    } else if let Some(tp) = &snap.thermal_pressure {
        let tc = if tp.starts_with("Nominal") {
            th.green
        } else if tp.starts_with("Fair") {
            th.yellow
        } else {
            th.red
        };
        rows.push(Line::from(vec![
            Span::styled(
                format!("{:<label_w$}", "STATUS"),
                Style::default().fg(th.muted),
            ),
            Span::styled(
                format!("Thermal: {tp}"),
                Style::default().fg(tc).add_modifier(Modifier::BOLD),
            ),
        ]));
    }

    rows
}

fn build_vitals_inline(snap: &Snapshot, max_w: usize, th: &Theme) -> Line<'static> {
    let mut items: Vec<(Vec<Span<'static>>, usize)> = Vec::new();

    if let Some(c) = snap.cpu_temp_c {
        let mut txt = format!("CPU {c:.1}°C");
        if let Some(hz) = snap.cpu_freq_hz {
            txt.push_str(&format!(" ({})", format_freq_hz(hz).replace(' ', "")));
        }
        let w = display_width(&txt);
        items.push((
            vec![Span::styled(
                txt,
                Style::default()
                    .fg(th.cpu_temp_color(c))
                    .add_modifier(Modifier::BOLD),
            )],
            w,
        ));
    } else if let Some(hz) = snap.cpu_freq_hz {
        let txt = format!("CPU {}", format_freq_hz(hz).replace(' ', ""));
        let w = display_width(&txt);
        items.push((
            vec![Span::styled(
                txt,
                Style::default().fg(th.text).add_modifier(Modifier::BOLD),
            )],
            w,
        ));
    }

    if let Some(hz) = snap.gpu_freq_hz {
        let txt = format!("GPU {}", format_freq_hz(hz).replace(' ', ""));
        let w = display_width(&txt);
        items.push((
            vec![Span::styled(
                txt,
                Style::default().fg(th.cyan).add_modifier(Modifier::BOLD),
            )],
            w,
        ));
    }

    if let Some(ext5v) = snap.ext5v_volts {
        let mut spans = vec![Span::styled(
            format!("5V {ext5v:.2}V"),
            Style::default()
                .fg(th.ext5v_color(ext5v))
                .add_modifier(Modifier::BOLD),
        )];
        let mut w = format!("5V {ext5v:.2}V").len();
        if let Some(ma) = snap.max_current_ma {
            let pd = format_usb_pd_label(ma);
            if !pd.is_empty() {
                let s = format!(" ({pd})");
                w += display_width(&s);
                let pd_c = if ma < 5000 { th.yellow } else { th.muted };
                spans.push(Span::styled(s, Style::default().fg(pd_c)));
            }
        }
        items.push((spans, w));
    } else if let Some(bat) = &snap.battery
        && let Some(pct) = bat.percent
    {
        let state = if bat.charging {
            "Chg"
        } else if bat.plugged_in {
            "AC"
        } else {
            "Bat"
        };
        let txt = format!("Batt {pct}% ({state})");
        let w = display_width(&txt);
        items.push((
            vec![Span::styled(
                txt,
                Style::default().fg(th.green).add_modifier(Modifier::BOLD),
            )],
            w,
        ));
    }

    if let Some(p) = snap.pmic_temp_c {
        let txt = format!("PMIC {p:.1}°C");
        let w = display_width(&txt);
        items.push((
            vec![Span::styled(
                txt,
                Style::default().fg(th.cyan).add_modifier(Modifier::BOLD),
            )],
            w,
        ));
    }
    if let Some(n) = snap.nvme_temp_c {
        let mut txt = format!("NVMe {n:.1}°C");
        if let Some(pcie) = &snap.pcie_gen {
            txt.push_str(&format!(" ({pcie})"));
        }
        let w = display_width(&txt);
        items.push((
            vec![Span::styled(
                txt,
                Style::default()
                    .fg(th.nvme_temp_color(n))
                    .add_modifier(Modifier::BOLD),
            )],
            w,
        ));
    }
    for s in snap.extra_temps.iter().take(2) {
        let txt = format!("{} {:.1}°C", s.label, s.temp_c);
        let w = display_width(&txt);
        items.push((
            vec![Span::styled(
                txt,
                Style::default().fg(th.cyan).add_modifier(Modifier::BOLD),
            )],
            w,
        ));
    }

    // Status item pinned last so it always gets priority to stay visible.
    let status_item: Option<(Vec<Span<'static>>, usize)> =
        if let Some(health) = snap.health_status() {
            let hc = match health.severity {
                HealthSeverity::Healthy => th.green,
                HealthSeverity::Warning => th.yellow,
                HealthSeverity::Critical => th.red,
            };
            let mut txt = health.summary;
            if health.raw_flags != 0 {
                txt.push_str(&format!(" (0x{:x})", health.raw_flags));
            }
            let w = display_width(&txt);
            Some((
                vec![Span::styled(
                    txt,
                    Style::default().fg(hc).add_modifier(Modifier::BOLD),
                )],
                w,
            ))
        } else if let Some(tp) = &snap.thermal_pressure {
            let tc = if tp.starts_with("Nominal") {
                th.green
            } else if tp.starts_with("Fair") {
                th.yellow
            } else {
                th.red
            };
            let txt = format!("Thermal: {tp}");
            let w = display_width(&txt);
            Some((
                vec![Span::styled(
                    txt,
                    Style::default().fg(tc).add_modifier(Modifier::BOLD),
                )],
                w,
            ))
        } else {
            None
        };

    let reserve_status = status_item.as_ref().map(|(_, w)| *w + 2).unwrap_or(0);
    let mut out_spans = Vec::new();
    let mut used = 0usize;

    for (spans, iw) in items {
        let need = iw + if used > 0 { 2 } else { 0 };
        if used + need + reserve_status > max_w {
            continue;
        }
        if used > 0 {
            out_spans.push(Span::raw("  "));
        }
        out_spans.extend(spans);
        used += need;
    }

    if let Some((spans, _)) = status_item {
        if used > 0 && used + 2 < max_w {
            out_spans.push(Span::raw("  "));
        }
        out_spans.extend(spans);
    }

    Line::from(out_spans)
}

fn draw_header_panel(frame: &mut Frame, area: Rect, app: &App, snap: &Snapshot, th: &Theme) {
    let block = plain_panel_block(border_color(app, th.border, th));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let w = inner.width as usize;
    let h = inner.height as usize;
    if w == 0 || h == 0 {
        return;
    }

    // Wide side-by-side: 4-line ASCII Chunky wordmark + meta/badges on left, `│` divider, vitals column on right.
    if h >= 4 && w >= LOGO_WIDTH + 3 + 18 {
        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([
                Constraint::Length(LOGO_WIDTH as u16),
                Constraint::Length(3),
                Constraint::Min(18),
            ])
            .split(inner);

        let mut brand_lines = build_logo_lines(app.tick_count);
        if h >= 5 {
            brand_lines.push(build_meta_or_badge_row(app, snap, LOGO_WIDTH, th));
        }
        frame.render_widget(Paragraph::new(brand_lines), cols[0]);

        let divider_lines: Vec<Line> = (0..h)
            .map(|_| Line::from(Span::styled(" │ ", Style::default().fg(th.border))))
            .collect();
        frame.render_widget(Paragraph::new(divider_lines), cols[1]);

        let vitals = build_vitals_column(snap, cols[2].width as usize, th);
        frame.render_widget(Paragraph::new(vitals), cols[2]);
        return;
    }

    // Medium wide: keep the big 4-line ASCII wordmark on top, inline vitals + meta/badges underneath.
    if h >= 5 && w >= LOGO_WIDTH {
        let mut lines = build_logo_lines(app.tick_count);
        if lines.len() < h {
            lines.push(build_vitals_inline(snap, w, th));
        }
        if lines.len() < h {
            lines.push(build_meta_or_badge_row(app, snap, w.min(LOGO_WIDTH), th));
        }
        frame.render_widget(Paragraph::new(lines), inner);
        return;
    }

    // Compact stacked header (80x24): brand + badges + live watts on row 1, inline vitals row 2, board row 3.
    let i_color = if app.tick_count.is_multiple_of(2) {
        BRAND_PINK
    } else {
        BRAND_GREEN
    };
    let mut left_spans = vec![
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
        Span::styled(format!(" {APP_VERSION}"), Style::default().fg(th.muted)),
    ];
    let mut left_w = 6 + 1 + APP_VERSION.len();
    let (badges, badge_w) = build_badge_spans(app, snap, th);
    if !badges.is_empty() {
        left_spans.push(Span::raw(" "));
        left_spans.extend(badges);
        left_w += 1 + badge_w;
    }

    let is_pi_scale = matches!(
        snap.capabilities.platform,
        PlatformKind::RaspberryPi5 | PlatformKind::Demo
    );
    let right_str = snap
        .effective_total_watts()
        .map(|val| format!("{val:.2} W"))
        .unwrap_or_default();
    let right_w = right_str.len();
    if right_w > 0 && left_w + 1 + right_w <= w {
        left_spans.push(Span::raw(" ".repeat(w - left_w - right_w)));
        let pwr_c = th.power_color(snap.effective_total_watts().unwrap_or(0.0), is_pi_scale);
        left_spans.push(Span::styled(
            right_str,
            Style::default().fg(pwr_c).add_modifier(Modifier::BOLD),
        ));
    }

    let mut lines = vec![Line::from(left_spans)];
    if h >= 2 {
        lines.push(build_vitals_inline(snap, w, th));
    }
    if h >= 3 {
        let mut board_str = snap.board_model.clone();
        if let Some(pcie) = &snap.pcie_gen {
            board_str.push_str(&format!(" (PCIe {pcie})"));
        }
        lines.push(Line::from(vec![
            Span::styled("BOARD ", Style::default().fg(th.muted)),
            Span::styled(
                truncate_chars(&board_str, w.saturating_sub(6)),
                Style::default().fg(th.text).add_modifier(Modifier::BOLD),
            ),
        ]));
    }
    frame.render_widget(Paragraph::new(lines), inner);
}

fn draw_fan_panel(
    frame: &mut Frame,
    area: Rect,
    app: &App,
    snap: &Snapshot,
    th: &Theme,
    compact: bool,
) {
    let block = plain_panel_block(border_color(app, th.cyan, th));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let w = inner.width as usize;
    let h = inner.height as usize;
    if w == 0 || h == 0 {
        return;
    }

    let mut lines: Vec<Line> = Vec::new();
    if h >= 3 {
        lines.push(Line::from(vec![
            Span::styled(
                "❄ FAN CONTROL ",
                Style::default().fg(th.cyan).add_modifier(Modifier::BOLD),
            ),
            Span::styled("(PWM)", Style::default().fg(th.muted)),
        ]));
    }
    if !compact && h >= 5 {
        lines.push(Line::raw(""));
    }

    // Inline MODE + SPEED + DUTY + thin progress bar on ONE crisp line (matching v0.6.1!).
    let (mode_bg, mode_txt) = match snap.fan_mode {
        FanMode::Auto => (th.green, " AUTO "),
        FanMode::Manual => (th.peach, " MANUAL "),
        FanMode::Unavailable => (th.yellow, " NO FAN "),
    };
    let mut row_spans = vec![
        Span::styled("MODE ", Style::default().fg(th.muted)),
        Span::styled(
            mode_txt,
            Style::default()
                .bg(mode_bg)
                .fg(th.bg)
                .add_modifier(Modifier::BOLD),
        ),
    ];
    let mut prefix_w = 5 + mode_txt.len();

    if let Some(rpm) = snap.fan_rpm {
        let rpm_txt = format!("{rpm} RPM");
        row_spans.push(Span::styled("  SPEED ", Style::default().fg(th.muted)));
        row_spans.push(Span::styled(
            rpm_txt.clone(),
            Style::default().fg(th.green).add_modifier(Modifier::BOLD),
        ));
        prefix_w += 8 + rpm_txt.len();
    }

    if let Some(pwm) = snap.fan_pwm_pct {
        let duty_lbl = "  DUTY ";
        let pct_txt = format!(" {pwm}%");
        let bar_room = w.saturating_sub(prefix_w + duty_lbl.len() + pct_txt.len());
        if bar_room >= 4 {
            row_spans.push(Span::styled(duty_lbl, Style::default().fg(th.muted)));
            let filled = ((bar_room as f64) * (pwm as f64 / 100.0)).round() as usize;
            let empty = bar_room.saturating_sub(filled);
            row_spans.push(Span::styled(
                "━".repeat(filled),
                Style::default().fg(th.cyan).add_modifier(Modifier::BOLD),
            ));
            row_spans.push(Span::styled(
                "─".repeat(empty),
                Style::default().fg(th.border),
            ));
            row_spans.push(Span::styled(
                pct_txt,
                Style::default().fg(th.cyan).add_modifier(Modifier::BOLD),
            ));
        } else {
            row_spans.push(Span::styled("  ", Style::default().fg(th.muted)));
            row_spans.push(Span::styled(
                format!("{pwm}%"),
                Style::default().fg(th.cyan).add_modifier(Modifier::BOLD),
            ));
        }
    }
    lines.push(Line::from(row_spans));

    // Thermal Curve pills (matching v0.6.1 padded chips + active hysteresis highlight).
    if !snap.curve_steps.is_empty() && lines.len() < h {
        if !compact && h >= 5 && lines.len() + 2 <= h {
            lines.push(Line::raw(""));
        }
        let active_idx = active_curve_step(
            snap.fan_mode,
            snap.capabilities.fan_pwm_read,
            snap.is_demo,
            snap.fan_pwm_pct,
            snap.cpu_temp_c,
            &snap.curve_steps,
        );

        let full_w: usize = 7 + snap
            .curve_steps
            .iter()
            .map(|s| display_width(&format!(" {}:{}% ", s.label, s.duty_pct)) + 1)
            .sum::<usize>();
        let use_compact = full_w > w;

        let mut curve_spans = vec![Span::styled(
            if use_compact { "CURVE " } else { "CURVE: " },
            Style::default().fg(th.muted),
        )];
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
            let txt = if use_compact {
                format!("{}:{}%", step.label.replace("°C", ""), step.duty_pct)
            } else {
                format!(" {}:{}% ", step.label, step.duty_pct)
            };
            curve_spans.push(Span::styled(txt, st));
            if i + 1 < snap.curve_steps.len() {
                curve_spans.push(Span::raw(" "));
            }
        }
        lines.push(Line::from(curve_spans));
    }

    // Inline fan error/hint if room remains (and also mirrored in header toast when compact).
    if let Some(err) = app.active_fan_err()
        && lines.len() < h
    {
        lines.push(Line::from(Span::styled(
            format!("⚠ {}", truncate_chars(err, w.saturating_sub(2))),
            Style::default().fg(th.red).add_modifier(Modifier::BOLD),
        )));
    }

    frame.render_widget(Paragraph::new(lines), inner);
}

fn draw_power_panel(
    frame: &mut Frame,
    area: Rect,
    app: &App,
    snap: &Snapshot,
    th: &Theme,
    compact: bool,
) {
    let block = plain_panel_block(border_color(app, th.accent, th));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let w = inner.width as usize;
    let h = inner.height as usize;
    if w < 12 || h < 2 {
        return;
    }

    let is_pi_scale = matches!(
        snap.capabilities.platform,
        PlatformKind::RaspberryPi5 | PlatformKind::Demo
    );
    let watts = snap.effective_total_watts();

    if watts.is_none() && app.trend_history.is_empty() {
        let mut lines = vec![
            Line::from(Span::styled(
                "⚡ SYSTEM TELEMETRY",
                Style::default().fg(th.accent).add_modifier(Modifier::BOLD),
            )),
            Line::raw(""),
            Line::from(Span::styled(
                "No live power counters exposed without root on this host.",
                Style::default().fg(th.muted),
            )),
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
    let title_str = if w >= 38 {
        "POWER CONSUMPTION"
    } else {
        "POWER"
    };
    let live_lbl = " LIVE DRAW: ";
    let live_val = format!("{live_w:.2} W ");
    let pill_w = live_lbl.len() + live_val.len();
    let title_w = title_str.len();
    let gap = w.saturating_sub(title_w + pill_w).max(1);

    let header_line = Line::from(vec![
        Span::styled(
            title_str,
            Style::default().fg(th.accent).add_modifier(Modifier::BOLD),
        ),
        Span::raw(" ".repeat(gap)),
        Span::styled(live_lbl, Style::default().bg(th.surface).fg(th.muted)),
        Span::styled(
            live_val,
            Style::default()
                .bg(th.surface)
                .fg(pwr_c)
                .add_modifier(Modifier::BOLD),
        ),
    ]);

    let mut all_lines = vec![header_line];
    if !compact && h >= 4 {
        all_lines.push(Line::raw(""));
    }

    let rem = h.saturating_sub(all_lines.len());
    let table_h = if w >= 47 && rem >= 11 {
        9
    } else if w >= 43 && rem >= 9 {
        7
    } else if rem >= 5 {
        4
    } else if rem >= 2 {
        2
    } else {
        rem
    };
    let spark_h = rem.saturating_sub(table_h);

    if spark_h > 0 {
        let hist: Vec<f64> = app.trend_history.iter().copied().collect();
        all_lines.extend(render_braille_sparkline(&hist, w, spark_h, is_pi_scale, th));
    }

    let (peak60, avg60, energy60_wh) = app.calc_60s_stats();
    let sess_avg = if app.session_samples > 0 {
        app.session_sum_w / app.session_samples as f64
    } else {
        live_w
    };
    let elapsed = format_duration_hms(app.session_start.elapsed().as_secs());

    all_lines.extend(render_metrics_table(
        w,
        &elapsed,
        peak60,
        app.session_peak_w,
        avg60,
        sess_avg,
        energy60_wh * 1000.0,
        app.session_energy_wh * 1000.0,
        table_h,
        th,
    ));

    frame.render_widget(Paragraph::new(all_lines), inner);
}

#[allow(clippy::too_many_arguments)]
fn render_metrics_table(
    avail_w: usize,
    elapsed: &str,
    peak60: f64,
    peak_sess: f64,
    avg60: f64,
    avg_sess: f64,
    mwh60: f64,
    mwh_sess: f64,
    lines_budget: usize,
    th: &Theme,
) -> Vec<Line<'static>> {
    if lines_budget == 0 || avail_w < 10 {
        return Vec::new();
    }

    let bdr = Style::default().fg(th.border);
    let e60 = format_energy_mwh(mwh60);
    let esess = format_energy_mwh(mwh_sess);

    if (lines_budget >= 9 && avail_w >= 47) || (lines_budget >= 7 && avail_w >= 43) {
        let full = lines_budget >= 9 && avail_w >= 47;
        let c1 = if avail_w.saturating_sub(4) < 30 {
            10
        } else {
            13
        };
        let rest = avail_w.saturating_sub(4 + c1).max(12);
        let c2 = rest / 2;
        let c3 = rest - c2;

        let top = Line::from(Span::styled(
            format!("┌{}┬{}┬{}┐", "─".repeat(c1), "─".repeat(c2), "─".repeat(c3)),
            bdr,
        ));
        let mid = Line::from(Span::styled(
            format!("├{}┼{}┼{}┤", "─".repeat(c1), "─".repeat(c2), "─".repeat(c3)),
            bdr,
        ));
        let bot = Line::from(Span::styled(
            format!("└{}┴{}┴{}┘", "─".repeat(c1), "─".repeat(c2), "─".repeat(c3)),
            bdr,
        ));

        let cell_l = |s: &str, w: usize, st: Style| -> Span<'static> {
            let inner_w = w.saturating_sub(2);
            Span::styled(format!(" {:<inner_w$} ", truncate_chars(s, inner_w)), st)
        };
        let cell_r = |s: &str, w: usize, st: Style| -> Span<'static> {
            let inner_w = w.saturating_sub(2);
            Span::styled(format!(" {:>inner_w$} ", truncate_chars(s, inner_w)), st)
        };
        let v = || Span::styled("│", bdr);

        let hdr = Line::from(vec![
            v(),
            cell_l(
                "METRIC",
                c1,
                Style::default().fg(th.muted).add_modifier(Modifier::BOLD),
            ),
            v(),
            cell_r(
                "LAST 60s",
                c2,
                Style::default().fg(th.cyan).add_modifier(Modifier::BOLD),
            ),
            v(),
            cell_r(
                &format!("SESSION {elapsed}"),
                c3,
                Style::default().fg(th.accent).add_modifier(Modifier::BOLD),
            ),
            v(),
        ]);
        let row_peak = Line::from(vec![
            v(),
            cell_l("Peak Draw", c1, Style::default().fg(th.text)),
            v(),
            cell_r(
                &format!("{peak60:.2} W"),
                c2,
                Style::default().fg(th.red).add_modifier(Modifier::BOLD),
            ),
            v(),
            cell_r(
                &format!("{peak_sess:.2} W"),
                c3,
                Style::default().fg(th.red).add_modifier(Modifier::BOLD),
            ),
            v(),
        ]);
        let row_avg = Line::from(vec![
            v(),
            cell_l("Avg Draw", c1, Style::default().fg(th.text)),
            v(),
            cell_r(
                &format!("{avg60:.2} W"),
                c2,
                Style::default().fg(th.text).add_modifier(Modifier::BOLD),
            ),
            v(),
            cell_r(
                &format!("{avg_sess:.2} W"),
                c3,
                Style::default().fg(th.text).add_modifier(Modifier::BOLD),
            ),
            v(),
        ]);
        let row_energy = Line::from(vec![
            v(),
            cell_l("Energy", c1, Style::default().fg(th.text)),
            v(),
            cell_r(
                &e60,
                c2,
                Style::default().fg(th.yellow).add_modifier(Modifier::BOLD),
            ),
            v(),
            cell_r(
                &esess,
                c3,
                Style::default().fg(th.yellow).add_modifier(Modifier::BOLD),
            ),
            v(),
        ]);

        return if full {
            vec![
                top,
                hdr,
                mid.clone(),
                row_peak,
                mid.clone(),
                row_avg,
                mid,
                row_energy,
                bot,
            ]
        } else {
            vec![top, hdr, mid, row_peak, row_avg, row_energy, bot]
        };
    }

    if lines_budget >= 4 {
        let c1 = 11usize.min(avail_w / 3);
        let rest = avail_w.saturating_sub(c1);
        let c2 = rest / 2;
        let c3 = rest - c2;
        return vec![
            Line::from(vec![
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
            ]),
            Line::from(vec![
                Span::styled(
                    format!("{:<c1$}", "Peak Draw"),
                    Style::default().fg(th.text),
                ),
                Span::styled(
                    format!("{:>c2$}", format!("{peak60:.2} W")),
                    Style::default().fg(th.red).add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    format!("{:>c3$}", format!("{peak_sess:.2} W")),
                    Style::default().fg(th.red).add_modifier(Modifier::BOLD),
                ),
            ]),
            Line::from(vec![
                Span::styled(format!("{:<c1$}", "Avg Draw"), Style::default().fg(th.text)),
                Span::styled(
                    format!("{:>c2$}", format!("{avg60:.2} W")),
                    Style::default().fg(th.text).add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    format!("{:>c3$}", format!("{avg_sess:.2} W")),
                    Style::default().fg(th.text).add_modifier(Modifier::BOLD),
                ),
            ]),
            Line::from(vec![
                Span::styled(format!("{:<c1$}", "Energy"), Style::default().fg(th.text)),
                Span::styled(
                    format!("{:>c2$}", e60),
                    Style::default().fg(th.yellow).add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    format!("{:>c3$}", esess),
                    Style::default().fg(th.yellow).add_modifier(Modifier::BOLD),
                ),
            ]),
        ];
    }

    if lines_budget >= 2 {
        return vec![
            Line::from(Span::styled(
                format!("Peak {peak60:.2} / {peak_sess:.2} W · Avg {avg60:.2} / {avg_sess:.2} W"),
                Style::default().fg(th.text),
            )),
            Line::from(Span::styled(
                format!("Energy {e60} / {esess} · {elapsed}"),
                Style::default().fg(th.yellow),
            )),
        ];
    }

    vec![Line::from(Span::styled(
        format!("P {peak60:.2}W · A {avg60:.2}W · E {e60}"),
        Style::default().fg(th.text),
    ))]
}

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

fn build_rail_label_spans(
    r: &PowerRail,
    c: Color,
    label_w: usize,
    th: &Theme,
) -> Vec<Span<'static>> {
    let main_len = r.label.chars().count();
    let id_needed = if r.name != r.label && !r.name.is_empty() {
        1 + r.name.chars().count()
    } else {
        0
    };

    if main_len + id_needed <= label_w {
        let pad = label_w - main_len - id_needed;
        let mut out = vec![Span::styled(
            r.label.clone(),
            Style::default().fg(c).add_modifier(Modifier::BOLD),
        )];
        if id_needed > 0 {
            out.push(Span::styled(
                format!(" {}", r.name),
                Style::default().fg(th.muted),
            ));
        }
        if pad > 0 {
            out.push(Span::raw(" ".repeat(pad)));
        }
        out
    } else if main_len < label_w.saturating_sub(2) && id_needed > 0 {
        let id_room = label_w - main_len - 1;
        vec![
            Span::styled(
                r.label.clone(),
                Style::default().fg(c).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!(" {}", truncate_chars(&r.name, id_room)),
                Style::default().fg(th.muted),
            ),
        ]
    } else {
        let truncated = truncate_chars(&r.label, label_w);
        let pad = label_w.saturating_sub(truncated.chars().count());
        vec![
            Span::styled(
                truncated,
                Style::default().fg(c).add_modifier(Modifier::BOLD),
            ),
            Span::raw(" ".repeat(pad)),
        ]
    }
}

fn draw_rails_panel(
    frame: &mut Frame,
    area: Rect,
    app: &App,
    snap: &Snapshot,
    th: &Theme,
    compact: bool,
) {
    let block = plain_panel_block(border_color(app, th.primary, th));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let w = inner.width as usize;
    let h = inner.height as usize;
    if w < 16 || h == 0 {
        return;
    }

    let rails = sorted_rails(snap, app.sort_by_watts);
    let total = snap.effective_total_watts().unwrap_or(0.0);
    let rail_colors = th.rail_colors();
    let title_str = if matches!(
        snap.capabilities.platform,
        PlatformKind::RaspberryPi5 | PlatformKind::Demo
    ) {
        "⚡ PMIC POWER RAILS"
    } else {
        "⚡ POWER RAILS / DOMAINS"
    };

    let pad_after_title = !compact && h >= 4;
    let rows_avail = h.saturating_sub(1 + usize::from(pad_after_title));
    if rows_avail == 0 {
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                title_str,
                Style::default().fg(th.primary).add_modifier(Modifier::BOLD),
            ))),
            inner,
        );
        return;
    }

    let has_va = rails.iter().any(|r| r.volts.is_some() || r.amps.is_some());

    // 2-column grid for short-but-wide panels (e.g. 80x24 stacked mode) so all 12 rails fit!
    if w >= 48 && rows_avail < 8 && rails.len() > rows_avail {
        let col_w = (w.saturating_sub(3)) / 2;
        let visible = rails.len().min(rows_avail * 2);
        let half = visible.div_ceil(2);
        let hidden = rails.len().saturating_sub(visible);

        let mut lines = Vec::new();
        let mut title_spans = vec![Span::styled(
            title_str,
            Style::default().fg(th.primary).add_modifier(Modifier::BOLD),
        )];
        if hidden > 0 {
            title_spans.push(Span::styled(
                format!(" +{hidden}"),
                Style::default().fg(th.muted),
            ));
        }
        lines.push(Line::from(title_spans));
        if pad_after_title {
            lines.push(Line::raw(""));
        }

        let show_va = has_va && app.show_rail_va;
        let val_w = if show_va { 12 } else { 6 };
        let bar_w = if col_w >= val_w + 18 {
            (col_w - val_w - 15).min(7)
        } else {
            0
        };
        let label_w = col_w
            .saturating_sub(val_w + if bar_w > 0 { bar_w + 1 } else { 0 })
            .max(4);

        let build_cell = |idx: usize| -> Vec<Span<'static>> {
            if idx >= visible {
                return vec![Span::raw(" ".repeat(col_w))];
            }
            let r = &rails[idx];
            let c = rail_colors[idx % rail_colors.len()];
            let share = if total > 0.0 {
                (r.watts / total).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let mut spans = build_rail_label_spans(r, c, label_w, th);
            let val_s = if show_va {
                format!(
                    "{:>5.2}V {:>5.2}A",
                    r.volts.unwrap_or(0.0),
                    r.amps.unwrap_or(0.0)
                )
            } else {
                format!("{:>5.2}W", r.watts)
            };
            spans.push(Span::styled(
                format!("{val_s:>val_w$}"),
                Style::default().fg(th.text).add_modifier(Modifier::BOLD),
            ));
            if bar_w > 0 {
                let filled = (bar_w as f64 * share).round() as usize;
                let empty = bar_w.saturating_sub(filled);
                spans.push(Span::raw(" "));
                spans.push(Span::styled(
                    "━".repeat(filled),
                    Style::default().fg(c).add_modifier(Modifier::BOLD),
                ));
                spans.push(Span::styled(
                    "─".repeat(empty),
                    Style::default().fg(th.border),
                ));
            }
            spans
        };

        for row in 0..half {
            let mut row_spans = build_cell(row);
            row_spans.push(Span::styled(" │ ", Style::default().fg(th.border)));
            row_spans.extend(build_cell(row + half));
            lines.push(Line::from(row_spans));
        }

        frame.render_widget(Paragraph::new(lines), inner);
        return;
    }

    // Single-column detailed rail table with auto W+Share+V+A on wide & uniform vertical spacing.
    let full = w >= 44;
    let show_both = full && has_va && w >= 60;
    let show_va_only = has_va && !show_both && app.show_rail_va;
    let label_w: usize = if full {
        23
    } else {
        w.saturating_sub(if show_va_only { 14 } else { 10 })
            .clamp(6, 23)
    };
    let metric_cols = if show_both {
        28
    } else if full {
        14
    } else if show_va_only {
        13
    } else {
        7
    };
    let bar_w = w.saturating_sub(label_w + metric_cols + 2);
    let show_bar = bar_w >= 3;

    let show_header = full && rows_avail >= rails.len() + 2;
    let cap = rows_avail.saturating_sub(usize::from(show_header)).max(1);
    let visible = rails.len().min(cap);
    let hidden = rails.len().saturating_sub(visible);

    let mut title_spans = vec![Span::styled(
        title_str,
        Style::default().fg(th.primary).add_modifier(Modifier::BOLD),
    )];
    if hidden > 0 {
        title_spans.push(Span::styled(
            format!(" +{hidden}"),
            Style::default().fg(th.muted),
        ));
    }

    let mut rail_lines: Vec<Line> = Vec::with_capacity(visible);
    for (i, r) in rails.iter().take(visible).enumerate() {
        let c = rail_colors[i % rail_colors.len()];
        let share = if total > 0.0 {
            (r.watts / total).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let mut spans = build_rail_label_spans(r, c, label_w, th);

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
            if full {
                spans.push(Span::styled(
                    format!(" {:>5.1}%", share * 100.0),
                    Style::default().fg(th.muted),
                ));
            }
        }

        if show_bar {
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

        rail_lines.push(Line::from(spans));
    }

    let mut out = vec![Line::from(title_spans)];
    if pad_after_title {
        out.push(Line::raw(""));
    }
    if show_header {
        let hdr = if show_both {
            format!(
                "{:<label_w$} {:>6} {:>6} {:>6} {:>6}  {}",
                "SUBSYSTEM (RAIL)", "WATTS", "SHARE", "VOLTS", "AMPS", "LOAD"
            )
        } else if show_va_only {
            format!(
                "{:<label_w$} {:>6} {:>6}  {}",
                "SUBSYSTEM (RAIL)", "VOLTS", "AMPS", "LOAD"
            )
        } else {
            format!(
                "{:<label_w$} {:>6} {:>6}  {}",
                "SUBSYSTEM (RAIL)", "WATTS", "SHARE", "LOAD"
            )
        };
        out.push(Line::from(Span::styled(
            hdr,
            Style::default().fg(th.muted).add_modifier(Modifier::BOLD),
        )));
    }

    // Uniform vertical spacing when extra height is available (matching v0.6.1 commit 2de4b3f).
    let free = rows_avail
        .saturating_sub(usize::from(show_header))
        .saturating_sub(rail_lines.len());
    let gaps = rail_lines.len().saturating_sub(1);
    let base_gap = if visible == rails.len() && gaps > 0 && free >= gaps {
        free / gaps
    } else {
        0
    };

    for (i, line) in rail_lines.into_iter().enumerate() {
        if i > 0 {
            for _ in 0..base_gap {
                out.push(Line::raw(""));
            }
        }
        out.push(line);
    }

    frame.render_widget(Paragraph::new(out), inner);
}

fn draw_footer(
    frame: &mut Frame,
    area: Rect,
    app: &App,
    snap: &Snapshot,
    th: &Theme,
    left_pad: usize,
) {
    let caps = &snap.capabilities;
    let mut items: Vec<(&str, String, Color)> = vec![("Q", "Quit".to_string(), th.red)];

    // Show Fan controls whenever PWM fan hardware exists (even without sudo, so users know it's available).
    if caps.fan_pwm_read || caps.fan_pwm_write {
        items.push(("M", "Fan Mode".to_string(), th.green));
        items.push(("+/-", "PWM".to_string(), th.peach));
    }
    items.push(("B", "Stress Test".to_string(), th.peach));
    if caps.cpu_governor {
        let g = snap.cpu_governor.as_deref().unwrap_or("Gov");
        items.push(("G", format!("Gov: {g}"), th.governor_color(g)));
    }
    items.push(("T", "Theme".to_string(), th.accent));
    if !snap.rails.is_empty() {
        let sort_lbl = if app.sort_by_watts { "Watts" } else { "Name" };
        items.push(("S", format!("Sort: {sort_lbl}"), th.primary));
    }
    if caps.rail_va {
        let rail_lbl = if app.show_rail_va { "Watts" } else { "V/A" };
        items.push(("V", format!("Rails: {rail_lbl}"), th.cyan));
    }
    items.push(("R", "Reset".to_string(), th.cyan));
    items.push(("P", "Pause".to_string(), th.yellow));
    // Show [U] Update in the footer on wider terminals; on compact screens (<100) it lives in the header badge and under [?] Help.
    if app.has_visible_update() && area.width >= 100 {
        items.push(("U", "Update".to_string(), th.green));
    }

    let help_key = "?";
    let help_desc = "Help";
    let help_need = help_key.len() + 2 + 1 + help_desc.len();

    let max_w = area.width as usize;
    let mut used = left_pad;
    let mut spans = Vec::new();
    if left_pad > 0 {
        spans.push(Span::raw(" ".repeat(left_pad)));
    }

    // Try full labels first, then medium (keeps active governor name), then compact.
    let label_for = |key: &str, desc: &str, level: u8| -> String {
        match (level, key) {
            (0, _) => desc.to_string(),
            (1, "B") => "Stress".to_string(),
            (1, "S") => "Sort".to_string(),
            (1, "V") => "V/A".to_string(),
            (1, _) => desc.to_string(),
            (_, "M") => "Fan".to_string(),
            (_, "B") => "Stress".to_string(),
            (_, "G") => "Gov".to_string(),
            (_, "S") => "Sort".to_string(),
            (_, "V") => "V/A".to_string(),
            _ => desc.to_string(),
        }
    };
    let width_at = |level: u8| -> usize {
        left_pad
            + items
                .iter()
                .map(|(k, d, _)| k.len() + 2 + 1 + label_for(k, d, level).len() + 2)
                .sum::<usize>()
            + help_need
    };
    let level = if width_at(0) <= max_w {
        0
    } else if width_at(1) <= max_w {
        1
    } else {
        2
    };

    // Always reserve room at the end so `[?] Help` is guaranteed visible even at 80x24.
    let budget_before_help = max_w.saturating_sub(help_need);
    for (key, desc, color) in items {
        let shown = label_for(key, &desc, level);
        let need = key.len() + 2 + 1 + shown.len() + 2;
        if used + need > budget_before_help {
            continue;
        }
        spans.push(Span::styled(
            format!("[{key}]"),
            Style::default().fg(color).add_modifier(Modifier::BOLD),
        ));
        spans.push(Span::styled(
            format!(" {shown}  "),
            Style::default().fg(th.text),
        ));
        used += need;
    }

    if used + help_need <= max_w {
        spans.push(Span::styled(
            format!("[{help_key}]"),
            Style::default().fg(th.muted).add_modifier(Modifier::BOLD),
        ));
        spans.push(Span::styled(
            format!(" {help_desc}"),
            Style::default().fg(th.text),
        ));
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
    let block = modal_block("TELEMETRY ERROR", th.red, th.red);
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
    if caps.fan_pwm_read || caps.fan_pwm_write {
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

    let block = modal_block("PiVOLT Keybindings", th.primary, th.primary);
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
    let fan_manual = (snap.capabilities.fan_pwm_write || app.backend.fan_touched())
        && fan_mode == FanMode::Manual;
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
    let block = modal_block(title, th.peach, th.peach);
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

    let block = modal_block("⬆ PiVOLT Update Available", th.green, th.green);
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

fn display_width(s: &str) -> usize {
    s.chars()
        .map(|c| {
            // Wide emoji glyphs take 2 terminal cells.
            if matches!(c, '🔥' | '⚡' | '📈' | '🎨') {
                2
            } else {
                1
            }
        })
        .sum()
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let count = s.chars().count();
    if count <= max_chars {
        return s.to_string();
    }
    if max_chars == 1 {
        return "…".to_string();
    }
    let mut out: String = s.chars().take(max_chars - 1).collect();
    out.push('…');
    out
}
