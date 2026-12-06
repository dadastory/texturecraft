struct Band {
    // Texel of the band's first column and row, and its columns and rows
    origin: vec2<u32>,
    size: vec2<u32>,
    // Texels per row of each plane, words per plane, the set's width, words per slot
    pitch: u32,
    area: u32,
    set_width: u32,
    slot_words: u32,
    // First entry, entries, invocations per dispatch row
    first: u32,
    count: u32,
    row: u32,
    padding: u32,
    // Per kind: offset in words per texel and words per texel
    kinds: array<vec4<u32>, 9>,
}
