//! SEC EDGAR API client for fetching company information and filings.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// SEC API client for accessing EDGAR data.
pub struct SecClient {
    client: reqwest::Client,
}

/// Company ticker entry from SEC's company_tickers.json.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TickerEntry {
    #[serde(deserialize_with = "deserialize_cik")]
    pub cik_str: String,
    pub ticker: String,
    pub title: String,
}

/// Deserialize CIK which can be either a string or integer in SEC JSON.
fn deserialize_cik<'de, D>(deserializer: D) -> std::result::Result<String, D::Error>
where
    D: serde::Deserializer<'de>,
{
    use serde::de::{self, Visitor};
    
    struct CikVisitor;
    
    impl<'de> Visitor<'de> for CikVisitor {
        type Value = String;
        
        fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
            formatter.write_str("a string or integer CIK")
        }
        
        fn visit_str<E: de::Error>(self, v: &str) -> std::result::Result<String, E> {
            Ok(v.to_string())
        }
        
        fn visit_string<E: de::Error>(self, v: String) -> std::result::Result<String, E> {
            Ok(v)
        }
        
        fn visit_u64<E: de::Error>(self, v: u64) -> std::result::Result<String, E> {
            Ok(v.to_string())
        }
        
        fn visit_i64<E: de::Error>(self, v: i64) -> std::result::Result<String, E> {
            Ok(v.to_string())
        }
    }
    
    deserializer.deserialize_any(CikVisitor)
}

/// Filing entry from SEC submissions API.
#[derive(Debug, Clone)]
pub struct FilingEntry {
    pub accession_number: String,
    pub form_type: String,
    pub filing_date: String,
    pub report_date: Option<String>,
    pub primary_document: String,
    pub primary_doc_description: Option<String>,
}

/// SEC submissions response structure.
#[derive(Debug, Deserialize)]
struct SubmissionsResponse {
    cik: String,
    name: String,
    tickers: Vec<String>,
    exchanges: Vec<String>,
    filings: FilingsData,
}

#[derive(Debug, Deserialize)]
struct FilingsData {
    recent: RecentFilings,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RecentFilings {
    accession_number: Vec<String>,
    form: Vec<String>,
    filing_date: Vec<String>,
    report_date: Vec<String>,
    primary_document: Vec<String>,
    primary_doc_description: Vec<String>,
}

impl SecClient {
    /// Create a new SEC API client.
    pub fn new() -> Result<Self> {
        let client = reqwest::Client::builder()
            .user_agent("TUI SEC Reader dev@example.com")
            .build()
            .context("Failed to create HTTP client")?;
        Ok(SecClient { client })
    }

    /// Fetch all company tickers from SEC.
    /// Returns a map of entries indexed by CIK.
    pub async fn fetch_company_tickers(&self) -> Result<Vec<TickerEntry>> {
        let url = "https://www.sec.gov/files/company_tickers.json";
        let response_text = self
            .client
            .get(url)
            .send()
            .await
            .context("Failed to fetch company tickers")?
            .text()
            .await
            .context("Failed to read company tickers response")?;

        let response: HashMap<String, TickerEntry> = serde_json::from_str(&response_text)
            .context("Failed to parse company tickers JSON")?;

        let entries: Vec<TickerEntry> = response
            .into_values()
            .map(|mut e| {
                // Pad CIK to 10 digits
                e.cik_str = format!("{:0>10}", e.cik_str);
                e
            })
            .collect();

        Ok(entries)
    }

    /// Fetch filing submissions for a company by CIK.
    pub async fn fetch_submissions(&self, cik: &str) -> Result<(String, Vec<FilingEntry>)> {
        // Ensure CIK is 10 digits with leading zeros
        let padded_cik = format!("{:0>10}", cik.trim_start_matches('0'));
        let url = format!("https://data.sec.gov/submissions/CIK{}.json", padded_cik);

        let response: SubmissionsResponse = self
            .client
            .get(&url)
            .send()
            .await
            .context("Failed to fetch submissions")?
            .json()
            .await
            .context("Failed to parse submissions JSON")?;

        let filings = Self::parse_filings(&response.filings.recent);
        Ok((response.name, filings))
    }

    fn parse_filings(recent: &RecentFilings) -> Vec<FilingEntry> {
        let mut entries = Vec::new();
        let count = recent.accession_number.len();

        for i in 0..count {
            entries.push(FilingEntry {
                accession_number: recent.accession_number[i].clone(),
                form_type: recent.form[i].clone(),
                filing_date: recent.filing_date[i].clone(),
                report_date: if recent.report_date[i].is_empty() {
                    None
                } else {
                    Some(recent.report_date[i].clone())
                },
                primary_document: recent.primary_document[i].clone(),
                primary_doc_description: if recent.primary_doc_description[i].is_empty() {
                    None
                } else {
                    Some(recent.primary_doc_description[i].clone())
                },
            });
        }

        entries
    }

    /// Filter filings to only include 10-K, 10-Q, and optionally 8-K.
    pub fn filter_filings(filings: &[FilingEntry], show_all: bool) -> Vec<FilingEntry> {
        filings
            .iter()
            .filter(|f| {
                if show_all {
                    return true;
                }
                let form = f.form_type.to_uppercase();
                form == "10-K" || form == "10-Q" || form.starts_with("10-K/") || form.starts_with("10-Q/")
            })
            .cloned()
            .collect()
    }

    /// Build the filing directory URL.
    pub fn build_filing_dir_url(cik: &str, accession_number: &str) -> String {
        let cik_clean = cik.trim_start_matches('0');
        let accession_clean = accession_number.replace('-', "");
        format!(
            "https://www.sec.gov/Archives/edgar/data/{}/{}",
            cik_clean, accession_clean
        )
    }

    /// Build the URL for downloading a filing document.
    pub fn build_document_url(cik: &str, accession_number: &str, document: &str) -> String {
        let dir_url = Self::build_filing_dir_url(cik, accession_number);
        format!("{}/{}", dir_url, document)
    }

    /// Fetch the filing index to find all documents in a filing.
    pub async fn fetch_filing_index(&self, cik: &str, accession_number: &str) -> Result<Vec<FilingDocument>> {
        let dir_url = Self::build_filing_dir_url(cik, accession_number);
        let index_url = format!("{}/index.json", dir_url);

        let response_text = self
            .client
            .get(&index_url)
            .send()
            .await
            .context("Failed to fetch filing index")?
            .text()
            .await
            .context("Failed to read filing index")?;

        let index: FilingIndex = serde_json::from_str(&response_text)
            .context("Failed to parse filing index JSON")?;

        Ok(index.directory.item)
    }

    /// Find the complete 10-K/10-Q document from the filing index.
    /// This looks for the largest .htm file that isn't an exhibit or graphic.
    pub fn find_complete_document(documents: &[FilingDocument], form_type: &str) -> Option<String> {
        // Filter to HTML files, excluding exhibits and graphics
        let htm_files: Vec<_> = documents
            .iter()
            .filter(|d| {
                let name = d.name.to_lowercase();
                let is_htm = name.ends_with(".htm") || name.ends_with(".html");
                let is_exhibit = name.contains("ex-") || name.contains("ex_") || name.starts_with("ex");
                let is_graphic = name.contains("graphic") || name.contains("image");
                let is_report = name.contains("10k") || name.contains("10q") || name.contains("10-k") || name.contains("10-q")
                    || form_type.to_lowercase().contains(&name.trim_end_matches(".htm").trim_end_matches(".html").to_lowercase());
                
                is_htm && !is_exhibit && !is_graphic && (is_report || d.size.parse::<u64>().unwrap_or(0) > 500_000)
            })
            .collect();

        // If we found report files, return the largest one
        if !htm_files.is_empty() {
            htm_files
                .into_iter()
                .max_by_key(|d| d.size.parse::<u64>().unwrap_or(0))
                .map(|d| d.name.clone())
        } else {
            // Fallback: just get the largest HTM file
            documents
                .iter()
                .filter(|d| {
                    let name = d.name.to_lowercase();
                    (name.ends_with(".htm") || name.ends_with(".html"))
                        && !name.contains("ex-") && !name.contains("ex_")
                })
                .max_by_key(|d| d.size.parse::<u64>().unwrap_or(0))
                .map(|d| d.name.clone())
        }
    }

    /// Download a filing document.
    pub async fn download_document(&self, url: &str) -> Result<String> {
        let response = self
            .client
            .get(url)
            .send()
            .await
            .context("Failed to download document")?;

        let content = response
            .text()
            .await
            .context("Failed to read document content")?;

        Ok(content)
    }

    /// Download the complete 10-K/10-Q document for a filing.
    pub async fn download_complete_filing(&self, cik: &str, filing: &FilingEntry) -> Result<String> {
        // First, try to get the filing index to find the complete document
        match self.fetch_filing_index(cik, &filing.accession_number).await {
            Ok(documents) => {
                if let Some(doc_name) = Self::find_complete_document(&documents, &filing.form_type) {
                    let url = Self::build_document_url(cik, &filing.accession_number, &doc_name);
                    return self.download_document(&url).await;
                }
            }
            Err(_) => {
                // Fall through to use primary document
            }
        }

        // Fallback to primary document
        let url = Self::build_document_url(cik, &filing.accession_number, &filing.primary_document);
        self.download_document(&url).await
    }
}

/// Filing index structure.
#[derive(Debug, Deserialize)]
struct FilingIndex {
    directory: FilingDirectory,
}

#[derive(Debug, Deserialize)]
struct FilingDirectory {
    item: Vec<FilingDocument>,
}

/// Document entry in the filing index.
#[derive(Debug, Clone, Deserialize)]
pub struct FilingDocument {
    pub name: String,
    #[serde(rename = "type")]
    pub doc_type: Option<String>,
    pub size: String,
}

impl Default for SecClient {
    fn default() -> Self {
        Self::new().expect("Failed to create SEC client")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_build_document_url() {
        let url = SecClient::build_document_url(
            "0000320193",
            "0000320193-24-000123",
            "aapl-20240930.htm",
        );
        assert_eq!(
            url,
            "https://www.sec.gov/Archives/edgar/data/320193/000032019324000123/aapl-20240930.htm"
        );
    }

    #[test]
    fn test_filter_filings() {
        let filings = vec![
            FilingEntry {
                accession_number: "1".into(),
                form_type: "10-K".into(),
                filing_date: "2024-01-01".into(),
                report_date: None,
                primary_document: "doc.htm".into(),
                primary_doc_description: None,
            },
            FilingEntry {
                accession_number: "2".into(),
                form_type: "8-K".into(),
                filing_date: "2024-01-02".into(),
                report_date: None,
                primary_document: "doc.htm".into(),
                primary_doc_description: None,
            },
            FilingEntry {
                accession_number: "3".into(),
                form_type: "4".into(),
                filing_date: "2024-01-03".into(),
                report_date: None,
                primary_document: "doc.htm".into(),
                primary_doc_description: None,
            },
        ];

        let filtered = SecClient::filter_filings(&filings, false);
        assert_eq!(filtered.len(), 1);

        let filtered_with_8k = SecClient::filter_filings(&filings, true);
        assert_eq!(filtered_with_8k.len(), 2);
    }
}
