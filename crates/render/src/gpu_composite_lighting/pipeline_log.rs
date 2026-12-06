// The pipelines' compile times (debug log lines of this crate)
pub(super) struct PipelineLog;

impl log::Log for PipelineLog {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.level() <= log::Level::Debug && metadata.target().starts_with("texturecraft_render")
    }

    fn log(&self, record: &log::Record) {
        if self.enabled(record.metadata()) {
            println!("BENCH {}", record.args());
        }
    }

    fn flush(&self) {}
}
