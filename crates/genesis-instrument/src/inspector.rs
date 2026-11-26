//! Non-RT native inspector. A UI session owns a working copy until the host
//! explicitly accepts its serialized patch. No pointer reaches the audio path.
use crate::bank::{factory_patch, Patch};
use serde_json::{json, Value};
use std::ffi::c_char;

const LIMIT: usize = 1 << 20;
const MODELS: &[&str] = &[
    "phase_mod",
    "feedback_fm",
    "granular",
    "modal",
    "spectral",
    "chaos",
    "wavefold_table",
];
const SOURCES: &[&str] = &["motion", "velocity", "envelope", "ecosystem"];
const TARGETS: &[&str] = &["colour", "coupling", "cutoff", "pan"];
const FEATURES: &[&str] = &["brightness", "transient", "resource"];

struct Field {
    label: String,
    path: String,
    kind: Kind,
}
enum Kind {
    Number(f64, f64, f64, &'static str),
    Toggle,
    Choice(&'static [&'static str]),
    Model,
    Add(&'static str),
    Remove(usize),
    Import(u32),
    Index(usize),
}
impl Field {
    fn new(label: impl Into<String>, path: impl Into<String>, kind: Kind) -> Self {
        Self {
            label: label.into(),
            path: path.into(),
            kind,
        }
    }
}
pub struct Inspector {
    document: Value,
    organism: usize,
    section: usize,
    fields: Vec<Field>,
    encoded: Vec<u8>,
}
impl Inspector {
    fn new(patch: Patch) -> Option<Self> {
        if !(2..=4).contains(&patch.organisms.len()) {
            return None;
        }
        let mut document = serde_json::to_value(patch).ok()?;
        // Backwards-compatible default fields may be absent in saved patches.
        for key in ["matrix", "feature_routes"] {
            document.as_object_mut()?.entry(key).or_insert(json!([]));
        }
        for o in document["organisms"].as_array_mut()? {
            let o = o.as_object_mut()?;
            o.entry("tune_semitones").or_insert(json!(0.0));
            o.entry("muted").or_insert(json!(false));
            o.entry("solo").or_insert(json!(false));
        }
        let mut out = Self {
            document,
            organism: 0,
            section: 0,
            fields: vec![],
            encoded: vec![],
        };
        out.list();
        Some(out)
    }
    fn list(&mut self) {
        self.fields.clear();
        let i = self.organism;
        if self.section == 2 {
            self.list_matrix();
            return;
        }
        if self.section == 1 {
            self.list_interactions();
            return;
        }
        let base = format!("/organisms/{i}");
        for (key, label, kind) in [
            ("gain", "Level", Kind::Number(0., 2., 0.025, "×")),
            ("pan", "Stereo pan", Kind::Number(-1., 1., 0.025, "")),
            (
                "tune_semitones",
                "Tuning",
                Kind::Number(-24., 24., 0.25, "st"),
            ),
            ("muted", "Mute at mixer", Kind::Toggle),
            ("solo", "Solo at mixer", Kind::Toggle),
        ] {
            self.fields
                .push(Field::new(label, format!("{base}/{key}"), kind));
        }
        let Some(nodes) = self.document["organisms"][i]["genome"]["graph"]["nodes"].as_array()
        else {
            return;
        };
        for (j, node) in nodes.iter().enumerate() {
            let op = &node["operator"];
            let name = op["op"].as_str().unwrap_or("");
            let id = node["id"].as_u64().unwrap_or_default();
            let path = format!("{base}/genome/graph/nodes/{j}/operator");
            let prefix = format!("#{id}  {}", name.replace('_', " "));
            if MODELS.contains(&name) {
                self.fields
                    .push(Field::new(format!("#{id}  Engine"), &path, Kind::Model));
            }
            if matches!(name, "sample_grains" | "granular") {
                self.fields.push(Field::new(
                    format!("#{id}  Import grain source WAV"),
                    &path,
                    Kind::Import(id as u32),
                ));
            }
            for (key, lo, hi, step, unit) in [
                ("ratio", 0.125, 16., 0.125, "×"),
                ("feedback", 0., 1., 0.025, ""),
                ("grain_ms", 8., 200., 1., "ms"),
                ("root_note", 0., 127., 1., "MIDI"),
                (
                    "decay",
                    if name == "modal" { 0.02 } else { 0. },
                    if name == "modal" { 3. } else { 10. },
                    0.01,
                    "s",
                ),
                ("attack", 0., 10., 0.005, "s"),
                ("sustain", 0., 1., 0.025, ""),
                ("release", 0., 10., 0.01, "s"),
                ("radians", 0., 8., 0.05, "rad"),
                ("shape", 0., 1., 0.025, ""),
                ("stretch", 0., 1., 0.025, ""),
                ("instability", 0., 1., 0.025, ""),
                ("hz", 10., 20_000., 10., "Hz"),
                ("linear", 0., 2., 0.025, "×"),
            ] {
                if op.get(key).is_some() {
                    self.fields.push(Field::new(
                        format!("{prefix}  /  {}", key.replace('_', " ")),
                        format!("{path}/{key}"),
                        Kind::Number(lo, hi, step, unit),
                    ));
                }
            }
        }
    }

    fn list_matrix(&mut self) {
        let Some(rows) = self.document["matrix"].as_array() else {
            return;
        };
        for n in 0..rows.len() {
            let base = format!("/matrix/{n}");
            for (key, label, kind) in [
                ("source", "Source", Kind::Choice(SOURCES)),
                ("target", "Destination", Kind::Choice(TARGETS)),
                ("depth", "Bipolar depth", Kind::Number(-1., 1., 0.025, "")),
                (
                    "curve",
                    "Response exponent",
                    Kind::Number(0.25, 4., 0.05, ""),
                ),
                (
                    "smoothing_ms",
                    "Smoothing",
                    Kind::Number(0., 2000., 1., "ms"),
                ),
            ] {
                self.fields.push(Field::new(
                    format!("Route {}  /  {label}", n + 1),
                    format!("{base}/{key}"),
                    kind,
                ));
            }
            self.fields.push(Field::new(
                format!("Remove route {}", n + 1),
                "/matrix",
                Kind::Remove(n),
            ));
        }
        if rows.len() < 16 {
            self.fields.push(Field::new(
                "Add modulation route",
                "/matrix",
                Kind::Add("matrix"),
            ));
        }
    }
    fn list_interactions(&mut self) {
        let count = self.document["organisms"].as_array().map_or(0, Vec::len);
        for (name, tab) in [("routes", "Audio"), ("feature_routes", "Feature")] {
            let Some(rows) = self.document[name].as_array() else {
                continue;
            };
            for (n, row) in rows.iter().enumerate() {
                if row["to"].as_u64() != Some(self.organism as u64) {
                    continue;
                }
                let path = format!("/{name}/{n}");
                self.fields.push(Field::new(
                    format!("{tab} {}  /  Source organism", n + 1),
                    format!("{path}/from"),
                    Kind::Index(count),
                ));
                if name == "routes" {
                    self.fields.push(Field::new(
                        format!("{tab} {}  /  One-sample send", n + 1),
                        format!("{path}/weight"),
                        Kind::Number(-1., 1., 0.025, ""),
                    ));
                } else {
                    for (key, kind) in [
                        ("feature", Kind::Choice(FEATURES)),
                        ("depth", Kind::Number(-1., 1., 0.025, "")),
                        ("response_ms", Kind::Number(1., 2000., 1., "ms")),
                    ] {
                        self.fields.push(Field::new(
                            format!("{tab} {}  /  {}", n + 1, key.replace('_', " ")),
                            format!("{path}/{key}"),
                            kind,
                        ));
                    }
                }
                if name != "routes" || rows.len() > 1 {
                    self.fields.push(Field::new(
                        format!("Remove {tab} send {}", n + 1),
                        format!("/{name}"),
                        Kind::Remove(n),
                    ));
                }
            }
            if rows.len() < 16 {
                self.fields.push(Field::new(
                    format!("Add incoming {tab} send"),
                    format!("/{name}"),
                    Kind::Add(name),
                ));
            }
        }
    }

    fn update(&mut self, index: usize, value: f64) -> bool {
        let Some(field) = self.fields.get(index) else {
            return false;
        };
        let Some(old) = self.document.pointer_mut(&field.path) else {
            return false;
        };
        if !value.is_finite() {
            return false;
        }
        *old = match field.kind {
            Kind::Number(lo, hi, _, _) => {
                let v = value.clamp(lo, hi);
                if field.path.ends_with("/root_note") {
                    json!(v.round() as u8)
                } else {
                    json!(v)
                }
            }
            Kind::Toggle => json!(value >= 0.5),
            Kind::Index(count) => json!(value.round().clamp(0., (count - 1) as f64) as usize),
            Kind::Choice(options) => {
                json!(options[value.round().clamp(0., (options.len() - 1) as f64) as usize])
            }
            Kind::Model => {
                let model = MODELS[value.round().clamp(0., (MODELS.len() - 1) as f64) as usize];
                if old["op"].as_str() == Some(model) {
                    return true;
                }
                let (param, default) = match model {
                    "phase_mod" => ("radians", 1.5),
                    "feedback_fm" => ("feedback", 0.5),
                    "granular" => ("grain_ms", 80.),
                    "modal" => ("decay", 0.8),
                    "spectral" => ("stretch", 0.4),
                    "chaos" => ("instability", 0.5),
                    _ => ("shape", 0.5),
                };
                json!({"op":model,param:default})
            }
            Kind::Import(_) => return false,
            Kind::Remove(n) => {
                let Some(array) = old.as_array_mut() else {
                    return false;
                };
                if n >= array.len() {
                    return false;
                }
                array.remove(n);
                self.list();
                return true;
            }
            Kind::Add(name) => {
                let Some(array) = old.as_array_mut() else {
                    return false;
                };
                if array.len() >= 16 {
                    return false;
                }
                let other = if self.organism == 0 { 1 } else { 0 };
                array.push(match name {
                    "matrix" => json!({"source":"velocity","target":"cutoff","depth":0.25,"curve":1.0,"smoothing_ms":12.0}),
                    "routes" => json!({"from":other,"to":self.organism,"weight":0.25}),
                    _=>json!({"from":other,"to":self.organism,"feature":"brightness","depth":0.25,"response_ms":25.0})
                });
                self.list();
                return true;
            }
        };
        if matches!(field.kind, Kind::Model) {
            self.list();
        }
        true
    }
}

#[repr(C)]
pub struct InspectorRow {
    label: [c_char; 96],
    display: [c_char; 96],
    min: f64,
    max: f64,
    step: f64,
    value: f64,
    action: u32,
}
fn copy_text(output: &mut [c_char], s: &str) {
    let mut len = s.len().min(output.len() - 1);
    while !s.is_char_boundary(len) {
        len -= 1;
    }
    for (dst, src) in output.iter_mut().zip(&s.as_bytes()[..len]) {
        *dst = *src as c_char;
    }
    output[len] = 0;
}

// All functions below operate synchronously on an editor-owned handle. Every
// pointer, including encoded patch bytes, is borrowed for the documented call.
#[no_mangle]
pub unsafe extern "C" fn genesis_inspector_open(
    program: u32,
    bytes: *const u8,
    len: usize,
) -> *mut Inspector {
    let patch = if program == 1 && len > 0 {
        if bytes.is_null() || len > LIMIT {
            return std::ptr::null_mut();
        }
        serde_json::from_slice(unsafe { std::slice::from_raw_parts(bytes, len) }).ok()
    } else {
        factory_patch(program as usize)
    };
    patch
        .and_then(Inspector::new)
        .map_or(std::ptr::null_mut(), |i| Box::into_raw(Box::new(i)))
}
#[no_mangle]
pub unsafe extern "C" fn genesis_inspector_close(ptr: *mut Inspector) {
    if !ptr.is_null() {
        drop(unsafe { Box::from_raw(ptr) });
    }
}
#[no_mangle]
pub unsafe extern "C" fn genesis_inspector_select(
    ptr: *mut Inspector,
    organism: usize,
    section: usize,
) -> usize {
    let Some(s) = (unsafe { ptr.as_mut() }) else {
        return 0;
    };
    let Some(count) = s.document["organisms"].as_array().map(Vec::len) else {
        return 0;
    };
    if organism >= count || section > 2 {
        return 0;
    }
    s.organism = organism;
    s.section = section;
    s.list();
    s.fields.len()
}
#[no_mangle]
pub unsafe extern "C" fn genesis_inspector_organism(
    ptr: *const Inspector,
    idx: usize,
    name: *mut c_char,
    capacity: usize,
) -> usize {
    let Some(s) = (unsafe { ptr.as_ref() }) else {
        return 0;
    };
    let Some(organisms) = s.document["organisms"].as_array() else {
        return 0;
    };
    if !name.is_null() && capacity > 0 && capacity <= 4096 {
        let text = organisms
            .get(idx)
            .and_then(|o| o["genome"]["id"].as_str())
            .unwrap_or("");
        copy_text(
            unsafe { std::slice::from_raw_parts_mut(name, capacity) },
            text,
        );
    }
    organisms.len()
}
#[no_mangle]
pub unsafe extern "C" fn genesis_inspector_info(
    ptr: *const Inspector,
    idx: usize,
    out: *mut InspectorRow,
) -> bool {
    let (Some(s), Some(o)) = (unsafe { ptr.as_ref() }, unsafe { out.as_mut() }) else {
        return false;
    };
    let Some(f) = s.fields.get(idx) else {
        return false;
    };
    let v = s.document.pointer(&f.path).unwrap_or(&Value::Null);
    let (min, max, step, value, display) = match f.kind {
        Kind::Number(l, h, step, unit) => {
            let x = v.as_f64().unwrap_or(l);
            (l, h, step, x, format!("{x:.3} {unit}"))
        }
        Kind::Toggle => {
            let on = v.as_bool().unwrap_or(false);
            (
                0.,
                1.,
                1.,
                f64::from(on),
                if on { "On" } else { "Off" }.to_string(),
            )
        }
        Kind::Index(n) => {
            let i = v.as_u64().unwrap_or(0) as usize;
            (
                0.,
                n as f64 - 1.,
                1.,
                i as f64,
                s.document["organisms"][i]["genome"]["id"]
                    .as_str()
                    .unwrap_or("?")
                    .to_string(),
            )
        }
        Kind::Choice(names) => {
            let name = v.as_str().unwrap_or("");
            (
                0.,
                names.len() as f64 - 1.,
                1.,
                names.iter().position(|s| *s == name).unwrap_or(0) as f64,
                name.to_string(),
            )
        }
        Kind::Model => {
            let name = v["op"].as_str().unwrap_or("");
            (
                0.,
                MODELS.len() as f64 - 1.,
                1.,
                MODELS.iter().position(|s| *s == name).unwrap_or(0) as f64,
                name.replace('_', " "),
            )
        }
        Kind::Import(_) => (0., 1., 1., 0., String::from("Browse…")),
        Kind::Add(_) | Kind::Remove(_) => (0., 1., 1., 0., String::from("Select")),
    };
    o.min = min;
    o.max = max;
    o.step = step;
    o.value = value;
    o.action = match f.kind {
        Kind::Import(_) => 2,
        Kind::Add(_) | Kind::Remove(_) => 1,
        _ => 0,
    };
    copy_text(&mut o.label, &f.label);
    copy_text(&mut o.display, &display);
    true
}
#[no_mangle]
pub unsafe extern "C" fn genesis_inspector_set(
    ptr: *mut Inspector,
    idx: usize,
    value: f64,
) -> bool {
    unsafe { ptr.as_mut() }.is_some_and(|s| s.update(idx, value))
}
#[no_mangle]
pub unsafe extern "C" fn genesis_inspector_bytes(
    ptr: *mut Inspector,
    len: *mut usize,
) -> *const u8 {
    let (Some(s), Some(out)) = (unsafe { ptr.as_mut() }, unsafe { len.as_mut() }) else {
        return std::ptr::null();
    };
    *out = 0;
    let encoded = serde_json::from_value::<Patch>(s.document.clone())
        .ok()
        .and_then(|p| serde_json::to_vec(&p).ok())
        .filter(|b| b.len() <= LIMIT);
    let Some(encoded) = encoded else {
        return std::ptr::null();
    };
    s.encoded = encoded;
    *out = s.encoded.len();
    s.encoded.as_ptr()
}

#[no_mangle]
pub unsafe extern "C" fn genesis_inspector_sample(
    ptr: *mut Inspector,
    idx: usize,
    data: *const u8,
    length: usize,
) -> bool {
    let Some(s) = (unsafe { ptr.as_mut() }) else {
        return false;
    };
    if data.is_null() || !(1..=262144).contains(&length) {
        return false;
    }
    let Some(Field {
        kind: Kind::Import(node_id),
        ..
    }) = s.fields.get(idx)
    else {
        return false;
    };
    let Ok(mut patch) = serde_json::from_value::<Patch>(s.document.clone()) else {
        return false;
    };
    let bytes = unsafe { std::slice::from_raw_parts(data, length) };
    if patch
        .import_sample(s.organism, *node_id, bytes, 60)
        .is_err()
    {
        return false;
    }
    let Some(mut refreshed) = Inspector::new(patch) else {
        return false;
    };
    refreshed.organism = s.organism;
    refreshed.section = s.section;
    refreshed.list();
    *s = refreshed;
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Instrument;
    use genesis_core::dsp::Midi;

    fn render(patch: Patch) -> Vec<f32> {
        let mut synth = Instrument::from_patch(24_000, patch).unwrap();
        synth.set_parameter(0, 0.12);
        synth.midi(Midi::NoteOn {
            note: 57,
            velocity: 112,
        });
        (0..16000)
            .map(|i| {
                if i == 14000 {
                    synth.midi(Midi::NoteOff { note: 57 });
                }
                let frame = synth.frame();
                (frame[0] + frame[1]) * 0.5
            })
            .collect()
    }

    fn normalized_difference(a: &[f32], b: &[f32]) -> f64 {
        let norm = |v: &[f32]| v.iter().map(|x| f64::from(*x).powi(2)).sum::<f64>().sqrt();
        let (x, y) = (norm(a), norm(b));
        assert!(x > 1e-6 && y > 1e-6);
        a.iter()
            .zip(b)
            .map(|(a, b)| (f64::from(*a) / x - f64::from(*b) / y).powi(2))
            .sum::<f64>()
            .sqrt()
    }

    fn edit_path(session: &mut Inspector, path: &str, value: f64) {
        let row = session
            .fields
            .iter()
            .position(|f| f.path.ends_with(path))
            .unwrap();
        assert!(session.update(row, value));
    }

    #[test]
    fn family_edits_are_audible_after_level_matching_and_recall() {
        for (slot, key, alternate) in [
            (1, "decay", 0.04),
            (2, "grain_ms", 160.),
            (3, "instability", 0.08),
            (4, "feedback", 0.14),
            (5, "stretch", 0.04),
            (6, "shape", 0.06),
        ] {
            let original = factory_patch(slot).unwrap();
            let preset = serde_json::to_vec(&original).unwrap();
            let mut session = Inspector::new(original.clone()).unwrap();
            edit_path(&mut session, &format!("/{key}"), alternate);
            let mut len = 0;
            let encoded = unsafe { genesis_inspector_bytes(&mut session, &mut len) };
            assert!(!encoded.is_null() && len > 0);
            let recalled = || serde_json::from_slice::<Patch>(&session.encoded).unwrap();
            let modified = render(recalled());
            assert_eq!(modified, render(recalled()));
            assert_eq!(
                preset,
                serde_json::to_vec(&factory_patch(slot).unwrap()).unwrap()
            );
            let difference = normalized_difference(&render(original), &modified);
            println!("program {slot} · {key} · level-matched difference {difference:.6}");
            assert!(difference > 0.0001, "program {slot}: {difference}");
        }
    }

    #[test]
    fn model_switches_and_per_organism_tune_use_the_prepared_engine() {
        let patch = factory_patch(1).unwrap();
        let mut session = Inspector::new(patch.clone()).unwrap();
        let baseline = render(patch);
        let i = session
            .fields
            .iter()
            .position(|f| matches!(f.kind, Kind::Model))
            .unwrap();
        assert!(session.update(i, 0.));
        edit_path(&mut session, "/radians", 3.);
        edit_path(&mut session, "/tune_semitones", 12.);
        edit_path(&mut session, "/solo", 1.);
        let changed = render(serde_json::from_value(session.document).unwrap());
        assert!(normalized_difference(&baseline, &changed) > 0.05);
    }

    #[test]
    fn routes_can_be_added_edited_restored_and_removed() {
        let patch = factory_patch(5).unwrap();
        let mut session = Inspector::new(patch.clone()).unwrap();
        for (section, path) in [(1, "/feature_routes"), (2, "/matrix")] {
            session.section = section;
            session.list();
            edit_path(&mut session, path, 1.);
            edit_path(&mut session, "/depth", -0.8);
            let modified = render(serde_json::from_value(session.document.clone()).unwrap());
            assert!(normalized_difference(&render(patch.clone()), &modified) > 1e-5);
            let row = session
                .fields
                .iter()
                .position(|f| matches!(f.kind, Kind::Remove(_)) && f.path == path)
                .unwrap();
            assert!(session.update(row, 1.));
            assert!(session
                .document
                .pointer(path)
                .unwrap()
                .as_array()
                .unwrap()
                .is_empty());
        }
    }
}
