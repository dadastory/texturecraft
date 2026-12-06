use super::TileImage;

pub enum QuickMaskAlpha {
    Gpu(wgpu::TextureView),
    Cpu(TileImage),
}
