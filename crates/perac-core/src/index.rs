use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::{PeracError, Workspace};

const COLUMNS: [&str; 6] = ["type", "name", "path", "description", "harnesses", "status"];
const LABELS: [&str; 6] = [
    "Type",
    "Name",
    "Path",
    "What it's for",
    "Harnesses",
    "Status",
];

/// Lifecycle status of an asset in `INDEX.md`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Active,
    Trial,
    Deprecated,
}

impl Status {
    /// Returns the canonical lowercase string for this status.
    pub fn as_str(self) -> &'static str {
        match self {
            Status::Active => "active",
            Status::Trial => "trial",
            Status::Deprecated => "deprecated",
        }
    }
}

impl fmt::Display for Status {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Status {
    type Err = PeracError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "active" => Ok(Status::Active),
            "trial" => Ok(Status::Trial),
            "deprecated" => Ok(Status::Deprecated),
            other => Err(PeracError::InvalidStatus(other.to_string())),
        }
    }
}

/// One row in `INDEX.md`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexRow {
    #[serde(rename = "type")]
    pub asset_type: String,
    pub name: String,
    pub path: String,
    pub description: String,
    pub harnesses: String,
    pub status: Status,
}

/// Parsed representation of `INDEX.md`, preserving surrounding Markdown prose.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexTable {
    pub rows: Vec<IndexRow>,
    preamble: Vec<String>,
    postamble: Vec<String>,
    header_labels: Vec<String>,
    min_widths: [usize; 6],
    has_trailing_newline: bool,
    had_table: bool,
    invalid_statuses: Vec<(String, String)>,
    raw_invalid_statuses: BTreeMap<usize, String>,
}

impl IndexTable {
    /// Parses `INDEX.md` Markdown content into structured rows and preserved prose.
    pub fn parse(text: &str) -> IndexTable {
        let normalized = text.replace("\r\n", "\n");
        let has_trailing_newline = normalized.ends_with('\n');
        let trimmed_body = normalized.strip_suffix('\n').unwrap_or(&normalized);

        let lines: Vec<String> = if normalized.is_empty() {
            Vec::new()
        } else {
            trimmed_body.split('\n').map(str::to_string).collect()
        };

        let start = lines.iter().position(|line| line.trim().starts_with('|'));
        let Some(start) = start else {
            return IndexTable {
                rows: Vec::new(),
                preamble: lines,
                postamble: Vec::new(),
                header_labels: LABELS.iter().map(|s| (*s).to_string()).collect(),
                min_widths: default_min_widths(),
                has_trailing_newline,
                had_table: false,
                invalid_statuses: Vec::new(),
                raw_invalid_statuses: BTreeMap::new(),
            };
        };

        let mut end = start;
        while end + 1 < lines.len() && lines[end + 1].trim().starts_with('|') {
            end += 1;
        }

        let preamble = lines[..start].to_vec();
        let postamble = lines[end + 1..].to_vec();

        let header_cells = cells_of(&lines[start]);
        let header_labels = (0..6)
            .map(|i| {
                header_cells
                    .get(i)
                    .map(|s| s.trim())
                    .filter(|s| !s.is_empty())
                    .unwrap_or(LABELS[i])
                    .to_string()
            })
            .collect();

        let mut min_widths = default_min_widths();
        if start < end {
            let sep_cells = cells_of(&lines[start + 1]);
            for (i, cell) in sep_cells.iter().take(6).enumerate() {
                if is_separator_cell(cell) {
                    let count = cell.replace(':', "").trim().chars().count();
                    min_widths[i] = min_widths[i].max(count);
                }
            }
        }

        let mut rows = Vec::new();
        let mut invalid_statuses = Vec::new();
        let mut raw_invalid_statuses = BTreeMap::new();
        for line in &lines[start..=end] {
            let cells = cells_of(line);
            if cells.len() < 3 {
                continue;
            }
            if is_separator_cell(&cells[0]) || cells[0] == "Type" {
                continue;
            }

            let path = cells[2].clone();
            let raw_status = cells.get(5).map(|s| s.trim()).unwrap_or("");
            let status = if raw_status.is_empty() {
                Status::Active
            } else if let Ok(parsed) = raw_status.parse::<Status>() {
                parsed
            } else {
                invalid_statuses.push((path.clone(), raw_status.to_string()));
                raw_invalid_statuses.insert(rows.len(), raw_status.to_string());
                Status::Active
            };

            rows.push(IndexRow {
                asset_type: cells[0].clone(),
                name: cells[1].clone(),
                path,
                description: cells.get(3).cloned().unwrap_or_default(),
                harnesses: cells.get(4).cloned().unwrap_or_default(),
                status,
            });
        }

        IndexTable {
            rows,
            preamble,
            postamble,
            header_labels,
            min_widths,
            has_trailing_newline,
            had_table: true,
            invalid_statuses,
            raw_invalid_statuses,
        }
    }

    /// Loads `INDEX.md` from a workspace.
    pub fn load(ws: &Workspace) -> Result<IndexTable, PeracError> {
        let path = ws.confine("INDEX.md")?;
        let content = fs::read_to_string(path)?;
        Ok(Self::parse(&content))
    }

    /// Renders the table back to Markdown, preserving surrounding prose and escaping pipes.
    pub fn render(&self) -> String {
        let labels: Vec<&str> = (0..6)
            .map(|i| {
                self.header_labels
                    .get(i)
                    .map(String::as_str)
                    .filter(|s| !s.is_empty())
                    .unwrap_or(LABELS[i])
            })
            .collect();

        let row_cells: Vec<[String; 6]> = self
            .rows
            .iter()
            .enumerate()
            .map(|(idx, row)| {
                row_to_cells(row, self.raw_invalid_statuses.get(&idx).map(String::as_str))
            })
            .collect();

        let mut widths = [0usize; 6];
        for i in 0..6 {
            let max_row_w = row_cells
                .iter()
                .map(|cells| cells[i].chars().count())
                .max()
                .unwrap_or(0);
            widths[i] = self.min_widths[i]
                .max(COLUMNS[i].len())
                .max(labels[i].chars().count())
                .max(max_row_w);
        }

        let header_line = format_cells(
            &[
                labels[0].to_string(),
                labels[1].to_string(),
                labels[2].to_string(),
                labels[3].to_string(),
                labels[4].to_string(),
                labels[5].to_string(),
            ],
            &widths,
        );
        let sep_line = format!(
            "| {} |",
            widths
                .iter()
                .map(|w| "-".repeat(*w))
                .collect::<Vec<_>>()
                .join(" | ")
        );

        let mut table_lines = Vec::with_capacity(2 + row_cells.len());
        table_lines.push(header_line);
        table_lines.push(sep_line);
        for cells in &row_cells {
            table_lines.push(format_cells(cells, &widths));
        }

        let mut out_lines = Vec::new();
        if self.had_table {
            out_lines.extend(self.preamble.iter().cloned());
            out_lines.extend(table_lines);
            out_lines.extend(self.postamble.iter().cloned());
        } else {
            let has_prose = self.preamble.iter().any(|line| !line.trim().is_empty());
            if has_prose {
                out_lines.extend(self.preamble.iter().cloned());
            }
            out_lines.extend(table_lines);
        }

        let mut out = out_lines.join("\n");
        if self.has_trailing_newline || !self.had_table {
            out.push('\n');
        }
        out
    }

    /// Writes the rendered table to `INDEX.md` inside the workspace.
    pub fn save(&self, ws: &Workspace) -> Result<(), PeracError> {
        let path = ws.confine("INDEX.md")?;
        fs::write(path, self.render())?;
        Ok(())
    }

    /// Checks whether an exact asset path is catalogued in the table.
    pub fn has_path(&self, asset_path: &str) -> bool {
        self.rows.iter().any(|row| row.path == asset_path)
    }

    /// Returns the status for an asset path, or `None` if uncatalogued.
    pub fn status_for(&self, asset_path: &str) -> Option<Status> {
        self.rows
            .iter()
            .find(|row| row.path == asset_path)
            .map(|row| row.status)
    }

    /// Returns the lowercased harness list claimed by a row, or `None` for any harness / uncatalogued.
    pub fn harnesses_for(&self, asset_path: &str) -> Option<Vec<String>> {
        let row = self.rows.iter().find(|row| row.path == asset_path)?;
        let cell = row.harnesses.trim();
        if cell.is_empty() || cell == "—" || cell == "-" {
            return None;
        }
        let parsed: Vec<String> = cell
            .split(',')
            .map(|part| part.trim().to_ascii_lowercase())
            .filter(|part| !part.is_empty() && part != "—" && part != "-")
            .collect();
        if parsed.is_empty() {
            None
        } else {
            Some(parsed)
        }
    }

    /// Returns whether `target` harness should include the asset at `asset_path`.
    pub fn supports(&self, target: &str, asset_path: &str) -> bool {
        let target_lower = target.trim().to_ascii_lowercase();
        match self.harnesses_for(asset_path) {
            None => true,
            Some(claimed) => claimed.iter().any(|h| h == &target_lower),
        }
    }

    /// Updates a row's status in memory; returns `true` if modified, `false` if missing or unchanged.
    pub fn set_status(&mut self, asset_path: &str, status: Status) -> Result<bool, PeracError> {
        let Some(idx) = self.rows.iter().position(|row| row.path == asset_path) else {
            return Ok(false);
        };
        let was_invalid = self.raw_invalid_statuses.contains_key(&idx)
            || self.invalid_statuses.iter().any(|(p, _)| p == asset_path);
        if self.rows[idx].status == status && !was_invalid {
            return Ok(false);
        }
        self.rows[idx].status = status;
        self.raw_invalid_statuses.remove(&idx);
        self.invalid_statuses.retain(|(p, _)| p != asset_path);
        Ok(true)
    }

    /// Updates a row's description in memory; returns `true` if modified, `false` if missing or unchanged.
    pub fn set_description(&mut self, asset_path: &str, description: &str) -> bool {
        let Some(row) = self.rows.iter_mut().find(|row| row.path == asset_path) else {
            return false;
        };
        let clean: String = description.split_whitespace().collect::<Vec<_>>().join(" ");
        if row.description == clean {
            return false;
        }
        row.description = clean;
        true
    }

    /// Appends a row if its path is not already catalogued. Returns `true` if appended.
    pub fn append_row(&mut self, row: IndexRow) -> bool {
        if self.has_path(&row.path) {
            return false;
        }
        self.rows.push(row);
        true
    }

    /// Returns `(path, raw_status)` pairs for rows that had an unrecognized status string during parse.
    pub fn invalid_statuses(&self) -> &[(String, String)] {
        &self.invalid_statuses
    }
}

fn default_min_widths() -> [usize; 6] {
    [
        COLUMNS[0].len(),
        COLUMNS[1].len(),
        COLUMNS[2].len(),
        COLUMNS[3].len(),
        COLUMNS[4].len(),
        COLUMNS[5].len(),
    ]
}

fn is_separator_cell(cell: &str) -> bool {
    let trimmed = cell.trim();
    let stripped = trimmed.trim_start_matches(':').trim_end_matches(':');
    stripped.len() >= 3 && stripped.bytes().all(|b| b == b'-')
}

fn cells_of(line: &str) -> Vec<String> {
    let trimmed = line.trim();
    let rest = trimmed.strip_prefix('|').unwrap_or(trimmed);
    let mut cells = Vec::new();
    let mut current = String::new();
    let mut chars = rest.chars().peekable();
    let mut ended_with_unescaped_pipe = false;

    while let Some(ch) = chars.next() {
        if ch == '\\' && chars.peek() == Some(&'|') {
            chars.next();
            current.push('|');
            ended_with_unescaped_pipe = false;
        } else if ch == '|' {
            cells.push(current.trim().to_string());
            current.clear();
            ended_with_unescaped_pipe = chars.peek().is_none();
        } else {
            current.push(ch);
            ended_with_unescaped_pipe = false;
        }
    }

    if !ended_with_unescaped_pipe {
        cells.push(current.trim().to_string());
    }
    cells
}

fn escape_cell(value: &str) -> String {
    value
        .replace("\r\n", " ")
        .replace('\n', " ")
        .replace('|', "\\|")
}

fn row_to_cells(row: &IndexRow, raw_status_override: Option<&str>) -> [String; 6] {
    [
        escape_cell(&row.asset_type),
        escape_cell(&row.name),
        escape_cell(&row.path),
        escape_cell(&row.description),
        escape_cell(&row.harnesses),
        raw_status_override
            .map(escape_cell)
            .unwrap_or_else(|| row.status.as_str().to_string()),
    ]
}

fn format_cells(cells: &[String; 6], widths: &[usize; 6]) -> String {
    let padded: Vec<String> = (0..6)
        .map(|i| {
            let char_len = cells[i].chars().count();
            let pad = widths[i].saturating_sub(char_len);
            if pad == 0 {
                cells[i].clone()
            } else {
                format!("{}{}", cells[i], " ".repeat(pad))
            }
        })
        .collect();
    format!("| {} |", padded.join(" | "))
}
