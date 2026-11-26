//! Non-realtime restore of a self-contained versioned ecosystem. The stream is
//! borrowed only during this call. Processing owns the resulting voices and plans.
use super::{bank::Patch, Instrument};
use std::ffi::c_void;

#[no_mangle]
pub unsafe extern "C" fn genesis_create_patch(
    sample_rate: f64,
    bytes: *const u8,
    length: usize,
) -> *mut c_void {
    if bytes.is_null()
        || !(1..=1_048_576).contains(&length)
        || !sample_rate.is_finite()
        || sample_rate.fract() != 0.0
        || !(8000.0..=384000.0).contains(&sample_rate)
    {
        return std::ptr::null_mut();
    }
    let bytes = unsafe { std::slice::from_raw_parts(bytes, length) };
    serde_json::from_slice::<Patch>(bytes)
        .ok()
        .and_then(|patch| Instrument::from_patch(sample_rate as u32, patch))
        .map_or(std::ptr::null_mut(), |i| Box::into_raw(Box::new(i)).cast())
}
