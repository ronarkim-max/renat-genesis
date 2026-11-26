//! A patch route evaluates real bipolar performance signals in the audio path.
pub(crate) fn modulation(source: usize, target: usize, amount: f32, signals: [f32; 4]) -> [f32; 4] {
    let mut offsets = [0.0; 4];
    if let (Some(signal), Some(destination)) = (signals.get(source), offsets.get_mut(target)) {
        if amount.is_finite() && signal.is_finite() {
            *destination = signal.clamp(-1.0, 1.0) * (2.0 * amount.clamp(0.0, 1.0) - 1.0);
        }
    }
    offsets
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matrix_is_sparse_and_bipolar() {
        let signals = [0.25, 0.5, -0.75, 1.0];
        assert_eq!(modulation(2, 1, 0.0, signals), [0.0, 0.75, 0.0, 0.0]);
        assert_eq!(modulation(3, 2, 0.5, signals), [0.0; 4]);
        assert_eq!(modulation(4, 2, 1.0, signals), [0.0; 4]);
    }
}
