// Preserve full-resolution seam sources before the next band reuses the scratch buffer

@group(0) @binding(0) var<uniform> band: Band;
@group(0) @binding(1) var<storage, read> scratch: array<u32>;

// (source texel, slot) of each source, ascending by texel
@group(0) @binding(2) var<storage, read> entries: array<vec2<u32>>;
@group(0) @binding(3) var<storage, read_write> slot_words: array<u32>;

@compute @workgroup_size(64)
fn gather(@builtin(global_invocation_id) id: vec3<u32>) {
    let n = id.y * band.row + id.x;
    if n >= band.count {
        return;
    }

    let entry = entries[band.first + n];
    let at = vec2(entry.x % band.set_width, entry.x / band.set_width);
    if any(at < band.origin) || any(at >= band.origin + band.size) {
        return;
    }

    let index = (at.y - band.origin.y) * band.pitch + (at.x - band.origin.x);
    for (var kind = 0u; kind < 9u; kind++) {
        let words = band.kinds[kind];
        for (var word = 0u; word < words.y; word++) {
            slot_words[entry.y * band.slot_words + words.x + word] = scratch[words.x * band.area + words.y * index + word];
        }
    }
}
