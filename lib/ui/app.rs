use super::tabs::SelectedTab;

use crate::trading::OrderTable;
use color_eyre::{config::HookBuilder, Result};
use crossbeam::atomic::AtomicCell;
use crossbeam::queue::SegQueue;
use crossterm::{
    cursor::EnableBlinking,
    event::{self, DisableMouseCapture, EnableMouseCapture, Event, KeyCode, KeyEventKind},
    execute,
    terminal::{
        self, disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
    },
    ExecutableCommand,
};
use dashmap::DashSet;
use ratatui::{
    backend::Backend, prelude::*, style::palette::tailwind, symbols::scrollbar, widgets::*,
    Terminal,
};
use std::sync::atomic::Ordering;
use std::sync::OnceLock;
use std::sync::RwLock;
use std::{collections::VecDeque, io::stderr, thread::yield_now, time::Instant};
use std::{
    sync::{atomic::AtomicBool, Arc},
    time::Duration,
};
use strum::IntoEnumIterator;
use tokio_util::sync::CancellationToken;
#[derive(Debug)]
pub struct SharedState {
    pub scroll_offset: AtomicCell<u16>,
    pub books: (Arc<OrderTable>, Arc<OrderTable>),
    pub logs: DashSet<String>,
}

pub static SHARED_STATE: OnceLock<SharedState> = OnceLock::new();

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum AppState {
    #[default]
    Running,
    Quitting,
}

pub struct App {
    app_state: AppState,
    pub table_state: TableState,
    pub selected_tab: AtomicCell<SelectedTab>,
    pub cancel: Arc<CancellationToken>,
    pub vertical_scroll_state: ScrollbarState,
    pub vertical_scroll: usize,
}

impl App {
    pub fn new(
        books: (Arc<OrderTable>, Arc<OrderTable>),
        cancel_token: Arc<CancellationToken>,
    ) -> Self {
        // initialized here

        let status = SHARED_STATE.get_or_init(|| SharedState {
            books,
            logs: DashSet::default(),
            scroll_offset: AtomicCell::default(),
        });
        Self {
            table_state: TableState::default().with_selected(0),
            app_state: AppState::default(),
            selected_tab: AtomicCell::default(),
            cancel: cancel_token,
            vertical_scroll_state: ScrollbarState::default(),
            vertical_scroll: 0,
        }
    }
    pub fn run(&mut self, terminal: &mut Terminal<impl Backend>) -> Result<()> {
        let tick_rate = Duration::from_millis(100);
        let mut last_tick = Instant::now();

        while self.is_running() {
            self.draw(terminal)?;
            let timeout = tick_rate.saturating_sub(last_tick.elapsed());
            self.handle_events(timeout)?;

            if last_tick.elapsed() >= tick_rate {
                //app.on_tick();
                last_tick = Instant::now();
            }
        }

        Ok(())
    }

    pub fn is_running(&mut self) -> bool {
        self.app_state == (AppState::Running)
    }

    fn draw(&mut self, terminal: &mut Terminal<impl Backend>) -> Result<()> {
        terminal.draw(|frame| frame.render_widget(self, frame.area()))?;
        Ok(())
    }

    pub fn next_tab(&self) {
        self.selected_tab.store(self.selected_tab.load().next());
    }

    pub fn previous_tab(&self) {
        self.selected_tab.store(self.selected_tab.load().previous());
    }

    pub fn quit(&mut self) {
        self.app_state = AppState::Quitting;
        self.cancel.cancel();
    }

    fn handle_events(&mut self, timeout: Duration) -> Result<()> {
        if event::poll(timeout)? {
            if let Event::Key(key) = event::read()? {
                if key.kind == KeyEventKind::Press {
                    use KeyCode::*;
                    match key.code {
                        Char('l') | Right => self.next_tab(),
                        Char('h') | Left => self.previous_tab(),
                        Char('q') | Esc => self.quit(),

                        KeyCode::Char('j') | KeyCode::Down => {
                            self.vertical_scroll.saturating_add(1);
                            self.vertical_scroll_state =
                                self.vertical_scroll_state.position(self.vertical_scroll)
                        }
                        KeyCode::Char('k') | KeyCode::Up => {
                            self.vertical_scroll.saturating_sub(1);
                            self.vertical_scroll_state =
                                self.vertical_scroll_state.position(self.vertical_scroll);
                        }

                        KeyCode::Char('c') => {
                            if let Some(shared_state) = SHARED_STATE.get() {
                                shared_state.logs.clear();
                                println!("{}", shared_state.books.1.len())
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        Ok(())
    }
}

impl Widget for &mut App {
    fn render(self, area: Rect, buf: &mut Buffer) {
        use Constraint::*;
        let vertical = Layout::vertical([Length(1), Min(0), Length(1)]);
        let [header_area, inner_area, footer_area] = vertical.areas(area);

        let horizontal = Layout::horizontal([Min(0), Length(20)]);
        let [tabs_area, title_area] = horizontal.areas(header_area);
        self.render_tabs(tabs_area, buf);
        let selected = self.selected_tab.load();
        self.selected_tab.load().render(inner_area, buf);
        if let Some(shared_state) = SHARED_STATE.get() {
            let length = match selected {
                SelectedTab::Logs => shared_state.logs.len(),
                SelectedTab::Deribit => shared_state.books.0.len(),
                SelectedTab::Okex => shared_state.books.1.len(),
            };

            self.vertical_scroll_state = self.vertical_scroll_state.content_length(length);
        }
        let scroll_area = inner_area.inner(Margin {
            vertical: 1,
            horizontal: 0,
        });
        Scrollbar::new(ScrollbarOrientation::VerticalLeft)
            .symbols(scrollbar::VERTICAL)
            .begin_symbol(None)
            .track_symbol(None)
            .end_symbol(None)
            .render(scroll_area, buf, &mut self.vertical_scroll_state);

        render_footer(footer_area, buf)
    }
}

impl App {
    fn render_tabs(&self, area: Rect, buf: &mut Buffer) {
        let titles = SelectedTab::iter().map(SelectedTab::title);
        let highlight_style = (Color::default(), self.selected_tab.load().palette().c700);
        let selected_index = self.selected_tab.load() as usize;
        Tabs::new(titles)
            .highlight_style(highlight_style)
            .select(selected_index)
            .padding("", "")
            .divider(" ")
            .render(area, buf);
    }
}

fn render_footer(area: Rect, buf: &mut Buffer) {
    Line::raw("◄ ► to change tab | Press q to quit")
        .centered()
        .render(area, buf);
}

pub fn init_error_hooks() -> Result<()> {
    let (panic, error) = HookBuilder::default().into_hooks();
    let panic = panic.into_panic_hook();
    let error = error.into_eyre_hook();
    color_eyre::eyre::set_hook(Box::new(move |e| {
        let _ = restore_terminal();
        error(e)
    }))?;
    std::panic::set_hook(Box::new(move |info| {
        let _ = restore_terminal();
        panic(info);
    }));
    Ok(())
}
pub fn restore_terminal() -> Result<()> {
    disable_raw_mode()?;
    stderr().execute(LeaveAlternateScreen)?;
    stderr().execute(DisableMouseCapture)?;
    stderr().execute(EnableBlinking)?;
    Ok(())
}

pub fn init_terminal() -> color_eyre::Result<Terminal<impl Backend>> {
    enable_raw_mode()?;
    let mut stderr = stderr();
    execute!(stderr, EnterAlternateScreen, EnableMouseCapture)?;
    let backend = CrosstermBackend::new(stderr);
    let terminal = Terminal::new(backend)?;
    Ok(terminal)
}

pub fn add_logs(msg: String) {
    use chrono::{DateTime, Local, TimeZone};
    if let Some(state) = SHARED_STATE.get() {
        let time = Local::now();
        if !msg.is_empty() {
            let formatted_time = time.format("%Y-%m-%d %I:%M:%S %p").to_string();
            state.logs.insert(format!("{formatted_time} - {msg}"));
        }
    }
}
