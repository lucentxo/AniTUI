use crate::{App, Screen};
use crossterm::event::KeyCode;
use ratatui::{
    layout::{Alignment, Constraint, Layout, Margin, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Borders, Clear, Gauge, List, ListItem, ListState, Paragraph, Wrap},
    Frame,
};
use ratatui_image::StatefulImage;
use std::time::Duration;
use tachyonfx::EffectRenderer;
use unicode_width::UnicodeWidthStr;

/// Wordmark with cat ears on the "AA" and a tail curling off the L; rows share one width.
const LOGO: &[&str] = &[
    "                     ▗▖       ▗▖                                                       ",
    "                    ▟██▙     ▟██▙                                                      ",
    "███╗   ██╗██╗   ██╗ █████╗  █████╗ ███╗   ███╗██╗███╗   ██╗ █████╗ ██╗            ▄█▀█▄",
    "████╗  ██║╚██╗ ██╔╝██╔══██╗██╔══██╗████╗ ████║██║████╗  ██║██╔══██╗██║              ▄█▀",
    "██╔██╗ ██║ ╚████╔╝ ███████║███████║██╔████╔██║██║██╔██╗ ██║███████║██║            ▄█▀  ",
    "██║╚██╗██║  ╚██╔╝  ██╔══██║██╔══██║██║╚██╔╝██║██║██║╚██╗██║██╔══██║██║        ▄▄█▀▀    ",
    "██║ ╚████║   ██║   ██║  ██║██║  ██║██║ ╚═╝ ██║██║██║ ╚████║██║  ██║███████████▀        ",
    "╚═╝  ╚═══╝   ╚═╝   ╚═╝  ╚═╝╚═╝  ╚═╝╚═╝     ╚═╝╚═╝╚═╝  ╚═══╝╚═╝  ╚═╝╚══════╝            ",
];

/// Narrow-window wordmark with a paw print; rows share one width.
const LOGO_COMPACT: &[&str] = &[
    "╔╗╔╦ ╦╔═╗╔═╗╔╦╗╦╔╗╔╔═╗╦     ▄█   █▄ ",
    "║║║╚╦╝╠═╣╠═╣║║║║║║║╠═╣║    █ ▄▄█▄▄ █",
    "╝╚╝ ╩ ╩ ╩╩ ╩╩ ╩╩╝╚╝╩ ╩╩═╝   ▀█████▀ ",
];

fn logo_width(logo: &[&str]) -> u16 {
    logo[0].width() as u16
}

const SPINNER: &[&str] = &["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
const BARS: &[&str] = &["▁", "▂", "▃", "▄", "▅", "▆", "▇", "█"];

pub fn draw(frame: &mut Frame<'_>, app: &mut App, elapsed: Duration) {
    let theme = app.theme;
    app.hits = Default::default();
    app.kitty.begin_frame();
    let area = frame.area();
    frame.render_widget(Block::default().style(Style::default().bg(theme.bg).fg(theme.text)), area);
    if area.width < 20 || area.height < 8 {
        frame.render_widget(
            Paragraph::new("Nyaaminal\nEnlarge to 20 × 8\nCtrl-C to quit").style(Style::default().fg(theme.primary)),
            area,
        );
        return;
    }

    particles(frame, app, area);

    let max_w = match app.screen {
        Screen::Episodes | Screen::Playing => 124,
        _ => 104,
    };
    let content = Rect::new(
        area.x + area.width.saturating_sub(max_w) / 2,
        area.y,
        area.width.min(max_w),
        area.height,
    )
    .inner(Margin::new(if area.width >= 40 { 2 } else { 1 }, 1));

    let error_height = if app.error.is_some() { 3.min(content.height / 3) } else { 0 };
    let pills = pills(app, content.width);
    let pill_rows = pills.last().map_or(1, |pill| pill.row + 1).min((content.height / 7).max(1));
    let rows = Layout::vertical([
        Constraint::Length(2),
        Constraint::Min(1),
        Constraint::Length(error_height),
        Constraint::Length(1 + pill_rows),
    ])
    .split(content);

    header(frame, app, rows[0]);
    match app.screen {
        // Replaces the screen rather than covering it: kitty artwork would show through.
        _ if app.login.is_some() => login(frame, app, rows[1]),
        Screen::Home => home(frame, app, rows[1]),
        Screen::Results => results(frame, app, rows[1]),
        Screen::Episodes => episodes(frame, app, rows[1]),
        Screen::Playing => playing(frame, app, rows[1]),
    }
    if let Some(error) = &app.error {
        frame.render_widget(
            Paragraph::new(format!("⚠ {error}  (Press r to retry, Esc to go back)"))
                .style(Style::default().fg(theme.accent))
                .wrap(Wrap { trim: true }),
            rows[2],
        );
    }
    footer(frame, app, pills, rows[3]);

    if app.motion {
        let effect_area = match app.screen {
            Screen::Home | Screen::Results => area,
            Screen::Episodes | Screen::Playing => rows[0],
        };
        frame.render_effect(&mut app.effect, effect_area, elapsed);
    }
}

fn spinner_frame(app: &App) -> &'static str {
    if !app.motion {
        return "●";
    }
    let idx = (app.started.elapsed().as_millis() / 80) as usize % SPINNER.len();
    SPINNER[idx]
}

fn lerp_color(a: Color, b: Color, t: f32) -> Color {
    let (Color::Rgb(ar, ag, ab), Color::Rgb(br, bg, bb)) = (a, b) else { return b };
    let (a, b) = ((ar, ag, ab), (br, bg, bb));
    let t = t.clamp(0.0, 1.0);
    Color::Rgb(
        (a.0 as f32 + (b.0 as f32 - a.0 as f32) * t) as u8,
        (a.1 as f32 + (b.1 as f32 - a.1 as f32) * t) as u8,
        (a.2 as f32 + (b.2 as f32 - a.2 as f32) * t) as u8,
    )
}

fn header(frame: &mut Frame<'_>, app: &App, area: Rect) {
    let theme = app.theme;
    let (badge, badge_color) = match app.screen {
        Screen::Home => ("home".into(), theme.info),
        Screen::Results => ("search results".into(), theme.primary),
        Screen::Episodes => ("episodes & preview".into(), theme.accent),
        Screen::Playing => (format!("now playing · {}", app.player), theme.success),
    };
    let mut spans = vec![
        Span::styled("✦ ", Style::default().fg(theme.accent)),
        Span::styled("Nyaaminal", Style::default().fg(theme.primary).add_modifier(Modifier::BOLD)),
        Span::styled("  │  ", Style::default().fg(theme.edge)),
        Span::styled(badge, Style::default().fg(badge_color)),
    ];
    if app.searching || app.loading_episodes || app.launching {
        spans.push(Span::styled(
            format!("   {} loading…", spinner_frame(app)),
            Style::default().fg(theme.warn),
        ));
    }
    frame.render_widget(Paragraph::new(Line::from(spans)), area);
}

fn particles(frame: &mut Frame<'_>, app: &App, area: Rect) {
    let theme = app.theme;
    if !app.motion || area.width < 36 || area.height < 12 {
        return;
    }
    let ms = app.started.elapsed().as_millis() as u64;
    let symbols = ["✦", "✧", "·", "∘", "⋆", "·"];
    let count = if app.screen == Screen::Home { 22u64 } else { 10u64 };
    for index in 0..count {
        let speed = 180 + (index % 4) * 90;
        let phase = ms / speed;
        let y = area.y + ((index * 13 + phase) % u64::from(area.height.max(1))) as u16;
        let drift = (phase / 3 + index * 5) % 5;
        let base_x = (index * 37 + index * index * 3) % u64::from(area.width.max(1));
        let x = area.x + ((base_x + drift) % u64::from(area.width.max(1))) as u16;
        let sym = symbols[(index as usize + (phase / 6) as usize) % symbols.len()];
        let color = match (index + phase / 8) % 4 {
            0 => lerp_color(theme.bg, theme.accent, 0.28),
            1 => lerp_color(theme.bg, theme.primary, 0.28),
            2 => lerp_color(theme.bg, theme.info, 0.28),
            _ => theme.edge,
        };
        frame.render_widget(
            Paragraph::new(sym).style(Style::default().fg(color)),
            Rect::new(x, y, 1, 1),
        );
    }
}

fn home(frame: &mut Frame<'_>, app: &mut App, area: Rect) {
    let theme = app.theme;
    // Largest logo that fits, leaving room for the tagline and search box below it.
    let logo = [LOGO, LOGO_COMPACT]
        .into_iter()
        .find(|logo| logo_width(logo) <= area.width && logo.len() as u16 + 8 <= area.height);
    let logo_h = logo.map_or(1, |logo| logo.len() as u16);
    let total_h = logo_h + 7;
    let width = area.width.min(78);
    let center = Rect::new(
        area.x + (area.width - width) / 2,
        area.y + area.height.saturating_sub(total_h) / 2,
        width,
        total_h.min(area.height),
    );
    let rows = Layout::vertical([
        Constraint::Length(logo_h),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(3),
        Constraint::Min(0),
    ])
    .split(center);

    if let Some(logo) = logo {
        let shift = if app.motion {
            app.started.elapsed().as_secs_f32() * 0.6
        } else {
            0.0
        };
        let logo_w = logo_width(logo);
        let len = f32::from(logo_w);
        let lines: Vec<Line> = logo
            .iter()
            .enumerate()
            .map(|(row_idx, row)| {
                let spans: Vec<Span> = row
                    .chars()
                    .enumerate()
                    .map(|(col_idx, ch)| {
                        let phase = (col_idx as f32 / len) * std::f32::consts::PI + (row_idx as f32 * 0.18) - shift;
                        let wave = phase.sin() * 0.5 + 0.5;
                        let color = if wave < 0.5 {
                            lerp_color(theme.accent, theme.primary, wave * 2.0)
                        } else {
                            lerp_color(theme.primary, theme.info, (wave - 0.5) * 2.0)
                        };
                        Span::styled(ch.to_string(), Style::default().fg(color).add_modifier(Modifier::BOLD))
                    })
                    .collect();
                Line::from(spans)
            })
            .collect();
        // Centered on the whole area, not the narrower search column, so the wide logo is never clipped.
        let logo_area = Rect::new(area.x + (area.width - logo_w) / 2, rows[0].y, logo_w, logo_h);
        frame.render_widget(Paragraph::new(lines), logo_area);
    } else {
        frame.render_widget(
            Paragraph::new("Nyaaminal")
                .alignment(Alignment::Center)
                .style(Style::default().fg(theme.primary).add_modifier(Modifier::BOLD)),
            rows[0],
        );
    }

    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled("✦ ", Style::default().fg(theme.accent)),
            Span::styled("anime terminal companion for ", Style::default().fg(theme.muted)),
            Span::styled(app.player, Style::default().fg(theme.info).add_modifier(Modifier::BOLD)),
            Span::styled(" ✦", Style::default().fg(theme.accent)),
        ]))
        .alignment(Alignment::Center),
        rows[2],
    );

    let show_btn = rows[4].width >= 32;
    let search_cols = Layout::horizontal(if show_btn {
        vec![Constraint::Min(1), Constraint::Length(1), Constraint::Length(12)]
    } else {
        vec![Constraint::Percentage(100)]
    })
    .split(rows[4]);

    let border_color = if app.motion {
        let pulse = (app.started.elapsed().as_secs_f32() * 2.2).sin() * 0.5 + 0.5;
        lerp_color(theme.primary, theme.accent, pulse)
    } else {
        theme.accent
    };
    let border = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(border_color))
        .title(Span::styled(" Search Anime ", Style::default().fg(theme.primary).add_modifier(Modifier::BOLD)))
        .style(Style::default().bg(theme.bg));
    let inner = border.inner(search_cols[0]);
    frame.render_widget(Clear, search_cols[0]);
    frame.render_widget(border, search_cols[0]);

    let prompt = " › ";
    let prompt_w = prompt.width() as u16;
    let available = inner.width.saturating_sub(prompt_w + 1) as usize;
    let mut start = app.query.len();
    let mut columns = 0;
    for (index, character) in app.query.char_indices().rev() {
        let char_width = unicode_width::UnicodeWidthChar::width(character).unwrap_or(0);
        if columns + char_width > available {
            break;
        }
        columns += char_width;
        start = index;
    }
    let visible = &app.query[start..];
    let line = if app.query.is_empty() {
        Line::from(vec![
            Span::styled(prompt, Style::default().fg(theme.accent).add_modifier(Modifier::BOLD)),
            Span::styled("Type a title, then press Enter…", Style::default().fg(theme.muted)),
        ])
    } else {
        Line::from(vec![
            Span::styled(prompt, Style::default().fg(theme.accent).add_modifier(Modifier::BOLD)),
            Span::styled(visible, Style::default().fg(theme.text)),
        ])
    };
    frame.render_widget(Paragraph::new(line), inner);
    if inner.width > prompt_w && inner.height > 0 {
        let cursor_x = inner.x + prompt_w + (visible.width() as u16).min(inner.width - prompt_w - 1);
        frame.set_cursor_position((cursor_x, inner.y));
    }

    if show_btn {
        let ready = !app.query.trim().is_empty();
        let btn_rect = search_cols[2];
        app.hits.search_button = btn_rect;
        let btn_border = Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(if ready { theme.accent } else { theme.edge }))
            .style(Style::default().bg(theme.bg));
        let btn_inner = btn_border.inner(btn_rect);
        frame.render_widget(Clear, btn_rect);
        frame.render_widget(btn_border, btn_rect);
        frame.render_widget(
            Paragraph::new("▸ Search")
                .alignment(Alignment::Center)
                .style(Style::default().fg(if ready { theme.accent } else { theme.muted }).add_modifier(Modifier::BOLD)),
            btn_inner,
        );
    }

    frame.render_widget(
        Paragraph::new("Enter / click Search   ·   Ctrl-U clear   ·   Esc quit")
            .alignment(Alignment::Center)
            .style(Style::default().fg(theme.muted)),
        rows[5],
    );
}

fn results(frame: &mut Frame<'_>, app: &mut App, area: Rect) {
    let theme = app.theme;
    let rows = Layout::vertical([Constraint::Length(2), Constraint::Min(1)]).split(area);
    let title = if app.searching {
        Line::from(vec![
            Span::styled(format!("{} ", spinner_frame(app)), Style::default().fg(theme.warn)),
            Span::styled(format!("Searching Miruro for “{}”…", app.query), Style::default().fg(theme.primary)),
        ])
    } else {
        Line::from(vec![
            Span::styled(format!("{} ", app.shows.len()), Style::default().fg(theme.accent).add_modifier(Modifier::BOLD)),
            Span::styled(format!("results for “{}”", app.query), Style::default().fg(theme.primary)),
        ])
    };
    frame.render_widget(Paragraph::new(title), rows[0]);

    let panel = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme.edge))
        .style(Style::default().bg(theme.bg));
    let inner = panel.inner(rows[1]);
    frame.render_widget(Clear, rows[1]);
    frame.render_widget(panel, rows[1]);
    app.hits.results_area = inner;

    if app.shows.is_empty() {
        let text = if app.searching {
            "Fetching anime catalogue…"
        } else if app.error.is_some() {
            "Search failed. Press r to try again, or / to change your search."
        } else {
            "No titles found. Press / and try another spelling."
        };
        frame.render_widget(
            Paragraph::new(text).style(Style::default().fg(theme.muted)).wrap(Wrap { trim: true }),
            inner,
        );
    } else {
        let items: Vec<ListItem> = app
            .shows
            .iter()
            .enumerate()
            .map(|(idx, show)| {
                let mut spans = vec![
                    Span::styled(format!("{:02} ", idx + 1), Style::default().fg(theme.muted)),
                    Span::styled(show.title.as_str(), Style::default().fg(theme.text)),
                ];
                if show.anilist_id.is_some() || show.mal_id.is_some() {
                    spans.push(Span::styled("  · metadata", Style::default().fg(theme.info)));
                }
                ListItem::new(Line::from(spans))
            })
            .collect();
        frame.render_stateful_widget(
            List::new(items)
                .highlight_symbol("▸ ")
                .highlight_style(Style::default().bg(theme.highlight).fg(theme.accent).add_modifier(Modifier::BOLD)),
            inner,
            &mut app.show_list,
        );
    }
}

fn episodes(frame: &mut Frame<'_>, app: &mut App, area: Rect) {
    let theme = app.theme;
    let rows = Layout::vertical([Constraint::Length(4), Constraint::Min(1)]).split(area);
    let title = app
        .selected_show
        .as_ref()
        .map(|show| show.title.as_str())
        .unwrap_or("");
    let dub_x = rows[0].x + title.width() as u16 + 2;
    app.hits.dub_pill = Rect::new(dub_x, rows[0].y, 5, 1);
    let meta_pills = build_show_pills(app);
    let mode_badge = if app.dub {
        Span::styled(" DUB ", Style::default().bg(theme.warn).fg(theme.bg).add_modifier(Modifier::BOLD))
    } else {
        Span::styled(" SUB ", Style::default().bg(theme.info).fg(theme.bg).add_modifier(Modifier::BOLD))
    };

    let mut header_lines = vec![Line::from(vec![
        Span::styled(title, Style::default().fg(theme.primary).add_modifier(Modifier::BOLD)),
        Span::raw("  "),
        mode_badge,
        Span::styled("  (d toggle)", Style::default().fg(theme.muted)),
    ])];
    if let Some(native) = app.metadata.as_ref().and_then(|m| m.native_title.as_deref()) {
        header_lines.push(Line::styled(native, Style::default().fg(theme.muted)));
    }
    header_lines.push(meta_pills);
    if !app.notice.is_empty() {
        header_lines.push(Line::styled(app.notice.as_str(), Style::default().fg(theme.warn)));
    }
    frame.render_widget(Paragraph::new(header_lines).wrap(Wrap { trim: true }), rows[0]);

    let wide = area.width >= 76;
    let columns = Layout::horizontal(if wide {
        vec![Constraint::Percentage(42), Constraint::Length(1), Constraint::Percentage(57)]
    } else {
        vec![Constraint::Percentage(100)]
    })
    .split(rows[1]);

    // Left: Episode selector
    let ep_title = if app.episodes.is_empty() {
        " Episodes ".to_owned()
    } else {
        format!(" Episodes ({}) ", app.episodes.len())
    };
    let ep_block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme.edge))
        .title(Span::styled(ep_title, Style::default().fg(theme.primary).add_modifier(Modifier::BOLD)))
        .style(Style::default().bg(theme.bg));
    let ep_inner = ep_block.inner(columns[0]);
    frame.render_widget(Clear, columns[0]);
    frame.render_widget(ep_block, columns[0]);
    app.hits.episodes_area = ep_inner;

    if app.loading_episodes {
        frame.render_widget(
            Paragraph::new(format!("{} Loading episodes…", spinner_frame(app))).style(Style::default().fg(theme.warn)),
            ep_inner,
        );
    } else if app.episodes.is_empty() {
        frame.render_widget(
            Paragraph::new("No episodes available.\nPress r to retry or Esc to return.")
                .style(Style::default().fg(theme.muted)),
            ep_inner,
        );
    } else {
        // Build only the visible rows: long shows have 1000+ episodes and this runs every frame.
        let height = usize::from(ep_inner.height).max(1);
        let len = app.episodes.len();
        let selected = app.episode_list.selected().map(|s| s.min(len - 1));
        let mut offset = app.episode_list.offset().min(len - 1);
        if let Some(s) = selected {
            if s < offset {
                offset = s;
            } else if s >= offset + height {
                offset = s + 1 - height;
            }
        }
        let max_title_len = ep_inner.width.saturating_sub(16) as usize;
        let items: Vec<ListItem> = app.episodes[offset..(offset + height).min(len)]
            .iter()
            .map(|ep| {
                let ep_num = ep.number.parse::<u32>().ok();
                let summary = ep_num.and_then(|n| app.episode_summaries.get(&n));
                let mut spans = vec![Span::styled(
                    format!("Ep {:>3}", ep.number),
                    Style::default().fg(theme.info).add_modifier(Modifier::BOLD),
                )];
                if ep_num.is_some_and(|n| n <= app.watched) {
                    spans.push(Span::styled(" ✓", Style::default().fg(theme.success)));
                }
                if let Some(s) = summary {
                    let t = truncate(&s.title, max_title_len.max(10));
                    spans.push(Span::styled(format!(" · {t}"), Style::default().fg(theme.text)));
                    if s.filler {
                        spans.push(Span::styled(" [Filler]", Style::default().fg(theme.warn)));
                    } else if s.recap {
                        spans.push(Span::styled(" [Recap]", Style::default().fg(theme.muted)));
                    }
                }
                ListItem::new(Line::from(spans))
            })
            .collect();
        frame.render_stateful_widget(
            List::new(items)
                .highlight_symbol("▸ ")
                .highlight_style(Style::default().bg(theme.highlight).fg(theme.accent).add_modifier(Modifier::BOLD)),
            ep_inner,
            &mut ListState::default().with_selected(selected.map(|s| s - offset)),
        );
        // Mouse hit-testing reads the offset back from the real list state.
        *app.episode_list.offset_mut() = offset;
    }

    if wide {
        show_and_episode_preview(frame, app, columns[2]);
    }
}

fn build_show_pills(app: &App) -> Line<'_> {
    let theme = app.theme;
    let Some(meta) = &app.metadata else {
        return Line::styled(
            if app.metadata_status.is_empty() {
                "Fetching AniList metadata…"
            } else {
                app.metadata_status.as_str()
            },
            Style::default().fg(theme.muted),
        );
    };
    let mut spans = Vec::new();
    if let Some(fmt) = &meta.format {
        spans.push(Span::styled(format!(" {fmt} "), Style::default().bg(theme.highlight).fg(theme.info)));
        spans.push(Span::raw(" "));
    }
    if let Some(year) = meta.season_year {
        spans.push(Span::styled(format!("{year}"), Style::default().fg(theme.text)));
        spans.push(Span::styled(" · ", Style::default().fg(theme.muted)));
    }
    if let Some(score) = meta.score {
        spans.push(Span::styled(format!("★ {score}%"), Style::default().fg(theme.warn).add_modifier(Modifier::BOLD)));
        spans.push(Span::styled(" · ", Style::default().fg(theme.muted)));
    }
    if let Some(studio) = &meta.studio {
        spans.push(Span::styled(studio.as_str(), Style::default().fg(theme.primary)));
        spans.push(Span::styled(" · ", Style::default().fg(theme.muted)));
    }
    if !meta.genres.is_empty() {
        spans.push(Span::styled(meta.genres.join(", "), Style::default().fg(theme.muted)));
    }
    Line::from(spans)
}

fn show_and_episode_preview(frame: &mut Frame<'_>, app: &mut App, area: Rect) {
    let theme = app.theme;
    let rows = Layout::vertical([Constraint::Percentage(52), Constraint::Length(1), Constraint::Percentage(47)])
        .split(area);

    // Top: Show preview card (poster + synopsis)
    let show_block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme.edge))
        .title(Span::styled(" Show Preview ", Style::default().fg(theme.primary).add_modifier(Modifier::BOLD)))
        .style(Style::default().bg(theme.bg));
    let show_inner = show_block.inner(rows[0]);
    frame.render_widget(Clear, rows[0]);
    frame.render_widget(show_block, rows[0]);

    let has_poster = show_inner.width >= 30 && show_inner.height >= 8;
    let show_cols = Layout::horizontal(if has_poster {
        vec![Constraint::Length(20), Constraint::Length(2), Constraint::Min(1)]
    } else {
        vec![Constraint::Percentage(100)]
    })
    .split(show_inner);

    if has_poster {
        if app.direct_kitty() && app.poster_art.is_some() {
            app.kitty.request(crate::kitty::Slot::Poster, app.poster_key, show_cols[0]);
        } else if let Some(poster) = app.poster.as_mut() {
            frame.render_stateful_widget(StatefulImage::default(), show_cols[0], poster);
        } else {
            frame.render_widget(
                Paragraph::new(app.artwork_status.as_str())
                    .style(Style::default().fg(theme.muted))
                    .wrap(Wrap { trim: true }),
                show_cols[0],
            );
        }
    }
    let syn_area = if has_poster { show_cols[2] } else { show_cols[0] };
    let show_text = if !app.metadata_status.is_empty() {
        format!("{}\nPress r to retry metadata.", app.metadata_status)
    } else if app.synopsis {
        app.metadata
            .as_ref()
            .map(|m| if m.synopsis.is_empty() { "No show synopsis available." } else { m.synopsis.as_str() })
            .unwrap_or("No show synopsis available.")
            .to_owned()
    } else {
        "Synopsis hidden to avoid spoilers.\nPress s to reveal show & episode synopses.".into()
    };
    frame.render_widget(
        Paragraph::new(show_text)
            .style(Style::default().fg(if app.synopsis { theme.text } else { theme.muted }))
            .wrap(Wrap { trim: true }),
        syn_area,
    );

    // Bottom: Selected episode preview card (thumbnail + episode info)
    let ep_block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme.accent))
        .title(Span::styled(" Episode Preview ", Style::default().fg(theme.accent).add_modifier(Modifier::BOLD)))
        .style(Style::default().bg(theme.bg));
    let ep_inner = ep_block.inner(rows[2]);
    frame.render_widget(Clear, rows[2]);
    frame.render_widget(ep_block, rows[2]);

    let Some(ep) = app.episode_list.selected().and_then(|i| app.episodes.get(i)) else {
        frame.render_widget(
            Paragraph::new("Select an episode to preview.").style(Style::default().fg(theme.muted)),
            ep_inner,
        );
        return;
    };
    let ep_num = ep.number.parse::<u32>().ok();
    let summary = ep_num.and_then(|n| app.episode_summaries.get(&n));
    let has_thumb_url = summary.is_some_and(|s| s.thumbnail.is_some())
        || ep_num.is_some_and(|n| app.episode_thumb_art.contains_key(&n));
    let has_thumb = ep_inner.width >= 38 && ep_inner.height >= 7 && has_thumb_url;

    let ep_cols = Layout::horizontal(if has_thumb {
        vec![Constraint::Length(28), Constraint::Length(2), Constraint::Min(1)]
    } else {
        vec![Constraint::Percentage(100)]
    })
    .split(ep_inner);

    if has_thumb {
        if app.direct_kitty() && ep_num.is_some_and(|n| app.episode_thumb_art.contains_key(&n)) {
            if let Some(n) = ep_num {
                // Show ID in the high bits so another show's episode N is never mistaken for this one.
                let key = (app.show_id << 32) | u64::from(n);
                app.kitty.request(crate::kitty::Slot::EpisodeThumb, key, ep_cols[0]);
            }
        } else if let Some(proto) = ep_num.and_then(|n| app.episode_thumbs.get_mut(&n)) {
            frame.render_stateful_widget(StatefulImage::default(), ep_cols[0], proto);
        } else {
            frame.render_widget(
                Paragraph::new(format!("{} Loading thumbnail…", spinner_frame(app)))
                    .style(Style::default().fg(theme.muted)),
                ep_cols[0],
            );
        }
    }

    let info_area = if has_thumb { ep_cols[2] } else { ep_cols[0] };
    let ep_title = summary
        .map(|s| s.title.as_str())
        .unwrap_or("Title unavailable");
    let mut lines = vec![Line::from(vec![
        Span::styled(format!("Episode {} ", ep.number), Style::default().fg(theme.info).add_modifier(Modifier::BOLD)),
        Span::styled("· ", Style::default().fg(theme.muted)),
        Span::styled(ep_title, Style::default().fg(theme.text).add_modifier(Modifier::BOLD)),
    ])];

    let mut meta_spans = Vec::new();
    if let Some(aired) = summary.and_then(|s| s.aired.as_deref()) {
        meta_spans.push(Span::styled(format!("Aired {aired}"), Style::default().fg(theme.muted)));
    }
    if let Some(score) = summary.and_then(|s| s.score) {
        if !meta_spans.is_empty() {
            meta_spans.push(Span::styled("  ·  ", Style::default().fg(theme.muted)));
        }
        meta_spans.push(Span::styled(format!("★ {score:.2}"), Style::default().fg(theme.warn)));
    }
    if let Some(runtime) = summary.and_then(|s| s.runtime) {
        if !meta_spans.is_empty() {
            meta_spans.push(Span::styled("  ·  ", Style::default().fg(theme.muted)));
        }
        meta_spans.push(Span::styled(format!("{runtime} min"), Style::default().fg(theme.muted)));
    }
    if summary.is_some_and(|s| s.filler) {
        meta_spans.push(Span::styled("  [Filler]", Style::default().fg(theme.warn)));
    } else if summary.is_some_and(|s| s.recap) {
        meta_spans.push(Span::styled("  [Recap]", Style::default().fg(theme.muted)));
    }
    if !meta_spans.is_empty() {
        lines.push(Line::from(meta_spans));
    }
    lines.push(Line::raw(""));
    if app.synopsis {
        let ep_syn = summary
            .and_then(|s| s.synopsis.as_deref())
            .filter(|s| !s.is_empty())
            .unwrap_or(if app.episode_guide_loading {
                "Loading episode synopsis…"
            } else if !app.episode_guide_status.is_empty() {
                app.episode_guide_status.as_str()
            } else {
                "No episode synopsis available."
            });
        lines.push(Line::styled(ep_syn, Style::default().fg(theme.text)));
    } else {
        lines.push(Line::styled("Spoiler mode on · press s to reveal synopsis", Style::default().fg(theme.muted)));
    }

    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: true }), info_area);
}

fn playing(frame: &mut Frame<'_>, app: &mut App, area: Rect) {
    let theme = app.theme;
    let wide = area.width >= 66 && area.height >= 17;
    let columns = Layout::horizontal(if wide {
        vec![Constraint::Length(24), Constraint::Length(2), Constraint::Min(1)]
    } else {
        vec![Constraint::Percentage(100)]
    })
    .split(area);

    let main = if wide {
        let art_block = Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(theme.edge))
            .style(Style::default().bg(theme.bg));
        let art_inner = art_block.inner(columns[0]);
        frame.render_widget(Clear, columns[0]);
        frame.render_widget(art_block, columns[0]);
        if app.direct_kitty() && app.poster_art.is_some() {
            app.kitty.request(crate::kitty::Slot::Poster, app.poster_key, art_inner);
        } else if let Some(poster) = app.poster.as_mut() {
            frame.render_stateful_widget(StatefulImage::default(), art_inner, poster);
        } else {
            frame.render_widget(
                Paragraph::new(app.artwork_status.as_str())
                    .wrap(Wrap { trim: true })
                    .style(Style::default().fg(theme.muted)),
                art_inner,
            );
        }
        columns[2]
    } else {
        columns[0]
    };

    let card = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme.edge))
        .style(Style::default().bg(theme.bg));
    let card_inner = card.inner(main);
    frame.render_widget(Clear, main);
    frame.render_widget(card, main);

    let rows = Layout::vertical([
        Constraint::Length(5),
        Constraint::Length(2),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(2),
        Constraint::Min(0),
    ])
    .split(card_inner);

    let title = app
        .metadata
        .as_ref()
        .map(|metadata| metadata.title.as_str())
        .or_else(|| app.selected_show.as_ref().map(|show| show.title.as_str()))
        .unwrap_or("");
    let episode = app
        .playing_episode
        .and_then(|index| app.episodes.get(index))
        .map(|episode| episode.number.as_str())
        .unwrap_or("");
    let ep_num = episode.parse::<u32>().ok();
    let ep_summary = ep_num.and_then(|n| app.episode_summaries.get(&n));
    let ep_title = app
        .episode_metadata
        .as_ref()
        .map(|m| m.title.as_str())
        .filter(|t| !t.is_empty())
        .or_else(|| ep_summary.map(|s| s.title.as_str()))
        .unwrap_or("Episode title unavailable");
    let aired = app
        .episode_metadata
        .as_ref()
        .and_then(|m| m.aired.as_deref())
        .or_else(|| ep_summary.and_then(|s| s.aired.as_deref()))
        .unwrap_or("unavailable");

    frame.render_widget(
        Paragraph::new(vec![
            Line::styled(title, Style::default().fg(theme.primary).add_modifier(Modifier::BOLD)),
            Line::from(vec![
                Span::styled(format!("Episode {episode}"), Style::default().fg(theme.info).add_modifier(Modifier::BOLD)),
                Span::styled(format!("  ·  {}", if app.dub { "dub" } else { "sub" }), Style::default().fg(theme.muted)),
            ]),
            Line::styled(ep_title, Style::default().fg(theme.text)),
            Line::styled(format!("Air date: {aired}"), Style::default().fg(theme.muted)),
        ])
        .wrap(Wrap { trim: true }),
        rows[0],
    );

    let state_line = if app.launching {
        Line::from(vec![
            Span::styled(format!("{} ", spinner_frame(app)), Style::default().fg(theme.warn)),
            Span::styled(format!("Resolving stream and opening {}…", app.player), Style::default().fg(theme.warn)),
        ])
    } else {
        match &app.playback {
            Some(playback) if playback.ended => {
                Line::styled("■ Playback ended · press n for next episode", Style::default().fg(theme.info))
            }
            Some(playback) if !playback.connected => {
                Line::styled(
                    format!("◌ {} telemetry unavailable · no estimated progress", app.player),
                    Style::default().fg(theme.muted),
                )
            }
            Some(playback) if playback.paused => {
                Line::styled(
                    format!("⏸ Paused in {}", app.player),
                    Style::default().fg(theme.warn).add_modifier(Modifier::BOLD),
                )
            }
            Some(_) => {
                let eq = equalizer(app);
                Line::from(vec![
                    Span::styled(
                        format!("▶ Playing in {}  ", app.player),
                        Style::default().fg(theme.success).add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(eq, Style::default().fg(theme.accent)),
                ])
            }
            None if app.error.is_some() => {
                Line::styled("⚠ Playback unavailable · press r to retry", Style::default().fg(theme.accent))
            }
            None => Line::styled(
                format!("Waiting for actual {} telemetry…", app.player),
                Style::default().fg(theme.muted),
            ),
        }
    };
    frame.render_widget(Paragraph::new(state_line).wrap(Wrap { trim: true }), rows[1]);

    if let Some(playback) = app.playback.as_ref().filter(|playback| playback.connected) {
        if playback.duration.is_finite() && playback.duration > 0.0 && playback.position.is_finite() {
            let ratio = (playback.position / playback.duration).clamp(0.0, 1.0);
            frame.render_widget(
                Gauge::default()
                    .ratio(ratio)
                    .use_unicode(true)
                    .label(Span::styled(
                        format!(" {} / {}  ({:.0}%) ", time(playback.position), time(playback.duration), ratio * 100.0),
                        Style::default().fg(theme.text).add_modifier(Modifier::BOLD),
                    ))
                    .gauge_style(Style::default().fg(theme.primary).bg(theme.highlight)),
                rows[2],
            );
        } else {
            frame.render_widget(
                Paragraph::new(format!("{} / duration unavailable", time(playback.position)))
                    .style(Style::default().fg(theme.muted)),
                rows[2],
            );
        }
    } else {
        frame.render_widget(Paragraph::new("--:-- / --:--").style(Style::default().fg(theme.muted)), rows[2]);
    }

    let notice = match app.current_skip() {
        Some(segment) => Line::styled(
            format!("⏭ Enter skips the {} (until {})", segment.label, time(segment.end)),
            Style::default().fg(theme.accent).add_modifier(Modifier::BOLD),
        ),
        None => Line::styled(app.notice.as_str(), Style::default().fg(theme.muted)),
    };
    frame.render_widget(Paragraph::new(notice), rows[3]);

    frame.render_widget(
        Paragraph::new("Space pause   ·   ← / → seek 10s   ·   p / n episode")
            .style(Style::default().fg(theme.info))
            .wrap(Wrap { trim: true }),
        rows[4],
    );
    synopsis(frame, app, rows[5]);
}

fn equalizer(app: &App) -> String {
    if !app.motion {
        return "▂▅▃▆".to_owned();
    }
    let tick = (app.started.elapsed().as_millis() / 110) as usize;
    (0..5)
        .map(|i| {
            let idx = (tick * (i + 2) + i * 3) % BARS.len();
            BARS[idx]
        })
        .collect()
}

fn synopsis(frame: &mut Frame<'_>, app: &App, area: Rect) {
    let theme = app.theme;
    let show = if !app.metadata_status.is_empty() {
        format!("{}\nPress r to retry metadata.", app.metadata_status)
    } else if app.synopsis {
        app.metadata
            .as_ref()
            .map(|metadata| {
                if metadata.synopsis.is_empty() {
                    "No show synopsis available."
                } else {
                    metadata.synopsis.as_str()
                }
            })
            .unwrap_or("No show synopsis available.")
            .to_owned()
    } else {
        "Hidden. Press s to reveal spoilers.".into()
    };
    let text = if matches!(app.screen, Screen::Playing) {
        let episode = if !app.synopsis {
            "Hidden. Press s to reveal spoilers."
        } else if !app.episode_metadata_status.is_empty() {
            app.episode_metadata_status.as_str()
        } else {
            app.episode_metadata
                .as_ref()
                .map(|metadata| metadata.synopsis.as_str())
                .filter(|synopsis| !synopsis.is_empty())
                .unwrap_or("No episode synopsis available.")
        };
        format!("Episode synopsis\n{episode}\n\nShow synopsis (AniList)\n{show}")
    } else {
        format!("Show synopsis (AniList)\n{show}")
    };
    frame.render_widget(
        Paragraph::new(text)
            .wrap(Wrap { trim: true })
            .style(Style::default().fg(theme.muted)),
        area,
    );
}

fn login(frame: &mut Frame<'_>, app: &App, area: Rect) {
    let theme = app.theme;
    let muted = Style::default().fg(theme.muted);
    let mut lines = Vec::new();
    if let Some(user) = app.anilist_user() {
        lines.push(Line::from(vec![
            Span::raw("Logged in as "),
            Span::styled(user, Style::default().fg(theme.primary).add_modifier(Modifier::BOLD)),
        ]));
        lines.push(Line::raw("Episodes are saved to your list once you pass 85% of them."));
        lines.push(Line::raw(""));
        lines.push(Line::styled("Enter log out   ·   Esc close", muted));
    } else {
        lines.push(Line::raw("1. Approve Nyaaminal in your browser. If it did not open, visit:"));
        lines.push(Line::styled(crate::anilist::LOGIN_URL, Style::default().fg(theme.info)));
        lines.push(Line::raw(""));
        lines.push(Line::raw("2. Paste the token here and press Enter."));
        let length = app.login.as_deref().map_or(0, str::len);
        lines.push(Line::from(vec![
            Span::styled(" › ", Style::default().fg(theme.accent).add_modifier(Modifier::BOLD)),
            if length == 0 {
                Span::styled("waiting for the token…", muted)
            } else {
                Span::styled(format!("{length} characters (hidden)"), Style::default().fg(theme.success))
            },
        ]));
        lines.push(Line::styled(app.login_status.as_str(), Style::default().fg(theme.warn)));
        lines.push(Line::raw(""));
        lines.push(Line::styled("Enter log in   ·   Ctrl-U clear   ·   Esc cancel", muted));
    }
    let panel = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme.accent))
        .title(Span::styled(" AniList ", Style::default().fg(theme.primary).add_modifier(Modifier::BOLD)))
        .style(Style::default().bg(theme.bg).fg(theme.text));
    frame.render_widget(Clear, area);
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: true }).block(panel), area);
}

/// A clickable footer item; clicking it presses `key`.
struct Pill {
    label: String,
    color: Color,
    key: KeyCode,
    x: u16,
    row: u16,
}

/// The footer items, flowed over as many rows as `width` needs.
fn pills(app: &App, width: u16) -> Vec<Pill> {
    let theme = app.theme;
    let art_mode = match app.picker.protocol_type() {
        ratatui_image::picker::ProtocolType::Kitty => "kitty",
        ratatui_image::picker::ProtocolType::Iterm2 => "iterm2",
        ratatui_image::picker::ProtocolType::Sixel => "sixel",
        ratatui_image::picker::ProtocolType::Halfblocks => "halfblocks",
    };
    let switch = |on: bool| if on { ("on", theme.info) } else { ("off", theme.muted) };
    let (motion, motion_color) = switch(app.motion);
    let (discord, discord_color) = switch(app.discord.is_some());
    let (skip, skip_color) = switch(app.auto_skip);
    let user = app.anilist_user();
    let mut items = vec![
        (format!("F2 motion {motion}"), motion_color, KeyCode::F(2)),
        (format!("F3 art: {art_mode}"), theme.primary, KeyCode::F(3)),
        (format!("F4 theme: {}", theme.name), theme.primary, KeyCode::F(4)),
        (format!("F5 discord {discord}"), discord_color, KeyCode::F(5)),
        (format!("F6 auto-skip {skip}"), skip_color, KeyCode::F(6)),
        (format!("F7 anilist: {}", user.unwrap_or("log in")), switch(user.is_some()).1, KeyCode::F(7)),
    ];
    if app.retry.is_some() {
        items.push(("r retry".into(), theme.accent, KeyCode::Char('r')));
    }
    let (mut x, mut row) = (0, 0);
    items
        .into_iter()
        .map(|(label, color, key)| {
            let label_width = label.width() as u16;
            if x > 0 && x + label_width > width {
                (x, row) = (0, row + 1);
            }
            let pill = Pill { label, color, key, x, row };
            x += label_width + 3;
            pill
        })
        .collect()
}

fn footer(frame: &mut Frame<'_>, app: &mut App, pills: Vec<Pill>, area: Rect) {
    let theme = app.theme;
    let keys = match app.screen {
        _ if app.login.is_some() => "",
        Screen::Home => "Enter search   Esc quit",
        Screen::Results => "↑↓ / click choose   Enter episodes   / search   Esc back   q quit",
        Screen::Episodes => "↑↓ / click choose   Enter play   d sub/dub   s spoiler   Esc back",
        Screen::Playing => "Esc stop / back   s spoiler   / search   q quit",
    };
    frame.render_widget(Paragraph::new(keys).style(Style::default().fg(theme.muted)), area);
    for pill in pills {
        let hit = Rect::new(area.x + pill.x, area.y + 1 + pill.row, pill.label.width() as u16, 1).intersection(area);
        if !hit.is_empty() {
            frame.render_widget(Paragraph::new(pill.label).style(Style::default().fg(pill.color)), hit);
            app.hits.pills.push((hit, pill.key));
        }
    }
}

fn truncate(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        return s.to_owned();
    }
    let mut out: String = s.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('…');
    out
}

fn time(seconds: f64) -> String {
    if !seconds.is_finite() || seconds < 0.0 {
        return "--:--".into();
    }
    let seconds = seconds as u64;
    if seconds >= 3600 {
        format!("{}:{:02}:{:02}", seconds / 3600, seconds / 60 % 60, seconds % 60)
    } else {
        format!("{}:{:02}", seconds / 60, seconds % 60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::{backend::TestBackend, Terminal};
    use ratatui_image::picker::Picker;

    #[test]
    fn playing_labels_and_hides_show_and_episode_synopses() {
        let mut terminal = Terminal::new(TestBackend::new(110, 40)).unwrap();
        let mut app = App::new(false, Picker::halfblocks());
        app.screen = Screen::Playing;
        app.metadata = Some(crate::media::Metadata {
            title: "Test show".into(),
            native_title: None,
            synopsis: "Show secret".into(),
            cover_url: None,
            episodes: Some(1),
            format: Some("TV".into()),
            status: None,
            season_year: Some(2024),
            score: Some(88),
            genres: vec![],
            studio: None,
            duration: None,
            streaming_episodes: vec![],
        });
        app.episode_metadata = Some(crate::media::EpisodeMetadata {
            title: "Test episode".into(),
            synopsis: "Episode secret".into(),
            aired: Some("2020-04-12".into()),
            score: Some(4.5),
            runtime: Some(24),
        });
        for revealed in [false, true] {
            app.synopsis = revealed;
            terminal.draw(|frame| draw(frame, &mut app, Duration::ZERO)).unwrap();
            let text: String = terminal.backend().buffer().content.iter().map(|cell| cell.symbol()).collect();
            for label in [
                "Test episode",
                "Air date: 2020-04-12",
                "Episode synopsis",
                "Show synopsis (AniList)",
            ] {
                assert!(text.contains(label), "Missing {label}");
            }
            assert_eq!(text.contains("Show secret"), revealed);
            assert_eq!(text.contains("Episode secret"), revealed);
        }
        app.episode_metadata = None;
        app.episode_metadata_status = "Episode metadata unavailable for noninteger specials".into();
        terminal.draw(|frame| draw(frame, &mut app, Duration::ZERO)).unwrap();
        let text: String = terminal.backend().buffer().content.iter().map(|cell| cell.symbol()).collect();
        assert!(text.contains("Episode metadata unavailable for noninteger specials"));
        assert!(text.contains("Show secret"));
        assert!(!text.contains("Episode secret"));
        assert_eq!(time(f64::NAN), "--:--");
        assert_eq!(time(3661.0), "1:01:01");
    }

    #[test]
    fn long_episode_list_renders_selection_and_keeps_click_offset() {
        let mut terminal = Terminal::new(TestBackend::new(110, 30)).unwrap();
        let mut app = App::new(false, Picker::halfblocks());
        app.screen = Screen::Episodes;
        app.episodes = (1..=1200).map(|n| crate::miruro::Episode { number: n.to_string() }).collect();
        app.episode_list.select(Some(1100));
        terminal.draw(|frame| draw(frame, &mut app, Duration::ZERO)).unwrap();
        let area = app.hits.episodes_area;
        let offset = app.episode_list.offset();
        assert!(offset <= 1100 && 1100 < offset + area.height as usize);
        let row = |y: u16| -> String {
            (area.x..area.right()).map(|x| terminal.backend().buffer()[(x, y)].symbol()).collect()
        };
        let selected_row = area.y + (1100 - offset) as u16;
        assert!(row(selected_row).contains("▸ Ep 1101"), "{}", row(selected_row));
        assert!(row(area.y).contains(&format!("Ep {}", offset + 1)));

        app.episode_list.select(Some(3));
        terminal.draw(|frame| draw(frame, &mut app, Duration::ZERO)).unwrap();
        assert_eq!(app.episode_list.offset(), 3, "scrolling up pins the selection to the top");
    }

    #[test]
    fn logo_rows_line_up() {
        for logo in [LOGO, LOGO_COMPACT] {
            let width = logo_width(logo);
            for row in logo {
                // Equal display width keeps ears and tail on their letters; one column per char rules
                // out double-width glyphs that render differently across terminals.
                assert_eq!(row.width() as u16, width, "{row:?}");
                assert_eq!(row.chars().count(), usize::from(width), "{row:?}");
            }
        }
    }

    #[test]
    fn home_picks_the_largest_logo_that_fits_and_keeps_it_aligned() {
        for (width, logo) in [(110, LOGO), (80, LOGO_COMPACT)] {
            let mut terminal = Terminal::new(TestBackend::new(width, 34)).unwrap();
            let mut app = App::new(false, Picker::halfblocks());
            terminal.draw(|frame| draw(frame, &mut app, Duration::ZERO)).unwrap();
            let buf = terminal.backend().buffer();
            let rows: Vec<String> = (0..buf.area.height)
                .map(|y| (0..buf.area.width).map(|x| buf[(x, y)].symbol()).collect())
                .collect();
            // Column where `text` starts in `row`, counted in cells.
            let col = |row: &str, text: &str| row.find(text).map(|byte| row[..byte].chars().count());
            let first = logo[0].trim();
            let top = rows.iter().position(|row| row.contains(first)).expect("logo on screen");
            let left = col(&rows[top], first).unwrap() - (logo[0].chars().count() - logo[0].trim_start().chars().count());
            for (i, line) in logo.iter().enumerate() {
                let text = line.trim();
                let indent = line.chars().count() - line.trim_start().chars().count();
                assert_eq!(col(&rows[top + i], text), Some(left + indent), "logo row {i} at width {width}");
            }
        }
    }

    #[test]
    fn undersized_screen_shows_resize_instead_of_home() {
        let mut terminal = Terminal::new(TestBackend::new(19, 7)).unwrap();
        let mut app = App::new(false, Picker::halfblocks());
        terminal.draw(|frame| draw(frame, &mut app, Duration::ZERO)).unwrap();
        let text: String = terminal.backend().buffer().content.iter().map(|cell| cell.symbol()).collect();
        assert!(text.contains("Enlarge to 20 × 8"));
        assert!(!text.contains("Search Anime"));
    }

    #[test]
    fn clickable_search_and_footer_pills_trigger_actions() {
        use crossterm::event::{KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
        use ratatui_image::picker::ProtocolType;

        let mut terminal = Terminal::new(TestBackend::new(110, 34)).unwrap();
        let mut app = App::new(false, Picker::halfblocks());
        app.query = "frieren".into();
        terminal.draw(|frame| draw(frame, &mut app, Duration::ZERO)).unwrap();

        let pill = |app: &App, key| app.hits.pills.iter().find(|(_, k)| *k == key).expect("pill on screen").0;
        let m = pill(&app, KeyCode::F(2));
        let a = pill(&app, KeyCode::F(3));
        let skip = pill(&app, KeyCode::F(6));
        let s = app.hits.search_button;
        assert!(m.width > 0 && a.width > 0 && s.width > 0);

        app.mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: m.x,
            row: m.y,
            modifiers: KeyModifiers::NONE,
        });
        assert!(app.motion);

        let before_art = app.picker.protocol_type();
        app.mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: a.x,
            row: a.y,
            modifiers: KeyModifiers::NONE,
        });
        assert_ne!(app.picker.protocol_type(), before_art);
        assert_eq!(app.picker.protocol_type(), ProtocolType::Kitty);

        assert!(!app.auto_skip, "auto-skip is opt-in");
        app.mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: skip.x,
            row: skip.y,
            modifiers: KeyModifiers::NONE,
        });
        assert!(app.auto_skip);

        app.mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: s.x + 1,
            row: s.y + 1,
            modifiers: KeyModifiers::NONE,
        });
        assert!(app.screen == Screen::Results);
        assert!(app.searching);
    }

    #[test]
    fn footer_pills_wrap_on_narrow_terminals() {
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
        let mut app = App::new(false, Picker::halfblocks());
        terminal.draw(|frame| draw(frame, &mut app, Duration::ZERO)).unwrap();
        assert_eq!(app.hits.pills.len(), 6, "every pill stays reachable");
        let text: String = terminal.backend().buffer().content.iter().map(|cell| cell.symbol()).collect();
        assert!(text.contains("F2 motion off") && text.contains("F7 anilist: log in"));
    }

    #[test]
    #[ignore]
    fn dump_screenshots() {
        use serde_json::{json, Value};

        fn color_rgb(c: Color, default: (u8, u8, u8)) -> [u8; 3] {
            match c {
                Color::Rgb(r, g, b) => [r, g, b],
                _ => [default.0, default.1, default.2],
            }
        }

        fn serialize_buffer(buf: &ratatui::buffer::Buffer, name: &str, images: Vec<Value>) -> Value {
            let mut rows = Vec::with_capacity(buf.area.height as usize);
            for y in 0..buf.area.height {
                let mut row = Vec::with_capacity(buf.area.width as usize);
                for x in 0..buf.area.width {
                    let cell = &buf[(x, y)];
                    row.push(json!({
                        "s": cell.symbol(),
                        "fg": color_rgb(cell.fg, (240, 238, 248)),
                        "bg": color_rgb(cell.bg, (24, 22, 38)),
                        "b": cell.modifier.contains(Modifier::BOLD),
                    }));
                }
                rows.push(Value::Array(row));
            }
            json!({
                "name": name,
                "width": buf.area.width,
                "height": buf.area.height,
                "rows": rows,
                "images": images,
            })
        }

        // Rendered to PNGs by scripts/screenshots.swift, which runs this test first.
        let scratch = concat!(env!("CARGO_MANIFEST_DIR"), "/target/screenshots");
        std::fs::create_dir_all(scratch).unwrap();
        let cover_path = format!("{scratch}/cover.png");
        let thumb_path = format!("{scratch}/ep1.png");

        let mut kitty_picker = Picker::halfblocks();
        kitty_picker.set_protocol_type(ratatui_image::picker::ProtocolType::Kitty);

        let meta = crate::media::lookup(Some(154587), Some(52991), "Frieren: Beyond Journey's End").unwrap();
        let cover_art = meta.cover_url.as_deref().and_then(|u| crate::media::cover(u).ok());
        if let Some(art) = &cover_art {
            art.image.save(&cover_path).unwrap();
        }
        let guide = crate::media::episode_guide(Some(154587), Some(52991)).unwrap_or_default();
        let ep1_thumb_url = guide
            .iter()
            .find(|e| e.number == 1)
            .and_then(|e| e.thumbnail.as_deref())
            .or_else(|| {
                meta.streaming_episodes
                    .iter()
                    .find(|e| e.number == 1)
                    .and_then(|e| e.thumbnail.as_deref())
            });
        let ep1_art = ep1_thumb_url.and_then(|u| crate::media::cover(u).ok());
        if let Some(art) = &ep1_art {
            art.image.save(&thumb_path).unwrap();
        }

        let mut frames = Vec::new();

        // 1. Home
        {
            let mut terminal = Terminal::new(TestBackend::new(112, 34)).unwrap();
            let mut app = App::new(true, kitty_picker.clone());
            app.effect = tachyonfx::fx::sleep(0);
            app.query = "frieren".into();
            terminal.draw(|frame| draw(frame, &mut app, Duration::from_millis(16))).unwrap();
            frames.push(serialize_buffer(terminal.backend().buffer(), "preview-home", vec![]));
        }

        // 2. Results
        {
            let mut terminal = Terminal::new(TestBackend::new(112, 34)).unwrap();
            let mut app = App::new(true, kitty_picker.clone());
            app.effect = tachyonfx::fx::sleep(0);
            app.screen = Screen::Results;
            app.query = "frieren".into();
            app.shows = vec![
                crate::miruro::Show { id: "154587:frieren-beyond-journeys-end:52991".into(), title: "Frieren: Beyond Journey's End".into(), anilist_id: Some(154587), mal_id: Some(52991) },
                crate::miruro::Show { id: "182255:frieren-season-2:59978".into(), title: "Frieren: Beyond Journey's End Season 2".into(), anilist_id: Some(182255), mal_id: Some(59978) },
                crate::miruro::Show { id: "170068:frieren-mini-anime:56805".into(), title: "Frieren: Beyond Journey's End Mini Anime".into(), anilist_id: Some(170068), mal_id: Some(56805) },
            ];
            app.show_list.select(Some(0));
            terminal.draw(|frame| draw(frame, &mut app, Duration::from_millis(16))).unwrap();
            frames.push(serialize_buffer(terminal.backend().buffer(), "preview-results", vec![]));
        }

        // 3. Episodes + Preview
        {
            let mut terminal = Terminal::new(TestBackend::new(124, 38)).unwrap();
            let mut app = App::new(true, kitty_picker.clone());
            app.effect = tachyonfx::fx::sleep(0);
            app.screen = Screen::Episodes;
            app.selected_show = Some(crate::miruro::Show {
                id: "154587:frieren-beyond-journeys-end:52991".into(),
                title: "Frieren: Beyond Journey's End".into(),
                anilist_id: Some(154587),
                mal_id: Some(52991),
            });
            app.anilist_id = Some(154587);
            app.mal_id = Some(52991);
            for s in &guide {
                app.episode_summaries.insert(s.number, s.clone());
            }
            for se in &meta.streaming_episodes {
                app.episode_summaries.entry(se.number).or_insert_with(|| crate::media::EpisodeSummary {
                    number: se.number,
                    title: se.title.clone(),
                    synopsis: None,
                    aired: None,
                    score: None,
                    runtime: None,
                    thumbnail: se.thumbnail.clone(),
                    filler: false,
                    recap: false,
                });
            }
            app.metadata = Some(meta.clone());
            app.episodes = (1..=28).map(|n| crate::miruro::Episode { number: n.to_string() }).collect();
            app.poster_key = 1;
            app.episode_list.select(Some(0));
            app.poster_art = cover_art.as_ref().map(|a| crate::media::Art {
                image: a.image.clone(),
                png_base64: a.png_base64.clone(),
            });
            if let Some(a) = ep1_art.as_ref() {
                app.episode_thumb_art.insert(1, crate::media::Art {
                    image: a.image.clone(),
                    png_base64: a.png_base64.clone(),
                });
            }
            terminal.draw(|frame| draw(frame, &mut app, Duration::from_millis(16))).unwrap();
            let mut imgs = Vec::new();
            for req in app.kitty.pending_requests() {
                let path = match req.slot {
                    crate::kitty::Slot::Poster if cover_art.is_some() => &cover_path,
                    crate::kitty::Slot::EpisodeThumb if ep1_art.is_some() => &thumb_path,
                    _ => continue,
                };
                imgs.push(json!({
                    "path": path,
                    "x": req.area.x,
                    "y": req.area.y,
                    "width": req.area.width,
                    "height": req.area.height,
                }));
            }
            frames.push(serialize_buffer(terminal.backend().buffer(), "preview-episodes", imgs));
        }

        // 4. Playing in IINA
        {
            let mut terminal = Terminal::new(TestBackend::new(124, 36)).unwrap();
            let mut app = App::new(true, kitty_picker);
            app.effect = tachyonfx::fx::sleep(0);
            app.screen = Screen::Playing;
            app.selected_show = Some(crate::miruro::Show {
                id: "154587:frieren-beyond-journeys-end:52991".into(),
                title: "Frieren: Beyond Journey's End".into(),
                anilist_id: Some(154587),
                mal_id: Some(52991),
            });
            app.metadata = Some(meta);
            app.episodes = (1..=28).map(|n| crate::miruro::Episode { number: n.to_string() }).collect();
            app.playing_episode = Some(0);
            let ep1_meta = guide.iter().find(|e| e.number == 1).map(|s| crate::media::EpisodeMetadata {
                title: s.title.clone(),
                synopsis: s.synopsis.clone().unwrap_or_default(),
                aired: s.aired.clone(),
                score: s.score,
                runtime: s.runtime,
            });
            app.episode_metadata = ep1_meta;
            app.poster_key = 1;
            app.poster_art = cover_art.as_ref().map(|a| crate::media::Art {
                image: a.image.clone(),
                png_base64: a.png_base64.clone(),
            });
            app.playback = Some(crate::player::Playback {
                position: 862.0,
                duration: 1450.0,
                paused: false,
                connected: true,
                ended: false,
            });
            terminal.draw(|frame| draw(frame, &mut app, Duration::from_millis(16))).unwrap();
            let mut imgs = Vec::new();
            for req in app.kitty.pending_requests() {
                if matches!(req.slot, crate::kitty::Slot::Poster) && cover_art.is_some() {
                    imgs.push(json!({
                        "path": cover_path,
                        "x": req.area.x,
                        "y": req.area.y,
                        "width": req.area.width,
                        "height": req.area.height,
                    }));
                }
            }
            frames.push(serialize_buffer(terminal.backend().buffer(), "preview-playing", imgs));
        }

        std::fs::write(format!("{scratch}/frames.json"), serde_json::to_string(&frames).unwrap()).unwrap();
    }
}
