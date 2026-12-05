//! The replay buffer: already-encoded video frames and raw audio, kept in RAM.
//! Old data falls off the front, so memory use stays flat no matter how long it runs.

use std::collections::VecDeque;
use std::sync::Arc;

pub const AUDIO_RATE: u32 = 48_000;
const CH: usize = 2;

/// One encoded video frame, stored as the MPEG-TS packets that carry it.
pub struct VideoFrame {
    /// Capture time on the QPC clock (seconds).
    pub time: f64,
    pub key: bool,
    pub data: Arc<Vec<u8>>,
}

#[derive(Default)]
pub struct VideoRing {
    pub frames: VecDeque<VideoFrame>,
    /// PAT + PMT packets for the current capture session (needed to read the TS back).
    pub psi: Vec<u8>,
    pub bytes: usize,
    pub max_seconds: f64,
}

impl VideoRing {
    pub fn new(max_seconds: f64) -> Self {
        Self { max_seconds, ..Default::default() }
    }

    pub fn clear(&mut self) {
        self.frames = VecDeque::new();
        self.psi.clear();
        self.bytes = 0;
    }

    pub fn push(&mut self, frame: VideoFrame) {
        self.bytes += frame.data.len();
        self.frames.push_back(frame);
        // Keep a few extra seconds so a clip can always start on a keyframe.
        let newest = self.frames.back().map(|f| f.time).unwrap_or(0.0);
        while let Some(front) = self.frames.front() {
            if newest - front.time > self.max_seconds + 3.0 {
                self.bytes -= front.data.len();
                self.frames.pop_front();
            } else {
                break;
            }
        }
    }

    pub fn seconds(&self) -> f64 {
        match (self.frames.front(), self.frames.back()) {
            (Some(a), Some(b)) => (b.time - a.time).min(self.max_seconds),
            _ => 0.0,
        }
    }
}

/// Raw stereo 16-bit audio on a timeline tied to the QPC clock.
/// Gaps (silence, device switches) are filled with zeros, so audio stays in sync with video.
pub struct AudioRing {
    /// Time of frame index 0.
    t0: Option<f64>,
    /// Frame index of `data[0]`.
    start: i64,
    data: VecDeque<i16>,
    pub max_seconds: f64,
}

impl AudioRing {
    pub fn new(max_seconds: f64) -> Self {
        Self { t0: None, start: 0, data: VecDeque::new(), max_seconds }
    }

    pub fn clear(&mut self) {
        self.t0 = None;
        self.start = 0;
        self.data = VecDeque::new();
    }

    fn end(&self) -> i64 {
        self.start + (self.data.len() / CH) as i64
    }

    /// Adds interleaved stereo samples whose first frame was captured at `time`.
    pub fn push(&mut self, time: f64, samples: &[i16]) {
        let t0 = *self.t0.get_or_insert(time);
        let max_frames = (self.max_seconds + 5.0) * AUDIO_RATE as f64;
        let expected = ((time - t0) * AUDIO_RATE as f64).round() as i64;
        let tolerance = (AUDIO_RATE / 50) as i64; // 20 ms
        let diff = expected - self.end();

        if expected < self.start || diff as f64 > max_frames {
            // Clock jumped (sleep/resume): start a fresh timeline.
            self.t0 = Some(time);
            self.start = 0;
            self.data.clear();
        } else if diff > tolerance {
            // Nothing was played for a while: fill the gap with silence.
            self.data.extend(std::iter::repeat_n(0i16, diff as usize * CH));
        } else if diff < -tolerance {
            // Device clock drifted ahead: overwrite from where this packet belongs.
            let keep = ((expected - self.start).max(0) as usize) * CH;
            self.data.truncate(keep);
        }
        self.data.extend(samples.iter().copied());

        let excess = self.data.len() / CH;
        if excess as f64 > max_frames {
            let drop = excess - max_frames as usize;
            self.data.drain(..drop * CH);
            self.start += drop as i64;
        }
    }

    /// `frames` stereo frames starting at `time`; anything not captured is silence.
    pub fn extract(&self, time: f64, frames: usize) -> Vec<i16> {
        let mut out = vec![0i16; frames * CH];
        let Some(t0) = self.t0 else { return out };
        let first = ((time - t0) * AUDIO_RATE as f64).round() as i64;
        let from = first.max(self.start);
        let to = (first + frames as i64).min(self.end());
        if from >= to {
            return out;
        }
        let src_off = ((from - self.start) as usize) * CH;
        let dst_off = ((from - first) as usize) * CH;
        let n = ((to - from) as usize) * CH;
        let (a, b) = self.data.as_slices();
        for i in 0..n {
            let si = src_off + i;
            out[dst_off + i] = if si < a.len() { a[si] } else { b[si - a.len()] };
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_gap_and_extract() {
        let mut r = AudioRing::new(10.0);
        r.push(100.0, &vec![1i16; 480 * 2]); // 10 ms at t=100
        r.push(100.5, &vec![2i16; 480 * 2]); // after a 490 ms gap
        let out = r.extract(100.0, 48000);
        assert_eq!(out[0], 1);
        assert_eq!(out[479 * 2], 1);
        assert_eq!(out[480 * 2], 0); // silence in the gap
        assert_eq!(out[24000 * 2], 2);
        // before the buffer: silence
        assert!(r.extract(99.0, 100).iter().all(|&s| s == 0));
    }

    #[test]
    fn audio_trims_old() {
        let mut r = AudioRing::new(1.0);
        for i in 0..1000 {
            r.push(i as f64 * 0.01, &vec![5i16; 480 * 2]);
        }
        assert!(r.data.len() / 2 <= (6.0 * 48000.0) as usize + 480);
        assert_eq!(r.extract(9.0, 10)[0], 5);
    }

    #[test]
    fn video_trims() {
        let mut v = VideoRing::new(2.0);
        for i in 0..600 {
            v.push(VideoFrame { time: i as f64 / 60.0, key: i % 120 == 0, data: Arc::new(vec![0; 10]) });
        }
        assert!(v.frames.len() <= 60 * 5 + 1);
        assert!(v.seconds() <= 2.0);
    }
}
