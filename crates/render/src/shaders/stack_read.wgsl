// Read modes for one step of the shared layer evaluator
const READ_NONE: u32 = 0u;
// Paint or fill content, including fill effects
const READ_CONTENT: u32 = 1u;
// The fill of a generator source, even if the source is tagged as paint
const READ_FILL: u32 = 2u;
// The unprojected value for a generator's anchor height
const READ_RAW: u32 = 3u;
const READ_DONE: u32 = 4u;

struct StackRead {
    mode: u32,
    operation: Operation,
}
