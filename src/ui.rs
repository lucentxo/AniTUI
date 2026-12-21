use crate::{App, Screen};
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

/// One surface color for the screen and every panel, so boxes differ only by their borders.
pub const BG: Color = Color::Rgb(24, 22, 38);
const HIGHLIGHT: Color = Color::Rgb(42, 38, 66);
const TEXT: Color = Color::Rgb(240, 238, 248);
const LAVENDER: Color = Color::Rgb(187, 154, 247);
const ROSE: Color = Color::Rgb(255, 137, 180);
const CYAN: Color = Color::Rgb(125, 207, 255);
const GOLD: Color = Color::Rgb(224, 175, 104);
const MINT: Color = Color::Rgb(158, 206, 106);
pub const MUTED: Color = Color::Rgb(132, 127, 165);
const EDGE: Color = Color::Rgb(56, 50, 82);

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
    app.hits = Default::default();
    app.kitty.begin_frame();
    let area = frame.area();
    frame.render_widget(Block::default().style(Style::default().bg(BG).fg(TEXT)), area);
    if area.width < 20 || area.height < 8 {
        frame.render_widget(
            Paragraph::new("Nyaaminal\nEnlarge to 20 × 8\nCtrl-C to quit").style(Style::default().fg(LAVENDER)),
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
    let rows = Layout::vertical([
        Constraint::Length(2),
        Constraint::Min(1),
        Constraint::Length(error_height),
        Constraint::Length(2),
    ])
    .split(content);

    header(frame, app, rows[0]);
    match app.screen {
        Screen::Home => home(frame, app, rows[1]),
        Screen::Results => results(frame, app, rows[1]),
        Screen::Episodes => episodes(frame, app, rows[1]),
        Screen::Playing => playing(frame, app, rows[1]),
    }
    if let Some(error) = &app.error {
        frame.render_widget(
            Paragraph::new(format!("⚠ {error}  (Press r to retry, Esc to go back)"))
                .style(Style::default().fg(ROSE))
                .wrap(Wrap { trim: true }),
            rows[2],
        );
    }
    footer(frame, app, rows[3]);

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

fn lerp_color(a: (u8, u8, u8), b: (u8, u8, u8), t: f32) -> Color {
    let t = t.clamp(0.0, 1.0);
    Color::Rgb(
        (a.0 as f32 + (b.0 as f32 - a.0 as f32) * t) as u8,
        (a.1 as f32 + (b.1 as f32 - a.1 as f32) * t) as u8,
        (a.2 as f32 + (b.2 as f32 - a.2 as f32) * t) as u8,
    )
}

fn header(frame: &mut Frame<'_>, app: &App, area: Rect) {
    let (badge, badge_color) = match app.screen {
        Screen::Home => ("home", CYAN),
        Screen::Results => ("search results", LAVENDER),
        Screen::Episodes => ("episodes & preview", ROSE),
        Screen::Playing => ("now playing · IINA", MINT),
    };
    let mut spans = vec![
        Span::styled("✦ ", Style::default().fg(ROSE)),
        Span::styled("Nyaaminal", Style::default().fg(LAVENDER).add_modifier(Modifier::BOLD)),
        Span::styled("  │  ", Style::default().fg(EDGE)),
        Span::styled(badge, Style::default().fg(badge_color)),
    ];
    if app.searching || app.loading_episodes || app.launching {
        spans.push(Span::styled(
            format!("   {} loading…", spinner_frame(app)),
            Style::default().fg(GOLD),
        ));
    }
    frame.render_widget(Paragraph::new(Line::from(spans)), area);
}

fn particles(frame: &mut Frame<'_>, app: &App, area: Rect) {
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
            0 => Color::Rgb(88, 60, 100),
            1 => Color::Rgb(66, 62, 105),
            2 => Color::Rgb(54, 78, 102),
            _ => EDGE,
        };
        frame.render_widget(
            Paragraph::new(sym).style(Style::default().fg(color)),
            Rect::new(x, y, 1, 1),
        );
    }
}

fn home(frame: &mut Frame<'_>, app: &mut App, area: Rect) {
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
                            lerp_color((255, 137, 180), (187, 154, 247), wave * 2.0)
                        } else {
                            lerp_color((187, 154, 247), (125, 207, 255), (wave - 0.5) * 2.0)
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
                .style(Style::default().fg(LAVENDER).add_modifier(Modifier::BOLD)),
            rows[0],
        );
    }

    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled("✦ ", Style::default().fg(ROSE)),
            Span::styled("anime terminal companion for ", Style::default().fg(MUTED)),
            Span::styled("IINA", Style::default().fg(CYAN).add_modifier(Modifier::BOLD)),
            Span::styled(" ✦", Style::default().fg(ROSE)),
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
        lerp_color((187, 154, 247), (255, 137, 180), pulse)
    } else {
        ROSE
    };
    let border = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(border_color))
        .title(Span::styled(" Search Anime ", Style::default().fg(LAVENDER).add_modifier(Modifier::BOLD)))
        .style(Style::default().bg(BG));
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
            Span::styled(prompt, Style::default().fg(ROSE).add_modifier(Modifier::BOLD)),
            Span::styled("Type a title, then press Enter…", Style::default().fg(MUTED)),
        ])
    } else {
        Line::from(vec![
            Span::styled(prompt, Style::default().fg(ROSE).add_modifier(Modifier::BOLD)),
            Span::styled(visible, Style::default().fg(TEXT)),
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
            .border_style(Style::default().fg(if ready { ROSE } else { EDGE }))
            .style(Style::default().bg(BG));
        let btn_inner = btn_border.inner(btn_rect);
        frame.render_widget(Clear, btn_rect);
        frame.render_widget(btn_border, btn_rect);
        frame.render_widget(
            Paragraph::new("▸ Search")
                .alignment(Alignment::Center)
                .style(Style::default().fg(if ready { ROSE } else { MUTED }).add_modifier(Modifier::BOLD)),
            btn_inner,
        );
    }

    frame.render_widget(
        Paragraph::new("Enter / click Search   ·   Ctrl-U clear   ·   Esc quit")
            .alignment(Alignment::Center)
            .style(Style::default().fg(MUTED)),
        rows[5],
    );
}

fn results(frame: &mut Frame<'_>, app: &mut App, area: Rect) {
    let rows = Layout::vertical([Constraint::Length(2), Constraint::Min(1)]).split(area);
    let title = if app.searching {
        Line::from(vec![
            Span::styled(format!("{} ", spinner_frame(app)), Style::default().fg(GOLD)),
            Span::styled(format!("Searching Miruro for “{}”…", app.query), Style::default().fg(LAVENDER)),
        ])
    } else {
        Line::from(vec![
            Span::styled(format!("{} ", app.shows.len()), Style::default().fg(ROSE).add_modifier(Modifier::BOLD)),
            Span::styled(format!("results for “{}”", app.query), Style::default().fg(LAVENDER)),
        ])
    };
    frame.render_widget(Paragraph::new(title), rows[0]);

    let panel = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(EDGE))
        .style(Style::default().bg(BG));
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
            Paragraph::new(text).style(Style::default().fg(MUTED)).wrap(Wrap { trim: true }),
            inner,
        );
    } else {
        let items: Vec<ListItem> = app
            .shows
            .iter()
            .enumerate()
            .map(|(idx, show)| {
                let mut spans = vec![
                    Span::styled(format!("{:02} ", idx + 1), Style::default().fg(MUTED)),
                    Span::styled(show.title.as_str(), Style::default().fg(TEXT)),
                ];
                if show.anilist_id.is_some() || show.mal_id.is_some() {
                    spans.push(Span::styled("  · metadata", Style::default().fg(CYAN)));
                }
                ListItem::new(Line::from(spans))
            })
            .collect();
        frame.render_stateful_widget(
            List::new(items)
                .highlight_symbol("▸ ")
                .highlight_style(Style::default().bg(HIGHLIGHT).fg(ROSE).add_modifier(Modifier::BOLD)),
            inner,
            &mut app.show_list,
        );
    }
}

fn episodes(frame: &mut Frame<'_>, app: &mut App, area: Rect) {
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
        Span::styled(" DUB ", Style::default().bg(GOLD).fg(BG).add_modifier(Modifier::BOLD))
    } else {
        Span::styled(" SUB ", Style::default().bg(CYAN).fg(BG).add_modifier(Modifier::BOLD))
    };

    let mut header_lines = vec![Line::from(vec![
        Span::styled(title, Style::default().fg(LAVENDER).add_modifier(Modifier::BOLD)),
        Span::raw("  "),
        mode_badge,
        Span::styled("  (d toggle)", Style::default().fg(MUTED)),
    ])];
    if let Some(native) = app.metadata.as_ref().and_then(|m| m.native_title.as_deref()) {
        header_lines.push(Line::styled(native, Style::default().fg(MUTED)));
    }
    header_lines.push(meta_pills);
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
        .border_style(Style::default().fg(EDGE))
        .title(Span::styled(ep_title, Style::default().fg(LAVENDER).add_modifier(Modifier::BOLD)))
        .style(Style::default().bg(BG));
    let ep_inner = ep_block.inner(columns[0]);
    frame.render_widget(Clear, columns[0]);
    frame.render_widget(ep_block, columns[0]);
    app.hits.episodes_area = ep_inner;

    if app.loading_episodes {
        frame.render_widget(
            Paragraph::new(format!("{} Loading episodes…", spinner_frame(app))).style(Style::default().fg(GOLD)),
            ep_inner,
        );
    } else if app.episodes.is_empty() {
        frame.render_widget(
            Paragraph::new("No episodes available.\nPress r to retry or Esc to return.")
                .style(Style::default().fg(MUTED)),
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
        let max_title_len = ep_inner.width.saturating_sub(14) as usize;
        let items: Vec<ListItem> = app.episodes[offset..(offset + height).min(len)]
            .iter()
            .map(|ep| {
                let ep_num = ep.number.parse::<u32>().ok();
                let summary = ep_num.and_then(|n| app.episode_summaries.get(&n));
                let mut spans = vec![Span::styled(
                    format!("Ep {:>3}", ep.number),
                    Style::default().fg(CYAN).add_modifier(Modifier::BOLD),
                )];
                if let Some(s) = summary {
                    let t = truncate(&s.title, max_title_len.max(10));
                    spans.push(Span::styled(format!(" · {t}"), Style::default().fg(TEXT)));
                    if s.filler {
                        spans.push(Span::styled(" [Filler]", Style::default().fg(GOLD)));
                    } else if s.recap {
                        spans.push(Span::styled(" [Recap]", Style::default().fg(MUTED)));
                    }
                }
                ListItem::new(Line::from(spans))
            })
            .collect();
        frame.render_stateful_widget(
            List::new(items)
                .highlight_symbol("▸ ")
                .highlight_style(Style::default().bg(HIGHLIGHT).fg(ROSE).add_modifier(Modifier::BOLD)),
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
    let Some(meta) = &app.metadata else {
        return Line::styled(
            if app.metadata_status.is_empty() {
                "Fetching AniList metadata…"
            } else {
                app.metadata_status.as_str()
            },
            Style::default().fg(MUTED),
        );
    };
    let mut spans = Vec::new();
    if let Some(fmt) = &meta.format {
        spans.push(Span::styled(format!(" {fmt} "), Style::default().bg(HIGHLIGHT).fg(CYAN)));
        spans.push(Span::raw(" "));
    }
    if let Some(year) = meta.season_year {
        spans.push(Span::styled(format!("{year}"), Style::default().fg(TEXT)));
        spans.push(Span::styled(" · ", Style::default().fg(MUTED)));
    }
    if let Some(score) = meta.score {
        spans.push(Span::styled(format!("★ {score}%"), Style::default().fg(GOLD).add_modifier(Modifier::BOLD)));
        spans.push(Span::styled(" · ", Style::default().fg(MUTED)));
    }
    if let Some(studio) = &meta.studio {
        spans.push(Span::styled(studio.as_str(), Style::default().fg(LAVENDER)));
        spans.push(Span::styled(" · ", Style::default().fg(MUTED)));
    }
    if !meta.genres.is_empty() {
        spans.push(Span::styled(meta.genres.join(", "), Style::default().fg(MUTED)));
    }
    Line::from(spans)
}

fn show_and_episode_preview(frame: &mut Frame<'_>, app: &mut App, area: Rect) {
    let rows = Layout::vertical([Constraint::Percentage(52), Constraint::Length(1), Constraint::Percentage(47)])
        .split(area);

    // Top: Show preview card (poster + synopsis)
    let show_block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(EDGE))
        .title(Span::styled(" Show Preview ", Style::default().fg(LAVENDER).add_modifier(Modifier::BOLD)))
        .style(Style::default().bg(BG));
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
                    .style(Style::default().fg(MUTED))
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
            .style(Style::default().fg(if app.synopsis { TEXT } else { MUTED }))
            .wrap(Wrap { trim: true }),
        syn_area,
    );

    // Bottom: Selected episode preview card (thumbnail + episode info)
    let ep_block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(ROSE))
        .title(Span::styled(" Episode Preview ", Style::default().fg(ROSE).add_modifier(Modifier::BOLD)))
        .style(Style::default().bg(BG));
    let ep_inner = ep_block.inner(rows[2]);
    frame.render_widget(Clear, rows[2]);
    frame.render_widget(ep_block, rows[2]);

    let Some(ep) = app.episode_list.selected().and_then(|i| app.episodes.get(i)) else {
        frame.render_widget(
            Paragraph::new("Select an episode to preview.").style(Style::default().fg(MUTED)),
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
                    .style(Style::default().fg(MUTED)),
                ep_cols[0],
            );
        }
    }

    let info_area = if has_thumb { ep_cols[2] } else { ep_cols[0] };
    let ep_title = summary
        .map(|s| s.title.as_str())
        .unwrap_or("Title unavailable");
    let mut lines = vec![Line::from(vec![
        Span::styled(format!("Episode {} ", ep.number), Style::default().fg(CYAN).add_modifier(Modifier::BOLD)),
        Span::styled("· ", Style::default().fg(MUTED)),
        Span::styled(ep_title, Style::default().fg(TEXT).add_modifier(Modifier::BOLD)),
    ])];

    let mut meta_spans = Vec::new();
    if let Some(aired) = summary.and_then(|s| s.aired.as_deref()) {
        meta_spans.push(Span::styled(format!("Aired {aired}"), Style::default().fg(MUTED)));
    }
    if let Some(score) = summary.and_then(|s| s.score) {
        if !meta_spans.is_empty() {
            meta_spans.push(Span::styled("  ·  ", Style::default().fg(MUTED)));
        }
        meta_spans.push(Span::styled(format!("★ {score:.2}"), Style::default().fg(GOLD)));
    }
    if let Some(runtime) = summary.and_then(|s| s.runtime) {
        if !meta_spans.is_empty() {
            meta_spans.push(Span::styled("  ·  ", Style::default().fg(MUTED)));
        }
        meta_spans.push(Span::styled(format!("{runtime} min"), Style::default().fg(MUTED)));
    }
    if summary.is_some_and(|s| s.filler) {
        meta_spans.push(Span::styled("  [Filler]", Style::default().fg(GOLD)));
    } else if summary.is_some_and(|s| s.recap) {
        meta_spans.push(Span::styled("  [Recap]", Style::default().fg(MUTED)));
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
        lines.push(Line::styled(ep_syn, Style::default().fg(TEXT)));
    } else {
        lines.push(Line::styled("Spoiler mode on · press s to reveal synopsis", Style::default().fg(MUTED)));
    }

    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: true }), info_area);
}

fn playing(frame: &mut Frame<'_>, app: &mut App, area: Rect) {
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
            .border_style(Style::default().fg(EDGE))
            .style(Style::default().bg(BG));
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
                    .style(Style::default().fg(MUTED)),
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
        .border_style(Style::default().fg(EDGE))
        .style(Style::default().bg(BG));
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
            Line::styled(title, Style::default().fg(LAVENDER).add_modifier(Modifier::BOLD)),
            Line::from(vec![
                Span::styled(format!("Episode {episode}"), Style::default().fg(CYAN).add_modifier(Modifier::BOLD)),
                Span::styled(format!("  ·  {}", if app.dub { "dub" } else { "sub" }), Style::default().fg(MUTED)),
            ]),
            Line::styled(ep_title, Style::default().fg(TEXT)),
            Line::styled(format!("Air date: {aired}"), Style::default().fg(MUTED)),
        ])
        .wrap(Wrap { trim: true }),
        rows[0],
    );

    let state_line = if app.launching {
        Line::from(vec![
            Span::styled(format!("{} ", spinner_frame(app)), Style::default().fg(GOLD)),
            Span::styled("Resolving stream and opening IINA…", Style::default().fg(GOLD)),
        ])
    } else {
        match &app.playback {
            Some(playback) if playback.ended => {
                Line::styled("■ Playback ended · press n for next episode", Style::default().fg(CYAN))
            }
            Some(playback) if !playback.connected => {
                Line::styled("◌ IINA telemetry unavailable · no estimated progress", Style::default().fg(MUTED))
            }
            Some(playback) if playback.paused => {
                Line::styled("⏸ Paused in IINA", Style::default().fg(GOLD).add_modifier(Modifier::BOLD))
            }
            Some(_) => {
                let eq = equalizer(app);
                Line::from(vec![
                    Span::styled("▶ Playing in IINA  ", Style::default().fg(MINT).add_modifier(Modifier::BOLD)),
                    Span::styled(eq, Style::default().fg(ROSE)),
                ])
            }
            None if app.error.is_some() => {
                Line::styled("⚠ Playback unavailable · press r to retry", Style::default().fg(ROSE))
            }
            None => Line::styled("Waiting for actual IINA telemetry…", Style::default().fg(MUTED)),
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
                        Style::default().fg(TEXT).add_modifier(Modifier::BOLD),
                    ))
                    .gauge_style(Style::default().fg(LAVENDER).bg(HIGHLIGHT)),
                rows[2],
            );
        } else {
            frame.render_widget(
                Paragraph::new(format!("{} / duration unavailable", time(playback.position)))
                    .style(Style::default().fg(MUTED)),
                rows[2],
            );
        }
    } else {
        frame.render_widget(Paragraph::new("--:-- / --:--").style(Style::default().fg(MUTED)), rows[2]);
    }

    frame.render_widget(
        Paragraph::new("Space pause   ·   ← / → seek 10s   ·   p / n episode")
            .style(Style::default().fg(CYAN))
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
            .style(Style::default().fg(MUTED)),
        area,
    );
}

fn footer(frame: &mut Frame<'_>, app: &mut App, area: Rect) {
    let keys = match app.screen {
        Screen::Home => "Enter search   Esc quit",
        Screen::Results => "↑↓ / click choose   Enter episodes   / search   Esc back   q quit",
        Screen::Episodes => "↑↓ / click choose   Enter play   d sub/dub   s spoiler   Esc back",
        Screen::Playing => "Esc stop / back   s spoiler   / search   q quit",
    };
    let art_mode = match app.picker.protocol_type() {
        ratatui_image::picker::ProtocolType::Kitty => "kitty",
        ratatui_image::picker::ProtocolType::Iterm2 => "iterm2",
        ratatui_image::picker::ProtocolType::Sixel => "sixel",
        ratatui_image::picker::ProtocolType::Halfblocks => "halfblocks",
    };
    let motion_label = format!("F2 motion {}", if app.motion { "on" } else { "off" });
    let art_label = format!("F3 art: {art_mode}");
    let retry_label = "r retry";

    if area.height >= 2 {
        let y = area.y + 1;
        let mut x = area.x;
        let mw = (motion_label.width() as u16).min(area.right().saturating_sub(x));
        app.hits.motion_pill = Rect::new(x, y, mw, 1);
        x += mw + 3;
        let aw = (art_label.width() as u16).min(area.right().saturating_sub(x));
        app.hits.art_pill = Rect::new(x, y, aw, 1);
        x += aw + 3;
        if app.retry.is_some() {
            let rw = (retry_label.width() as u16).min(area.right().saturating_sub(x));
            app.hits.retry_pill = Rect::new(x, y, rw, 1);
        }
    }

    let mut status_spans = vec![
        Span::styled(
            motion_label,
            Style::default().fg(if app.motion { CYAN } else { MUTED }),
        ),
        Span::styled("   ", Style::default().fg(MUTED)),
        Span::styled(art_label, Style::default().fg(LAVENDER)),
    ];
    if app.retry.is_some() {
        status_spans.push(Span::styled("   ", Style::default().fg(MUTED)));
        status_spans.push(Span::styled(retry_label, Style::default().fg(ROSE)));
    }
    frame.render_widget(
        Paragraph::new(vec![
            Line::styled(keys, Style::default().fg(MUTED)),
            Line::from(status_spans),
        ]),
        area,
    );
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

        let m = app.hits.motion_pill;
        let a = app.hits.art_pill;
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
