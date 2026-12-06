use std::hash::Hasher;
use std::io::Read;

/// Bytes read at a time when a file is compared with its print
const COMPARE_CHUNK_BYTES: usize = 64 * 1024;

/// The length and hash of a file's bytes: enough to tell a published file from one another writer
/// changed, without keeping the bytes in memory
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ContentPrint {
    len: u64,
    hash: u64,
}

impl ContentPrint {
    pub(crate) fn of(bytes: &[u8]) -> Self {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        hasher.write(bytes);

        Self { len: bytes.len() as u64, hash: hasher.finish() }
    }

    /// Whether everything `reader` yields has this print; a read error is no match
    pub(crate) fn matches(self, mut reader: impl Read) -> bool {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        let mut chunk = vec![0u8; COMPARE_CHUNK_BYTES];
        let mut len = 0u64;
        loop {
            match reader.read(&mut chunk) {
                Ok(0) => break,
                Ok(read) => {
                    len += read as u64;
                    if len > self.len {
                        return false;
                    }

                    let Some(bytes) = chunk.get(..read) else { return false };
                    hasher.write(bytes);
                }
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                Err(_) => return false,
            }
        }

        len == self.len && hasher.finish() == self.hash
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_print_matches_the_same_bytes_in_any_chunking_and_nothing_else() {
        let bytes: Vec<u8> = (0..COMPARE_CHUNK_BYTES * 2 + 7).map(|i| (i % 251) as u8).collect();
        let print = ContentPrint::of(&bytes);
        let mut changed = bytes.clone();
        if let Some(last) = changed.last_mut() {
            *last ^= 1;
        }

        assert!(print.matches(bytes.as_slice()));
        assert!(!print.matches(changed.as_slice()));
        assert!(!print.matches(&bytes[..bytes.len() - 1]));
        assert!(!print.matches([bytes.as_slice(), b"x"].concat().as_slice()));
    }
}
