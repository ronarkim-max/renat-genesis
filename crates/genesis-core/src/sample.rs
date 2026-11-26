//! Portable local audio assets. A content address covers every original WAV
//! byte, including the file header. Decoding and hashing are setup operations.
use serde::{de::Error as _, Deserialize, Deserializer, Serialize, Serializer};
use sha2::{Digest, Sha256};
use std::{fmt, sync::Arc};

pub const MAX_WAV_BYTES: usize = 256 * 1024;
pub const MAX_ASSET_BYTES: usize = 448 * 1024;
pub const MAX_ASSETS: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SampleId(pub [u8; 32]);

impl fmt::Display for SampleId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for byte in self.0 {
            write!(f, "{byte:02x}")?;
        }
        Ok(())
    }
}

impl Serialize for SampleId {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}
impl<'de> Deserialize<'de> for SampleId {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        if s.len() != 64 {
            return Err(D::Error::custom("invalid sample hash length"));
        }
        let mut bytes = [0; 32];
        for (dst, pair) in bytes.iter_mut().zip(s.as_bytes().chunks_exact(2)) {
            *dst =
                hex_pair(pair).ok_or_else(|| D::Error::custom("invalid lowercase sample hash"))?;
        }
        Ok(Self(bytes))
    }
}

fn hex_pair(pair: &[u8]) -> Option<u8> {
    let nibble = |c| match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        _ => None,
    };
    Some((nibble(pair[0])? << 4) | nibble(pair[1])?)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SampleError {
    Size,
    InvalidRiff,
    InvalidFormat,
    UnsupportedFormat,
    InvalidSample,
    HashMismatch,
    DuplicateAsset,
    InvalidEncoding,
    MissingAsset,
    InvalidTarget,
    InvalidRootNote,
    InvalidPatch,
}
impl fmt::Display for SampleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "sample asset: {self:?}")
    }
}
impl std::error::Error for SampleError {}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SampleAsset {
    pub sha256: SampleId,
    pub wav_hex: String,
}

#[derive(Clone)]
pub struct PreparedSample {
    pub(crate) id: SampleId,
    pub(crate) rate: u32,
    pub(crate) data: Arc<[f32]>,
}

impl SampleAsset {
    pub fn import(wav: &[u8]) -> Result<Self, SampleError> {
        decode(wav)?;
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let mut hex = String::with_capacity(wav.len() * 2);
        for &v in wav {
            hex.push(HEX[(v >> 4) as usize] as char);
            hex.push(HEX[(v & 15) as usize] as char);
        }
        Ok(Self {
            sha256: SampleId(Sha256::digest(wav).into()),
            wav_hex: hex,
        })
    }

    pub fn prepare(&self) -> Result<PreparedSample, SampleError> {
        if self.wav_hex.len() > 2 * MAX_WAV_BYTES {
            return Err(SampleError::Size);
        }
        if self.wav_hex.len() % 2 != 0 {
            return Err(SampleError::InvalidEncoding);
        }
        let wav = self
            .wav_hex
            .as_bytes()
            .chunks_exact(2)
            .map(|p| hex_pair(p).ok_or(SampleError::InvalidEncoding))
            .collect::<Result<Vec<_>, _>>()?;
        if SampleId(Sha256::digest(&wav).into()) != self.sha256 {
            return Err(SampleError::HashMismatch);
        }
        let (rate, data) = decode(&wav)?;
        Ok(PreparedSample {
            id: self.sha256,
            rate,
            data: data.into(),
        })
    }
}

pub fn prepare_assets(assets: &[SampleAsset]) -> Result<Vec<PreparedSample>, SampleError> {
    if assets.len() > MAX_ASSETS {
        return Err(SampleError::Size);
    }
    let mut bytes = 0_usize;
    let mut prepared = Vec::new();
    for asset in assets {
        bytes = bytes
            .checked_add(asset.wav_hex.len())
            .ok_or(SampleError::Size)?;
        if bytes > 2 * MAX_ASSET_BYTES {
            return Err(SampleError::Size);
        }
        if prepared
            .iter()
            .any(|s: &PreparedSample| s.id == asset.sha256)
        {
            return Err(SampleError::DuplicateAsset);
        }
        prepared.push(asset.prepare()?);
    }
    Ok(prepared)
}

fn decode(wav: &[u8]) -> Result<(u32, Vec<f32>), SampleError> {
    use SampleError::*;
    if wav.len() > MAX_WAV_BYTES {
        return Err(Size);
    }
    if wav.len() < 12 || &wav[..4] != b"RIFF" || &wav[8..12] != b"WAVE" {
        return Err(InvalidRiff);
    }
    let u32le = |b: &[u8]| u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
    let u16le = |b: &[u8]| u16::from_le_bytes([b[0], b[1]]);
    if u32le(&wav[4..8]) as usize != wav.len() - 8 {
        return Err(InvalidRiff);
    }
    let mut cursor = 12;
    let mut format = None;
    let mut data = None;
    while cursor < wav.len() {
        let header = wav.get(cursor..cursor + 8).ok_or(InvalidRiff)?;
        let len = u32le(&header[4..8]) as usize;
        cursor += 8;
        let end = cursor.checked_add(len).ok_or(InvalidRiff)?;
        let chunk = wav.get(cursor..end).ok_or(InvalidRiff)?;
        match &header[..4] {
            b"fmt " if format.replace(chunk).is_some() => return Err(InvalidFormat),
            b"data" if data.replace(chunk).is_some() => return Err(InvalidFormat),
            _ => {}
        }
        cursor = end + (len & 1);
        if cursor > wav.len() {
            return Err(InvalidRiff);
        }
    }
    let fmt = format.filter(|f| f.len() >= 16).ok_or(InvalidFormat)?;
    let data = data.ok_or(InvalidFormat)?;
    let encoding = u16le(fmt);
    let channels = u16le(&fmt[2..]) as usize;
    let rate = u32le(&fmt[4..]);
    let bits = u16le(&fmt[14..]);
    if !(8000..=192000).contains(&rate)
        || !matches!(channels, 1 | 2)
        || !matches!((encoding, bits), (1, 16 | 24 | 32) | (3, 32))
    {
        return Err(UnsupportedFormat);
    }
    let width = usize::from(bits / 8);
    let stride = channels * width;
    if usize::from(u16le(&fmt[12..])) != stride
        || u32le(&fmt[8..]) != rate * stride as u32
        || data.len() % stride != 0
        || data.len() / stride < 2
    {
        return Err(InvalidFormat);
    }
    let mut mono = Vec::with_capacity(data.len() / stride);
    for frame in data.chunks_exact(stride) {
        let mut sum = 0.0;
        for bytes in frame.chunks_exact(width) {
            let s = match (encoding, bits) {
                (1, 16) => i16::from_le_bytes([bytes[0], bytes[1]]) as f32 / 32768.0,
                (1, 24) => {
                    i32::from_le_bytes([0, bytes[0], bytes[1], bytes[2]]) as f32 / 2_147_483_648.0
                }
                (1, 32) => {
                    i32::from_le_bytes(bytes.try_into().expect("PCM32 width")) as f32
                        / 2_147_483_648.0
                }
                _ => f32::from_le_bytes(bytes.try_into().expect("float32 width")),
            };
            if !(-1.0..=1.0).contains(&s) {
                return Err(InvalidSample);
            }
            sum += s;
        }
        mono.push(sum / channels as f32);
    }
    Ok((rate, mono))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wave(kind: u16, bits: u16, channels: u16, pcm: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend(b"RIFF");
        out.extend((36 + pcm.len() as u32 + pcm.len() as u32 % 2).to_le_bytes());
        out.extend(b"WAVEfmt ");
        out.extend(16_u32.to_le_bytes());
        out.extend(kind.to_le_bytes());
        out.extend(channels.to_le_bytes());
        out.extend(32_000_u32.to_le_bytes());
        let stride = bits / 8 * channels;
        out.extend((32_000 * u32::from(stride)).to_le_bytes());
        out.extend(stride.to_le_bytes());
        out.extend(bits.to_le_bytes());
        out.extend(b"data");
        out.extend((pcm.len() as u32).to_le_bytes());
        out.extend(pcm);
        if pcm.len() % 2 != 0 {
            out.push(0);
        }
        out
    }

    #[test]
    fn decode_signed_pcm_and_stereo_float_without_changing_original() {
        for (width, pcm) in [
            (16, vec![0, 128, 0, 64]),
            (24, vec![0, 0, 128, 0, 0, 64]),
            (32, vec![0, 0, 0, 128, 0, 0, 0, 64]),
        ] {
            let wav = wave(1, width, 1, &pcm);
            let asset = SampleAsset::import(&wav).unwrap();
            assert_eq!(asset.sha256.0, <[u8; 32]>::from(Sha256::digest(&wav)));
            assert_eq!(&*asset.prepare().unwrap().data, &[-1.0, 0.5]);
        }
        let pcm: Vec<_> = [-0.25_f32, 0.75, -1.0, 0.5]
            .into_iter()
            .flat_map(|x| x.to_le_bytes())
            .collect();
        let asset = SampleAsset::import(&wave(3, 32, 2, &pcm)).unwrap();
        assert_eq!(&*asset.prepare().unwrap().data, &[0.25, -0.25]);
        let serialized = serde_json::to_vec(&asset).unwrap();
        let reload: SampleAsset = serde_json::from_slice(&serialized).unwrap();
        assert_eq!(reload.sha256, asset.sha256);
        assert_eq!(reload.wav_hex, asset.wav_hex);
    }

    #[test]
    fn reject_malformed_corrupt_and_excessive_assets() {
        let wav = wave(1, 16, 1, &[0, 0, 0, 0]);
        assert!(matches!(
            SampleAsset::import(&wav[..wav.len() - 1]),
            Err(SampleError::InvalidRiff)
        ));
        let mut bad = wav.clone();
        bad[40..44].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(matches!(
            SampleAsset::import(&bad),
            Err(SampleError::InvalidRiff)
        ));
        assert!(matches!(
            SampleAsset::import(&wave(6, 16, 1, &[0; 8])),
            Err(SampleError::UnsupportedFormat)
        ));
        let nan: Vec<_> = [f32::NAN, 0.0]
            .into_iter()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        assert!(matches!(
            SampleAsset::import(&wave(3, 32, 1, &nan)),
            Err(SampleError::InvalidSample)
        ));
        let mut asset = SampleAsset::import(&wav).unwrap();
        assert!(matches!(
            prepare_assets(&[asset.clone(), asset.clone()]),
            Err(SampleError::DuplicateAsset)
        ));
        asset.wav_hex.push_str("00");
        assert!(matches!(asset.prepare(), Err(SampleError::HashMismatch)));
        assert!(matches!(
            SampleAsset::import(&vec![0; MAX_WAV_BYTES + 1]),
            Err(SampleError::Size)
        ));
    }

    #[test]
    fn external_sample_runs_through_a_real_grain_reader_and_replays() {
        use crate::{
            dsp::{Engine, EngineError, Midi},
            ir::{compile, Edge, Genome, Graph, Node, Operator},
        };
        let pcm: Vec<_> = (0..5000).flat_map(|_| 8192_i16.to_le_bytes()).collect();
        let asset = SampleAsset::import(&wave(1, 16, 1, &pcm)).unwrap();
        let defs = [
            Operator::Pitch,
            Operator::Neighbor,
            Operator::SampleGrains {
                grain_ms: 40.0,
                asset: asset.sha256,
                root_note: 60,
            },
        ];
        let g = Genome {
            schema_version: 1,
            id: "sample-probe".into(),
            graph: Graph {
                nodes: defs
                    .into_iter()
                    .enumerate()
                    .map(|(id, operator)| Node {
                        id: id as u32,
                        version: 1,
                        operator,
                    })
                    .collect(),
                edges: vec![
                    Edge {
                        from: 0,
                        to: 2,
                        input: 0,
                    },
                    Edge {
                        from: 1,
                        to: 2,
                        input: 1,
                    },
                ],
                stereo: [2; 2],
            },
        };
        let plan = compile(&g).unwrap();
        assert!(matches!(
            Engine::new(plan.clone(), 48_000, 42),
            Err(EngineError::MissingAsset(_))
        ));
        let mut e =
            Engine::new_with_samples(plan, 48_000, 42, &[asset.prepare().unwrap()]).unwrap();
        let render = |e: &mut Engine| {
            e.handle_midi(Midi::NoteOn {
                note: 60,
                velocity: 100,
            });
            (0..8192).map(|_| e.frame(0.0)[0]).collect::<Vec<_>>()
        };
        let audio = render(&mut e);
        // Two complementary Hann windows overlap-add over a constant +0.25 PCM.
        assert!(audio.iter().all(|x| (x - 0.25 * 0.12).abs() < 3e-6));
        e.reset();
        assert_eq!(audio, render(&mut e));
    }
    #[test]
    fn native_rate_and_root_key_determine_grain_playback_pitch() {
        use crate::{
            dsp::{Engine, Midi},
            ir::{compile, Edge, Genome, Graph, Node, Operator},
        };
        let pcm: Vec<_> = (0..6400)
            .flat_map(|i| {
                let phase = std::f32::consts::TAU * 400.0 * i as f32 / 32_000.0;
                ((phase.sin() * 24_000.0) as i16).to_le_bytes()
            })
            .collect();
        let asset = SampleAsset::import(&wave(1, 16, 1, &pcm)).unwrap();
        let g = Genome {
            schema_version: 1,
            id: "grain-pitch".into(),
            graph: Graph {
                nodes: [
                    Operator::Pitch,
                    Operator::Neighbor,
                    Operator::SampleGrains {
                        grain_ms: 200.0,
                        asset: asset.sha256,
                        root_note: 69,
                    },
                ]
                .into_iter()
                .enumerate()
                .map(|(id, operator)| Node {
                    id: id as u32,
                    version: 1,
                    operator,
                })
                .collect(),
                edges: vec![
                    Edge {
                        from: 0,
                        to: 2,
                        input: 0,
                    },
                    Edge {
                        from: 1,
                        to: 2,
                        input: 1,
                    },
                ],
                stereo: [2; 2],
            },
        };
        for (note, expected) in [(69, 400.0), (81, 800.0)] {
            let mut engine = Engine::new_with_samples(
                compile(&g).unwrap(),
                48_000,
                101,
                &[asset.prepare().unwrap()],
            )
            .unwrap();
            engine.handle_midi(Midi::NoteOn {
                note,
                velocity: 100,
            });
            let x: Vec<_> = (0..4_600).map(|_| engine.frame(0.0)[0]).collect();
            let crossings: Vec<_> = x[500..]
                .windows(2)
                .enumerate()
                .filter(|(_, w)| w[0] <= 0.0 && w[1] > 0.0)
                .map(|(i, _)| i)
                .collect();
            let measured = (crossings.len() - 1) as f32 * 48_000.0
                / (crossings.last().unwrap() - crossings[0]) as f32;
            assert!(
                (measured - expected).abs() < 3.0,
                "{measured} vs {expected}"
            );
        }
    }
}
