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

/// Called on one background worker owned by the editor controller.
#[no_mangle]
pub unsafe extern "C" fn genesis_breed(
    program: u32,
    bytes: *const u8,
    len: usize,
    seed: u64,
    out: *mut u8,
    capacity: usize,
) -> usize {
    if out.is_null() || len > 1_048_576 {
        return 0;
    }
    let source = if program == 1 && len > 0 {
        if bytes.is_null() {
            return 0;
        }
        serde_json::from_slice(unsafe { std::slice::from_raw_parts(bytes, len) }).ok()
    } else {
        crate::bank::factory_patch(program as usize)
    };
    let Some(child) =
        source.and_then(|p| crate::colony::reproduce(&p, seed, &Default::default()).ok())
    else {
        return 0;
    };
    let Ok(data) = serde_json::to_vec(&child.patch) else {
        return 0;
    };
    if data.len() > capacity {
        return 0;
    }
    unsafe {
        std::ptr::copy_nonoverlapping(data.as_ptr(), out, data.len());
    }
    data.len()
}
