use super::FormatError::{self, ArchiveLimitExceeded};

pub struct ExtractBudget {
    pub max_pdf_pages: usize,
    pub max_mime_parts: usize,
    pub max_zip_entries: usize,
    pub max_total_decompressed_bytes: usize,
    pub max_entry_bytes: usize,
    pub max_compression_ratio: usize,
    pub max_extracted_utf8_bytes: usize,
    pub max_xml_depth: usize,
    pub max_xml_attrs: usize,
    pub max_spreadsheet_cells: usize,
    pub max_columns: usize,
    cells: usize,
    total: usize,
}
impl Default for ExtractBudget {
    fn default() -> Self {
        Self {
            max_pdf_pages: 200,
            max_mime_parts: 128,
            max_zip_entries: 2048,
            max_total_decompressed_bytes: 64 * 1024 * 1024,
            max_entry_bytes: 16 * 1024 * 1024,
            max_compression_ratio: 100,
            max_extracted_utf8_bytes: super::MAX_EXTRACTED_BYTES,
            max_xml_depth: 128,
            max_xml_attrs: 128,
            max_spreadsheet_cells: 250_000,
            max_columns: 1024,
            cells: 0,
            total: 0,
        }
    }
}
impl ExtractBudget {
    pub fn charge_cells(&mut self, columns: usize, rows: usize) -> Result<(), FormatError> {
        let count = columns.checked_mul(rows).ok_or(ArchiveLimitExceeded)?;
        self.cells = self
            .cells
            .checked_add(count)
            .filter(|n| *n <= self.max_spreadsheet_cells)
            .ok_or(ArchiveLimitExceeded)?;
        Ok(())
    }

    pub fn charge_entry(&mut self, actual: usize, compressed: u64) -> Result<(), FormatError> {
        let total = self.total.checked_add(actual).ok_or(ArchiveLimitExceeded)?;
        if actual > self.max_entry_bytes
            || total > self.max_total_decompressed_bytes
            || (compressed > 4096
                && actual as u64
                    > compressed
                        .checked_mul(self.max_compression_ratio as u64)
                        .ok_or(ArchiveLimitExceeded)?)
        {
            return Err(ArchiveLimitExceeded);
        }
        self.total = total;
        Ok(())
    }
}
#[test]
fn actual_limits() {
    let mut b = ExtractBudget::default();
    assert!(b.charge_entry(409701, 4097).is_err());
    assert!(b.charge_entry(b.max_entry_bytes + 1, 4096).is_err());
    for _ in 0..4 {
        b.charge_entry(b.max_entry_bytes, b.max_entry_bytes as u64)
            .unwrap();
    }
    assert!(b.charge_entry(1, 1).is_err());
}
