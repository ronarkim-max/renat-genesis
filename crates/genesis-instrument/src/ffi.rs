//! Opaque C interface. The host keeps each instance confined to one caller at
//! a time, deactivates it before destruction, and supplies valid output spans.
use super::Instrument;
use genesis_core::dsp::Midi;
use std::ffi::{c_double, c_float, c_int, c_uint, c_void};
use std::ptr;

#[no_mangle]
pub extern "C" fn genesis_create(sample_rate: c_double) -> *mut c_void {
    if !sample_rate.is_finite() || sample_rate.fract() != 0.0 {
        return ptr::null_mut();
    }
    Instrument::new(sample_rate as u32).map_or(ptr::null_mut(), |instrument| {
        Box::into_raw(Box::new(instrument)).cast()
    })
}

#[no_mangle]
pub unsafe extern "C" fn genesis_destroy(instance: *mut c_void) {
    if !instance.is_null() {
        drop(unsafe { Box::from_raw(instance.cast::<Instrument>()) });
    }
}

#[no_mangle]
pub unsafe extern "C" fn genesis_note(instance: *mut c_void, note: c_int, velocity: c_int) {
    unsafe {
        genesis_note_id(instance, note, velocity, -1);
    }
}

#[no_mangle]
pub unsafe extern "C" fn genesis_note_id(
    instance: *mut c_void,
    note: c_int,
    velocity: c_int,
    note_id: c_int,
) {
    if !(0..=127).contains(&note) || !(0..=127).contains(&velocity) {
        return;
    }
    if let Some(instrument) = unsafe { instance.cast::<Instrument>().as_mut() } {
        instrument.midi_with_id(
            Midi::NoteOn {
                note: note as u8,
                velocity: velocity as u8,
            },
            note_id,
        );
    }
}

#[no_mangle]
pub unsafe extern "C" fn genesis_reset(instance: *mut c_void) {
    if let Some(instrument) = unsafe { instance.cast::<Instrument>().as_mut() } {
        instrument.reset();
    }
}

#[no_mangle]
pub unsafe extern "C" fn genesis_sustain(instance: *mut c_void, down: c_int) {
    if let Some(instrument) = unsafe { instance.cast::<Instrument>().as_mut() } {
        instrument.sustain(down != 0);
    }
}

#[no_mangle]
pub unsafe extern "C" fn genesis_all_off(instance: *mut c_void) {
    if let Some(instrument) = unsafe { instance.cast::<Instrument>().as_mut() } {
        instrument.midi(Midi::AllNotesOff);
    }
}

#[no_mangle]
pub unsafe extern "C" fn genesis_param(instance: *mut c_void, id: c_uint, normalized: c_double) {
    if let Some(instrument) = unsafe { instance.cast::<Instrument>().as_mut() } {
        instrument.set_parameter(id as usize, normalized as f32);
    }
}

#[no_mangle]
pub unsafe extern "C" fn genesis_render(
    instance: *mut c_void,
    left: *mut c_float,
    right: *mut c_float,
    count: c_int,
) {
    if count <= 0 || left.is_null() || right.is_null() {
        return;
    }
    let length = count as usize;
    if let Some(instrument) = unsafe { instance.cast::<Instrument>().as_mut() } {
        for frame in 0..length {
            let [l, r] = instrument.frame();
            unsafe {
                left.add(frame).write(l);
                right.add(frame).write(r);
            }
        }
    } else {
        unsafe {
            ptr::write_bytes(left, 0, length);
            ptr::write_bytes(right, 0, length);
        }
    }
}
