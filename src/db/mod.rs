//! Database module for managing SQLite storage of SEC filings with annotations.

use anyhow::Result;
use rusqlite::{Connection, params};
use std::path::Path;

/// Primary database manager for the SEC reader application.
pub struct Database {
    conn: Connection,
}

/// Represents a company with its SEC identifiers.
#[derive(Debug, Clone)]
pub struct Company {
    pub cik: String,
    pub ticker: String,
    pub name: String,
    pub exchange: Option<String>,
}

/// Represents an SEC filing (10-K, 10-Q, or 8-K).
#[derive(Debug, Clone)]
pub struct Filing {
    pub id: i64,
    pub cik: String,
    pub accession_number: String,
    pub form_type: String,
    pub filing_date: String,
    pub report_date: Option<String>,
    pub primary_doc_url: String,
    pub downloaded_at: Option<String>,
    pub raw_html: Option<String>,
}

/// Represents an HTML node for offset-based navigation.
#[derive(Debug, Clone)]
pub struct HtmlNode {
    pub id: i64,
    pub filing_id: i64,
    pub node_type: String,
    pub parent_id: Option<i64>,
    pub sibling_order: i32,
    pub tag_name: Option<String>,
    pub text_content: Option<String>,
    pub byte_start: i64,
    pub byte_end: i64,
}

/// Highlight color options.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HighlightColor {
    Yellow,
    Red,
    Blue,
    Brown,
    Green,
}

impl HighlightColor {
    pub fn as_str(&self) -> &'static str {
        match self {
            HighlightColor::Yellow => "yellow",
            HighlightColor::Red => "red",
            HighlightColor::Blue => "blue",
            HighlightColor::Brown => "brown",
            HighlightColor::Green => "green",
        }
    }

    pub fn from_str(s: &str) -> Option<Self> {
        match s {
            "yellow" => Some(HighlightColor::Yellow),
            "red" => Some(HighlightColor::Red),
            "blue" => Some(HighlightColor::Blue),
            "brown" => Some(HighlightColor::Brown),
            "green" => Some(HighlightColor::Green),
            _ => None,
        }
    }

    pub fn from_number(n: u8) -> Option<Self> {
        match n {
            1 => Some(HighlightColor::Yellow),
            2 => Some(HighlightColor::Red),
            3 => Some(HighlightColor::Blue),
            4 => Some(HighlightColor::Brown),
            5 => Some(HighlightColor::Green),
            _ => None,
        }
    }
}

/// Represents a highlight annotation on a filing.
#[derive(Debug, Clone)]
pub struct Highlight {
    pub id: i64,
    pub filing_id: i64,
    pub start_node_id: i64,
    pub start_offset: i32,
    pub end_node_id: i64,
    pub end_offset: i32,
    pub color: HighlightColor,
    pub created_at: String,
    pub text_preview: Option<String>,
}

/// Represents a note attached to a highlight.
#[derive(Debug, Clone)]
pub struct Note {
    pub id: i64,
    pub highlight_id: i64,
    pub content: String,
    pub created_at: String,
    pub updated_at: String,
}

impl Database {
    /// Create or open the database at the given path.
    pub fn new<P: AsRef<Path>>(path: P) -> Result<Self> {
        let conn = Connection::open(path)?;
        let db = Database { conn };
        db.init_schema()?;
        Ok(db)
    }

    /// Initialize database schema.
    fn init_schema(&self) -> Result<()> {
        self.conn.execute_batch(
            r#"
            -- Company ticker/CIK cache
            CREATE TABLE IF NOT EXISTS companies (
                cik TEXT PRIMARY KEY,
                ticker TEXT,
                name TEXT,
                exchange TEXT
            );
            CREATE INDEX IF NOT EXISTS idx_companies_ticker ON companies(ticker);
            CREATE INDEX IF NOT EXISTS idx_companies_name ON companies(name);

            -- Downloaded filings
            CREATE TABLE IF NOT EXISTS filings (
                id INTEGER PRIMARY KEY,
                cik TEXT,
                accession_number TEXT UNIQUE,
                form_type TEXT,
                filing_date TEXT,
                report_date TEXT,
                primary_doc_url TEXT,
                downloaded_at TEXT,
                raw_html TEXT
            );
            CREATE INDEX IF NOT EXISTS idx_filings_cik ON filings(cik);
            CREATE INDEX IF NOT EXISTS idx_filings_form_type ON filings(form_type);

            -- HTML nodes for offset-based navigation
            CREATE TABLE IF NOT EXISTS html_nodes (
                id INTEGER PRIMARY KEY,
                filing_id INTEGER,
                node_type TEXT,
                parent_id INTEGER,
                sibling_order INTEGER,
                tag_name TEXT,
                text_content TEXT,
                byte_start INTEGER,
                byte_end INTEGER,
                FOREIGN KEY (filing_id) REFERENCES filings(id) ON DELETE CASCADE
            );
            CREATE INDEX IF NOT EXISTS idx_html_nodes_filing ON html_nodes(filing_id);

            -- Highlights with 5 colors
            CREATE TABLE IF NOT EXISTS highlights (
                id INTEGER PRIMARY KEY,
                filing_id INTEGER,
                start_node_id INTEGER,
                start_offset INTEGER,
                end_node_id INTEGER,
                end_offset INTEGER,
                color TEXT CHECK(color IN ('yellow','red','blue','brown','green')),
                created_at TEXT,
                text_preview TEXT,
                FOREIGN KEY (filing_id) REFERENCES filings(id) ON DELETE CASCADE
            );
            CREATE INDEX IF NOT EXISTS idx_highlights_filing ON highlights(filing_id);

            -- Notes attached to highlights
            CREATE TABLE IF NOT EXISTS notes (
                id INTEGER PRIMARY KEY,
                highlight_id INTEGER,
                content TEXT,
                created_at TEXT,
                updated_at TEXT,
                FOREIGN KEY (highlight_id) REFERENCES highlights(id) ON DELETE CASCADE
            );
            CREATE INDEX IF NOT EXISTS idx_notes_highlight ON notes(highlight_id);
            "#,
        )?;
        Ok(())
    }

    // ==================== Company Operations ====================

    /// Insert or update a company.
    pub fn upsert_company(&self, company: &Company) -> Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO companies (cik, ticker, name, exchange) VALUES (?1, ?2, ?3, ?4)",
            params![company.cik, company.ticker, company.name, company.exchange],
        )?;
        Ok(())
    }

    /// Bulk insert companies (for initial load from SEC).
    pub fn bulk_insert_companies(&mut self, companies: &[Company]) -> Result<()> {
        let tx = self.conn.transaction()?;
        for company in companies {
            tx.execute(
                "INSERT OR REPLACE INTO companies (cik, ticker, name, exchange) VALUES (?1, ?2, ?3, ?4)",
                params![company.cik, company.ticker, company.name, company.exchange],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Search companies by name or ticker prefix.
    pub fn search_companies(&self, query: &str) -> Result<Vec<Company>> {
        let pattern = format!("%{}%", query);
        let mut stmt = self.conn.prepare(
            "SELECT cik, ticker, name, exchange FROM companies 
             WHERE ticker LIKE ?1 OR name LIKE ?1 
             ORDER BY ticker LIMIT 50",
        )?;
        let rows = stmt.query_map(params![pattern], |row| {
            Ok(Company {
                cik: row.get(0)?,
                ticker: row.get(1)?,
                name: row.get(2)?,
                exchange: row.get(3)?,
            })
        })?;
        let mut results = Vec::new();
        for row in rows {
            results.push(row?);
        }
        Ok(results)
    }

    /// Get the count of companies in the database.
    pub fn company_count(&self) -> Result<i64> {
        let count: i64 = self.conn.query_row("SELECT COUNT(*) FROM companies", [], |row| row.get(0))?;
        Ok(count)
    }

    // ==================== Filing Operations ====================

    /// Insert a new filing.
    pub fn insert_filing(&self, filing: &Filing) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO filings (cik, accession_number, form_type, filing_date, report_date, primary_doc_url, downloaded_at, raw_html)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                filing.cik,
                filing.accession_number,
                filing.form_type,
                filing.filing_date,
                filing.report_date,
                filing.primary_doc_url,
                filing.downloaded_at,
                filing.raw_html,
            ],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Update filing with downloaded HTML content.
    pub fn update_filing_html(&self, filing_id: i64, html: &str, downloaded_at: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE filings SET raw_html = ?1, downloaded_at = ?2 WHERE id = ?3",
            params![html, downloaded_at, filing_id],
        )?;
        Ok(())
    }

    /// Get filings for a company.
    pub fn get_filings_for_company(&self, cik: &str, include_8k: bool) -> Result<Vec<Filing>> {
        let query = if include_8k {
            "SELECT id, cik, accession_number, form_type, filing_date, report_date, primary_doc_url, downloaded_at, raw_html
             FROM filings WHERE cik = ?1 ORDER BY filing_date DESC"
        } else {
            "SELECT id, cik, accession_number, form_type, filing_date, report_date, primary_doc_url, downloaded_at, raw_html
             FROM filings WHERE cik = ?1 AND form_type IN ('10-K', '10-Q') ORDER BY filing_date DESC"
        };
        let mut stmt = self.conn.prepare(query)?;
        let rows = stmt.query_map(params![cik], Self::row_to_filing)?;
        let mut results = Vec::new();
        for row in rows {
            results.push(row?);
        }
        Ok(results)
    }

    /// Get downloaded filings (with HTML content).
    pub fn get_downloaded_filings(&self) -> Result<Vec<Filing>> {
        let mut stmt = self.conn.prepare(
            "SELECT f.id, f.cik, f.accession_number, f.form_type, f.filing_date, f.report_date, 
                    f.primary_doc_url, f.downloaded_at, NULL as raw_html
             FROM filings f
             WHERE f.downloaded_at IS NOT NULL
             ORDER BY f.downloaded_at DESC",
        )?;
        let rows = stmt.query_map([], Self::row_to_filing)?;
        let mut results = Vec::new();
        for row in rows {
            results.push(row?);
        }
        Ok(results)
    }

    /// Search downloaded filings by company name or form type.
    pub fn search_downloaded_filings(&self, query: &str) -> Result<Vec<(Filing, Company)>> {
        let pattern = format!("%{}%", query);
        let mut stmt = self.conn.prepare(
            "SELECT f.id, f.cik, f.accession_number, f.form_type, f.filing_date, f.report_date, 
                    f.primary_doc_url, f.downloaded_at, NULL as raw_html,
                    c.cik as c_cik, c.ticker, c.name, c.exchange
             FROM filings f
             JOIN companies c ON f.cik = c.cik
             WHERE f.downloaded_at IS NOT NULL 
               AND (c.ticker LIKE ?1 OR c.name LIKE ?1 OR f.form_type LIKE ?1)
             ORDER BY f.downloaded_at DESC
             LIMIT 50",
        )?;
        let rows = stmt.query_map(params![pattern], |row| {
            let filing = Filing {
                id: row.get(0)?,
                cik: row.get(1)?,
                accession_number: row.get(2)?,
                form_type: row.get(3)?,
                filing_date: row.get(4)?,
                report_date: row.get(5)?,
                primary_doc_url: row.get(6)?,
                downloaded_at: row.get(7)?,
                raw_html: row.get(8)?,
            };
            let company = Company {
                cik: row.get(9)?,
                ticker: row.get(10)?,
                name: row.get(11)?,
                exchange: row.get(12)?,
            };
            Ok((filing, company))
        })?;
        let mut results = Vec::new();
        for row in rows {
            results.push(row?);
        }
        Ok(results)
    }

    /// Get a filing by ID with full HTML content.
    pub fn get_filing_with_html(&self, id: i64) -> Result<Option<Filing>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, cik, accession_number, form_type, filing_date, report_date, primary_doc_url, downloaded_at, raw_html
             FROM filings WHERE id = ?1",
        )?;
        let mut rows = stmt.query_map(params![id], Self::row_to_filing)?;
        match rows.next() {
            Some(row) => Ok(Some(row?)),
            None => Ok(None),
        }
    }

    /// Get filing by accession number.
    pub fn get_filing_by_accession(&self, accession: &str) -> Result<Option<Filing>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, cik, accession_number, form_type, filing_date, report_date, primary_doc_url, downloaded_at, raw_html
             FROM filings WHERE accession_number = ?1",
        )?;
        let mut rows = stmt.query_map(params![accession], Self::row_to_filing)?;
        match rows.next() {
            Some(row) => Ok(Some(row?)),
            None => Ok(None),
        }
    }

    /// Delete a filing and all associated data.
    pub fn delete_filing(&self, id: i64) -> Result<()> {
        self.conn.execute("DELETE FROM filings WHERE id = ?1", params![id])?;
        Ok(())
    }

    fn row_to_filing(row: &rusqlite::Row) -> rusqlite::Result<Filing> {
        Ok(Filing {
            id: row.get(0)?,
            cik: row.get(1)?,
            accession_number: row.get(2)?,
            form_type: row.get(3)?,
            filing_date: row.get(4)?,
            report_date: row.get(5)?,
            primary_doc_url: row.get(6)?,
            downloaded_at: row.get(7)?,
            raw_html: row.get(8)?,
        })
    }

    // ==================== HTML Nodes Operations ====================

    /// Insert HTML nodes for a filing.
    pub fn insert_html_nodes(&mut self, filing_id: i64, nodes: &[HtmlNode]) -> Result<()> {
        let tx = self.conn.transaction()?;
        for node in nodes {
            tx.execute(
                "INSERT INTO html_nodes (filing_id, node_type, parent_id, sibling_order, tag_name, text_content, byte_start, byte_end)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    filing_id,
                    node.node_type,
                    node.parent_id,
                    node.sibling_order,
                    node.tag_name,
                    node.text_content,
                    node.byte_start,
                    node.byte_end,
                ],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Get HTML nodes for a filing.
    pub fn get_html_nodes(&self, filing_id: i64) -> Result<Vec<HtmlNode>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, filing_id, node_type, parent_id, sibling_order, tag_name, text_content, byte_start, byte_end
             FROM html_nodes WHERE filing_id = ?1 ORDER BY id",
        )?;
        let rows = stmt.query_map(params![filing_id], |row| {
            Ok(HtmlNode {
                id: row.get(0)?,
                filing_id: row.get(1)?,
                node_type: row.get(2)?,
                parent_id: row.get(3)?,
                sibling_order: row.get(4)?,
                tag_name: row.get(5)?,
                text_content: row.get(6)?,
                byte_start: row.get(7)?,
                byte_end: row.get(8)?,
            })
        })?;
        let mut results = Vec::new();
        for row in rows {
            results.push(row?);
        }
        Ok(results)
    }

    // ==================== Highlight Operations ====================

    /// Create a new highlight.
    pub fn create_highlight(&self, highlight: &Highlight) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO highlights (filing_id, start_node_id, start_offset, end_node_id, end_offset, color, created_at, text_preview)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                highlight.filing_id,
                highlight.start_node_id,
                highlight.start_offset,
                highlight.end_node_id,
                highlight.end_offset,
                highlight.color.as_str(),
                highlight.created_at,
                highlight.text_preview,
            ],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Get all highlights for a filing.
    pub fn get_highlights(&self, filing_id: i64) -> Result<Vec<Highlight>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, filing_id, start_node_id, start_offset, end_node_id, end_offset, color, created_at, text_preview
             FROM highlights WHERE filing_id = ?1 ORDER BY start_node_id, start_offset",
        )?;
        let rows = stmt.query_map(params![filing_id], |row| {
            let color_str: String = row.get(6)?;
            Ok(Highlight {
                id: row.get(0)?,
                filing_id: row.get(1)?,
                start_node_id: row.get(2)?,
                start_offset: row.get(3)?,
                end_node_id: row.get(4)?,
                end_offset: row.get(5)?,
                color: HighlightColor::from_str(&color_str).unwrap_or(HighlightColor::Yellow),
                created_at: row.get(7)?,
                text_preview: row.get(8)?,
            })
        })?;
        let mut results = Vec::new();
        for row in rows {
            results.push(row?);
        }
        Ok(results)
    }

    /// Delete a highlight.
    pub fn delete_highlight(&self, id: i64) -> Result<()> {
        self.conn.execute("DELETE FROM highlights WHERE id = ?1", params![id])?;
        Ok(())
    }

    // ==================== Notes Operations ====================

    /// Create a new note.
    pub fn create_note(&self, note: &Note) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO notes (highlight_id, content, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4)",
            params![note.highlight_id, note.content, note.created_at, note.updated_at],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Get notes for a highlight.
    pub fn get_notes_for_highlight(&self, highlight_id: i64) -> Result<Vec<Note>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, highlight_id, content, created_at, updated_at
             FROM notes WHERE highlight_id = ?1 ORDER BY created_at",
        )?;
        let rows = stmt.query_map(params![highlight_id], |row| {
            Ok(Note {
                id: row.get(0)?,
                highlight_id: row.get(1)?,
                content: row.get(2)?,
                created_at: row.get(3)?,
                updated_at: row.get(4)?,
            })
        })?;
        let mut results = Vec::new();
        for row in rows {
            results.push(row?);
        }
        Ok(results)
    }

    /// Get all notes for a filing.
    pub fn get_notes_for_filing(&self, filing_id: i64) -> Result<Vec<(Note, Highlight)>> {
        let mut stmt = self.conn.prepare(
            "SELECT n.id, n.highlight_id, n.content, n.created_at, n.updated_at,
                    h.id, h.filing_id, h.start_node_id, h.start_offset, h.end_node_id, h.end_offset, h.color, h.created_at, h.text_preview
             FROM notes n
             JOIN highlights h ON n.highlight_id = h.id
             WHERE h.filing_id = ?1
             ORDER BY h.start_node_id, h.start_offset",
        )?;
        let rows = stmt.query_map(params![filing_id], |row| {
            let color_str: String = row.get(11)?;
            let note = Note {
                id: row.get(0)?,
                highlight_id: row.get(1)?,
                content: row.get(2)?,
                created_at: row.get(3)?,
                updated_at: row.get(4)?,
            };
            let highlight = Highlight {
                id: row.get(5)?,
                filing_id: row.get(6)?,
                start_node_id: row.get(7)?,
                start_offset: row.get(8)?,
                end_node_id: row.get(9)?,
                end_offset: row.get(10)?,
                color: HighlightColor::from_str(&color_str).unwrap_or(HighlightColor::Yellow),
                created_at: row.get(12)?,
                text_preview: row.get(13)?,
            };
            Ok((note, highlight))
        })?;
        let mut results = Vec::new();
        for row in rows {
            results.push(row?);
        }
        Ok(results)
    }

    /// Update a note's content.
    pub fn update_note(&self, id: i64, content: &str, updated_at: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE notes SET content = ?1, updated_at = ?2 WHERE id = ?3",
            params![content, updated_at, id],
        )?;
        Ok(())
    }

    /// Delete a note.
    pub fn delete_note(&self, id: i64) -> Result<()> {
        self.conn.execute("DELETE FROM notes WHERE id = ?1", params![id])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_database_creation() {
        let db = Database::new(":memory:").unwrap();
        assert_eq!(db.company_count().unwrap(), 0);
    }

    #[test]
    fn test_company_operations() {
        let db = Database::new(":memory:").unwrap();
        let company = Company {
            cik: "0000320193".to_string(),
            ticker: "AAPL".to_string(),
            name: "Apple Inc.".to_string(),
            exchange: Some("NASDAQ".to_string()),
        };
        db.upsert_company(&company).unwrap();
        
        let results = db.search_companies("AAPL").unwrap();
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].ticker, "AAPL");
    }
}
