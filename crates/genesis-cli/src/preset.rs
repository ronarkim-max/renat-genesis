//! The SDK's VST3 PresetFile container carries a GENESIS component state.
//! Packing and unpacking are non-destructive. Rendered audio and external paths
//! have no role in this exchange format.
use super::{load, Result};
use genesis_instrument::{bank::Patch, Instrument, CONTROL_DEFAULTS};
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{Read, Write};

const CLASS_ID: &[u8; 32] = b"1EA9BDC3FAFA4074A1BF3828C9B8B8B1";
const PATCH_LIMIT: usize = 1 << 20;
const HEADER: usize = 48;
const PARAM_COUNT: usize = 22;
const PAYLOAD: usize = 12 + PARAM_COUNT * 8;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Project {
    patch: Patch,
    /// Stable host parameter IDs in ascending order.
    controls: [f64; PARAM_COUNT],
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Input {
    Project(Project),
    Patch(Patch),
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = u32::MAX;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb88320 & (0_u32.wrapping_sub(crc & 1)));
        }
    }
    !crc
}

fn validate(project: &Project) -> Result<()> {
    project.patch.prepare_samples()?;
    if project.controls.iter().any(|p| !(0.0..=1.0).contains(p))
        || [(3, 1.0), (4, 6.0), (16, 3.0), (17, 3.0)]
            .iter()
            .any(|&(i, steps): &(usize, f64)| {
                let value = project.controls[i];
                value != (value * steps).round() / steps
            })
    {
        return Err("invalid embedded project parameters".into());
    }
    Instrument::from_patch(48_000, project.patch.clone()).ok_or("unplayable ecosystem")?;
    Ok(())
}

fn encode(project: &Project) -> Result<Vec<u8>> {
    validate(project)?;
    let bytes = serde_json::to_vec(&project.patch)?;
    if bytes.len() > PATCH_LIMIT {
        return Err("ecosystem exceeds 1 MiB".into());
    }
    let mut state = Vec::with_capacity(PAYLOAD + bytes.len() + 4);
    state.extend(b"RGSI");
    state.extend(3_u16.to_le_bytes());
    state.extend(1_u16.to_le_bytes());
    state.extend((bytes.len() as u32).to_le_bytes());
    for value in project.controls {
        state.extend(value.to_le_bytes());
    }
    state.extend(bytes);
    state.extend(crc32(&state).to_le_bytes());
    let mut preset = Vec::with_capacity(HEADER + state.len() + 28);
    preset.extend(b"VST3");
    preset.extend(1_u32.to_le_bytes());
    preset.extend(CLASS_ID);
    preset.extend(((HEADER + state.len()) as u64).to_le_bytes());
    preset.extend(&state);
    preset.extend(b"List");
    preset.extend(1_u32.to_le_bytes());
    preset.extend(b"Comp");
    preset.extend((HEADER as u64).to_le_bytes());
    preset.extend((state.len() as u64).to_le_bytes());
    Ok(preset)
}

fn u64_size(bytes: &[u8]) -> Result<usize> {
    Ok(usize::try_from(u64::from_le_bytes(bytes.try_into()?))?)
}

fn decode(bytes: &[u8]) -> Result<Project> {
    if bytes.len() < HEADER || &bytes[..8] != b"VST3\x01\0\0\0" || &bytes[8..40] != CLASS_ID {
        return Err("unsupported VST preset or instrument class".into());
    }
    let list = u64_size(&bytes[40..HEADER])?;
    let directory = bytes
        .get(list..)
        .filter(|d| list >= HEADER && d.len() >= 8 && &d[..4] == b"List")
        .ok_or("invalid VST chunk list")?;
    let count = u32::from_le_bytes(directory[4..8].try_into()?) as usize;
    if !(1..=128).contains(&count) || directory.len() < 8 + 20 * count {
        return Err("invalid VST chunk count".into());
    }
    let mut component = None;
    for entry in directory[8..8 + 20 * count].chunks_exact(20) {
        if &entry[..4] == b"Comp" {
            let offset = u64_size(&entry[4..12])?;
            let end = offset
                .checked_add(u64_size(&entry[12..])?)
                .ok_or("invalid chunk size")?;
            if offset < HEADER || end > list || component.is_some() {
                return Err("invalid component chunk".into());
            }
            component = bytes.get(offset..end);
        }
    }
    let state = component.ok_or("missing component chunk")?;
    if state.len() < PAYLOAD + 4 || &state[..8] != b"RGSI\x03\0\x01\0" {
        return Err("expected an embedded v3 ecosystem".into());
    }
    let size = u32::from_le_bytes(state[8..12].try_into()?) as usize;
    if size > PATCH_LIMIT
        || state.len() != PAYLOAD + size + 4
        || crc32(&state[..PAYLOAD + size])
            != u32::from_le_bytes(state[PAYLOAD + size..].try_into()?)
    {
        return Err("ecosystem length or checksum mismatch".into());
    }
    let mut controls = [0.0; PARAM_COUNT];
    for (value, data) in controls.iter_mut().zip(state[12..PAYLOAD].chunks_exact(8)) {
        *value = f64::from_le_bytes(data.try_into()?);
    }
    let project = Project {
        patch: serde_json::from_slice(&state[PAYLOAD..PAYLOAD + size])?,
        controls,
    };
    validate(&project)?;
    Ok(project)
}

pub fn run(action: &str, input: &str, output: &str) -> Result<()> {
    let data = match action {
        "pack" => {
            let project = match load::<Input>(input)? {
                Input::Project(project) => project,
                Input::Patch(patch) => {
                    let mut controls = CONTROL_DEFAULTS.map(f64::from);
                    controls[4] = 1.0 / 6.0;
                    Project { patch, controls }
                }
            };
            encode(&project)?
        }
        "unpack" => {
            const LIMIT: usize = PATCH_LIMIT + 65536;
            let mut data = Vec::new();
            File::open(input)?
                .take((LIMIT + 1) as u64)
                .read_to_end(&mut data)?;
            if data.len() > LIMIT {
                return Err("preset exceeds size limit".into());
            }
            serde_json::to_vec_pretty(&decode(&data)?)?
        }
        _ => return Err("preset expects pack or unpack".into()),
    };
    File::create_new(output)?.write_all(&data)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use genesis_instrument::bank::factory_patch;

    #[test]
    fn edited_ecosystem_and_automation_survive_vst_preset_round_trip() {
        let patch = factory_patch(3).unwrap();
        let mut controls = CONTROL_DEFAULTS.map(f64::from);
        controls[4] = 1.0 / 6.0;
        controls[13] = 0.31;
        let mut project = Project { patch, controls };
        project.patch.name = "Rift study".into();
        project.patch.routes[0].weight *= 0.375;
        let bytes = encode(&project).unwrap();
        let reopened = decode(&bytes).unwrap();
        assert_eq!(
            serde_json::to_value(project).unwrap(),
            serde_json::to_value(reopened).unwrap()
        );
        let mut corrupt = bytes.clone();
        corrupt[HEADER + PAYLOAD + 8] ^= 32;
        assert!(decode(&corrupt).is_err());
        assert!(decode(&bytes[..bytes.len() - 1]).is_err());
    }
}
