use std::io::{Read, Seek};

/// Each reader keeps its own logical position in the file originally opened by the caller.
#[derive(Clone)]
pub(super) struct SharedFile {
    file: std::sync::Arc<std::fs::File>,
    len: u64,
    position: u64,
}

impl SharedFile {
    pub(super) fn new(file: std::fs::File) -> std::io::Result<Self> {
        let len = file.metadata()?.len();
        Ok(Self { file: std::sync::Arc::new(file), len, position: 0 })
    }

    /// Size of the file when it was opened, the one end-relative seeks use.
    pub(super) fn len(&self) -> u64 {
        self.len
    }

    /// Size of the file now, to notice a file that changes while it is read.
    pub(super) fn current_len(&self) -> std::io::Result<u64> {
        Ok(self.file.metadata()?.len())
    }

    #[cfg(windows)]
    fn reopen_for_worker(&self) -> std::io::Result<Self> {
        // Independent handles let Windows overlap reads while keeping the original file identity
        let file = cap_primitives::fs::reopen(&self.file, cap_primitives::fs::OpenOptions::new().read(true))?;
        Ok(Self { file: std::sync::Arc::new(file), len: self.len, position: 0 })
    }

    pub(super) fn open_worker(&self) -> std::io::Result<std::io::BufReader<Self>> {
        #[cfg(windows)]
        let file = self.reopen_for_worker()?;
        #[cfg(unix)]
        let file = self.clone();

        Ok(std::io::BufReader::new(file))
    }
}

impl Read for SharedFile {
    fn read(&mut self, bytes: &mut [u8]) -> std::io::Result<usize> {
        #[cfg(unix)]
        let read = std::os::unix::fs::FileExt::read_at(&*self.file, bytes, self.position)?;
        #[cfg(windows)]
        let read = std::os::windows::fs::FileExt::seek_read(&*self.file, bytes, self.position)?;

        self.position += read as u64;

        Ok(read)
    }
}

impl Seek for SharedFile {
    fn seek(&mut self, from: std::io::SeekFrom) -> std::io::Result<u64> {
        let position = match from {
            std::io::SeekFrom::Start(offset) => Some(offset),
            std::io::SeekFrom::End(offset) => self.len.checked_add_signed(offset),
            std::io::SeekFrom::Current(offset) => self.position.checked_add_signed(offset),
        };
        let Some(position) = position else {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "seek before the start of the file"));
        };

        self.position = position;

        Ok(position)
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn a_worker_can_read_without_moving_the_original_windows_handle() {
        use std::io::SeekFrom;

        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("archive");
        std::fs::write(&path, b"archive").unwrap();
        let original = SharedFile::new(std::fs::File::open(&path).unwrap()).unwrap();
        let mut original_handle = &*original.file;
        original_handle.seek(SeekFrom::Start(1)).unwrap();

        let mut worker = original.reopen_for_worker().unwrap();
        worker.seek(SeekFrom::Start(2)).unwrap();
        let mut sample = [0; 2];
        worker.read_exact(&mut sample).unwrap();

        assert_eq!(&sample, b"ch");
        assert_eq!(original_handle.stream_position().unwrap(), 1);
    }
}
