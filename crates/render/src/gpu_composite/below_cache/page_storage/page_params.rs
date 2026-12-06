use super::{MATERIAL_CACHE_PAGE, Pod, Zeroable, upload_composite_buffer};

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct PageParams {
    pub(super) page: [u32; 4],
    pub(super) rect: [u32; 4],
    pub(super) scratch: [u32; 4],
}

impl PageParams {
    pub(super) fn for_batch([width, height]: [u32; 2]) -> Self {
        Self { page: [width, height, width.div_ceil(MATERIAL_CACHE_PAGE), MATERIAL_CACHE_PAGE], ..Self::zeroed() }
    }

    pub(super) fn upload(&self, device: &wgpu::Device) -> Result<wgpu::Buffer, String> {
        upload_composite_buffer(device, "tc_material_page_params", bytemuck::bytes_of(self), wgpu::BufferUsages::UNIFORM)
    }
}
