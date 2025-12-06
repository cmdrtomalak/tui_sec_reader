//! Main application state and logic.

use anyhow::Result;
use crossterm::event::{KeyCode, KeyModifiers};
use ratatui::{
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, List, ListItem, ListState, Paragraph, Wrap},
    Frame,
};

use crate::db::{Company, Database, Filing, Highlight, HighlightColor, Note};
use crate::parser::{DocumentLine, HtmlParser, ParsedDocument, ParsedTable};
use crate::sec::{FilingEntry, SecClient};

use super::components::{InputField, StatusBar};
use super::report_viewer::ReportViewer;
use super::table_view::TableViewer;

/// Application mode/screen states.
#[derive(Debug, Clone, PartialEq)]
pub enum AppMode {
    /// Home screen showing downloaded reports.
    Home,
    /// Searching for a company on SEC.
    CompanySearch,
    /// Showing search results for companies.
    CompanyResults,
    /// Listing filings for a selected company.
    FilingsList,
    /// Viewing a report.
    ReportView,
    /// Searching within a report (vim-style /).
    ReportSearch,
    /// Viewing a table in spreadsheet mode.
    TableView,
    /// Viewing all highlights.
    HighlightsList,
    /// Viewing all notes.
    NotesList,
    /// Creating a highlight (color selection).
    HighlightCreate,
    /// Creating/editing a note.
    NoteEdit,
}

/// Main application state.
pub struct App {
    /// Database connection.
    pub db: Database,
    /// SEC API client.
    pub sec_client: Option<SecClient>,
    /// Current application mode.
    pub mode: AppMode,
    /// Previous mode for returning.
    pub prev_mode: Option<AppMode>,
    /// Whether the app should quit.
    pub should_quit: bool,
    /// Status message.
    pub status_message: String,
    /// Error message (if any).
    pub error_message: Option<String>,

    // Search state
    pub search_input: InputField,
    pub company_results: Vec<Company>,
    pub company_list_state: ListState,

    // Filing state
    pub selected_company: Option<Company>,
    pub filings: Vec<FilingEntry>,
    pub filing_list_state: ListState,
    pub show_all_filings: bool,

    // Downloaded reports
    pub downloaded_reports: Vec<(Filing, Company)>,
    pub report_list_state: ListState,

    // Report viewer state
    pub current_filing: Option<Filing>,
    pub parsed_document: Option<ParsedDocument>,
    pub report_viewer: ReportViewer,
    pub table_viewer: TableViewer,
    pub current_table_index: Option<usize>,

    // Highlights and notes
    pub highlights: Vec<Highlight>,
    pub highlight_list_state: ListState,
    pub notes: Vec<(Note, Highlight)>,
    pub note_list_state: ListState,
    pub note_input: InputField,
    pub selected_highlight_for_note: Option<Highlight>,

    // Selection state for highlighting
    pub selection_start: Option<(usize, usize)>,
    pub selection_end: Option<(usize, usize)>,
    pub is_selecting: bool,

    // Report search state (vim-style /)
    pub report_search_input: InputField,
    pub search_match_line: Option<usize>,
    pub last_search_query: Option<String>,

    // Async state
    pub loading: bool,
    pub pending_operation: Option<String>,
}

impl App {
    /// Create a new application instance.
    pub fn new(db: Database) -> Self {
        let sec_client = SecClient::new().ok();

        let mut app = App {
            db,
            sec_client,
            mode: AppMode::Home,
            prev_mode: None,
            should_quit: false,
            status_message: "Welcome to SEC Report Reader".to_string(),
            error_message: None,

            search_input: InputField::new(),
            company_results: Vec::new(),
            company_list_state: ListState::default(),

            selected_company: None,
            filings: Vec::new(),
            filing_list_state: ListState::default(),
            show_all_filings: false,

            downloaded_reports: Vec::new(),
            report_list_state: ListState::default(),

            current_filing: None,
            parsed_document: None,
            report_viewer: ReportViewer::new(),
            table_viewer: TableViewer::new(),
            current_table_index: None,

            highlights: Vec::new(),
            highlight_list_state: ListState::default(),
            notes: Vec::new(),
            note_list_state: ListState::default(),
            note_input: InputField::new(),
            selected_highlight_for_note: None,

            selection_start: None,
            selection_end: None,
            is_selecting: false,

            report_search_input: InputField::new(),
            search_match_line: None,
            last_search_query: None,

            loading: false,
            pending_operation: None,
        };

        // Load initial data
        app.load_downloaded_reports();
        app
    }

    /// Load downloaded reports from database.
    fn load_downloaded_reports(&mut self) {
        match self.db.search_downloaded_filings("") {
            Ok(reports) => {
                self.downloaded_reports = reports;
                if !self.downloaded_reports.is_empty() {
                    self.report_list_state.select(Some(0));
                }
            }
            Err(e) => {
                self.error_message = Some(format!("Failed to load reports: {}", e));
            }
        }
    }

    /// Draw the application UI.
    pub fn draw(&mut self, frame: &mut Frame) {
        let size = frame.area();

        // Main layout: content area + status bar
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(0), Constraint::Length(2)])
            .split(size);

        // Draw main content based on mode
        match self.mode {
            AppMode::Home => self.draw_home(frame, chunks[0]),
            AppMode::CompanySearch => self.draw_company_search(frame, chunks[0]),
            AppMode::CompanyResults => self.draw_company_results(frame, chunks[0]),
            AppMode::FilingsList => self.draw_filings_list(frame, chunks[0]),
            AppMode::ReportView => self.draw_report_view(frame, chunks[0]),
            AppMode::ReportSearch => {
                self.draw_report_view(frame, chunks[0]);
                self.draw_report_search_bar(frame, chunks[0]);
            }
            AppMode::TableView => self.draw_table_view(frame, chunks[0]),
            AppMode::HighlightsList => self.draw_highlights_list(frame, chunks[0]),
            AppMode::NotesList => self.draw_notes_list(frame, chunks[0]),
            AppMode::HighlightCreate => {
                self.draw_report_view(frame, chunks[0]);
                self.draw_highlight_color_popup(frame, size);
            }
            AppMode::NoteEdit => {
                if self.prev_mode == Some(AppMode::ReportView) {
                    self.draw_report_view(frame, chunks[0]);
                }
                self.draw_note_edit_popup(frame, size);
            }
        }

        // Draw status bar
        self.draw_status_bar(frame, chunks[1]);
    }

    fn draw_home(&self, frame: &mut Frame, area: Rect) {
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Length(3), Constraint::Min(0)])
            .split(area);

        // Title/search area
        let title = Paragraph::new("SEC Report Reader - Downloaded Reports")
            .style(Style::default().add_modifier(Modifier::BOLD))
            .block(Block::default().borders(Borders::ALL));
        frame.render_widget(title, chunks[0]);

        // Report list
        let items: Vec<ListItem> = self
            .downloaded_reports
            .iter()
            .map(|(filing, company)| {
                let downloaded = filing.downloaded_at.as_deref().unwrap_or("?");
                ListItem::new(format!(
                    "{} | {} | {} | {}",
                    company.ticker, filing.form_type, filing.filing_date, downloaded
                ))
            })
            .collect();

        let list = List::new(items)
            .block(Block::default().borders(Borders::ALL).title("Reports"))
            .highlight_style(Style::default().bg(Color::DarkGray).add_modifier(Modifier::BOLD))
            .highlight_symbol("> ");

        frame.render_stateful_widget(list, chunks[1], &mut self.report_list_state.clone());
    }

    fn draw_company_search(&self, frame: &mut Frame, area: Rect) {
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Length(3), Constraint::Min(0)])
            .split(area);

        // Search input
        let search_block = Block::default()
            .borders(Borders::ALL)
            .title("Search Company (name or ticker)");
        let search_text = Paragraph::new(self.search_input.value())
            .block(search_block);
        frame.render_widget(search_text, chunks[0]);

        // Help text
        let help = Paragraph::new("Enter company name or ticker, then press Enter to search.\nPress Escape to cancel.")
            .block(Block::default().borders(Borders::ALL).title("Help"));
        frame.render_widget(help, chunks[1]);
    }

    fn draw_company_results(&self, frame: &mut Frame, area: Rect) {
        let items: Vec<ListItem> = self
            .company_results
            .iter()
            .map(|c| {
                ListItem::new(format!(
                    "{} - {} ({})",
                    c.ticker,
                    c.name,
                    c.exchange.as_deref().unwrap_or("N/A")
                ))
            })
            .collect();

        let title = format!("Search Results ({} found)", items.len());
        let list = List::new(items)
            .block(Block::default().borders(Borders::ALL).title(title))
            .highlight_style(Style::default().bg(Color::DarkGray).add_modifier(Modifier::BOLD))
            .highlight_symbol("> ");

        frame.render_stateful_widget(list, area, &mut self.company_list_state.clone());
    }

    fn draw_filings_list(&self, frame: &mut Frame, area: Rect) {
        let company_name = self
            .selected_company
            .as_ref()
            .map(|c| format!("{} ({})", c.name, c.ticker))
            .unwrap_or_else(|| "Unknown".to_string());

        let items: Vec<ListItem> = self
            .filings
            .iter()
            .map(|f| {
                let desc = f.primary_doc_description.as_deref().unwrap_or("");
                ListItem::new(format!(
                    "{} | {} | {}",
                    f.form_type, f.filing_date, desc
                ))
            })
            .collect();

        let filter_text = if self.show_all_filings { "All" } else { "10-K/10-Q" };
        let title = format!("{} - Filings [{}] (press 'a' to toggle)", company_name, filter_text);
        let list = List::new(items)
            .block(Block::default().borders(Borders::ALL).title(title))
            .highlight_style(Style::default().bg(Color::DarkGray).add_modifier(Modifier::BOLD))
            .highlight_symbol("> ");

        frame.render_stateful_widget(list, area, &mut self.filing_list_state.clone());
    }

    fn draw_report_view(&mut self, frame: &mut Frame, area: Rect) {
        self.report_viewer.render(
            frame,
            area,
            self.parsed_document.as_ref(),
            &self.highlights,
            self.is_selecting,
            self.selection_start,
            self.selection_end,
        );
    }

    fn draw_report_search_bar(&self, frame: &mut Frame, area: Rect) {
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(0), Constraint::Length(1)])
            .split(area);
        
        let search_text = format!("/{}", self.report_search_input.value());
        let paragraph = Paragraph::new(search_text)
            .style(Style::default().bg(Color::Blue).fg(Color::White));
            
        frame.render_widget(Clear, chunks[1]); // Clear background
        frame.render_widget(paragraph, chunks[1]);
        
        // Set cursor
        frame.set_cursor(
            chunks[1].x + 1 + self.report_search_input.cursor_position() as u16,
            chunks[1].y,
        );
    }

    fn draw_table_view(&mut self, frame: &mut Frame, area: Rect) {
        if let Some(doc) = &self.parsed_document {
            if let Some(idx) = self.current_table_index {
                if let Some(table) = doc.tables.get(idx) {
                    self.table_viewer.render(frame, area, table);
                }
            }
        }
    }

    fn draw_highlights_list(&self, frame: &mut Frame, area: Rect) {
        let items: Vec<ListItem> = self
            .highlights
            .iter()
            .map(|h| {
                let preview = h.text_preview.as_deref().unwrap_or("...");
                let color = match h.color {
                    HighlightColor::Yellow => Color::Yellow,
                    HighlightColor::Red => Color::Red,
                    HighlightColor::Blue => Color::Blue,
                    HighlightColor::Brown => Color::Rgb(139, 69, 19),
                    HighlightColor::Green => Color::Green,
                };
                ListItem::new(Line::from(vec![
                    Span::styled("█ ", Style::default().fg(color)),
                    Span::raw(preview),
                ]))
            })
            .collect();

        let list = List::new(items)
            .block(Block::default().borders(Borders::ALL).title("Highlights (press Enter to jump, 'd' to delete)"))
            .highlight_style(Style::default().bg(Color::DarkGray).add_modifier(Modifier::BOLD))
            .highlight_symbol("> ");

        frame.render_stateful_widget(list, area, &mut self.highlight_list_state.clone());
    }

    fn draw_notes_list(&self, frame: &mut Frame, area: Rect) {
        let items: Vec<ListItem> = self
            .notes
            .iter()
            .map(|(note, highlight)| {
                let preview = &note.content[..note.content.len().min(60)];
                let color = match highlight.color {
                    HighlightColor::Yellow => Color::Yellow,
                    HighlightColor::Red => Color::Red,
                    HighlightColor::Blue => Color::Blue,
                    HighlightColor::Brown => Color::Rgb(139, 69, 19),
                    HighlightColor::Green => Color::Green,
                };
                ListItem::new(Line::from(vec![
                    Span::styled("█ ", Style::default().fg(color)),
                    Span::raw(preview),
                ]))
            })
            .collect();

        let list = List::new(items)
            .block(Block::default().borders(Borders::ALL).title("Notes (press Enter to jump, 'd' to delete)"))
            .highlight_style(Style::default().bg(Color::DarkGray).add_modifier(Modifier::BOLD))
            .highlight_symbol("> ");

        frame.render_stateful_widget(list, area, &mut self.note_list_state.clone());
    }

    fn draw_highlight_color_popup(&self, frame: &mut Frame, area: Rect) {
        let popup_area = centered_rect(40, 10, area);
        frame.render_widget(Clear, popup_area);

        let colors = vec![
            ("1: Yellow", Color::Yellow),
            ("2: Red", Color::Red),
            ("3: Blue", Color::Blue),
            ("4: Brown", Color::Rgb(139, 69, 19)),
            ("5: Green", Color::Green),
        ];

        let lines: Vec<Line> = colors
            .iter()
            .map(|(label, color)| {
                Line::from(vec![
                    Span::styled("█ ", Style::default().fg(*color)),
                    Span::raw(*label),
                ])
            })
            .collect();

        let popup = Paragraph::new(lines)
            .block(Block::default().borders(Borders::ALL).title("Select Highlight Color"))
            .wrap(Wrap { trim: true });

        frame.render_widget(popup, popup_area);
    }

    fn draw_note_edit_popup(&self, frame: &mut Frame, area: Rect) {
        let popup_area = centered_rect(60, 40, area);
        frame.render_widget(Clear, popup_area);

        let lines_selected = self.selection_end.map(|(e, _)| e).unwrap_or(0).saturating_sub(
            self.selection_start.map(|(s, _)| s).unwrap_or(0)
        ) + 1;

        let title = format!(
            "Add Note (Tab to save, Esc to cancel) - {} lines selected",
            lines_selected
        );

        // Add blinking cursor to the text
        let text_with_cursor = format!("{}▌", self.note_input.value());

        let content = Paragraph::new(text_with_cursor)
            .block(Block::default().borders(Borders::ALL).title(title))
            .wrap(Wrap { trim: true });

        frame.render_widget(content, popup_area);
    }

    fn draw_status_bar(&self, frame: &mut Frame, area: Rect) {
        let shortcuts = self.get_current_shortcuts();
        
        let mut spans = vec![
            Span::styled(
                if self.loading { " Loading... " } else { " Ready " },
                Style::default().bg(Color::Blue).fg(Color::White),
            ),
            Span::raw(" "),
        ];

        for (key, action) in shortcuts {
            spans.push(Span::styled(key, Style::default().add_modifier(Modifier::BOLD)));
            spans.push(Span::raw(format!(":{} ", action)));
        }

        if let Some(err) = &self.error_message {
            spans.push(Span::styled(
                format!(" ERROR: {} ", err),
                Style::default().bg(Color::Red).fg(Color::White),
            ));
        }

        let status_line = Line::from(spans);
        let status = Paragraph::new(status_line);
        frame.render_widget(status, area);
    }

    fn get_current_shortcuts(&self) -> Vec<(&str, &str)> {
        match self.mode {
            AppMode::Home => vec![
                ("q", "Quit"),
                ("/", "Search SEC"),
                ("s", "Search Local"),
                ("Enter", "Open"),
                ("d", "Delete"),
            ],
            AppMode::CompanySearch => vec![
                ("Esc", "Cancel"),
                ("Enter", "Search"),
            ],
            AppMode::CompanyResults | AppMode::FilingsList => vec![
                ("Esc", "Back"),
                ("Enter", "Select"),
                ("a", "Toggle 8-K"),
                ("j/k", "Navigate"),
            ],
            AppMode::ReportView => vec![
                ("Esc", "Back"),
                ("Ctrl+H", "Highlight"),
                ("Ctrl+N", "Note"),
                ("Ctrl+V", "View"),
                ("j/k/h/l", "Move"),
                ("[/]", "H-Scroll"),
                ("n/p", "Next/Prev"),
            ],
            AppMode::ReportSearch => vec![
                ("Esc", "Cancel"),
                ("Enter", "Done"),
            ],
            AppMode::TableView => vec![
                ("Esc", "Back"),
                ("h/j/k/l", "Navigate"),
            ],
            AppMode::HighlightsList | AppMode::NotesList => vec![
                ("Esc", "Back"),
                ("Enter", "Jump"),
                ("d", "Delete"),
            ],
            AppMode::HighlightCreate => vec![
                ("1-5", "Color"),
                ("Esc", "Cancel"),
            ],
            AppMode::NoteEdit => vec![
                ("Esc", "Cancel"),
                ("Tab", "Save"),
            ],
        }
    }

    /// Handle keyboard input.
    pub async fn handle_key(&mut self, code: KeyCode, modifiers: KeyModifiers) -> Result<bool> {
        // Check for quit
        if code == KeyCode::Char('q') && modifiers.is_empty() && self.mode == AppMode::Home {
            return Ok(true);
        }

        match self.mode {
            AppMode::Home => self.handle_home_key(code, modifiers),
            AppMode::CompanySearch => self.handle_search_key(code, modifiers).await,
            AppMode::CompanyResults => self.handle_company_results_key(code, modifiers).await,
            AppMode::FilingsList => self.handle_filings_key(code, modifiers).await,
            AppMode::ReportView => self.handle_report_key(code, modifiers),
            AppMode::ReportSearch => self.handle_report_search_key(code, modifiers),
            AppMode::TableView => self.handle_table_key(code, modifiers),
            AppMode::HighlightsList => self.handle_highlights_key(code, modifiers),
            AppMode::NotesList => self.handle_notes_key(code, modifiers),
            AppMode::HighlightCreate => self.handle_highlight_create_key(code, modifiers),
            AppMode::NoteEdit => self.handle_note_edit_key(code, modifiers),
        }

        Ok(false)
    }

    fn handle_home_key(&mut self, code: KeyCode, _modifiers: KeyModifiers) {
        match code {
            KeyCode::Char('/') => {
                self.mode = AppMode::CompanySearch;
                self.search_input.clear();
            }
            KeyCode::Char('s') => {
                // Local search (TODO: implement)
                self.status_message = "Local search not yet implemented".to_string();
            }
            KeyCode::Enter => {
                if let Some(idx) = self.report_list_state.selected() {
                    if let Some((filing, _)) = self.downloaded_reports.get(idx) {
                        self.open_filing(filing.id);
                    }
                }
            }
            KeyCode::Char('d') => {
                if let Some(idx) = self.report_list_state.selected() {
                    if let Some((filing, _)) = self.downloaded_reports.get(idx) {
                        let _ = self.db.delete_filing(filing.id);
                        self.load_downloaded_reports();
                    }
                }
            }
            KeyCode::Down | KeyCode::Char('j') => {
                let len = self.downloaded_reports.len();
                list_next(&mut self.report_list_state, len);
            }
            KeyCode::Up | KeyCode::Char('k') => {
                let len = self.downloaded_reports.len();
                list_prev(&mut self.report_list_state, len);
            }
            _ => {}
        }
    }

    async fn handle_search_key(&mut self, code: KeyCode, _modifiers: KeyModifiers) {
        match code {
            KeyCode::Esc => {
                self.mode = AppMode::Home;
            }
            KeyCode::Enter => {
                let query = self.search_input.value().to_string();
                if !query.is_empty() {
                    self.search_companies_online(&query).await;
                }
            }
            KeyCode::Char(c) => {
                self.search_input.push(c);
            }
            KeyCode::Backspace => {
                self.search_input.pop();
            }
            _ => {}
        }
    }

    async fn handle_company_results_key(&mut self, code: KeyCode, _modifiers: KeyModifiers) {
        match code {
            KeyCode::Esc => {
                self.mode = AppMode::CompanySearch;
            }
            KeyCode::Enter => {
                if let Some(idx) = self.company_list_state.selected() {
                    if let Some(company) = self.company_results.get(idx).cloned() {
                        self.selected_company = Some(company);
                        self.fetch_filings_from_sec().await;
                        self.mode = AppMode::FilingsList;
                    }
                }
            }
            KeyCode::Down | KeyCode::Char('j') => {
                let len = self.company_results.len();
                list_next(&mut self.company_list_state, len);
            }
            KeyCode::Up | KeyCode::Char('k') => {
                let len = self.company_results.len();
                list_prev(&mut self.company_list_state, len);
            }
            _ => {}
        }
    }

    async fn handle_filings_key(&mut self, code: KeyCode, _modifiers: KeyModifiers) {
        match code {
            KeyCode::Esc => {
                self.mode = AppMode::CompanyResults;
            }
            KeyCode::Char('a') => {
                self.show_all_filings = !self.show_all_filings;
                self.fetch_filings_from_sec().await;
            }
            KeyCode::Enter => {
                if let Some(idx) = self.filing_list_state.selected() {
                    if let Some(filing) = self.filings.get(idx).cloned() {
                        self.download_filing_from_sec(filing).await;
                    }
                }
            }
            KeyCode::Down | KeyCode::Char('j') => {
                let len = self.filings.len();
                list_next(&mut self.filing_list_state, len);
            }
            KeyCode::Up | KeyCode::Char('k') => {
                let len = self.filings.len();
                list_prev(&mut self.filing_list_state, len);
            }
            _ => {}
        }
    }

    fn handle_report_key(&mut self, code: KeyCode, modifiers: KeyModifiers) {
        // Check for Ctrl+S (view highlights)
        if code == KeyCode::Char('s') && modifiers.contains(KeyModifiers::CONTROL) {
            self.prev_mode = Some(AppMode::ReportView);
            self.mode = AppMode::HighlightsList;
            return;
        }

        // Check for Ctrl+N (add note with highlight)
        if code == KeyCode::Char('n') && modifiers.contains(KeyModifiers::CONTROL) {
            if !self.is_selecting {
                // Start selection for note
                self.is_selecting = true;
                self.selection_start = Some((self.report_viewer.cursor_line, self.report_viewer.cursor_col));
                self.status_message = "Select text with j/k, then press Ctrl+N again to add note".to_string();
            } else {
                // End selection and go to note creation
                self.selection_end = Some((self.report_viewer.cursor_line, self.report_viewer.cursor_col));
                self.mode = AppMode::NoteEdit;
                self.note_input.clear();
                self.status_message = "Type your note, Tab to save".to_string();
            }
            return;
        }

        // Check for Ctrl+V (view/edit note on highlighted text)
        if code == KeyCode::Char('v') && modifiers.contains(KeyModifiers::CONTROL) {
            self.view_note_at_cursor();
            return;
        }

        // Check for Ctrl+H (start/end highlight selection without note)
        if code == KeyCode::Char('h') && modifiers.contains(KeyModifiers::CONTROL) {
            if self.is_selecting {
                // End selection and show color picker
                self.selection_end = Some((self.report_viewer.cursor_line, self.report_viewer.cursor_col));
                self.mode = AppMode::HighlightCreate;
            } else {
                // Start selection
                self.is_selecting = true;
                self.selection_start = Some((self.report_viewer.cursor_line, self.report_viewer.cursor_col));
                self.status_message = "Select text with j/k, then press Ctrl+H to choose color".to_string();
            }
            return;
        }

        match code {
            KeyCode::Esc => {
                if self.is_selecting {
                    self.is_selecting = false;
                    self.selection_start = None;
                    self.selection_end = None;
                } else {
                    self.mode = AppMode::Home;
                    self.current_filing = None;
                    self.parsed_document = None;
                }
            }
            KeyCode::Char('t') => {
                // Open table view if cursor is on a table
                if let Some(doc) = &self.parsed_document {
                    if let Some(line) = doc.lines.get(self.report_viewer.cursor_line) {
                        if let Some(table_idx) = line.table_index {
                            self.current_table_index = Some(table_idx);
                            self.prev_mode = Some(AppMode::ReportView);
                            self.mode = AppMode::TableView;
                        }
                    }
                }
            }
            KeyCode::Char('/') => {
                self.mode = AppMode::ReportSearch;
                self.report_search_input.clear();
                self.search_match_line = None;
            }
            KeyCode::Char('n') => {
                self.find_next_match();
            }
            KeyCode::Char('p') => {
                self.find_prev_match();
            }
            // Scrolling
            KeyCode::Down | KeyCode::Char('j') => {
                self.report_viewer.cursor_down();
            }
            KeyCode::Up | KeyCode::Char('k') => {
                self.report_viewer.cursor_up();
            }
            KeyCode::Left | KeyCode::Char('h') if !modifiers.contains(KeyModifiers::CONTROL) => {
                self.report_viewer.cursor_left();
            }
            KeyCode::Right | KeyCode::Char('l') => {
                let max_col = self.parsed_document.as_ref()
                    .and_then(|doc| doc.lines.get(self.report_viewer.cursor_line))
                    .map(|l| l.text.chars().count())
                    .unwrap_or(0);
                self.report_viewer.cursor_right(max_col);
            }
            // Horizontal scrolling with [ and ]
            KeyCode::Char('[') => {
                self.report_viewer.scroll_left();
            }
            KeyCode::Char(']') => {
                self.report_viewer.scroll_right();
            }
            KeyCode::PageDown | KeyCode::Char(' ') => {
                self.report_viewer.page_down();
            }
            KeyCode::PageUp => {
                self.report_viewer.page_up();
            }
            KeyCode::Char('f') if modifiers.contains(KeyModifiers::CONTROL) => {
                self.report_viewer.page_down();
            }
            KeyCode::Char('b') if modifiers.contains(KeyModifiers::CONTROL) => {
                self.report_viewer.page_up();
            }
            KeyCode::Char('d') if modifiers.contains(KeyModifiers::CONTROL) => {
                self.report_viewer.half_page_down();
            }
            KeyCode::Char('u') if modifiers.contains(KeyModifiers::CONTROL) => {
                self.report_viewer.half_page_up();
            }
            _ => {}
        }
    }

    fn handle_report_search_key(&mut self, code: KeyCode, _modifiers: KeyModifiers) {
        match code {
            KeyCode::Esc => {
                self.mode = AppMode::ReportView;
                self.report_search_input.clear();
                self.search_match_line = None;
            }
            KeyCode::Enter => {
                let query = self.report_search_input.value().to_string();
                if !query.is_empty() {
                    self.last_search_query = Some(query);
                }
                self.mode = AppMode::ReportView; 
            }
            KeyCode::Char(c) => {
                self.report_search_input.push(c);
                self.perform_incremental_search();
            }
            KeyCode::Backspace => {
                self.report_search_input.pop();
                self.perform_incremental_search();
            }
            _ => {}
        }
    }

    fn perform_incremental_search(&mut self) {
        let query = self.report_search_input.value().to_lowercase();
        if query.is_empty() {
            self.search_match_line = None;
            return;
        }

        if let Some(doc) = &self.parsed_document {
            // Start searching from current scroll position
            let start_line = self.report_viewer.scroll_offset;
            
            // Search forward from current view
            let found = doc.lines.iter()
                .enumerate()
                .skip(start_line)
                .find(|(_, line)| line.text.to_lowercase().contains(&query));

            if let Some((idx, line)) = found {
                let col_byte = line.text.to_lowercase().find(&query).unwrap_or(0);
                let char_col = line.text[..col_byte].chars().count();
                self.search_match_line = Some(idx);
                self.report_viewer.jump_to_pos(idx, char_col);
            } else {
                // Wrap around to beginning
                let found_wrap = doc.lines.iter()
                    .enumerate()
                    .take(start_line)
                    .find(|(_, line)| line.text.to_lowercase().contains(&query));
                
                if let Some((idx, line)) = found_wrap {
                    let col_byte = line.text.to_lowercase().find(&query).unwrap_or(0);
                    let char_col = line.text[..col_byte].chars().count();
                    self.search_match_line = Some(idx);
                    self.report_viewer.jump_to_pos(idx, char_col);
                } else {
                    self.search_match_line = None;
                }
            }
        }
    }

    fn find_next_match(&mut self) {
        if let Some(query) = &self.last_search_query {
            let query = query.to_lowercase();
            if let Some(doc) = &self.parsed_document {
                // Start from next line
                let start_line = self.report_viewer.cursor_line + 1;
                
                let found = doc.lines.iter()
                    .enumerate()
                    .skip(start_line)
                    .find(|(_, line)| line.text.to_lowercase().contains(&query));

                if let Some((idx, line)) = found {
                    let col_byte = line.text.to_lowercase().find(&query).unwrap_or(0);
                    let char_col = line.text[..col_byte].chars().count();
                    self.search_match_line = Some(idx);
                    self.report_viewer.jump_to_pos(idx, char_col);
                } else {
                    // Wrap around
                     let found_wrap = doc.lines.iter()
                        .enumerate()
                        .take(start_line)
                        .find(|(_, line)| line.text.to_lowercase().contains(&query));
                    
                    if let Some((idx, line)) = found_wrap {
                        let col_byte = line.text.to_lowercase().find(&query).unwrap_or(0);
                        let char_col = line.text[..col_byte].chars().count();
                        self.search_match_line = Some(idx);
                        self.report_viewer.jump_to_pos(idx, char_col);
                    }
                }
            }
        }
    }

    fn find_prev_match(&mut self) {
        if let Some(query) = &self.last_search_query {
             let query = query.to_lowercase();
             if let Some(doc) = &self.parsed_document {
                 // Search backwards from current line
                 let start_line = self.report_viewer.cursor_line;
                 
                 // rfind in previous lines
                 let found = doc.lines.iter()
                    .enumerate()
                    .take(start_line)
                    .rfind(|(_, line)| line.text.to_lowercase().contains(&query));

                 if let Some((idx, line)) = found {
                    let col_byte = line.text.to_lowercase().find(&query).unwrap_or(0);
                    let char_col = line.text[..col_byte].chars().count();
                    self.search_match_line = Some(idx);
                    self.report_viewer.jump_to_pos(idx, char_col);
                 } else {
                     // Wrap to end
                     let found_wrap = doc.lines.iter()
                        .enumerate()
                        .skip(start_line + 1)
                        .rfind(|(_, line)| line.text.to_lowercase().contains(&query));
                     
                     if let Some((idx, line)) = found_wrap {
                        let col_byte = line.text.to_lowercase().find(&query).unwrap_or(0);
                        let char_col = line.text[..col_byte].chars().count();
                        self.search_match_line = Some(idx);
                        self.report_viewer.jump_to_pos(idx, char_col);
                     }
                 }
             }
        }
    }

    fn handle_table_key(&mut self, code: KeyCode, modifiers: KeyModifiers) {
        match code {
            KeyCode::Esc => {
                self.mode = self.prev_mode.take().unwrap_or(AppMode::ReportView);
            }
            KeyCode::Down | KeyCode::Char('j') => {
                self.table_viewer.scroll_down();
            }
            KeyCode::Up | KeyCode::Char('k') => {
                self.table_viewer.scroll_up();
            }
            KeyCode::Left | KeyCode::Char('h') => {
                self.table_viewer.scroll_left();
            }
            KeyCode::Right | KeyCode::Char('l') => {
                self.table_viewer.scroll_right();
            }
            KeyCode::PageDown | KeyCode::Char(' ') => {
                self.table_viewer.page_down();
            }
            KeyCode::PageUp => {
                self.table_viewer.page_up();
            }
            KeyCode::Char('f') if modifiers.contains(KeyModifiers::CONTROL) => {
                self.table_viewer.page_down();
            }
            KeyCode::Char('b') if modifiers.contains(KeyModifiers::CONTROL) => {
                self.table_viewer.page_up();
            }
            _ => {}
        }
    }

    fn handle_highlights_key(&mut self, code: KeyCode, _modifiers: KeyModifiers) {
        match code {
            KeyCode::Esc => {
                self.mode = self.prev_mode.take().unwrap_or(AppMode::ReportView);
            }
            KeyCode::Enter => {
                if let Some(idx) = self.highlight_list_state.selected() {
                    if let Some(highlight) = self.highlights.get(idx) {
                        // Jump to highlight location
                        self.report_viewer.jump_to_node(highlight.start_node_id as usize);
                        self.mode = AppMode::ReportView;
                    }
                }
            }
            KeyCode::Char('d') => {
                if let Some(idx) = self.highlight_list_state.selected() {
                    if let Some(highlight) = self.highlights.get(idx) {
                        let _ = self.db.delete_highlight(highlight.id);
                        self.load_highlights();
                    }
                }
            }
            KeyCode::Char('n') => {
                if let Some(idx) = self.highlight_list_state.selected() {
                    if let Some(highlight) = self.highlights.get(idx).cloned() {
                        self.selected_highlight_for_note = Some(highlight);
                        self.note_input.clear();
                        self.prev_mode = Some(AppMode::HighlightsList);
                        self.mode = AppMode::NoteEdit;
                    }
                }
            }
            KeyCode::Down | KeyCode::Char('j') => {
                let len = self.highlights.len();
                list_next(&mut self.highlight_list_state, len);
            }
            KeyCode::Up | KeyCode::Char('k') => {
                let len = self.highlights.len();
                list_prev(&mut self.highlight_list_state, len);
            }
            _ => {}
        }
    }

    fn handle_notes_key(&mut self, code: KeyCode, _modifiers: KeyModifiers) {
        match code {
            KeyCode::Esc => {
                self.mode = self.prev_mode.take().unwrap_or(AppMode::ReportView);
            }
            KeyCode::Enter => {
                if let Some(idx) = self.note_list_state.selected() {
                    if let Some((_, highlight)) = self.notes.get(idx) {
                        self.report_viewer.jump_to_node(highlight.start_node_id as usize);
                        self.mode = AppMode::ReportView;
                    }
                }
            }
            KeyCode::Char('d') => {
                if let Some(idx) = self.note_list_state.selected() {
                    if let Some((note, _)) = self.notes.get(idx) {
                        let _ = self.db.delete_note(note.id);
                        self.load_notes();
                    }
                }
            }
            KeyCode::Down | KeyCode::Char('j') => {
                let len = self.notes.len();
                list_next(&mut self.note_list_state, len);
            }
            KeyCode::Up | KeyCode::Char('k') => {
                let len = self.notes.len();
                list_prev(&mut self.note_list_state, len);
            }
            _ => {}
        }
    }

    fn handle_highlight_create_key(&mut self, code: KeyCode, _modifiers: KeyModifiers) {
        match code {
            KeyCode::Esc => {
                self.is_selecting = false;
                self.selection_start = None;
                self.selection_end = None;
                self.mode = AppMode::ReportView;
            }
            KeyCode::Char(c) if c >= '1' && c <= '5' => {
                if let Some(color) = HighlightColor::from_number(c as u8 - b'0') {
                    self.create_highlight(color);
                }
                self.is_selecting = false;
                self.selection_start = None;
                self.selection_end = None;
                self.mode = AppMode::ReportView;
            }
            _ => {}
        }
    }

    fn handle_note_edit_key(&mut self, code: KeyCode, _modifiers: KeyModifiers) {
        match code {
            KeyCode::Esc => {
                self.mode = AppMode::ReportView;
                self.is_selecting = false;
                self.selection_start = None;
                self.selection_end = None;
                self.status_message = "Note cancelled".to_string();
            }
            KeyCode::Tab => {
                // Tab saves the note
                if self.selected_highlight_for_note.is_some() {
                    // Editing existing highlight's note
                    self.save_or_update_note();
                } else {
                    // Creating new highlight with note
                    self.save_note_with_highlight();
                }
                self.mode = AppMode::ReportView;
                self.is_selecting = false;
                self.selection_start = None;
                self.selection_end = None;
            }
            KeyCode::Enter => {
                // Enter adds a newline
                self.note_input.push('\n');
            }
            KeyCode::Char(c) => {
                self.note_input.push(c);
            }
            KeyCode::Backspace => {
                self.note_input.pop();
            }
            _ => {}
        }
    }
}

impl App {
    /// Initialize company tickers from SEC (called at startup).
    pub async fn init_company_tickers(&mut self) {
        // Check if we already have companies cached
        if let Ok(count) = self.db.company_count() {
            if count > 0 {
                self.status_message = format!("Loaded {} companies from cache", count);
                return;
            }
        }

        // Fetch from SEC
        self.loading = true;
        self.status_message = "Fetching company list from SEC...".to_string();

        if let Some(client) = &self.sec_client {
            match client.fetch_company_tickers().await {
                Ok(tickers) => {
                    let companies: Vec<Company> = tickers
                        .into_iter()
                        .map(|t| Company {
                            cik: t.cik_str,
                            ticker: t.ticker,
                            name: t.title,
                            exchange: None,
                        })
                        .collect();

                    let count = companies.len();
                    if let Err(e) = self.db.bulk_insert_companies(&companies) {
                        self.error_message = Some(format!("Failed to cache companies: {}", e));
                    } else {
                        self.status_message = format!("Loaded {} companies from SEC", count);
                    }
                }
                Err(e) => {
                    self.error_message = Some(format!("Failed to fetch companies: {}", e));
                }
            }
        }

        self.loading = false;
    }

    /// Search companies online from SEC.
    async fn search_companies_online(&mut self, query: &str) {
        // First try local database
        match self.db.search_companies(query) {
            Ok(results) if !results.is_empty() => {
                self.company_results = results;
                self.company_list_state.select(Some(0));
                self.mode = AppMode::CompanyResults;
                return;
            }
            _ => {}
        }

        // If no local results and we have no companies cached, try fetching
        if let Ok(0) = self.db.company_count() {
            self.init_company_tickers().await;
            // Try again after fetching
            if let Ok(results) = self.db.search_companies(query) {
                if !results.is_empty() {
                    self.company_results = results;
                    self.company_list_state.select(Some(0));
                    self.mode = AppMode::CompanyResults;
                    return;
                }
            }
        }

        self.status_message = format!("No results found for '{}'", query);
        self.mode = AppMode::CompanyResults;
        self.company_results = Vec::new();
    }

    /// Fetch filings from SEC for the selected company.
    async fn fetch_filings_from_sec(&mut self) {
        let Some(company) = &self.selected_company else {
            self.error_message = Some("No company selected".to_string());
            return;
        };

        self.loading = true;
        self.status_message = format!("Fetching filings for {}...", company.ticker);

        if let Some(client) = &self.sec_client {
            match client.fetch_submissions(&company.cik).await {
                Ok((_name, all_filings)) => {
                    // Filter to 10-K/10-Q (or show all)
                    self.filings = crate::sec::SecClient::filter_filings(&all_filings, self.show_all_filings);
                    if !self.filings.is_empty() {
                        self.filing_list_state.select(Some(0));
                    }
                    let filter_text = if self.show_all_filings { "All" } else { "10-K/10-Q" };
                    self.status_message = format!("Found {} {} filings", self.filings.len(), filter_text);
                }
                Err(e) => {
                    self.error_message = Some(format!("Failed to fetch filings: {}", e));
                    self.filings = Vec::new();
                }
            }
        } else {
            self.error_message = Some("SEC client not available".to_string());
        }

        self.loading = false;
    }

    /// Download a filing from SEC and open it.
    async fn download_filing_from_sec(&mut self, filing: FilingEntry) {
        // Check if already downloaded
        if let Ok(Some(existing)) = self.db.get_filing_by_accession(&filing.accession_number) {
            self.open_filing(existing.id);
            return;
        }

        let Some(company) = &self.selected_company else {
            self.error_message = Some("No company selected".to_string());
            return;
        };

        self.loading = true;
        self.status_message = format!("Downloading complete {} (this may take a moment)...", filing.form_type);

        if let Some(client) = &self.sec_client {
            // Use download_complete_filing to get the full document
            match client.download_complete_filing(&company.cik, &filing).await {
                Ok(html_content) => {
                    let content_size = html_content.len();
                    // Save to database
                    let now = chrono_lite_now();
                    let new_filing = Filing {
                        id: 0,
                        cik: company.cik.clone(),
                        accession_number: filing.accession_number.clone(),
                        form_type: filing.form_type.clone(),
                        filing_date: filing.filing_date.clone(),
                        report_date: filing.report_date.clone(),
                        primary_doc_url: crate::sec::SecClient::build_document_url(
                            &company.cik,
                            &filing.accession_number,
                            &filing.primary_document,
                        ),
                        downloaded_at: Some(now.clone()),
                        raw_html: Some(html_content),
                    };

                    match self.db.insert_filing(&new_filing) {
                        Ok(id) => {
                            self.status_message = format!(
                                "Filing downloaded successfully ({:.1} KB)",
                                content_size as f64 / 1024.0
                            );
                            self.load_downloaded_reports();
                            self.open_filing(id);
                        }
                        Err(e) => {
                            self.error_message = Some(format!("Failed to save filing: {}", e));
                        }
                    }
                }
                Err(e) => {
                    self.error_message = Some(format!("Failed to download filing: {}", e));
                }
            }
        } else {
            self.error_message = Some("SEC client not available".to_string());
        }

        self.loading = false;
    }

    /// Process any pending async operations (called in main loop).
    pub async fn process_pending(&mut self) {
        // Currently no background operations, but this is where we'd handle them
    }

    fn open_filing(&mut self, filing_id: i64) {
        match self.db.get_filing_with_html(filing_id) {
            Ok(Some(filing)) => {
                if let Some(html) = &filing.raw_html {
                    let mut parser = HtmlParser::new(filing_id);
                    let doc = parser.parse(html);
                    self.parsed_document = Some(doc);
                    self.current_filing = Some(filing);
                    self.load_highlights();
                    self.load_notes();
                    self.report_viewer.reset();
                    self.mode = AppMode::ReportView;
                } else {
                    self.error_message = Some("Filing has no HTML content".to_string());
                }
            }
            Ok(None) => {
                self.error_message = Some("Filing not found".to_string());
            }
            Err(e) => {
                self.error_message = Some(format!("Error loading filing: {}", e));
            }
        }
    }

    fn load_highlights(&mut self) {
        if let Some(filing) = &self.current_filing {
            match self.db.get_highlights(filing.id) {
                Ok(highlights) => {
                    self.highlights = highlights;
                    if !self.highlights.is_empty() {
                        self.highlight_list_state.select(Some(0));
                    }
                }
                Err(e) => {
                    self.error_message = Some(format!("Error loading highlights: {}", e));
                }
            }
        }
    }

    fn load_notes(&mut self) {
        if let Some(filing) = &self.current_filing {
            match self.db.get_notes_for_filing(filing.id) {
                Ok(notes) => {
                    self.notes = notes;
                    if !self.notes.is_empty() {
                        self.note_list_state.select(Some(0));
                    }
                }
                Err(e) => {
                    self.error_message = Some(format!("Error loading notes: {}", e));
                }
            }
        }
    }

    fn create_highlight(&mut self, color: HighlightColor) {
        if let (Some(start), Some(end)) = (self.selection_start, self.selection_end) {
            if let Some(filing) = &self.current_filing {
                // Get text preview from selection
                let preview = self
                    .parsed_document
                    .as_ref()
                    .and_then(|doc| {
                        let line = doc.lines.get(start.0)?;
                        Some(line.text[..line.text.len().min(50)].to_string())
                    });

                let highlight = Highlight {
                    id: 0,
                    filing_id: filing.id,
                    start_node_id: start.0 as i64,
                    start_offset: start.1 as i32,
                    end_node_id: end.0 as i64,
                    end_offset: end.1 as i32,
                    color,
                    created_at: chrono_lite_now(),
                    text_preview: preview,
                };

                match self.db.create_highlight(&highlight) {
                    Ok(_) => {
                        self.load_highlights();
                        self.status_message = "Highlight created".to_string();
                    }
                    Err(e) => {
                        self.error_message = Some(format!("Failed to create highlight: {}", e));
                    }
                }
            }
        }
    }

    fn save_note(&mut self) {
        if let Some(highlight) = &self.selected_highlight_for_note {
            let now = chrono_lite_now();
            let note = Note {
                id: 0,
                highlight_id: highlight.id,
                content: self.note_input.value().to_string(),
                created_at: now.clone(),
                updated_at: now,
            };

            match self.db.create_note(&note) {
                Ok(_) => {
                    self.load_notes();
                    self.status_message = "Note saved".to_string();
                }
                Err(e) => {
                    self.error_message = Some(format!("Failed to save note: {}", e));
                }
            }
        }
        self.selected_highlight_for_note = None;
        self.note_input.clear();
    }

    /// Save or update a note for an existing highlight.
    fn save_or_update_note(&mut self) {
        let Some(highlight) = &self.selected_highlight_for_note else {
            self.error_message = Some("No highlight selected".to_string());
            return;
        };

        let now = chrono_lite_now();
        let content = self.note_input.value().to_string();

        // Check if there's an existing note to update
        let existing_note = self.notes.iter().find(|(_, h)| h.id == highlight.id).map(|(n, _)| n.clone());

        if let Some(note) = existing_note {
            // Update existing note
            match self.db.update_note(note.id, &content, &now) {
                Ok(_) => {
                    self.load_notes();
                    self.status_message = "Note updated".to_string();
                }
                Err(e) => {
                    self.error_message = Some(format!("Failed to update note: {}", e));
                }
            }
        } else {
            // Create new note for existing highlight
            let note = Note {
                id: 0,
                highlight_id: highlight.id,
                content,
                created_at: now.clone(),
                updated_at: now,
            };

            match self.db.create_note(&note) {
                Ok(_) => {
                    self.load_notes();
                    self.status_message = "Note saved".to_string();
                }
                Err(e) => {
                    self.error_message = Some(format!("Failed to save note: {}", e));
                }
            }
        }

        self.selected_highlight_for_note = None;
        self.note_input.clear();
    }

    /// View/edit a note when cursor is on highlighted text.
    fn view_note_at_cursor(&mut self) {
        let cursor_line = self.report_viewer.cursor_line;
        
        // Find a highlight that contains the cursor line
        let highlight = self.highlights.iter().find(|h| {
            let start_line = h.start_node_id as usize;
            let end_line = h.end_node_id as usize;
            cursor_line >= start_line && cursor_line <= end_line
        });

        let Some(highlight) = highlight.cloned() else {
            self.status_message = "No highlight at cursor position. Use Ctrl+N to add a note.".to_string();
            return;
        };

        // Check if there's a note for this highlight
        let note = self.notes.iter().find(|(_, h)| h.id == highlight.id);

        if let Some((note, _)) = note {
            // Load existing note for editing
            self.note_input.set(&note.content);
            self.selection_start = Some((highlight.start_node_id as usize, 0));
            self.selection_end = Some((highlight.end_node_id as usize, 0));
            self.selected_highlight_for_note = Some(highlight);
            self.mode = AppMode::NoteEdit;
            self.status_message = "Editing existing note. Tab to save changes.".to_string();
        } else {
            // No note exists, create new one for this highlight
            self.note_input.clear();
            self.selection_start = Some((highlight.start_node_id as usize, 0));
            self.selection_end = Some((highlight.end_node_id as usize, 0));
            self.selected_highlight_for_note = Some(highlight);
            self.mode = AppMode::NoteEdit;
            self.status_message = "Adding note to existing highlight. Tab to save.".to_string();
        }
    }

    /// Save a note along with its highlight (from selection).
    fn save_note_with_highlight(&mut self) {
        let Some(filing) = &self.current_filing else {
            self.error_message = Some("No filing selected".to_string());
            return;
        };
        
        let Some((start_line, _)) = self.selection_start else {
            self.error_message = Some("No selection start".to_string());
            return;
        };
        
        let Some((end_line, _)) = self.selection_end else {
            self.error_message = Some("No selection end".to_string());
            return;
        };

        // Normalize so start <= end
        let (lo, hi) = if start_line <= end_line { (start_line, end_line) } else { (end_line, start_line) };

        // First create highlight (default to yellow for notes)
        let now = chrono_lite_now();
        let highlight = Highlight {
            id: 0,
            filing_id: filing.id,
            start_node_id: lo as i64,
            start_offset: 0,
            end_node_id: hi as i64,
            end_offset: 0,
            color: HighlightColor::Yellow,
            created_at: now.clone(),
            text_preview: None,
        };

        match self.db.create_highlight(&highlight) {
            Ok(highlight_id) => {
                // Now create the note
                let note_content = self.note_input.value().to_string();
                if !note_content.trim().is_empty() {
                    let note = Note {
                        id: 0,
                        highlight_id,
                        content: note_content,
                        created_at: now.clone(),
                        updated_at: now,
                    };

                    match self.db.create_note(&note) {
                        Ok(_) => {
                            self.load_highlights();
                            self.load_notes();
                            self.status_message = "Note and highlight saved".to_string();
                        }
                        Err(e) => {
                            self.error_message = Some(format!("Highlight created but note failed: {}", e));
                        }
                    }
                } else {
                    self.load_highlights();
                    self.status_message = "Highlight saved (no note text)".to_string();
                }
            }
            Err(e) => {
                self.error_message = Some(format!("Failed to create highlight: {}", e));
            }
        }

        self.note_input.clear();
    }
}

/// Helper to navigate list selection forward.
fn list_next(state: &mut ListState, len: usize) {
    if len == 0 {
        return;
    }
    let i = match state.selected() {
        Some(i) => (i + 1).min(len - 1),
        None => 0,
    };
    state.select(Some(i));
}

/// Helper to navigate list selection backward.
fn list_prev(state: &mut ListState, len: usize) {
    if len == 0 {
        return;
    }
    let i = match state.selected() {
        Some(i) => i.saturating_sub(1),
        None => 0,
    };
    state.select(Some(i));
}

/// Helper to create a centered rect.
fn centered_rect(percent_x: u16, percent_y: u16, area: Rect) -> Rect {
    let popup_layout = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Percentage((100 - percent_y) / 2),
            Constraint::Percentage(percent_y),
            Constraint::Percentage((100 - percent_y) / 2),
        ])
        .split(area);

    Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage((100 - percent_x) / 2),
            Constraint::Percentage(percent_x),
            Constraint::Percentage((100 - percent_x) / 2),
        ])
        .split(popup_layout[1])[1]
}

/// Simple timestamp generator (no external chrono dependency).
fn chrono_lite_now() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let duration = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    format!("{}", duration.as_secs())
}
