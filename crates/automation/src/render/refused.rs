/// Why the GPU did not composite a set
pub(super) enum Refused {
    /// The set composites on the CPU (its layout or layer stack)
    Cpu,
    /// The GPU reported an error
    Device(String),
}

impl Refused {
    pub(super) fn of(error: String) -> Refused {
        if texturecraft_render::gpu_memory::is_device_error(&error) { Refused::Device(error) } else { Refused::Cpu }
    }
}
