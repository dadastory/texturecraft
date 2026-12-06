// The height operation's index plus one, or zero if no height sample is needed
fn mask_height_op(layer: Operation, mask: f32) -> u32 {
    let contrast = bitcast<f32>(layer.constraints.z);
    if contrast == 0.0 || mask <= 0.0 || mask >= 1.0 {
        return 0u;
    }

    return layer.constraints.y;
}

// Apply height contrast with zero height when there was no source
fn mask_with_height(layer: Operation, mask: f32, height: f32) -> f32 {
    let contrast = bitcast<f32>(layer.constraints.z);
    if contrast == 0.0 || mask <= 0.0 || mask >= 1.0 {
        return mask;
    }

    if !(abs(height) <= 3.402823466e38) {
        return mask;
    }

    let offset = bitcast<f32>(layer.constraints.w);
    return clamp(mask + contrast * 4.0 * mask * (1.0 - mask) * (height + offset), 0.0, 1.0);
}
