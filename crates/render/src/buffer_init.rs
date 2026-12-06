//! Buffers created with their contents, without wgpu's panic on a lost device.

/// [`wgpu::util::DeviceExt::create_buffer_init`] that never panics. wgpu's version expects the
/// new buffer to be mapped, but a lost device (a driver reset) or an allocation failure returns
/// an invalid buffer without a mapping, and the app closed there. This one leaves an invalid
/// buffer empty: its creation error reaches the error scope or the device's error handler like
/// any other GPU error.
pub trait BufferInit {
    fn buffer_init(&self, descriptor: &wgpu::util::BufferInitDescriptor<'_>) -> wgpu::Buffer;
}

impl BufferInit for wgpu::Device {
    fn buffer_init(&self, descriptor: &wgpu::util::BufferInitDescriptor<'_>) -> wgpu::Buffer {
        let contents = descriptor.contents;
        let label = descriptor.label;
        if contents.is_empty() {
            return self.create_buffer(&wgpu::BufferDescriptor { label, size: 0, usage: descriptor.usage, mapped_at_creation: false });
        }

        // A mapped buffer's size must be a nonzero multiple of the copy alignment
        let size = (contents.len() as wgpu::BufferAddress).next_multiple_of(wgpu::COPY_BUFFER_ALIGNMENT);
        let buffer = self.create_buffer(&wgpu::BufferDescriptor { label, size, usage: descriptor.usage, mapped_at_creation: true });
        if let Ok(mut mapped) = buffer.get_mapped_range_mut(..) {
            mapped.slice(..contents.len()).copy_from_slice(contents);
        }

        buffer.unmap();
        buffer
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    #[test]
    fn a_buffer_holds_its_contents_with_an_unaligned_length() {
        let Some(headless) = crate::headless::Headless::for_required_tests() else { return };
        let contents = [1u8, 2, 3, 4, 5, 6, 7];

        let buffer =
            headless.device.buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("test"), contents: &contents, usage: wgpu::BufferUsages::COPY_SRC });

        let (device, queue) = (&headless.device, &headless.queue);
        let read = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: buffer.size(),
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.copy_buffer_to_buffer(&buffer, 0, &read, 0, buffer.size());
        queue.submit([encoder.finish()]);
        read.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        device.poll(wgpu::PollType::Wait { submission_index: None, timeout: None }).unwrap();

        assert!(buffer.size() >= contents.len() as u64);
        assert_eq!(read.slice(..).get_mapped_range().unwrap()[..contents.len()], contents);
    }

    #[test]
    fn a_lost_device_returns_a_buffer_instead_of_closing_the_app() {
        // Keep the GPU test turn until the private device drops
        let Some(_gpu) = crate::headless::Headless::for_required_tests() else { return };

        // Destroying the shared device would invalidate later tests
        let adapter = crate::headless::adapter().unwrap();
        let (device, _queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).unwrap();
        device.on_uncaptured_error(std::sync::Arc::new(|_| {}));
        device.destroy();

        let buffer = device.buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("tc_lost_device_test"),
            contents: &[0u8; 48],
            usage: wgpu::BufferUsages::UNIFORM,
        });

        assert!(buffer.size() >= 48);
    }
}
