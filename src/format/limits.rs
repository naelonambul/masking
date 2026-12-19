use super::FormatError::{self, ArchiveLimitExceeded};

pub struct ExtractBudget {
    pub max_zip_entries: usize,
    pub max_total_decompressed_bytes: usize,
    pub max_entry_bytes: usize,
    pub max_compression_ratio: usize,
    pub max_extracted_utf8_bytes: usize,
    pub max_xml_depth: usize,
    pub max_xml_attrs: usize,
    total: usize,
}
impl Default for ExtractBudget {
    fn default() -> Self {
        Self {
            max_zip_entries: 2048,
            max_total_decompressed_bytes: 64 * 1024 * 1024,
            max_entry_bytes: 16 * 1024 * 1024,
            max_compression_ratio: 100,
            max_extracted_utf8_bytes: 8 * 1024 * 1024,
            max_xml_depth: 128,
            max_xml_attrs: 128,
            total: 0,
        }
    }
}
impl ExtractBudget {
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
