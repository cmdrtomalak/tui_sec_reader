//! Spreadsheet-style table viewer for financial data.

use ratatui::{
    layout::{Constraint, Rect},
    style::{Color, Modifier, Style},
    widgets::{Block, Borders, Cell, Row, Scrollbar, ScrollbarOrientation, ScrollbarState, Table, TableState},
    Frame,
};

use crate::parser::ParsedTable;

/// Table viewer for spreadsheet-style display of financial tables.
pub struct TableViewer {
    /// Vertical scroll state.
    pub table_state: TableState,
    /// Horizontal scroll offset.
    pub h_scroll: usize,
    /// Selected row index.
    pub selected_row: usize,
    /// Selected column index.
    pub selected_col: usize,
    /// Visible height.
    pub visible_height: usize,
}

impl TableViewer {
    pub fn new() -> Self {
        TableViewer {
            table_state: TableState::default(),
            h_scroll: 0,
            selected_row: 0,
            selected_col: 0,
            visible_height: 20,
        }
    }

    pub fn reset(&mut self) {
        self.table_state = TableState::default();
        self.h_scroll = 0;
        self.selected_row = 0;
        self.selected_col = 0;
    }

    pub fn scroll_down(&mut self) {
        self.selected_row = self.selected_row.saturating_add(1);
        self.table_state.select(Some(self.selected_row));
    }

    pub fn scroll_up(&mut self) {
        self.selected_row = self.selected_row.saturating_sub(1);
        self.table_state.select(Some(self.selected_row));
    }

    pub fn scroll_left(&mut self) {
        self.selected_col = self.selected_col.saturating_sub(1);
        if self.selected_col < self.h_scroll {
            self.h_scroll = self.selected_col;
        }
    }

    pub fn scroll_right(&mut self) {
        self.selected_col = self.selected_col.saturating_add(1);
    }

    pub fn page_down(&mut self) {
        let jump = self.visible_height.saturating_sub(2);
        self.selected_row = self.selected_row.saturating_add(jump);
        self.table_state.select(Some(self.selected_row));
    }

    pub fn page_up(&mut self) {
        let jump = self.visible_height.saturating_sub(2);
        self.selected_row = self.selected_row.saturating_sub(jump);
        self.table_state.select(Some(self.selected_row));
    }

    pub fn render(&mut self, frame: &mut Frame, area: Rect, table: &ParsedTable) {
        self.visible_height = area.height.saturating_sub(4) as usize;
        let num_rows = table.rows.len();
        let num_cols = table.headers.len().max(
            table.rows.iter().map(|r| r.len()).max().unwrap_or(0)
        );

        // Clamp selection
        if num_rows > 0 {
            self.selected_row = self.selected_row.min(num_rows - 1);
        }
        if num_cols > 0 {
            self.selected_col = self.selected_col.min(num_cols - 1);
        }

        // Calculate column widths
        let mut col_widths: Vec<u16> = vec![10; num_cols];
        for (i, header) in table.headers.iter().enumerate() {
            if i < col_widths.len() {
                col_widths[i] = col_widths[i].max(header.len() as u16 + 2);
            }
        }
        for row in &table.rows {
            for (i, cell) in row.iter().enumerate() {
                if i < col_widths.len() {
                    col_widths[i] = col_widths[i].max(cell.len() as u16 + 2).min(40);
                }
            }
        }

        // Build header row
        let header_cells: Vec<Cell> = table
            .headers
            .iter()
            .enumerate()
            .map(|(i, h)| {
                let style = if i == self.selected_col {
                    Style::default()
                        .bg(Color::Blue)
                        .fg(Color::White)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default()
                        .bg(Color::DarkGray)
                        .fg(Color::White)
                        .add_modifier(Modifier::BOLD)
                };
                Cell::from(h.clone()).style(style)
            })
            .collect();

        let header = Row::new(header_cells).height(1);

        // Build data rows
        let rows: Vec<Row> = table
            .rows
            .iter()
            .enumerate()
            .map(|(row_idx, row_data)| {
                let cells: Vec<Cell> = (0..num_cols)
                    .map(|col_idx| {
                        let content = row_data.get(col_idx).cloned().unwrap_or_default();
                        let style = if row_idx == self.selected_row && col_idx == self.selected_col {
                            Style::default()
                                .bg(Color::Yellow)
                                .fg(Color::Black)
                                .add_modifier(Modifier::BOLD)
                        } else if row_idx == self.selected_row {
                            Style::default().bg(Color::DarkGray)
                        } else if col_idx == self.selected_col {
                            Style::default().fg(Color::Cyan)
                        } else if row_idx % 2 == 0 {
                            Style::default()
                        } else {
                            Style::default().bg(Color::Rgb(30, 30, 30))
                        };
                        Cell::from(content).style(style)
                    })
                    .collect();
                Row::new(cells).height(1)
            })
            .collect();

        // Build table widget
        let widths: Vec<Constraint> = col_widths
            .iter()
            .map(|&w| Constraint::Length(w))
            .collect();

        let title = format!(
            "Financial Table - Row {}/{} Col {}/{} [h/j/k/l to navigate, Esc to close]",
            self.selected_row + 1,
            num_rows,
            self.selected_col + 1,
            num_cols
        );

        let table_widget = Table::new(rows, widths)
            .header(header)
            .block(Block::default().borders(Borders::ALL).title(title))
            .row_highlight_style(Style::default().add_modifier(Modifier::REVERSED))
            .column_spacing(1);

        self.table_state.select(Some(self.selected_row));
        frame.render_stateful_widget(table_widget, area, &mut self.table_state);
    }
}

impl Default for TableViewer {
    fn default() -> Self {
        Self::new()
    }
}
