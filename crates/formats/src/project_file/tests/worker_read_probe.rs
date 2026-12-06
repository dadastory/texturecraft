use std::io::{self, Read, Seek, SeekFrom};
use std::sync::atomic::{AtomicUsize, Ordering};

pub(super) struct WorkerReadProbe<'a, R> {
    reader: R,
    bytes_read: &'a AtomicUsize,
}

impl<'a, R> WorkerReadProbe<'a, R> {
    pub(super) fn new(reader: R, bytes_read: &'a AtomicUsize) -> Self {
        Self { reader, bytes_read }
    }
}

impl<R: Read> Read for WorkerReadProbe<'_, R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let bytes_read = self.reader.read(buffer)?;
        self.bytes_read.fetch_add(bytes_read, Ordering::Relaxed);

        Ok(bytes_read)
    }
}

impl<R: Seek> Seek for WorkerReadProbe<'_, R> {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        self.reader.seek(position)
    }
}
