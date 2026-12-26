//! The strong network rests while nobody speaks. That must save work, and must not cost a word.
use wazn_dsp::{ai::*, cfg::*, *};

fn speech() -> Vec<f32> {
    let p = format!("{}/../vendor/DeepFilterNet/assets/clean_freesound_33711.wav", env!("CARGO_MANIFEST_DIR"));
    hound::WavReader::open(p).unwrap().samples::<i16>().map(|x| x.unwrap() as f32 / 32768.0).collect()
}

struct Noise(u32);
impl Noise {
    fn next(&mut self, g: f32) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 as f32 / u32::MAX as f32 * 2.0 - 1.0) * g
    }
}

/// The first seconds, while it still learns how loud the room is, are not counted.
const LEARN: usize = 6 * 100;

/// Returns the cleaned sound and the share of the time the network rested.
fn clean(x: &[f32], awake: bool) -> (Vec<f32>, f32) {
    let c = AiCfg { on: true, mode: "ultra".into(), strength: 95.0 };
    let mut n = Isolator::default();
    loop {
        let mut w = x[..BLOCK].to_vec();
        n.process(&c, &mut w);
        if !n.loading() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    if awake {
        n.stay_awake();
    }
    let mut y = x.to_vec();
    let mut rest = 0;
    for (i, b) in y.chunks_exact_mut(BLOCK).enumerate() {
        n.process(&c, b);
        rest += (i >= LEARN && n.asleep()) as usize;
    }
    (y, rest as f32 / (x.len() / BLOCK - LEARN) as f32)
}

#[test]
fn silence_is_cheap() {
    let (sp, mut nz) = (speech(), Noise(1));
    let s = 48000;
    let room: Vec<f32> = (0..s * 20).map(|_| nz.next(0.002)).collect();
    let call: Vec<f32> = (0..s * 36).map(|i| if (i / s) % 6 == 2 { sp[i % sp.len()] } else { 0.0 } + nz.next(0.002)).collect();
    let talk: Vec<f32> = (0..s * 15).map(|i| sp[i % sp.len()] + nz.next(0.002)).collect();
    let (room, call, talk) = (clean(&room, false).1, clean(&call, false).1, clean(&talk, false).1);
    println!("rests {:.0}% of a quiet room, {:.0}% of a call, {:.0}% of nonstop speech", room * 100.0, call * 100.0, talk * 100.0);
    assert!(room > 0.95 && call > 0.45 && talk < 0.3);
}

#[test]
fn no_word_loses_its_start() {
    let (sp, mut nz) = (speech(), Noise(7));
    let e: Vec<f32> = sp.chunks(480).map(rms).collect();
    let mut starts: Vec<usize> = vec![];
    for i in 12..e.len() - 60 {
        if e[i] > 0.008 && e[i - 8..i].iter().all(|v| *v < 0.007) && starts.last().map(|l| i - l > 40).unwrap_or(true) {
            starts.push(i);
        }
    }
    assert!(starts.len() > 5);
    for (name, noise, gain) in [("normal voice", 0.002, 1.0), ("soft voice", 0.002, 0.2), ("noisy room", 0.012, 1.0)] {
        // three seconds of room, then a word, again and again
        let mut x: Vec<f32> = (0..48000 * 4).map(|_| nz.next(noise)).collect();
        let mut at = vec![];
        for o in &starts {
            let a = o * 480 - 4800;
            x.extend((0..48000 * 3).map(|_| nz.next(noise)));
            at.push(x.len() + 4800);
            x.extend((0..38400).map(|i| sp[a + i] * gain * (i as f32 / 480.0).min(1.0) + nz.next(noise)));
        }
        x.truncate(x.len() / BLOCK * BLOCK);
        x.extend(vec![0.0; 4800]);
        let ((full, _), (ours, rest)) = (clean(&x, true), clean(&x, false));
        let mut diff: Vec<f32> = at
            .iter()
            .map(|t| {
                let r = t + 1440..t + 1440 + 4800; // the first tenth of a second of the word
                lin_to_db(rms(&ours[r.clone()]) / rms(&full[r]).max(1e-5))
            })
            .collect();
        diff.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!("{name}: rested {:.0}%, word starts {:+.1} dB in the middle, {:+.1} dB at worst", rest * 100.0, diff[diff.len() / 2], diff[0]);
        assert!(rest > 0.3 && diff[diff.len() / 2] > -1.0 && diff[0] > -4.0, "{diff:?}");
    }
}
