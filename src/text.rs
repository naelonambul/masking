// Store only end offsets so chunked inputs need one copy of the document.
pub fn chunk_ends(text: &str, max: usize) -> Vec<usize> {
    let mut ends = Vec::new();
    let mut used = 0;
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        let count = line.chars().count();
        if used > 0 && used + count > max {
            ends.push(offset);
            used = 0
        }
        if count > max {
            for (i, _) in line.char_indices().skip(max).step_by(max) {
                ends.push(offset + i)
            }
            used = (count - 1) % max + 1;
        } else {
            used += count
        }
        offset += line.len();
    }
    if offset > 0 {
        ends.push(offset)
    }
    ends
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn boundaries() {
        let text = "한글\r\n\n 가나다라🙂마\n  끝 ";
        for max in 1..20 {
            let mut start = 0;
            let mut joined = String::new();
            for end in chunk_ends(text, max) {
                let chunk = &text[start..end];
                assert!((1..=max).contains(&chunk.chars().count()));
                joined.push_str(chunk);
                start = end;
            }
            assert_eq!(joined, text);
        }
        assert_eq!(chunk_ends("a\nbbb\n", 4), [2, 6]);
    }
}
