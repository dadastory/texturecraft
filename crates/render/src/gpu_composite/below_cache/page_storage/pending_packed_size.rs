use std::sync::mpsc::{self, TryRecvError};
use std::sync::{Mutex, PoisonError};

/// Allocator telemetry collected after the cache is usable. Shader decisions and
/// rendered texels stay on the GPU.
pub(in super::super::super) struct PendingPackedSize {
    pub(in super::super) charge: std::sync::Arc<super::super::CacheBufferCharge>,
    pub(in super::super::super) allocation: wgpu::Buffer,
    pub(super) packed_bytes: Option<u64>,
    pub(super) header_bytes: u64,
    pub(super) readback: wgpu::Buffer,
    pub(super) mapped: Mutex<mpsc::Receiver<Result<(), wgpu::BufferAsyncError>>>,
}

impl PendingPackedSize {
    pub(in super::super::super) fn size(&mut self) -> Option<Result<u64, String>> {
        if let Some(bytes) = self.packed_bytes {
            return Some(Ok(bytes));
        }

        match self.mapped.get_mut().unwrap_or_else(PoisonError::into_inner).try_recv() {
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err("The material cache allocator counter was interrupted.".into())),
            Ok(Err(error)) => Some(Err(error.to_string())),
            Ok(Ok(())) => {
                let bytes = self.readback.slice(..).get_mapped_range().map(|bytes| u64::from(bytemuck::pod_read_unaligned::<u32>(&bytes)) * 4);
                self.readback.unmap();
                let size = bytes.map(|payload| self.header_bytes + payload).map_err(|error| error.to_string());
                self.packed_bytes = size.as_ref().ok().copied();
                Some(size)
            }
        }
    }
}
