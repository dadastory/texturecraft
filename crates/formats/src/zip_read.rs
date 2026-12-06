//! Reading files out of a zip archive held in memory (a downloaded texture pack).
//!
//! Entry names are only labels here, never joined to a path. Declared sizes can lie, so every
//! read goes through a limit.

mod zip_files;

pub use zip_files::ZipFiles;

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use super::*;

    fn make(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut archive = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for (n, b) in files {
            archive.start_file(*n, options).unwrap();
            archive.write_all(b).unwrap();
        }
        archive.finish().unwrap().into_inner()
    }

    #[test]
    fn lists_reads_and_caps() {
        let mut archive = ZipFiles::open(make(&[("a/x.png", b"hello"), ("b.txt", &[7u8; 5000])])).unwrap();
        assert_eq!(archive.list(10), vec![("a/x.png".to_string(), 5), ("b.txt".to_string(), 5000)]);
        assert_eq!(archive.list(1).len(), 1);
        assert_eq!(archive.read("a/x.png", 100).unwrap(), b"hello");
        assert!(archive.read("b.txt", 100).is_err(), "over the cap");
        assert!(archive.read("nope", 100).is_err());
    }

    #[test]
    fn entry_count_is_not_capped() {
        // Above the 4096 entries a texture pack once allowed
        let names: Vec<String> = (0..4097).map(|index| format!("{index}.png")).collect();
        let entries: Vec<(&str, &[u8])> = names.iter().map(|name| (name.as_str(), b"".as_slice())).collect();
        let bytes = make(&entries);

        let mut archive = ZipFiles::open(bytes).unwrap();

        assert_eq!(archive.list(usize::MAX).len(), names.len());
    }

    #[test]
    fn garbage_is_an_error() {
        assert!(ZipFiles::open(b"not a zip".to_vec()).is_err());
        assert!(ZipFiles::open(Vec::new()).is_err());
    }
}
