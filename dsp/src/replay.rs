use std::collections::VecDeque;
use std::sync::Arc;

const PKT: usize = 188;

/// Keeps the last seconds of an MPEG-TS stream in memory, cut at key frames, so a clip starts on a
/// clean picture and nothing is written to the disk until the user asks for it.
pub struct ReplayBuffer {
    max_secs: f64,
    chunks: VecDeque<(f64, Arc<Vec<u8>>)>,
    cur: Vec<u8>,
    cur_t: f64,
    partial: Vec<u8>,
    pat: Vec<u8>,
    pmt: Vec<u8>,
    pmt_pid: u16,
    video_pid: u16,
    started: bool,
    bytes: usize,
}
impl ReplayBuffer {
    pub fn new(max_secs: f64) -> Self {
        ReplayBuffer {
            max_secs,
            chunks: VecDeque::new(),
            cur: Vec::new(),
            cur_t: 0.0,
            partial: Vec::new(),
            pat: Vec::new(),
            pmt: Vec::new(),
            pmt_pid: 0x1FFF,
            video_pid: 0x1FFF,
            started: false,
            bytes: 0,
        }
    }
    pub fn set_max(&mut self, secs: f64) {
        self.max_secs = secs;
    }
    pub fn bytes(&self) -> usize {
        self.bytes + self.cur.len()
    }
    pub fn seconds(&self, now: f64) -> f64 {
        match self.chunks.front() {
            Some((t, _)) => now - t,
            None if self.started => now - self.cur_t,
            None => 0.0,
        }
    }

    fn on_tables(&mut self, pid: u16, p: &[u8]) {
        let start = p[1] & 0x40 != 0;
        if !start {
            return;
        }
        let mut o = 4;
        if p[3] & 0x20 != 0 {
            o += 1 + p[4] as usize;
        }
        if o >= PKT {
            return;
        }
        o += 1 + p[o] as usize; // pointer field
        if o + 12 >= PKT {
            return;
        }
        let len = (((p[o + 1] & 0x0F) as usize) << 8 | p[o + 2] as usize).min(PKT - o - 3);
        let end = (o + 3 + len).saturating_sub(4);
        if pid == 0 {
            self.pat = p.to_vec();
            let mut i = o + 8;
            while i + 4 <= end {
                let prog = (p[i] as u16) << 8 | p[i + 1] as u16;
                if prog != 0 {
                    self.pmt_pid = ((p[i + 2] & 0x1F) as u16) << 8 | p[i + 3] as u16;
                }
                i += 4;
            }
        } else {
            self.pmt = p.to_vec();
            let info = ((p[o + 10] & 0x0F) as usize) << 8 | p[o + 11] as usize;
            let mut i = o + 12 + info;
            while i + 5 <= end {
                let ty = p[i];
                let es = ((p[i + 1] & 0x1F) as u16) << 8 | p[i + 2] as u16;
                if matches!(ty, 0x1B | 0x24 | 0x10 | 0x06) && self.video_pid == 0x1FFF {
                    self.video_pid = es;
                }
                i += 5 + (((p[i + 3] & 0x0F) as usize) << 8 | p[i + 4] as usize);
            }
        }
    }

    /// Feed bytes as they come from the encoder. `now` is any steady clock in seconds.
    pub fn feed(&mut self, data: &[u8], now: f64) {
        self.partial.extend_from_slice(data);
        let mut buf = std::mem::take(&mut self.partial);
        let mut i = 0;
        while i + PKT <= buf.len() {
            if buf[i] != 0x47 {
                i += 1;
                continue;
            }
            let p: [u8; PKT] = buf[i..i + PKT].try_into().unwrap();
            i += PKT;
            let pid = ((p[1] & 0x1F) as u16) << 8 | p[2] as u16;
            if pid == 0 || pid == self.pmt_pid {
                self.on_tables(pid, &p);
                if self.started {
                    self.cur.extend_from_slice(&p);
                }
                continue;
            }
            let key = pid == self.video_pid && p[1] & 0x40 != 0 && p[3] & 0x20 != 0 && p[4] > 0 && p[5] & 0x40 != 0;
            if key {
                if self.started {
                    let done = std::mem::take(&mut self.cur);
                    self.bytes += done.len();
                    self.cur = Vec::with_capacity(done.len() + done.len() / 8);
                    self.chunks.push_back((self.cur_t, Arc::new(done)));
                }
                self.started = true;
                self.cur_t = now;
                self.cur.extend_from_slice(&self.pat);
                self.cur.extend_from_slice(&self.pmt);
                self.evict(now);
            }
            if self.started {
                self.cur.extend_from_slice(&p);
            }
        }
        buf.drain(..i);
        self.partial = buf;
    }

    fn evict(&mut self, now: f64) {
        while self.chunks.len() >= 2 && self.chunks[1].0 <= now - self.max_secs {
            if let Some((_, c)) = self.chunks.pop_front() {
                self.bytes -= c.len();
            }
        }
    }

    /// The last `secs` seconds. Cheap: the finished parts are shared, not copied.
    pub fn snapshot(&self, secs: f64, now: f64) -> (f64, Vec<Arc<Vec<u8>>>) {
        let from = now - secs;
        let mut start = 0;
        for (i, (t, _)) in self.chunks.iter().enumerate() {
            if *t <= from {
                start = i;
            }
        }
        let mut out: Vec<Arc<Vec<u8>>> = self.chunks.iter().skip(start).map(|c| c.1.clone()).collect();
        let t0 = self.chunks.get(start).map(|c| c.0).unwrap_or(self.cur_t);
        if !self.cur.is_empty() {
            out.push(Arc::new(self.cur.clone()));
        }
        if out.is_empty() {
            return (0.0, out);
        }
        (now - t0, out)
    }

    /// Bytes of a packet that has not arrived completely yet.
    pub fn unfinished(&self) -> &[u8] {
        &self.partial
    }
    pub fn started(&self) -> bool {
        self.started
    }

    pub fn clear(&mut self) {
        let m = self.max_secs;
        *self = ReplayBuffer::new(m);
    }
}
