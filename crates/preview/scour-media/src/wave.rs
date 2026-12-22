//! A sound's loudness along its length, from its decoded samples: the
//! loudness of each 20 ms, then the loudest of those in each stretch shown.

/// Root-mean-square loudness, a window at a time, kept as the samples come.
pub(crate) struct Peaks {
    window: usize,
    channels: usize,
    sum: f64,
    count: usize,
    values: Vec<f32>,
}

impl Peaks {
    pub(crate) fn new(rate: u32, channels: u32) -> Peaks {
        Peaks {
            window: (rate / 50).max(1) as usize,
            channels: channels.max(1) as usize,
            sum: 0.0,
            count: 0,
            values: Vec::new(),
        }
    }

    /// Samples interleaved by channel, from -1 to 1.
    pub(crate) fn push(&mut self, samples: &[f32]) {
        for frame in samples.chunks(self.channels) {
            let square: f32 = frame.iter().map(|s| s * s).sum::<f32>() / frame.len() as f32;
            self.sum += f64::from(square);
            self.count += 1;
            if self.count == self.window {
                self.close();
            }
        }
    }

    fn close(&mut self) {
        self.values
            .push((self.sum / self.count as f64).sqrt() as f32);
        (self.sum, self.count) = (0.0, 0);
    }

    /// `n` values from 0 to 1, against the loudest; `None` for no sound at all.
    pub(crate) fn finish(mut self, n: usize) -> Option<Vec<f32>> {
        if self.count > 0 {
            self.close();
        }
        let len = self.values.len();
        if len == 0 || n == 0 {
            return None;
        }
        let out: Vec<f32> = (0..n)
            .map(|i| {
                let from = (i * len / n).min(len - 1);
                let to = ((i + 1) * len / n).clamp(from + 1, len);
                self.values[from..to].iter().copied().fold(0.0, f32::max)
            })
            .collect();
        let top = out.iter().copied().fold(0.0, f32::max);
        Some(if top > 0.0 {
            out.iter().map(|v| v / top).collect()
        } else {
            out
        })
    }
}

#[cfg(test)]
mod tests {
    use super::Peaks;

    #[test]
    fn a_loud_half_and_a_quiet_half_are_drawn_so() {
        let mut p = Peaks::new(1000, 2);
        p.push(&[0.8; 2000]);
        p.push(&[0.2; 2000]);
        let w = p.finish(4).unwrap();
        assert_eq!(w.len(), 4);
        assert!((w[0] - 1.0).abs() < 1e-6 && (w[1] - 1.0).abs() < 1e-6);
        assert!((w[3] - 0.25).abs() < 1e-3, "{w:?}");
    }

    #[test]
    fn nothing_decoded_is_no_waveform() {
        assert_eq!(Peaks::new(44_100, 1).finish(64), None);
    }
}
