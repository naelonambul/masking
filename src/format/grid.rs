use super::{
    FormatError::{self, ArchiveLimitExceeded, IncompleteExtraction},
    limits::ExtractBudget,
    package::Markdown,
};

pub(super) fn positive(value: &str) -> Result<usize, FormatError> {
    value
        .parse()
        .map_err(|_| ArchiveLimitExceeded)
        .and_then(|n| {
            if n == 0 {
                Err(IncompleteExtraction)
            } else {
                Ok(n)
            }
        })
}

// Keep repetitions compact until the full table width and output cost are known.
#[derive(Default)]
pub(super) struct Grid {
    hidden: Vec<bool>,
    pub column: usize,
    row: Vec<String>,
    rows: Vec<(Vec<String>, usize)>,
    width: usize,
    bytes: usize,
}

impl Grid {
    pub fn hide(
        &mut self,
        start: usize,
        end: usize,
        budget: &ExtractBudget,
    ) -> Result<(), FormatError> {
        if end < start || !self.rows.is_empty() || !self.row.is_empty() {
            return Err(IncompleteExtraction);
        }
        let end = end.min(budget.max_columns);
        if start < end {
            self.hidden.resize(self.hidden.len().max(end), false);
            self.hidden[start..end].fill(true);
        }
        Ok(())
    }

    pub fn hidden(&self, col: usize) -> bool {
        self.hidden.get(col).copied().unwrap_or(false)
    }

    pub fn cell(
        &mut self,
        value: &str,
        repeat: usize,
        budget: &ExtractBudget,
    ) -> Result<(), FormatError> {
        let start = self.column;
        self.column = start.checked_add(repeat).ok_or(ArchiveLimitExceeded)?;
        if value.trim().is_empty() {
            return Ok(());
        }
        if self.column > budget.max_columns {
            return Err(ArchiveLimitExceeded);
        }
        let value = value.trim().replace(['\r', '\n'], " ").replace('|', "\\|");
        for col in start..self.column {
            if self.hidden(col) {
                continue;
            }
            self.bytes = self
                .bytes
                .checked_add(value.len())
                .ok_or(ArchiveLimitExceeded)?;
            if self.bytes > budget.max_extracted_utf8_bytes {
                return Err(ArchiveLimitExceeded);
            }
            self.row.resize_with(col, String::new);
            self.row.push(value.clone());
        }
        Ok(())
    }

    // XLSX explicitly lists each cell. Count even empty trailing cells, while
    // ODF's repeated empty ranges remain implicit and cost no expansion.
    pub fn end_xlsx_row(&mut self, budget: &mut ExtractBudget) -> Result<(), FormatError> {
        budget.charge_cells(self.column - self.row.len(), 1)?;
        self.end_row(1, budget)
    }

    pub fn end_row(
        &mut self,
        repeat: usize,
        budget: &mut ExtractBudget,
    ) -> Result<(), FormatError> {
        self.column = 0;
        if self.row.is_empty() {
            return Ok(());
        }
        budget.charge_cells(self.row.len(), repeat)?;
        self.width = self.width.max(self.row.len());
        self.rows.push((std::mem::take(&mut self.row), repeat));
        Ok(())
    }

    pub fn finish(
        &mut self,
        out: &mut Markdown,
        budget: &mut ExtractBudget,
    ) -> Result<(), FormatError> {
        let grid = std::mem::take(self);
        let mut first = true;
        for (row, repeat) in grid.rows {
            budget.charge_cells(grid.width - row.len(), repeat)?;
            for _ in 0..repeat {
                out.visible = true;
                out.push("|")?;
                for col in 0..grid.width {
                    if !grid.hidden.get(col).copied().unwrap_or(false) {
                        out.push(" ")?;
                        if let Some(value) = row.get(col) {
                            out.push(value)?;
                        }
                        out.push(" |")?;
                    }
                }
                out.push("\n")?;
                if first {
                    out.push("|")?;
                    for col in 0..grid.width {
                        if !grid.hidden.get(col).copied().unwrap_or(false) {
                            out.push(" --- |")?;
                        }
                    }
                    out.push("\n")?;
                    first = false;
                }
            }
        }
        if !first {
            out.push("\n")?;
        }
        Ok(())
    }
}
