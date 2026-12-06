//! Native release probe for the CPU/GPU crossover measurements in docs/optimization-refactor.

#[cfg(not(target_arch = "wasm32"))]
mod native;

#[cfg(not(target_arch = "wasm32"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    native::run()
}

#[cfg(target_arch = "wasm32")]
fn main() -> Result<(), &'static str> {
    Err("the native bake tracer requires a hardware compute adapter")
}
