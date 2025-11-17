use std::{collections::VecDeque, iter, ops::Deref};

use anyhow::{Ok, Result};

use super::table;
use futures_util::future::select;
use itertools::Itertools;
use ratatui::{
    backend::Backend,
    buffer::Buffer,
    layout::{Constraint, Rect},
    style::{
        palette::tailwind::{self, BLUE},
        Color, Modifier, Style, Stylize,
    },
    symbols,
    text::Line,
    widgets::*,
    Terminal,
};
use strum::{Display, EnumIter, FromRepr, IntoEnumIterator};

use super::app::SHARED_STATE;
use crate::ui::table::UiTable;
use tailwind::SLATE;

const TODO_HEADER_STYLE: Style = Style::new().fg(SLATE.c100).bg(BLUE.c800);
const NORMAL_ROW_BG: Color = tailwind::SLATE.c950;
const ALT_ROW_BG_COLOR: Color = SLATE.c900;
const SELECTED_STYLE: Style = Style::new().bg(SLATE.c800).add_modifier(Modifier::BOLD);
const TEXT_FG_COLOR: Color = SLATE.c200;
#[derive(Default, Clone, Copy, Display, FromRepr, EnumIter)]
pub enum SelectedTab {
    #[default]
    #[strum(to_string = "Logs")]
    Logs,
    #[strum(to_string = "Deribit")]
    Deribit,
    #[strum(to_string = "Okex")]
    Okex,
}

impl SelectedTab {
    pub fn previous(self) -> SelectedTab {
        let current_index: usize = self as usize;
        let previous_index = current_index.saturating_sub(1);
        SelectedTab::from_repr(previous_index).unwrap_or(self)
    }

    /// Get the next tab, if there is no next tab return the current tab.
    pub fn next(self) -> SelectedTab {
        let current_index = self as usize;
        let next_index = current_index.saturating_add(1);
        SelectedTab::from_repr(next_index).unwrap_or(self)
    }
}

impl Widget for SelectedTab {
    fn render(self, area: Rect, buf: &mut Buffer) {
        use SelectedTab::*;
        match self {
            Logs => self.render_logs(area, buf),
            Deribit => self.render_tab1(area, buf),
            Okex => self.render_tab2(area, buf),
        }
    }
}

impl SelectedTab {
    fn render_logs(self, area: Rect, buf: &mut Buffer) {
        use ratatui::widgets::List;
        let mut state = ListState::default();

        let block = Block::new()
            .title(Line::raw("LOGS").centered())
            .borders(Borders::TOP)
            .border_set(symbols::border::EMPTY)
            .border_style(TODO_HEADER_STYLE);

        let mut list = Vec::default();
        let mut scroll_offset = 0;

        let mut log_columns = 0;

        if let Some(state) = SHARED_STATE.get() {
            list.extend(
                state
                    .logs
                    .iter()
                    .map(|ref_multi| ref_multi.key().to_owned()),
            );

            scroll_offset = state.scroll_offset.load();

            log_columns = state.logs.len() / area.height as usize;
        }

        let list: Vec<ListItem> = list
            .into_iter()
            .enumerate()
            .map(|(i, todo_item)| {
                let color = alternate_colors(i);
                ListItem::new(
                    Line::styled(format!(" ☐  {}", todo_item), TEXT_FG_COLOR).left_aligned(),
                )
                .bg(color)
            })
            .collect();
        let items = List::new(list)
            .block(block.clone())
            .highlight_style(SELECTED_STYLE)
            .highlight_symbol(">")
            .highlight_spacing(HighlightSpacing::Always);

        StatefulWidget::render(items, area, buf, &mut state);
    }
    fn render_tab1(self, area: Rect, buf: &mut Buffer) {
        Paragraph::new("Deribit table")
            .block(self.block())
            .render(area, buf);
    }
    fn render_tab2(self, area: Rect, buf: &mut Buffer) {
        Paragraph::new("Okex").block(self.block()).render(area, buf);

        if let Some(shared_state) = SHARED_STATE.get() {
            let okex_table = shared_state.books.1.as_ref();
            okex_table.iter().for_each(|book_ref| {
                let (instrument, col) = book_ref.pair();
                let mut ui_table = UiTable::new(col);

                ui_table.render(area, buf);
            })
        }
    }
}

impl SelectedTab {
    fn block(self) -> Block<'static> {
        Block::bordered()
            .border_set(symbols::border::PROPORTIONAL_TALL)
            .padding(Padding::horizontal(1))
            .border_style(self.palette().c700)
    }

    pub const fn palette(&self) -> tailwind::Palette {
        match self {
            Self::Logs => tailwind::BLUE,
            Self::Deribit => tailwind::EMERALD,
            Self::Okex => tailwind::INDIGO,
        }
    }

    pub fn title(self) -> Line<'static> {
        format!("  {self}  ")
            .fg(tailwind::SLATE.c200)
            .bg(self.palette().c900)
            .into()
    }
}

const fn alternate_colors(i: usize) -> Color {
    if i % 2 == 0 {
        NORMAL_ROW_BG
    } else {
        ALT_ROW_BG_COLOR
    }
}
