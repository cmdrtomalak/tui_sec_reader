//! Reusable UI components.

use ratatui::{
    layout::Rect,
    style::{Color, Style},
    widgets::{Block, Borders, Paragraph},
    Frame,
};

/// Simple text input field.
pub struct InputField {
    content: String,
    cursor_pos: usize,
}

impl InputField {
    pub fn new() -> Self {
        InputField {
            content: String::new(),
            cursor_pos: 0,
        }
    }

    pub fn value(&self) -> &str {
        &self.content
    }

    pub fn push(&mut self, c: char) {
        self.content.insert(self.cursor_pos, c);
        self.cursor_pos += 1;
    }

    pub fn pop(&mut self) {
        if self.cursor_pos > 0 {
            self.cursor_pos -= 1;
            self.content.remove(self.cursor_pos);
        }
    }

    pub fn clear(&mut self) {
        self.content.clear();
        self.cursor_pos = 0;
    }

    pub fn set(&mut self, value: &str) {
        self.content = value.to_string();
        self.cursor_pos = self.content.len();
    }

    pub fn cursor_position(&self) -> usize {
        self.cursor_pos
    }
}

impl Default for InputField {
    fn default() -> Self {
        Self::new()
    }
}

/// Status bar component.
pub struct StatusBar {
    pub message: String,
    pub error: Option<String>,
}

impl StatusBar {
    pub fn new() -> Self {
        StatusBar {
            message: String::new(),
            error: None,
        }
    }

    pub fn set_message(&mut self, msg: &str) {
        self.message = msg.to_string();
        self.error = None;
    }

    pub fn set_error(&mut self, err: &str) {
        self.error = Some(err.to_string());
    }

    pub fn clear_error(&mut self) {
        self.error = None;
    }

    pub fn render(&self, frame: &mut Frame, area: Rect) {
        let (text, style) = if let Some(err) = &self.error {
            (err.as_str(), Style::default().bg(Color::Red).fg(Color::White))
        } else {
            (self.message.as_str(), Style::default().bg(Color::Blue).fg(Color::White))
        };

        let paragraph = Paragraph::new(text).style(style);
        frame.render_widget(paragraph, area);
    }
}

impl Default for StatusBar {
    fn default() -> Self {
        Self::new()
    }
}

/// Loading spinner indicator.
pub struct LoadingIndicator {
    frames: Vec<&'static str>,
    current_frame: usize,
}

impl LoadingIndicator {
    pub fn new() -> Self {
        LoadingIndicator {
            frames: vec!["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"],
            current_frame: 0,
        }
    }

    pub fn tick(&mut self) {
        self.current_frame = (self.current_frame + 1) % self.frames.len();
    }

    pub fn current(&self) -> &str {
        self.frames[self.current_frame]
    }
}

impl Default for LoadingIndicator {
    fn default() -> Self {
        Self::new()
    }
}
