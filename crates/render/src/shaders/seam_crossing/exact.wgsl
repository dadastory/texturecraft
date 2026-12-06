// Decode the full-resolution source words for a reduced display
struct Exact {
    words: u32,
    first_word: u32,
    // Matches the host texture format (0 for sRGB bytes, 1 for linear bytes, 2 for half floats)
    mode: u32,
    occlusion_word: u32,
}
