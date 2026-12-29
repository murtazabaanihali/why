//! Event-driven inspector. No polling, background process or automatic writes.
use crate::{
    compare, diagnose,
    scan::{self, Report, Scanner},
    store,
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
        app.refresh_list(r);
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
    fn refresh_list(&mut self, r: &Report) {
        let query = self.filter.to_lowercase();
        self.names = r
            .tools
            .keys()
            .filter(|n| n.to_lowercase().contains(&query))
            .cloned()
            .collect();
        self.names.sort_by_cached_key(|n| {
            let res = &r.tools[n];
            let priority = if r.mismatched(n, res) {
                0
            } else if r.pins_for(n).next().is_some() {
                1
            } else if scan::COMMON.contains(&n.as_str()) {
                if res.shadows() > 0 { 2 } else { 3 }
            } else {
                4
            };
            (
                !n.eq_ignore_ascii_case(&query),
                !n.to_lowercase().starts_with(&query),
                priority,
                scan::COMMON
                    .iter()
                    .position(|&k| k == n)
                    .unwrap_or(usize::MAX),
            )
        });
        self.selected = 0;
        self.offset = 0;
    }
    fn compare(&mut self, r: &Report) {
        self.offset = 0;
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
                (Ok(x), Ok(y)) => p = view::delta(&compare::diff(a, b, &x, &y, None), true),
                (Err(e), _) | (_, Err(e)) => p.section(Coral, "ERROR", e),
            }
        }
        self.comparison = p;
    }
    fn go(&mut self, tab: usize, r: &Report) {
        self.tab = tab;
        self.offset = 0;
        if tab == 2 {
            self.compare(r);
        }
    }
    fn move_by(&mut self, n: isize) {
        if self.tab == 0 {
            self.selected = self
                .selected
                .saturating_add_signed(n)
                .min(self.names.len().saturating_sub(1));
            self.offset = 0;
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
                        self.refresh_list(r);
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
                                self.refresh_list(r);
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
                    self.refresh_list(r);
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
        let [nav, stats, body, bar] = Layout::vertical([
            Constraint::Length(2),
            Constraint::Length(2),
            Constraint::Fill(1),
            Constraint::Length(2),
        ])
        .areas(area.inner(Margin::new(1, 0)));
        let mut top = vec![span(Mint, " ╱╱ ").bold(), span(Text, "why  ").bold()];
        for (i, tab) in ["Inspect", "Doctor", "Compare"].iter().enumerate() {
            let s = format!(" {} {tab} ", i + 1);
            top.push(if i == self.tab {
                badge(Mint, s)
            } else {
                span(Muted, s)
            });
            top.push(Span::raw(" "));
        }
        let nav = Rect::new(nav.x, nav.y + 1, nav.width, 1);
        f.render_widget(Line::from(top), nav);
        if wide {
            f.render_widget(
                Line::from(vec![
                    span(Mint, "● "),
                    span(Muted, format!("LOCAL   /   {} {}  ", r.os, r.arch)),
                ])
                .right_aligned(),
                nav,
            );
        }
        let mut status = vec![
            span(Text, format!("  {}", r.count())).bold(),
            span(
                Muted,
                if r.count() == 1 {
                    " command    "
                } else {
                    " commands    "
                },
            ),
            span(Text, r.path.len().to_string()).bold(),
            span(
                Muted,
                if r.path.len() == 1 {
                    " PATH entry    "
                } else {
                    " PATH entries    "
                },
            ),
            span(Gold, r.path_problems().to_string()).bold(),
            span(
                Muted,
                if r.path_problems() == 1 {
                    " warning"
                } else {
                    " warnings"
                },
            ),
        ];
        if wide {
            status.extend([
                span(Muted, "    │    "),
                span(Iris, (self.snapshots.len() - 1).to_string()),
                span(
                    Muted,
                    if self.snapshots.len() == 2 {
                        " snapshot"
                    } else {
                        " snapshots"
                    },
                ),
            ]);
        }
        f.render_widget(
            Line::from(status),
            Rect::new(stats.x, stats.y + 1, stats.width, 1),
        );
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
                    (
                        format!("RESOLUTION   /   {}", clean(n)),
                        view::explain(r, n, self.trace, true),
                    )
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
            1 => {
                let findings = diagnose::findings(r, false);
                self.max_scroll = draw_page(
                    f,
                    body,
                    "ENVIRONMENT   /   health check",
                    &view::doctor(r, &findings, true),
                    self.offset,
                );
            }
            _ => {
                let title = format!(
                    "COMPARE    a: {}    →    b: {}",
                    self.snapshots[self.a], self.snapshots[self.b]
                );
                self.max_scroll = draw_page(f, body, &title, &self.comparison, self.offset);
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
                0 => "/ search|↑↓ select|p PATH|J/K scroll|s save|r refresh|? help|q quit",
                1 => "↑↓ scroll|s save|r refresh|? help|q quit",
                _ => "a/b cycle|x swap|↑↓ scroll|s save|? help|q quit",
            };
            for hint in hints.split('|') {
                let (k, v) = hint.split_once(' ').unwrap();
                keys.push(span(Mint, format!("  {k} ")).bold());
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
        let block = block(format!("COMMANDS   /   {}", self.names.len()));
        let inside = block.inner(area);
        f.render_widget(block, area);
        let height = inside.height.saturating_sub(2) as usize;
        let start = self
            .selected
            .saturating_sub(height / 2)
            .min(self.names.len().saturating_sub(height));
        let mut lines = vec![
            Line::from(vec![
                span(Mint, " /  "),
                span(
                    Muted,
                    if self.filter.is_empty() {
                        "Search commands".to_string()
                    } else {
                        clean(&self.filter)
                    },
                ),
            ]),
            Line::raw(""),
        ];
        for (i, n) in self.names.iter().enumerate().skip(start).take(height) {
            let res = &r.tools[n];
            let active = i == self.selected;
            let (tone, icon) = if res.winner().is_none() || r.mismatched(n, res) {
                (Coral, "!")
            } else if res.shadows() > 0 {
                (Gold, "◆")
            } else {
                (Mint, "·")
            };
            let mut line = Line::from(vec![
                span(Mint, if active { " ▸ " } else { "   " }),
                span(tone, format!("{icon}  ")),
                span(if active { Mint } else { Text }, clean(n)),
            ]);
            if active {
                line.spans.push(Span::raw(" ".repeat(
                    inside.width as usize - line.width().min(inside.width as usize),
                )));
                line = line.bg(SELECT).bold();
            }
            lines.push(line);
        }
        f.render_widget(Paragraph::new(lines), inside);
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
        let lines = if save {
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
                Line::raw(""),
                Line::from(span(Mint, "  ╱╱ why    Stop guessing. Know what runs.").bold()),
                Line::raw(""),
                Line::from(span(
                    Text,
                    "  1 / 2 / 3   Inspect, Doctor, Compare   ·   Tab cycles",
                )),
                Line::from(span(
                    Text,
                    "  /           Filter, then Enter to inspect · Esc resets",
                )),
                Line::from(span(
                    Text,
                    "  ↑ ↓  j k    Move selection or scroll · g / G jump",
                )),
                Line::from(span(
                    Text,
                    "  J K  PgDn   Scroll details · p toggles the full PATH trace",
                )),
                Line::from(span(
                    Text,
                    "  s / r       Save a private snapshot / refresh live data",
                )),
                Line::from(span(
                    Text,
                    "  a b x       Cycle left, right, swap in Compare",
                )),
                Line::from(span(Text, "  q  Ctrl+C   Quit")),
                Line::raw(""),
                Line::from(span(
                    Gold,
                    "  ! missing or pin conflict   ◆ shadowed   · selected",
                )),
                Line::from(span(
                    Muted,
                    "  External commands only. Shell aliases can take precedence.",
                )),
                Line::raw(""),
                Line::from(span(Iris, "  Made by Murtaza Baanihali  ·  dhem.io")),
                Line::from(span(Muted, "  Press any key to close")),
            ]
        };
        f.render_widget(
            Paragraph::new(lines)
                .wrap(Wrap { trim: false })
                .block(block(if save { "SAVE SNAPSHOT" } else { "FIELD GUIDE" })),
            rect,
        );
    }
}
fn draw_page(f: &mut Frame, area: Rect, title: &str, page: &Page, offset: usize) -> usize {
    let mut panel = block(title.to_owned());
    let inside = panel.inner(area);
    let rows = page.wrap(inside.width.into());
    let max = rows.len().saturating_sub(inside.height as usize);
    let offset = offset.min(max);
    if max > 0 {
        panel = panel.title_bottom(
            Line::from(span(Muted, format!(" ↑↓  {} / {} ", offset + 1, max + 1))).right_aligned(),
        );
    }
    f.render_widget(panel, area);
    let lines = rows
        .into_iter()
        .skip(offset)
        .take(inside.height as usize)
        .map(|r| {
            let label = span(r.tone, format!(" {:12} ", r.label));
            let body = span(if r.tone == Muted { Muted } else { Text }, r.body);
            Line::from(vec![
                label.bold(),
                if r.heading { body.bold() } else { body },
            ])
        })
        .collect::<Vec<_>>();
    f.render_widget(Paragraph::new(lines), inside);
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
        app.refresh_list(&r);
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
