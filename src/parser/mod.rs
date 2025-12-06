//! HTML parser for extracting text nodes and tables from SEC filings.

use crate::db::HtmlNode;
use scraper::{Html, Selector, ElementRef};

/// Parsed content from an HTML document.
#[derive(Debug, Clone)]
pub struct ParsedDocument {
    /// All text lines for display.
    pub lines: Vec<DocumentLine>,
    /// HTML nodes for offset tracking.
    pub nodes: Vec<HtmlNode>,
    /// Tables extracted from the document.
    pub tables: Vec<ParsedTable>,
}

/// Line style for rendering.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LineStyle {
    Normal,
    Heading1,
    Heading2,
    Heading3,
    Bold,
    Centered,
    TableHeader,
    TableRow,
    TableBorder,
}

/// A single line in the rendered document.
#[derive(Debug, Clone)]
pub struct DocumentLine {
    /// The text content of the line.
    pub text: String,
    /// Node ID this line belongs to.
    pub node_id: i64,
    /// Character offset within the node.
    pub char_offset: usize,
    /// Whether this line is part of a table.
    pub is_table: bool,
    /// Table index if this is a table line.
    pub table_index: Option<usize>,
    /// Row index within the table.
    pub table_row: Option<usize>,
    /// Line style for rendering.
    pub style: LineStyle,
    /// Indentation level.
    pub indent: usize,
}

impl DocumentLine {
    fn new(text: String, node_id: i64) -> Self {
        DocumentLine {
            text,
            node_id,
            char_offset: 0,
            is_table: false,
            table_index: None,
            table_row: None,
            style: LineStyle::Normal,
            indent: 0,
        }
    }

    fn with_style(mut self, style: LineStyle) -> Self {
        self.style = style;
        self
    }

    fn with_indent(mut self, indent: usize) -> Self {
        self.indent = indent;
        self
    }
}

/// A parsed table from the document.
#[derive(Debug, Clone)]
pub struct ParsedTable {
    /// Table headers.
    pub headers: Vec<String>,
    /// Table rows (each row is a vector of cell values).
    pub rows: Vec<Vec<String>>,
    /// The line index in the document where this table starts.
    pub start_line: usize,
    /// The line index where this table ends.
    pub end_line: usize,
    /// Node ID of the table element.
    pub node_id: i64,
    /// Column widths for display.
    pub col_widths: Vec<usize>,
}

/// Parser for SEC filing HTML documents.
pub struct HtmlParser {
    filing_id: i64,
    node_counter: i64,
}

impl HtmlParser {
    /// Create a new parser for a filing.
    pub fn new(filing_id: i64) -> Self {
        HtmlParser {
            filing_id,
            node_counter: 0,
        }
    }

    /// Parse an HTML document into structured content.
    pub fn parse(&mut self, html: &str) -> ParsedDocument {
        let document = Html::parse_document(html);
        let mut nodes = Vec::new();
        let mut lines = Vec::new();
        let mut tables = Vec::new();

        // Try to find the body, otherwise use the whole document
        let body_selector = Selector::parse("body").unwrap();
        let root = document.select(&body_selector).next();

        if let Some(body) = root {
            self.parse_element(&body, &mut nodes, &mut lines, &mut tables, None, 0, 0);
        } else {
            // Parse from document root
            for child in document.root_element().children() {
                if let Some(element) = ElementRef::wrap(child) {
                    self.parse_element(&element, &mut nodes, &mut lines, &mut tables, None, 0, 0);
                }
            }
        }

        // Post-process: remove leading empty lines and navigation
        lines = self.cleanup_lines(lines);

        // If no content was extracted, add raw text
        if lines.is_empty() && !html.is_empty() {
            let text = Self::strip_html_tags(html);
            for line in text.lines() {
                let trimmed = line.trim();
                if !trimmed.is_empty() {
                    lines.push(DocumentLine::new(trimmed.to_string(), 0));
                }
            }
        }

        ParsedDocument { lines, nodes, tables }
    }

    /// Clean up lines - remove nav sections, fix spacing
    fn cleanup_lines(&self, lines: Vec<DocumentLine>) -> Vec<DocumentLine> {
        let mut result = Vec::new();
        let mut skip_mode = false;
        let mut consecutive_empty = 0;

        for line in lines {
            let text_lower = line.text.to_lowercase();
            
            // Skip navigation/link sections at the beginning
            if result.is_empty() {
                // Skip lines that look like navigation
                if text_lower.contains("table of contents")
                    || text_lower.contains("click here")
                    || text_lower.starts_with("http")
                    || (text_lower.len() < 5 && !line.text.chars().any(|c| c.is_alphabetic()))
                {
                    continue;
                }
            }

            // Detect start of actual content (typically PART I or similar)
            if !skip_mode && (text_lower.contains("part i") || text_lower.contains("form 10")) {
                skip_mode = false;
            }

            // Skip mostly-empty lines or very short link-looking text
            let trimmed = line.text.trim();
            if trimmed.is_empty() {
                consecutive_empty += 1;
                // Only add up to 2 consecutive empty lines
                if consecutive_empty <= 2 && !result.is_empty() {
                    result.push(DocumentLine::new(String::new(), line.node_id));
                }
                continue;
            }

            consecutive_empty = 0;
            result.push(line);
        }

        result
    }

    fn parse_element(
        &mut self,
        element: &ElementRef,
        nodes: &mut Vec<HtmlNode>,
        lines: &mut Vec<DocumentLine>,
        tables: &mut Vec<ParsedTable>,
        parent_id: Option<i64>,
        sibling_order: i32,
        depth: usize,
    ) {
        let tag_name = element.value().name().to_lowercase();

        // Skip script, style, hidden elements, and nav elements
        if matches!(tag_name.as_str(), "script" | "style" | "head" | "nav" | "header" | "footer" | "noscript") {
            return;
        }

        // Skip links that are just navigation
        if tag_name == "a" {
            let text = Self::get_element_text(element);
            if text.len() < 30 && (text.to_lowercase().contains("click") || text.starts_with("http")) {
                return;
            }
        }

        self.node_counter += 1;
        let node_id = self.node_counter;

        // Handle tables specially
        if tag_name == "table" {
            let start_line = lines.len();
            let table = self.parse_table(element, node_id, start_line);
            if !table.rows.is_empty() || !table.headers.is_empty() {
                self.add_formatted_table(&table, lines, node_id, tables.len());
                let mut table_with_lines = table;
                table_with_lines.start_line = start_line;
                table_with_lines.end_line = lines.len();
                tables.push(table_with_lines);
            }

            nodes.push(HtmlNode {
                id: node_id,
                filing_id: self.filing_id,
                node_type: "table".to_string(),
                parent_id,
                sibling_order,
                tag_name: Some(tag_name),
                text_content: None,
                byte_start: 0,
                byte_end: 0,
            });

            return;
        }

        // Determine if this is a block element
        let is_block = matches!(
            tag_name.as_str(),
            "p" | "div" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | 
            "li" | "ul" | "ol" | "section" | "article" | "blockquote" | "pre"
        );

        // Determine line style
        let style = match tag_name.as_str() {
            "h1" => LineStyle::Heading1,
            "h2" => LineStyle::Heading2,
            "h3" | "h4" | "h5" | "h6" => LineStyle::Heading3,
            "b" | "strong" => LineStyle::Bold,
            _ => {
                // Check for centered text via style attribute
                if let Some(style_attr) = element.value().attr("style") {
                    if style_attr.contains("text-align") && style_attr.contains("center") {
                        LineStyle::Centered
                    } else {
                        LineStyle::Normal
                    }
                } else if let Some(align) = element.value().attr("align") {
                    if align == "center" {
                        LineStyle::Centered
                    } else {
                        LineStyle::Normal
                    }
                } else {
                    LineStyle::Normal
                }
            }
        };

        // Add blank line before block elements (except first)
        if is_block && !lines.is_empty() {
            let last_empty = lines.last().map(|l| l.text.is_empty()).unwrap_or(true);
            if !last_empty && matches!(tag_name.as_str(), "h1" | "h2" | "h3" | "h4" | "p") {
                lines.push(DocumentLine::new(String::new(), node_id));
            }
        }

        // Collect direct text content (not from children)
        let mut text_parts = Vec::new();

        for child in element.children() {
            if let Some(text) = child.value().as_text() {
                let trimmed = text.trim();
                if !trimmed.is_empty() {
                    text_parts.push(trimmed.to_string());
                }
            } else if let Some(child_element) = ElementRef::wrap(child) {
                // If we have accumulated text, add it first
                if !text_parts.is_empty() && is_block {
                    let text = text_parts.join(" ");
                    self.add_wrapped_text(&text, lines, node_id, style, depth);
                    text_parts.clear();
                }
                // Recursively parse child elements
                self.parse_element(&child_element, nodes, lines, tables, Some(node_id), sibling_order, depth + 1);
            }
        }

        // Add remaining text
        if !text_parts.is_empty() {
            let text = text_parts.join(" ");
            // Always wrap text to prevent long lines
            self.add_wrapped_text(&text, lines, node_id, style, depth);
        }

        // Add blank line after certain block elements
        if is_block && matches!(tag_name.as_str(), "p" | "h1" | "h2" | "h3") {
            if let Some(last) = lines.last() {
                if !last.text.is_empty() {
                    lines.push(DocumentLine::new(String::new(), node_id));
                }
            }
        }

        // Store the node
        nodes.push(HtmlNode {
            id: node_id,
            filing_id: self.filing_id,
            node_type: "element".to_string(),
            parent_id,
            sibling_order,
            tag_name: Some(tag_name),
            text_content: None,
            byte_start: 0,
            byte_end: 0,
        });
    }

    /// Add text with word wrapping at ~80 chars
    fn add_wrapped_text(
        &self,
        text: &str,
        lines: &mut Vec<DocumentLine>,
        node_id: i64,
        style: LineStyle,
        _depth: usize,
    ) {
        // Account for 2 char cursor indicator + borders
        let max_width = 76;
        let words: Vec<&str> = text.split_whitespace().collect();
        let mut current_line = String::new();

        for word in words {
            if current_line.is_empty() {
                current_line = word.to_string();
            } else if current_line.len() + 1 + word.len() <= max_width {
                current_line.push(' ');
                current_line.push_str(word);
            } else {
                lines.push(DocumentLine::new(current_line, node_id).with_style(style));
                current_line = word.to_string();
            }
        }

        if !current_line.is_empty() {
            lines.push(DocumentLine::new(current_line, node_id).with_style(style));
        }
    }

    fn parse_table(&mut self, table_element: &ElementRef, node_id: i64, _start_line: usize) -> ParsedTable {
        let mut headers = Vec::new();
        let mut rows = Vec::new();

        let th_selector = Selector::parse("th").unwrap();
        let thead_selector = Selector::parse("thead").unwrap();
        let tr_selector = Selector::parse("tr").unwrap();
        let td_selector = Selector::parse("td").unwrap();

        // Try to get headers from thead > tr > th
        if let Some(thead) = table_element.select(&thead_selector).next() {
            if let Some(header_row) = thead.select(&tr_selector).next() {
                headers = header_row
                    .select(&th_selector)
                    .map(|th| Self::get_cell_text(&th))
                    .collect();
            }
        }

        // If no thead, check first row for th elements
        if headers.is_empty() {
            if let Some(first_row) = table_element.select(&tr_selector).next() {
                let ths: Vec<String> = first_row
                    .select(&th_selector)
                    .map(|th| Self::get_cell_text(&th))
                    .collect();
                if !ths.is_empty() {
                    headers = ths;
                }
            }
        }

        // Parse body rows
        let tbody_selector = Selector::parse("tbody").unwrap();
        let body = table_element.select(&tbody_selector).next();

        let row_iter: Box<dyn Iterator<Item = ElementRef>> = if let Some(tbody) = body {
            Box::new(tbody.select(&tr_selector))
        } else {
            Box::new(table_element.select(&tr_selector))
        };

        for tr in row_iter {
            // Get cells (either td or th)
            let mut cells: Vec<String> = tr
                .select(&td_selector)
                .map(|td| Self::get_cell_text(&td))
                .collect();

            // If no td cells, try th cells (for header rows without thead)
            if cells.is_empty() {
                cells = tr
                    .select(&th_selector)
                    .map(|th| Self::get_cell_text(&th))
                    .collect();
                // Skip if this matches our headers
                if cells == headers {
                    continue;
                }
            }

            // Skip empty rows
            if !cells.is_empty() && cells.iter().any(|c| !c.is_empty()) {
                rows.push(cells);
            }
        }

        // Calculate column widths
        let col_count = headers.len().max(rows.iter().map(|r| r.len()).max().unwrap_or(0));
        let mut col_widths = vec![0; col_count];

        for (i, h) in headers.iter().enumerate() {
            col_widths[i] = col_widths[i].max(h.len()).max(5);
        }
        for row in &rows {
            for (i, cell) in row.iter().enumerate() {
                if i < col_widths.len() {
                    col_widths[i] = col_widths[i].max(cell.len()).max(5);
                }
            }
        }

        // Cap column widths
        for w in &mut col_widths {
            *w = (*w).min(30);
        }

        ParsedTable {
            headers,
            rows,
            start_line: 0,
            end_line: 0,
            node_id,
            col_widths,
        }
    }

    /// Add formatted table lines with proper borders
    fn add_formatted_table(
        &self,
        table: &ParsedTable,
        lines: &mut Vec<DocumentLine>,
        node_id: i64,
        table_index: usize,
    ) {
        let col_widths = &table.col_widths;
        if col_widths.is_empty() {
            return;
        }

        // Build border lines
        let top_border = self.make_table_border(col_widths, '┌', '┬', '┐');
        let mid_border = self.make_table_border(col_widths, '├', '┼', '┤');
        let bot_border = self.make_table_border(col_widths, '└', '┴', '┘');

        // Add top border
        lines.push(DocumentLine {
            text: top_border.clone(),
            node_id,
            char_offset: 0,
            is_table: true,
            table_index: Some(table_index),
            table_row: None,
            style: LineStyle::TableBorder,
            indent: 0,
        });

        // Add header row if present
        if !table.headers.is_empty() {
            let header_line = self.make_table_row(&table.headers, col_widths);
            lines.push(DocumentLine {
                text: header_line,
                node_id,
                char_offset: 0,
                is_table: true,
                table_index: Some(table_index),
                table_row: None,
                style: LineStyle::TableHeader,
                indent: 0,
            });
            lines.push(DocumentLine {
                text: mid_border.clone(),
                node_id,
                char_offset: 0,
                is_table: true,
                table_index: Some(table_index),
                table_row: None,
                style: LineStyle::TableBorder,
                indent: 0,
            });
        }

        // Add data rows
        for (row_idx, row) in table.rows.iter().enumerate() {
            let row_line = self.make_table_row(row, col_widths);
            lines.push(DocumentLine {
                text: row_line,
                node_id,
                char_offset: row_idx,
                is_table: true,
                table_index: Some(table_index),
                table_row: Some(row_idx),
                style: LineStyle::TableRow,
                indent: 0,
            });
        }

        // Add bottom border
        lines.push(DocumentLine {
            text: bot_border,
            node_id,
            char_offset: 0,
            is_table: true,
            table_index: Some(table_index),
            table_row: None,
            style: LineStyle::TableBorder,
            indent: 0,
        });

        // Add blank line after table
        lines.push(DocumentLine::new(String::new(), node_id));
    }

    fn make_table_border(&self, widths: &[usize], left: char, mid: char, right: char) -> String {
        let mut result = String::new();
        result.push(left);
        for (i, w) in widths.iter().enumerate() {
            result.push_str(&"─".repeat(*w + 2));
            if i < widths.len() - 1 {
                result.push(mid);
            }
        }
        result.push(right);
        result
    }

    fn make_table_row(&self, cells: &[String], widths: &[usize]) -> String {
        let mut result = String::from("│");
        for (i, w) in widths.iter().enumerate() {
            let cell = cells.get(i).map(|s| s.as_str()).unwrap_or("");
            let display = if cell.len() > *w {
                format!("{:.width$}", cell, width = *w)
            } else {
                format!("{:width$}", cell, width = *w)
            };
            result.push(' ');
            result.push_str(&display);
            result.push_str(" │");
        }
        result
    }

    fn get_cell_text(element: &ElementRef) -> String {
        element
            .text()
            .collect::<Vec<_>>()
            .join(" ")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    }

    fn get_element_text(element: &ElementRef) -> String {
        element
            .text()
            .collect::<Vec<_>>()
            .join(" ")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    }

    fn strip_html_tags(html: &str) -> String {
        let mut result = String::new();
        let mut in_tag = false;

        for c in html.chars() {
            match c {
                '<' => in_tag = true,
                '>' => in_tag = false,
                _ if !in_tag => result.push(c),
                _ => {}
            }
        }

        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_simple_html() {
        let html = r#"
            <html>
            <body>
                <h1>Test Document</h1>
                <p>This is a paragraph.</p>
            </body>
            </html>
        "#;

        let mut parser = HtmlParser::new(1);
        let doc = parser.parse(html);

        assert!(!doc.lines.is_empty());
        assert!(doc.lines.iter().any(|l| l.text.contains("Test Document")));
    }

    #[test]
    fn test_parse_table() {
        let html = r#"
            <table>
                <thead>
                    <tr><th>Year</th><th>Revenue</th></tr>
                </thead>
                <tbody>
                    <tr><td>2023</td><td>$100M</td></tr>
                    <tr><td>2024</td><td>$120M</td></tr>
                </tbody>
            </table>
        "#;

        let mut parser = HtmlParser::new(1);
        let doc = parser.parse(html);

        assert_eq!(doc.tables.len(), 1);
        assert_eq!(doc.tables[0].headers.len(), 2);
        assert_eq!(doc.tables[0].rows.len(), 2);
    }
}
