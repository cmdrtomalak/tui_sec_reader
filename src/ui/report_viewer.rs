//! Report viewer for displaying SEC filing content with highlights.

use ratatui::{
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Paragraph, Scrollbar, ScrollbarOrientation, ScrollbarState},
    Frame,
};

use crate::db::{Highlight, HighlightColor};
use crate::parser::{DocumentLine, LineStyle, ParsedDocument};

/// Report viewer state and rendering.
pub struct ReportViewer {
    /// Current vertical scroll offset (line number).
    pub scroll_offset: usize,
    /// Current horizontal scroll offset (column).
    pub h_scroll_offset: usize,
    /// Cursor line position.
    pub cursor_line: usize,
    /// Cursor column position.
    pub cursor_col: usize,
    /// Visible height (lines).
    pub visible_height: usize,
    /// Visible width (columns).
    pub visible_width: usize,
    /// Total content height (lines).
    pub total_lines: usize,
    /// Max line width in current document.
    pub max_line_width: usize,
}

impl ReportViewer {
    pub fn new() -> Self {
        ReportViewer {
            scroll_offset: 0,
            h_scroll_offset: 0,
            cursor_line: 0,
            cursor_col: 0,
            visible_height: 40,
            visible_width: 80,
            total_lines: 0,
            max_line_width: 0,
        }
    }

    pub fn reset(&mut self) {
        self.scroll_offset = 0;
        self.h_scroll_offset = 0;
        self.cursor_line = 0;
        self.cursor_col = 0;
    }

    /// Move cursor down and scroll if needed
    pub fn cursor_down(&mut self) {
        if self.cursor_line < self.total_lines.saturating_sub(1) {
            self.cursor_line += 1;
            // Auto-scroll if cursor goes below visible area
            if self.cursor_line >= self.scroll_offset + self.visible_height {
                self.scroll_offset = self.cursor_line.saturating_sub(self.visible_height - 1);
            }
        }
    }

    /// Move cursor up and scroll if needed
    pub fn cursor_up(&mut self) {
        if self.cursor_line > 0 {
            self.cursor_line -= 1;
            // Auto-scroll if cursor goes above visible area
            if self.cursor_line < self.scroll_offset {
                self.scroll_offset = self.cursor_line;
            }
        }
    }

    /// Move cursor left
    pub fn cursor_left(&mut self) {
        if self.cursor_col > 0 {
            self.cursor_col -= 1;
            // Auto-scroll horizontally if cursor goes left of visible area
            if self.cursor_col < self.h_scroll_offset {
                self.h_scroll_offset = self.cursor_col;
            }
        }
    }

    /// Move cursor right
    pub fn cursor_right(&mut self, max_col: usize) {
        if self.cursor_col < max_col {
            self.cursor_col += 1;
            // Auto-scroll horizontally if cursor goes right of visible area
            let effective_width = self.visible_width.saturating_sub(4); // Account for cursor indicator
            if self.cursor_col >= self.h_scroll_offset + effective_width {
                self.h_scroll_offset = self.cursor_col.saturating_sub(effective_width - 1);
            }
        }
    }

    /// Scroll right by a quarter of visible width
    pub fn scroll_right(&mut self) {
        let quarter = self.visible_width / 4;
        self.h_scroll_offset = (self.h_scroll_offset + quarter).min(
            self.max_line_width.saturating_sub(self.visible_width / 2)
        );
    }

    /// Scroll left by a quarter of visible width
    pub fn scroll_left(&mut self) {
        let quarter = self.visible_width / 4;
        self.h_scroll_offset = self.h_scroll_offset.saturating_sub(quarter);
    }

    pub fn scroll_down(&mut self, lines: usize) {
        let max_scroll = self.total_lines.saturating_sub(self.visible_height);
        self.scroll_offset = (self.scroll_offset + lines).min(max_scroll);
        if self.cursor_line < self.scroll_offset {
            self.cursor_line = self.scroll_offset;
        }
    }

    pub fn scroll_up(&mut self, lines: usize) {
        self.scroll_offset = self.scroll_offset.saturating_sub(lines);
        let max_cursor = self.scroll_offset + self.visible_height.saturating_sub(1);
        if self.cursor_line > max_cursor {
            self.cursor_line = max_cursor;
        }
    }

    pub fn page_down(&mut self) {
        let page = self.visible_height.saturating_sub(2);
        self.scroll_down(page);
        self.cursor_line = (self.cursor_line + page).min(self.total_lines.saturating_sub(1));
    }

    pub fn page_up(&mut self) {
        let page = self.visible_height.saturating_sub(2);
        self.scroll_up(page);
        self.cursor_line = self.cursor_line.saturating_sub(page);
    }

    pub fn half_page_down(&mut self) {
        let half = self.visible_height / 2;
        self.scroll_down(half);
        self.cursor_line = (self.cursor_line + half).min(self.total_lines.saturating_sub(1));
    }

    pub fn half_page_up(&mut self) {
        let half = self.visible_height / 2;
        self.scroll_up(half);
        self.cursor_line = self.cursor_line.saturating_sub(half);
    }

    pub fn jump_to_line(&mut self, line: usize) {
        self.cursor_line = line.min(self.total_lines.saturating_sub(1));
        self.scroll_offset = self.cursor_line.saturating_sub(self.visible_height / 2);
        self.cursor_col = 0;
        self.h_scroll_offset = 0;
    }

    pub fn jump_to_pos(&mut self, line: usize, col: usize) {
        self.cursor_line = line.min(self.total_lines.saturating_sub(1));
        self.cursor_col = col;
        self.scroll_offset = self.cursor_line.saturating_sub(self.visible_height / 2);
        
        // Center horizontally if possible, or at least ensure visible
        if self.cursor_col >= self.visible_width {
            self.h_scroll_offset = self.cursor_col.saturating_sub(self.visible_width / 2);
        } else {
            self.h_scroll_offset = 0;
        }
    }

    pub fn jump_to_node(&mut self, node_id: usize) {
        self.jump_to_line(node_id);
    }

    pub fn render(
        &mut self,
        frame: &mut Frame,
        area: Rect,
        document: Option<&ParsedDocument>,
        highlights: &[Highlight],
        is_selecting: bool,
        selection_start: Option<(usize, usize)>,
        selection_end: Option<(usize, usize)>,
    ) {
        // Update visible dimensions
        self.visible_height = area.height.saturating_sub(2) as usize;
        self.visible_width = area.width.saturating_sub(3) as usize; // Account for borders + scrollbar

        let Some(doc) = document else {
            let empty = Paragraph::new("No document loaded")
                .block(Block::default().borders(Borders::ALL).title("Report"));
            frame.render_widget(empty, area);
            return;
        };

        self.total_lines = doc.lines.len();
        // Use character count for proper UTF-8 handling
        self.max_line_width = doc.lines.iter().map(|l| l.text.chars().count()).max().unwrap_or(0);

        // Create layout with scrollbar
        let chunks = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Min(0), Constraint::Length(1)])
            .split(area);

        // Render document content with horizontal scrolling
        let visible_lines: Vec<Line> = doc
            .lines
            .iter()
            .enumerate()
            .skip(self.scroll_offset)
            .take(self.visible_height)
            .map(|(line_idx, doc_line)| {
                self.render_line(
                    line_idx,
                    doc_line,
                    highlights,
                    is_selecting,
                    selection_start,
                    selection_end,
                )
            })
            .collect();

        let h_indicator = if self.h_scroll_offset > 0 {
            format!("←{}", self.h_scroll_offset)
        } else {
            String::new()
        };

        let cursor_pos = format!(
            "L{}/{} C{} {}",
            self.cursor_line + 1,
            self.total_lines,
            self.cursor_col,
            h_indicator,
        );

        let title = if is_selecting {
            format!("{} [SELECTING - j/k/h/l move, Tab save]", cursor_pos)
        } else {
            format!("{} [j/k/h/l nav, Tab/S-Tab horiz scroll]", cursor_pos)
        };

        let paragraph = Paragraph::new(visible_lines)
            .block(Block::default().borders(Borders::ALL).title(title));

        frame.render_widget(paragraph, chunks[0]);

        // Render vertical scrollbar
        let scrollbar = Scrollbar::new(ScrollbarOrientation::VerticalRight)
            .begin_symbol(Some("▲"))
            .end_symbol(Some("▼"));

        let mut scrollbar_state = ScrollbarState::new(self.total_lines)
            .position(self.scroll_offset);

        frame.render_stateful_widget(scrollbar, chunks[1], &mut scrollbar_state);
    }

    fn render_line(
        &self,
        line_idx: usize,
        doc_line: &DocumentLine,
        highlights: &[Highlight],
        is_selecting: bool,
        selection_start: Option<(usize, usize)>,
        _selection_end: Option<(usize, usize)>,
    ) -> Line<'static> {
        let text = &doc_line.text;
        let is_cursor_line = line_idx == self.cursor_line;

        // Apply horizontal scroll - get visible portion of text using chars (UTF-8 safe)
        let visible_width = self.visible_width.saturating_sub(4);
        let visible_text: String = text.chars()
            .skip(self.h_scroll_offset)
            .take(visible_width)
            .collect();
        let visible_char_count = visible_text.chars().count();

        // Check if this line has any highlights
        let line_highlight = highlights.iter().find(|h| {
            let start_line = h.start_node_id as usize;
            let end_line = h.end_node_id as usize;
            line_idx >= start_line && line_idx <= end_line
        });

        // Check if this line is part of selection
        let is_in_selection = is_selecting && selection_start.map_or(false, |(start_line, _)| {
            let end_line = self.cursor_line;
            let (lo, hi) = if start_line <= end_line { (start_line, end_line) } else { (end_line, start_line) };
            line_idx >= lo && line_idx <= hi
        });

        // Determine base style from line type
        let base_style = match doc_line.style {
            LineStyle::Heading1 => Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
            LineStyle::Heading2 => Style::default()
                .fg(Color::LightCyan)
                .add_modifier(Modifier::BOLD),
            LineStyle::Heading3 => Style::default()
                .fg(Color::White)
                .add_modifier(Modifier::BOLD),
            LineStyle::Bold => Style::default()
                .add_modifier(Modifier::BOLD),
            LineStyle::Centered => Style::default()
                .fg(Color::White),
            LineStyle::TableHeader => Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
            LineStyle::TableRow => Style::default()
                .fg(Color::White),
            LineStyle::TableBorder => Style::default()
                .fg(Color::DarkGray),
            LineStyle::Normal => Style::default(),
        };

        // Build the line with cursor marker
        let mut spans = Vec::new();

        // Add cursor indicator
        if is_cursor_line {
            spans.push(Span::styled("▶ ", Style::default().fg(Color::Yellow)));
        } else {
            spans.push(Span::raw("  "));
        }

        // Apply highlighting/selection/cursor styles
        let final_style = if let Some(h) = line_highlight {
            let bg_color = match h.color {
                HighlightColor::Yellow => Color::Yellow,
                HighlightColor::Red => Color::LightRed,
                HighlightColor::Blue => Color::LightBlue,
                HighlightColor::Brown => Color::Rgb(205, 133, 63),
                HighlightColor::Green => Color::LightGreen,
            };
            base_style.bg(bg_color).fg(Color::Black)
        } else if is_in_selection {
            base_style.bg(Color::DarkGray).fg(Color::White)
        } else if is_cursor_line {
            base_style.add_modifier(Modifier::BOLD)
        } else {
            base_style
        };

        // Show cursor column indicator when on cursor line
        if is_cursor_line && self.cursor_col >= self.h_scroll_offset {
            let cursor_in_view = self.cursor_col - self.h_scroll_offset;
            if cursor_in_view < visible_char_count {
                // Split text at cursor position using chars (UTF-8 safe)
                let before: String = visible_text.chars().take(cursor_in_view).collect();
                let cursor_char: String = visible_text.chars().nth(cursor_in_view)
                    .map(|c| c.to_string())
                    .unwrap_or_else(|| " ".to_string());
                let rest: String = visible_text.chars().skip(cursor_in_view + 1).collect();
                
                spans.push(Span::styled(before, final_style));
                spans.push(Span::styled(
                    cursor_char,
                    final_style.bg(Color::White).fg(Color::Black),
                ));
                spans.push(Span::styled(rest, final_style));
            } else {
                // Cursor is past end of line, show block at end
                spans.push(Span::styled(visible_text, final_style));
                if cursor_in_view == visible_char_count {
                    spans.push(Span::styled(
                        " ",
                        final_style.bg(Color::White).fg(Color::Black),
                    ));
                }
            }
        } else {
            spans.push(Span::styled(visible_text, final_style));
        }

        Line::from(spans)
    }
}

impl Default for ReportViewer {
    fn default() -> Self {
        Self::new()
    }
}
