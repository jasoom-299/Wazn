//! The sound board: short sounds that friends hear through the microphone.
//! Every sound is converted once, when it is added, so that pressing its key plays it at once.
use crate::config::Sound;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Longest sound, in seconds.
pub const MOST: f32 = 60.0;
const RATE: usize = 48_000;

fn dir() -> PathBuf {
    let d = crate::config::data_dir().join("sounds");
    let _ = std::fs::create_dir_all(&d);
    d
}
fn file(id: &str) -> Option<PathBuf> {
    // ids are made here and hold only letters and digits; anything else did not come from us
    (!id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric())).then(|| dir().join(format!("{id}.pcm")))
}

/// Recently used sounds stay in memory.
#[derive(Default)]
pub struct Board {
    near: Mutex<HashMap<String, Arc<Vec<i16>>>>,
}
impl Board {
    pub fn load(&self, id: &str) -> Option<Arc<Vec<i16>>> {
        if let Some(p) = self.near.lock().unwrap().get(id) {
            return Some(p.clone());
        }
        let b = std::fs::read(file(id)?).ok()?;
        let pcm: Arc<Vec<i16>> = Arc::new(b.chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]])).collect());
        let mut near = self.near.lock().unwrap();
        // about 40 MB at most
        if near.values().map(|v| v.len() * 2).sum::<usize>() + b.len() > 40 << 20 {
            near.clear();
        }
        near.insert(id.into(), pcm.clone());
        Some(pcm)
    }
    pub fn remove(&self, id: &str) {
        self.near.lock().unwrap().remove(id);
        if let Some(f) = file(id) {
            let _ = std::fs::remove_file(f);
        }
    }
}

/// Reads any common sound (or the sound of a video), evens out its loudness and keeps a copy.
pub fn add(src: &Path) -> Result<Sound, String> {
    let raw = crate::clips::decode(src, MOST)?;
    let mut x: Vec<f32> = raw.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).map(|v| if v.is_finite() { v } else { 0.0 }).collect();
    level(&mut x);
    if x.len() < RATE / 50 {
        return Err("empty".into());
    }
    use std::hash::{BuildHasher, Hasher};
    let id = format!("s{:x}", std::collections::hash_map::RandomState::new().build_hasher().finish());
    let b: Vec<u8> = x.iter().flat_map(|v| ((v * 32767.0).round().clamp(-32768.0, 32767.0) as i16).to_le_bytes()).collect();
    std::fs::write(file(&id).ok_or("id")?, b).map_err(|e| e.to_string())?;
    let name: String = src.file_stem().unwrap_or_default().to_string_lossy().chars().take(40).collect();
    Ok(Sound { id, name, secs: (x.len() / 2) as f32 / RATE as f32, ..Default::default() })
}

/// Cuts silence off both ends and brings every sound to a similar loudness, so that none of them
/// jumps out of the row. `x` is stereo.
fn level(x: &mut Vec<f32>) {
    let loud = |f: &[f32]| f.iter().any(|v| v.abs() > 0.004);
    let Some(a) = x.chunks_exact(2).position(loud) else {
        x.clear();
        return;
    };
    let z = x.chunks_exact(2).rposition(loud).unwrap_or(0);
    // a breath of room before and after
    let (a, z) = (a.saturating_sub(RATE / 100), (z + RATE / 10).min(x.len() / 2));
    x.truncate(z * 2);
    x.drain(..a * 2);
    // loudness of the loud half of its 50 ms pieces
    let mut e: Vec<f32> = x.chunks(RATE / 10).map(wazn_dsp::rms).collect();
    e.sort_by(|a, b| b.total_cmp(a));
    let n = (e.len() / 2).max(1);
    let r = (e[..n].iter().map(|v| v * v).sum::<f32>() / n as f32).sqrt().max(1e-5);
    let g = (0.14 / r).min(0.89 / wazn_dsp::peak(x).max(1e-5)).min(20.0);
    let len = x.len();
    for (i, v) in x.iter_mut().enumerate() {
        // no click at the cut
        let edge = (i.min(len - 1 - i) as f32 / 480.0).min(1.0);
        *v *= g * edge;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sounds_end_up_alike() {
        let make = |amp: f32| {
            let mut x = vec![0.0f32; RATE]; // half a second of silence
            x.extend((0..RATE * 2).map(|i| ((i / 2) as f32 * 0.06).sin() * amp));
            x.extend(vec![0.0f32; RATE * 2]);
            level(&mut x);
            x
        };
        let (a, b) = (make(0.02), make(0.9));
        let (ra, rb) = (wazn_dsp::rms(&a), wazn_dsp::rms(&b));
        assert!((ra / rb - 1.0).abs() < 0.05 && wazn_dsp::peak(&b) <= 0.9, "{ra} {rb}");
        // the silence around it is gone: 1 s of sound and a tenth of room
        assert!((a.len() as f32 / 2.0 / RATE as f32 - 1.11).abs() < 0.02, "{}", a.len());
        let mut q = vec![0.0; 1000];
        level(&mut q);
        assert!(q.is_empty());
        assert!(file("../x").is_none() && file("").is_none() && file("s1f").is_some());
    }
}
