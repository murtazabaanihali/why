//! Event-driven inspector. No polling, background process or automatic writes.
use crate::{
    compare, diagnose,
    scan::{self, Report, Scanner},
    store,
    view::outline::{self, Health, Outline},
    view::{
        self, Page,
        Tone::{self, *},
        clean,
    },
};
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::{
    prelude::*,
    widgets::{Block, BorderType, Clear, Padding, Paragraph, Wrap},
};
use std::io;

const INK: Color = Color::Rgb(13, 19, 31);
const CARD: Color = Color::Rgb(20, 29, 45);
const EDGE: Color = Color::Rgb(50, 66, 89);
const SELECT: Color = Color::Rgb(29, 66, 72);
fn tint(t: Tone) -> Color {
    let (r, g, b) = t.rgb();
    Color::Rgb(r, g, b)
}
fn span(t: Tone, s: impl Into<String>) -> Span<'static> {
    Span::styled(s.into(), Style::new().fg(tint(t)))
}
fn badge(t: Tone, s: impl Into<String>) -> Span<'static> {
    span(t, s).bg(tint(t)).fg(INK).bold()
}
fn block(title: impl Into<String>) -> Block<'static> {
    Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(EDGE))
        .bg(CARD)
        .padding(Padding::horizontal(1))
        .title(Line::from(vec![
            Span::raw(" "),
            span(Iris, title).bold(),
            Span::raw(" "),
        ]))
}
#[derive(Default, PartialEq)]
enum Mode {
    #[default]
    Browse,
    Search,
    Save,
    Help,
}
#[derive(Default)]
struct App {
    tab: usize,
    mode: Mode,
    filter: String,
    trace: bool,
    all_commands: bool,
    full_doctor: bool,
    health: Health,
    changes: Option<Outline>,
    cursor: usize,
    expanded: bool,
    follow: bool,
    input: String,
    selected: usize,
    offset: usize,
    max_scroll: usize,
    names: Vec<String>,
    snapshots: Vec<String>,
    a: usize,
    b: usize,
    comparison: Page,
    message: String,
}
impl App {
    fn start(r: &Report) -> Self {
        let mut app = Self::default();
        app.refresh(r);
        app.reload_snapshots();
        app
    }
    fn reload_snapshots(&mut self) {
        self.snapshots = store::list().unwrap_or_else(|err| {
            self.message = err;
            vec![]
        });
        self.b = self.snapshots.len();
        self.a = 0;
        self.snapshots.push("live".into());
    }
    fn refresh(&mut self, r: &Report) {
        self.health = outline::health(r);
        self.refresh_list(r);
        self.reset_outline();
    }
    fn reset_outline(&mut self) {
        self.cursor = 0;
        self.expanded = false;
        self.follow = true;
        self.offset = 0;
    }
    fn group(&self, r: &Report, name: &str) -> usize {
        if self.health.alerts.contains_key(name) {
            0
        } else if scan::COMMON.contains(&name) || r.pins_for(name).next().is_some() {
            1
        } else {
            2
        }
    }
    fn refresh_list(&mut self, r: &Report) {
        let query = self.filter.to_lowercase();
        let focused = query.is_empty() && !self.all_commands;
        let mut names = r
            .tools
            .keys()
            .filter(|n| n.to_lowercase().contains(&query))
            .filter(|n| !focused || self.group(r, n) != 2)
            .cloned()
            .collect::<Vec<_>>();
        // An inventory of entirely custom commands is still browsable.
        if focused && names.is_empty() {
            names.extend(r.tools.keys().cloned());
        }
        names.sort_by_cached_key(|n| {
            (
                !n.eq_ignore_ascii_case(&query),
                !n.to_lowercase().starts_with(&query),
                self.group(r, n),
                self.health.alerts.get(n) != Some(&Coral),
                r.pins_for(n).next().is_none(),
                scan::COMMON
                    .iter()
                    .position(|k| k == n)
                    .unwrap_or(usize::MAX),
            )
        });
        self.names = names;
        self.selected = 0;
        self.offset = 0;
    }
    fn outline(&self) -> Option<&Outline> {
        match self.tab {
            1 if !self.full_doctor => Some(&self.health.outline),
            2 => self.changes.as_ref(),
            _ => None,
        }
    }
    fn compare(&mut self, r: &Report) {
        self.reset_outline();
        self.changes = None;
        let mut p = Page::default();
        if self.snapshots.len() < 2 {
            p.section(
                Mint,
                "FIRST DIFF",
                "Save a baseline here, then open why in your other terminal, IDE or hook.",
            );
            p.section(
                Iris,
                "1  CAPTURE",
                "Press s and name this environment, for example terminal.",
            );
            p.section(Iris,"2  COMPARE","Select terminal → live here, or run why diff terminal live in the other environment.");
        } else {
            let (a, b) = (&self.snapshots[self.a], &self.snapshots[self.b]);
            let read = |name: &str| {
                if name == "live" {
                    Ok(std::borrow::Cow::Borrowed(r))
                } else {
                    compare::read(name).map(std::borrow::Cow::Owned)
                }
            };
            match (read(a), read(b)) {
                (Ok(x), Ok(y)) => {
                    let d = compare::diff(a, b, &x, &y, None);
                    self.changes = Some(outline::changes(&d));
                    self.expanded = true;
                }
                (Err(e), _) | (_, Err(e)) => p.section(Coral, "ERROR", e),
            }
        }
        self.comparison = p;
    }
    fn go(&mut self, tab: usize, r: &Report) {
        self.tab = tab;
        if tab == 2 {
            self.compare(r);
        } else {
            self.reset_outline();
        }
    }
    fn move_by(&mut self, n: isize) {
        if self.tab == 0 {
            self.selected = self
                .selected
                .saturating_add_signed(n)
                .min(self.names.len().saturating_sub(1));
            self.offset = 0;
        } else if let Some(out) = self.outline() {
            self.cursor = self
                .cursor
                .saturating_add_signed(n)
                .min(out.items.len().saturating_sub(1));
            self.follow = true;
        } else {
            self.scroll(n);
        }
    }
    fn scroll(&mut self, n: isize) {
        self.offset = self.offset.saturating_add_signed(n).min(self.max_scroll);
    }
    fn key(&mut self, key: KeyEvent, r: &mut Report) -> bool {
        use KeyCode::*;
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == Char('c') {
            return true;
        }
        self.message.clear();
        if self.mode == Mode::Help {
            self.mode = Mode::Browse;
            return false;
        }
        if self.mode == Mode::Save {
            match key.code {
                Esc => self.mode = Mode::Browse,
                Enter => match Scanner::current().and_then(|s| {
                    let fresh = s.inventory(true);
                    compare::save(&self.input, &fresh, false)?;
                    Ok(fresh)
                }) {
                    Ok(fresh) => {
                        *r = fresh;
                        self.refresh(r);
                        self.reload_snapshots();
                        self.a = self
                            .snapshots
                            .iter()
                            .position(|n| n == &self.input)
                            .unwrap_or(0);
                        self.message = format!("Saved {} · private local snapshot", self.input);
                        self.mode = Mode::Browse;
                        if self.tab == 2 {
                            self.compare(r);
                        }
                    }
                    Err(e) => self.message = e,
                },
                Backspace => {
                    self.input.pop();
                }
                Char(c) if !c.is_control() && self.input.len() < 64 => self.input.push(c),
                _ => {}
            }
            return false;
        }
        if self.mode == Mode::Search {
            match key.code {
                Esc => {
                    self.mode = Mode::Browse;
                    self.filter.clear();
                    self.refresh_list(r);
                }
                Enter => {
                    if self.names.is_empty() && !self.filter.is_empty() {
                        match Scanner::current() {
                            Ok(scanner) => {
                                let n = scan::key(&self.filter);
                                r.tools.insert(n.clone(), scanner.resolve(&n));
                                self.refresh(r);
                            }
                            Err(e) => self.message = e,
                        }
                    }
                    self.mode = Mode::Browse;
                }
                Up => self.move_by(-1),
                Down => self.move_by(1),
                Backspace => {
                    self.filter.pop();
                    self.refresh_list(r);
                }
                Char(c) if !c.is_control() && self.filter.len() < 512 => {
                    self.filter.push(c);
                    self.refresh_list(r);
                }
                _ => {}
            }
            return false;
        }
        match key.code {
            Char('q') => return true,
            Char('?') => self.mode = Mode::Help,
            Char('1'..='3') => {
                if let Char(n) = key.code {
                    self.go(n as usize - '1' as usize, r)
                }
            }
            Tab | Right => self.go((self.tab + 1) % 3, r),
            BackTab | Left => self.go((self.tab + 2) % 3, r),
            Char('/') => {
                self.go(0, r);
                self.mode = Mode::Search;
                self.filter.clear();
                self.refresh_list(r);
            }
            Esc => {
                self.all_commands = false;
                self.full_doctor = false;
                self.trace = false;
                self.filter.clear();
                self.refresh_list(r);
                self.go(0, r);
            }
            Up | Char('k') => self.move_by(-1),
            Down | Char('j') => self.move_by(1),
            Char('J') => self.scroll(1),
            Char('K') => self.scroll(-1),
            PageDown => self.scroll(10),
            PageUp => self.scroll(-10),
            Home | Char('g') => self.move_by(isize::MIN),
            End | Char('G') => self.move_by(isize::MAX),
            Enter if self.outline().is_some() => {
                self.expanded = !self.expanded;
                self.follow = true;
            }
            Char('a') if self.tab == 0 => {
                let current = self.names.get(self.selected).cloned();
                self.filter.clear();
                self.all_commands = !self.all_commands;
                self.refresh_list(r);
                if let Some(i) = self.names.iter().position(|n| Some(n) == current.as_ref()) {
                    self.selected = i;
                }
            }
            Char('a') if self.tab == 1 => {
                self.full_doctor = !self.full_doctor;
                self.reset_outline();
            }
            Char('p') if self.tab == 0 => {
                self.trace = !self.trace;
                self.offset = 0;
            }
            Char('s') => {
                self.input.clear();
                self.mode = Mode::Save;
            }
            Char('r') => match Scanner::current() {
                Ok(s) => {
                    *r = s.inventory(true);
                    self.refresh(r);
                    self.reload_snapshots();
                    self.go(self.tab, r);
                }
                Err(e) => self.message = e,
            },
            Char('a' | 'b') if self.tab == 2 => {
                let idx = if key.code == Char('a') {
                    &mut self.a
                } else {
                    &mut self.b
                };
                *idx = (*idx + 1) % self.snapshots.len();
                self.compare(r);
            }
            Char('x') if self.tab == 2 => {
                std::mem::swap(&mut self.a, &mut self.b);
                self.compare(r);
            }
            _ => {}
        }
        false
    }
    fn draw(&mut self, f: &mut Frame, r: &Report) {
        let area = f.area();
        f.render_widget(Block::new().bg(INK), area);
        if area.width < 48 || area.height < 12 {
            f.render_widget(
                Paragraph::new(span(
                    Gold,
                    "  why  /  Resize to 48 × 12 or larger · q quits",
                )),
                area,
            );
            return;
        }
        let wide = area.width >= 82;
        let roomy = area.height >= 16;
        let [nav, body, bar] = Layout::vertical([
            Constraint::Length(if roomy { 3 } else { 2 }),
            Constraint::Fill(1),
            Constraint::Length(if roomy { 2 } else { 1 }),
        ])
        .areas(area.inner(Margin::new(1, 0)));
        let mut top = vec![span(Mint, " ╱╱ ").bold(), span(Text, "why  ").bold()];
        for (i, tab) in ["Inspect", "Doctor", "Compare"].iter().enumerate() {
            let mut label = format!(" {} {tab} ", i + 1);
            if i == 1 && self.health.count > 0 && area.width >= 60 {
                label.push_str(&format!("({}) ", self.health.count));
            }
            top.push(if i == self.tab {
                badge(Mint, label)
            } else {
                span(Muted, label)
            });
            top.push(Span::raw(" "));
        }
        let nav = Rect::new(nav.x, nav.y + u16::from(roomy), nav.width, 1);
        f.render_widget(Line::from(top), nav);
        match self.tab {
            0 => {
                let [side, detail] = Layout::horizontal([
                    Constraint::Length(if wide { 28 } else { 0 }),
                    Constraint::Fill(1),
                ])
                .areas(body);
                if wide {
                    self.side(f, side, r);
                }
                let (title, page) = if let Some(n) = self.names.get(self.selected) {
                    (clean(n), view::explain(r, n, self.trace, true))
                } else {
                    let mut p = Page::default();
                    p.section(
                        Gold,
                        "NO MATCH",
                        if self.filter.is_empty() {
                            "Press / to inspect an external command."
                        } else {
                            "Press Enter to diagnose this name, even if it is missing."
                        },
                    );
                    ("RESOLUTION".into(), p)
                };
                self.max_scroll = draw_page(f, detail, &title, &page, self.offset);
            }
            _ => {
                let title = if self.tab == 1 {
                    if self.full_doctor {
                        "ENVIRONMENT   /   full report"
                    } else {
                        "ENVIRONMENT   /   health"
                    }
                    .to_owned()
                } else if self.snapshots.len() < 2 {
                    "Compare environments".into()
                } else {
                    format!(
                        "a: {}    →    b: {}",
                        clean(&self.snapshots[self.a]),
                        clean(&self.snapshots[self.b])
                    )
                };
                if let Some(out) = self.outline() {
                    let inner = block("").inner(body);
                    let (lines, selected) =
                        outline_lines(out, self.cursor, self.expanded, inner.width);
                    if self.follow {
                        let height = usize::from(inner.height);
                        if self.expanded
                            || selected < self.offset
                            || selected >= self.offset + height
                        {
                            self.offset = if self.cursor == 0 {
                                0
                            } else {
                                selected.saturating_sub(1)
                            };
                        }
                        self.follow = false;
                    }
                    self.max_scroll = draw_lines(f, body, &title, lines, self.offset);
                } else if self.tab == 1 {
                    let findings = diagnose::findings(r, false);
                    self.max_scroll = draw_page(
                        f,
                        body,
                        &title,
                        &view::doctor(r, &findings, true),
                        self.offset,
                    );
                } else {
                    self.max_scroll = draw_page(f, body, &title, &self.comparison, self.offset);
                }
            }
        }
        self.offset = self.offset.min(self.max_scroll);
        let keys = if self.mode == Mode::Search {
            vec![
                badge(Mint, " / "),
                span(Text, format!(" {}▏", clean(&self.filter))),
                span(Muted, "    Enter inspect   Esc reset"),
            ]
        } else if !self.message.is_empty() {
            vec![span(Gold, format!("  {}", clean(&self.message)))]
        } else {
            let mut keys = vec![];
            let hints = match self.tab {
                0 if wide && self.trace => "/ search|↑↓ select|p summary|? help|q quit",
                0 if wide => "/ search|↑↓ select|p details|? help|q quit",
                0 => "/ find|↑↓ move|a list|p path|? help|q quit",
                1 if self.full_doctor => "↑↓ scroll|a summary|? help|q quit",
                1 if self.health.count == 0 => "a full report|? help|q quit",
                1 => "↑↓ move|Enter toggle|a all|? help|q quit",
                _ if self.snapshots.len() < 2 => "s save snapshot|? help|q quit",
                _ if self.changes.as_ref().is_none_or(|o| o.items.is_empty()) => {
                    "a/b cycle|x swap|? help|q quit"
                }
                _ if wide => "↑↓ select|Enter toggle|a/b cycle|x swap|? help|q quit",
                _ => "↑↓ move|Enter toggle|a/b pick|x swap|? help",
            };
            for hint in hints.split('|') {
                let (k, v) = hint.split_once(' ').unwrap();
                let pad = if wide { "  " } else { " " };
                keys.push(span(Mint, format!("{pad}{k} ")).bold());
                keys.push(span(Muted, v.to_string()));
            }
            keys
        };
        f.render_widget(Line::from(keys), bar);
        if self.mode == Mode::Save || self.mode == Mode::Help {
            self.modal(f);
        }
    }
    fn side(&self, f: &mut Frame, area: Rect, r: &Report) {
        let panel = block(if self.filter.is_empty() {
            "Commands".into()
        } else {
            view::plural(self.names.len(), "match", "matches")
        });
        let inside = panel.inner(area);
        f.render_widget(panel, area);
        let [search, list, toggle] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Fill(1),
            Constraint::Length(1),
        ])
        .areas(inside);
        let query = if self.filter.is_empty() {
            "Search commands".into()
        } else {
            clean(&self.filter)
        };
        f.render_widget(
            Line::from(vec![span(Mint, " /  "), span(Muted, query)]),
            search,
        );
        let action = if self.all_commands {
            "Focused list".into()
        } else {
            format!("All commands ({})", r.tools.len())
        };
        f.render_widget(
            Line::from(vec![span(Mint, " a  "), span(Muted, action)]),
            toggle,
        );
        let height = list.height as usize;
        // Leave room for group labels even on the shortest supported screen.
        let start = self.selected.saturating_sub(height.saturating_sub(2) / 2);
        let mut lines = Vec::new();
        let mut previous = None;
        for (i, n) in self.names.iter().enumerate().skip(start).take(height) {
            let group = self.group(r, n);
            if self.filter.is_empty() && previous != Some(group) {
                if height >= 10 {
                    lines.push(Line::raw(""));
                }
                let category = ["NEEDS ATTENTION", "DEVELOPER TOOLS", "OTHER COMMANDS"][group];
                lines.push(Line::from(
                    span(
                        if group == 0 { Gold } else { Muted },
                        format!(" {category}"),
                    )
                    .bold(),
                ));
                previous = Some(group);
            }
            let active = i == self.selected;
            let mut line = Line::from(vec![
                span(Mint, if active { " ▸ " } else { "   " }),
                span(if active { Mint } else { Text }, clean(n)),
            ]);
            if let Some(&tone) = self.health.alerts.get(n) {
                line.spans
                    .push(span(tone, if tone == Coral { "  !" } else { "  ◆" }));
            }
            if active {
                let pad = (list.width as usize).saturating_sub(line.width());
                line.spans.push(Span::raw(" ".repeat(pad)));
                line = line.bg(SELECT).bold();
                // A run of short groups can consume more space than the rows.
                lines.drain(..(lines.len() + 1).saturating_sub(height));
            }
            lines.push(line);
        }
        f.render_widget(Paragraph::new(lines), list);
    }
    fn modal(&self, f: &mut Frame) {
        let save = self.mode == Mode::Save;
        let area = f.area();
        let width = area.width.min(72);
        let height = area.height.min(if save { 10 } else { 19 });
        let rect = Rect::new(
            (area.width - width) / 2,
            (area.height - height) / 2,
            width,
            height,
        );
        f.render_widget(Clear, rect);
        let mut lines = if save {
            vec![
                Line::raw(""),
                Line::from(span(
                    Text,
                    "Capture PATH, project hints and command paths locally.",
                )),
                Line::from(span(
                    Muted,
                    "Use a new name: lowercase letters, digits, - or _.",
                )),
                Line::raw(""),
                Line::from(span(Mint, format!("  › {}▏", clean(&self.input)))),
                Line::from(span(Coral, clean(&self.message))),
                Line::from(span(Text, "Enter save     Esc cancel")),
            ]
        } else {
            vec![
                Line::from(span(Mint, "  1 2 3  Tabs  ·  Tab / Shift+Tab cycle").bold()),
                Line::from(span(Text, "  /      Search all  ·  Esc resets")),
                Line::from(span(Text, "  ↑↓ j k Select or scroll  ·  g G jump")),
                Line::from(span(Text, "  J K    Scroll details  ·  PgUp PgDn page")),
                Line::from(span(Text, "  Enter  Inspect result / toggle details")),
                Line::from(span(Text, "  a      All commands / full Doctor")),
                Line::from(span(Text, "  p      Toggle Inspect PATH trace")),
                Line::from(span(Text, "  a b x  Compare left, right, swap")),
                Line::from(span(Text, "  s / r  Save private snapshot / refresh")),
                Line::from(span(Text, "  q      Quit  ·  Ctrl+C also quits")),
                Line::raw(""),
                Line::from(span(Gold, "  ! conflict or missing   ◆ review")),
                Line::from(span(Muted, "  External files only, not shell aliases.")),
                Line::raw(""),
                Line::from(span(Iris, "  Made by Murtaza Baanihali  ·  dhem.io")),
                Line::from(span(Muted, "  Press any key to close")),
            ]
        };
        if !save && height < 18 {
            lines.truncate(10);
        }
        f.render_widget(
            Paragraph::new(lines)
                .wrap(Wrap { trim: false })
                .block(block(if save { "SAVE SNAPSHOT" } else { "FIELD GUIDE" })),
            rect,
        );
    }
}
fn page_lines(page: &Page, width: u16) -> Vec<Line<'static>> {
    page.wrap(width.into())
        .into_iter()
        .map(|r| {
            let label = span(r.tone, format!(" {:12} ", r.label));
            let body = span(if r.tone == Muted { Muted } else { Text }, r.body);
            Line::from(vec![
                label.bold(),
                if r.heading { body.bold() } else { body },
            ])
        })
        .collect()
}

fn outline_lines(
    out: &Outline,
    cursor: usize,
    expanded: bool,
    width: u16,
) -> (Vec<Line<'static>>, usize) {
    let tone = if out.items.is_empty() { Mint } else { Text };
    let mut lines = view::wrap_text(&out.summary, usize::from(width.saturating_sub(2)))
        .into_iter()
        .map(|s| Line::from(span(tone, format!(" {s}"))).bold())
        .collect::<Vec<_>>();
    lines.push(Line::raw(""));
    let mut selected = 0;
    for (i, item) in out.items.iter().enumerate() {
        let active = i == cursor;
        let open = active && expanded;
        if active {
            selected = lines.len();
        }
        for (j, part) in view::wrap_text(&item.title, usize::from(width.saturating_sub(4)))
            .into_iter()
            .enumerate()
        {
            let arrow = if j != 0 {
                "    "
            } else if open {
                " ▾  "
            } else {
                " ▸  "
            };
            let line = Line::from(span(item.tone, format!("{arrow}{part}")));
            lines.push(if active { line.bg(SELECT).bold() } else { line });
        }
        if open {
            lines.extend(page_lines(&item.details, width));
            lines.push(Line::raw(""));
        }
    }
    if let Some(note) = &out.note {
        lines.push(Line::raw(""));
        for part in view::wrap_text(note, usize::from(width.saturating_sub(4))) {
            lines.push(Line::from(span(Mint, format!(" {part}"))));
        }
    }
    (lines, selected)
}

fn draw_page(f: &mut Frame, area: Rect, title: &str, page: &Page, offset: usize) -> usize {
    let lines = page_lines(page, block("").inner(area).width);
    draw_lines(f, area, title, lines, offset)
}

fn draw_lines(
    f: &mut Frame,
    area: Rect,
    title: &str,
    lines: Vec<Line<'static>>,
    offset: usize,
) -> usize {
    let mut panel = block(title.to_owned());
    let inside = panel.inner(area);
    let max = lines.len().saturating_sub(inside.height as usize);
    let offset = offset.min(max);
    if max > 0 {
        panel = panel.title_bottom(
            Line::from(span(
                Muted,
                format!(" J/K scroll  {} / {} ", offset + 1, max + 1),
            ))
            .right_aligned(),
        );
    }
    f.render_widget(panel, area);
    let visible = lines
        .into_iter()
        .skip(offset)
        .take(inside.height as usize)
        .collect::<Vec<_>>();
    f.render_widget(Paragraph::new(visible), inside);
    max
}
fn session(r: &mut Report) -> io::Result<()> {
    let mut term = ratatui::try_init()?;
    let mut app = App::start(r);
    loop {
        term.draw(|f| app.draw(f, r))?;
        if let Event::Key(k) = event::read()?
            && k.kind != KeyEventKind::Release
            && app.key(k, r)
        {
            return Ok(());
        }
    }
}
pub fn run() -> Result<(), String> {
    let mut r = Scanner::current()?.inventory(true);
    let result = session(&mut r);
    let restored = ratatui::try_restore();
    result
        .and(restored)
        .map_err(|_| "Terminal I/O failed. Try why doctor instead.".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::backend::TestBackend;

    fn fixture() -> (App, Report) {
        let r: Report = serde_json::from_value(serde_json::json!({
            "schema":1,"captured_at":0,"os":"linux","arch":"x86_64","cwd":"/tmp","path_set":true,
            "extensions":[],"markers":[],"activation":{},"pins":[],
            "path":[{"path":"/bin","issues":[]}],
            "tools":{"node":{"candidates":[{"rank":1,"path":"/bin/node","state":"selected"}]},
                     "custom":{"candidates":[]} }
        }))
        .unwrap();
        let mut app = App {
            snapshots: vec!["live".into()],
            ..App::default()
        };
        app.refresh(&r);
        (app, r)
    }
    fn press(a: &mut App, r: &mut Report, key: KeyCode) -> bool {
        a.key(KeyEvent::new(key, KeyModifiers::NONE), r)
    }
    fn render(a: &mut App, r: &Report, w: u16, h: u16) -> String {
        let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
        t.draw(|f| a.draw(f, r)).unwrap();
        t.backend()
            .buffer()
            .content
            .iter()
            .map(|c| c.symbol())
            .collect()
    }
    #[test]
    fn inspector_navigation_and_search() {
        use KeyCode::*;
        let (mut a, mut r) = fixture();
        assert!(render(&mut a, &r, 100, 26).contains("/bin/node"));
        press(&mut a, &mut r, Char('p'));
        assert!(render(&mut a, &r, 100, 26).contains("Search order"));
        for k in [Char('/'), Char('c'), Char('u'), Enter] {
            assert!(!press(&mut a, &mut r, k));
        }
        assert_eq!(a.names, ["custom"]);
        assert!(render(&mut a, &r, 75, 20).contains("NOT FOUND"));
        for k in [Esc, End, Home, Tab] {
            press(&mut a, &mut r, k);
        }
        assert!(render(&mut a, &r, 100, 26).contains("ENVIRONMENT"));
        press(&mut a, &mut r, Tab);
        assert!(render(&mut a, &r, 100, 26).contains("FIRST DIFF"));
        press(&mut a, &mut r, Char('?'));
        assert!(render(&mut a, &r, 100, 26).contains("Murtaza Baanihali"));
        press(&mut a, &mut r, Esc);
        assert!(press(&mut a, &mut r, Char('q')));
    }
    fn conflict() -> (App, Report) {
        let (mut a, mut r) = fixture();
        r.path = serde_json::from_value(serde_json::json!([
            {"path":"/bin","issues":[]},
            {"path":"/bin","issues":[{"duplicate":1}]},
            {"path":"/bin","issues":[{"duplicate":1}]},
            {"path":"/other","issues":[]},
            {"path":"/gone","issues":["missing"]}
        ]))
        .unwrap();
        r.tools.insert(
            "node".into(),
            serde_json::from_value(serde_json::json!({
                "candidates":[
                    {"rank":1,"path":"/bin/node","state":"selected","version":"18.0"},
                    {"rank":4,"path":"/other/node","state":"shadowed","version":"22.0"}
                ]
            }))
            .unwrap(),
        );
        r.tools.insert(
            "git".into(),
            serde_json::from_value(serde_json::json!({
                "candidates":[{"rank":1,"path":"/bin/git","state":"selected"}]
            }))
            .unwrap(),
        );
        r.pins.push(crate::evidence::Pin {
            command: "node".into(),
            source: ".nvmrc".into(),
            wanted: "22".into(),
        });
        a.refresh(&r);
        (a, r)
    }

    #[test]
    fn focused_inspector_can_reach_the_full_inventory() {
        use KeyCode::*;
        let (mut a, mut r) = conflict();
        assert_eq!(a.names, ["node", "git"]);
        let wide = render(&mut a, &r, 116, 25);
        for text in [
            "NEEDS ATTENTION",
            "DEVELOPER TOOLS",
            "Selected",
            "CONFLICT",
            "/other/node",
            "Next step",
        ] {
            assert!(wide.contains(text), "{text}");
        }
        assert!(!wide.contains("PATH entries"));
        press(&mut a, &mut r, Down);
        press(&mut a, &mut r, Char('a'));
        assert_eq!(a.names[a.selected], "git");
        press(&mut a, &mut r, End);
        assert!(render(&mut a, &r, 82, 12).contains("▸ custom"));
        press(&mut a, &mut r, Char('a'));
        assert_eq!(a.names, ["node", "git"]);
        for key in [Char('/'), Char('c'), Char('u'), Enter] {
            press(&mut a, &mut r, key);
        }
        assert_eq!(a.names, ["custom"]);
        assert!(render(&mut a, &r, 48, 12).contains("NOT FOUND"));
    }

    #[test]
    fn doctor_groups_findings_and_expands_one_row_at_a_time() {
        use KeyCode::*;
        let (mut a, mut r) = conflict();
        press(&mut a, &mut r, Char('2'));
        let summary = render(&mut a, &r, 100, 24);
        // One command with two findings, and three affected directories.
        assert!(summary.contains("Doctor (4)"));
        assert!(summary.contains("1 command to review"));
        assert!(summary.contains("2 duplicate entries"));
        assert!(summary.contains("1 missing directory"));
        assert!(!summary.contains("/bin/node"));
        press(&mut a, &mut r, Enter);
        assert!(render(&mut a, &r, 100, 24).contains("22.0 looks compatible"));
        press(&mut a, &mut r, Down);
        let expanded = render(&mut a, &r, 66, 22);
        assert!(expanded.contains("same as #01"));
        assert!(!expanded.contains("/bin/node"));
        press(&mut a, &mut r, Enter);
        assert!(!render(&mut a, &r, 66, 22).contains("same as #01"));
        press(&mut a, &mut r, Char('a'));
        assert!(render(&mut a, &r, 100, 24).contains("same directory as #01"));
        press(&mut a, &mut r, Char('a'));
        assert!(!a.full_doctor && !a.expanded);
        assert_eq!(a.cursor, 0);
    }

    #[test]
    fn compare_shows_impact_from_captured_evidence_and_scrolls() {
        use KeyCode::*;
        let (mut a, mut r) = conflict();
        let mut other = r.clone();
        other.tools.get_mut("node").unwrap().candidates[0].version = Some("19.0".into());
        other.cwd = "test\\dir\x1b[31m\n".into();
        let d = compare::diff("base", "live", &r, &other, None);
        a.tab = 2;
        a.snapshots = vec!["base".into(), "live".into()];
        a.b = 1;
        a.changes = Some(outline::changes(&d));
        a.expanded = true;
        let wide = render(&mut a, &r, 106, 22);
        assert!(wide.contains("18.0 → 19.0 (inferred from paths)"));
        assert!(wide.contains("Next step"));
        render(&mut a, &r, 48, 12);
        press(&mut a, &mut r, PageDown);
        assert!(a.offset > 0);
        press(&mut a, &mut r, Down);
        let context = render(&mut a, &r, 90, 20);
        assert!(context.contains("working directory changed"));
        assert!(context.contains("�[31m�"));
        assert!(!context.contains("19.0"));
        press(&mut a, &mut r, Enter);
        assert!(!render(&mut a, &r, 90, 20).contains("�[31m�"));
    }

    #[test]
    fn resize_and_cancel_never_require_disk() {
        let (mut a, mut r) = fixture();
        for t in 0..3 {
            a.go(t, &r);
            for (w, h) in [(1, 1), (47, 11), (48, 12), (81, 23), (82, 24), (144, 50)] {
                render(&mut a, &r, w, h);
            }
        }
        for c in "sqa".chars() {
            assert!(!press(&mut a, &mut r, KeyCode::Char(c)));
        }
        assert!(render(&mut a, &r, 90, 24).contains("SAVE SNAPSHOT"));
        assert_eq!(a.input, "qa");
        press(&mut a, &mut r, KeyCode::Esc);
        assert!(a.mode == Mode::Browse);
        assert_eq!(a.snapshots, ["live"]);
    }
}
