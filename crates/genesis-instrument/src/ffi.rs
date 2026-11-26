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

/// Called by process() after rendering. Writes seven normalized VST meter values.
#[no_mangle]
pub unsafe extern "C" fn genesis_ecology_meters(instance: *const c_void, out: *mut f64) {
    let Some(instrument) = (unsafe { instance.cast::<Instrument>().as_ref() }) else {
        return;
    };
    if out.is_null() {
        return;
    }
    let states = instrument.organism_states();
    let mut meters = [0.; 7];
    meters[0] = states.len() as f64 / 4.;
    meters[1] = instrument.active_generation().min(64) as f64 / 64.;
    for (level, state) in meters[2..6].iter_mut().zip(states) {
        *level = state.energy as f64;
    }
    meters[6] = 1.;
    unsafe {
        std::ptr::copy_nonoverlapping(meters.as_ptr(), out, 7);
    }
}

#[no_mangle]
pub unsafe extern "C" fn genesis_resume_notes(destination: *mut c_void, source: *const c_void) {
    if destination.is_null() || source.is_null() || destination.cast_const() == source {
        return;
    }
    let destination = unsafe { &mut *destination.cast::<Instrument>() };
    let source = unsafe { &*source.cast::<Instrument>() };
    destination.transfer_notes_from(source);
}
