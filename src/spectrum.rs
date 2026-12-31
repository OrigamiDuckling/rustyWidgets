//! Shared-mode Windows playback only. Samples stay in memory and never leave
//! the monitoring thread. Only 25 magnitudes reach the renderer.
use windows::{
    Win32::{Foundation::E_FAIL, Media::Audio::*, System::Com::*},
    core::*,
};
const N: usize = 2048;
pub struct Output {
    client: IAudioClient,
    capture: IAudioCaptureClient,
    channels: usize,
    rate: f32,
    ring: [f32; N],
    cursor: usize,
}
impl Output {
    pub fn start() -> Result<Self> {
        // COM is initialized on the worker. WASAPI allocates the mix format,
        // which must be freed even if shared loopback cannot start.
        unsafe {
            let dev: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let client: IAudioClient = dev
                .GetDefaultAudioEndpoint(eRender, eMultimedia)?
                .Activate(CLSCTX_ALL, None)?;
            let fmt = client.GetMixFormat()?;
            let channels = (*fmt).nChannels as usize;
            let rate = (*fmt).nSamplesPerSec as f32;
            let float = (*fmt).wFormatTag == 3
                || ((*fmt).wFormatTag == 0xfffe
                    && (*fmt).cbSize >= 22
                    && std::ptr::read_unaligned(fmt.cast::<u8>().add(24).cast::<u32>()) == 3);
            let opened = if float
                && (*fmt).wBitsPerSample == 32
                && (1..=32).contains(&channels)
                && (*fmt).nBlockAlign as usize == channels * 4
                && rate > 0.
            {
                client.Initialize(
                    AUDCLNT_SHAREMODE_SHARED,
                    AUDCLNT_STREAMFLAGS_LOOPBACK,
                    2_000_000,
                    0,
                    fmt,
                    None,
                )
            } else {
                Err(Error::from_hresult(E_FAIL))
            };
            CoTaskMemFree(Some(fmt.cast()));
            opened?;
            let capture = client.GetService()?;
            client.Start()?;
            Ok(Self {
                client,
                capture,
                channels,
                rate,
                ring: [0.; N],
                cursor: 0,
            })
        }
    }
    pub fn sample(&mut self, out: &mut [f32; 25]) -> Result<()> {
        let mut received = false;
        // GetBuffer loans interleaved frames until the matching ReleaseBuffer.
        unsafe {
            for _ in 0..64 {
                if self.capture.GetNextPacketSize()? == 0 {
                    break;
                }
                let (mut ptr, mut frames, mut flags) = (std::ptr::null_mut(), 0, 0);
                self.capture
                    .GetBuffer(&mut ptr, &mut frames, &mut flags, None, None)?;
                if frames == 0 {
                    break;
                }
                received = true;
                for i in frames.saturating_sub(N as u32)..frames {
                    let value = if ptr.is_null() || flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0
                    {
                        0.
                    } else {
                        let frame = ptr.cast::<f32>().add(i as usize * self.channels);
                        (0..self.channels)
                            .map(|k| frame.add(k).read_unaligned())
                            .sum::<f32>()
                            / self.channels as f32
                    };
                    self.ring[self.cursor] = value;
                    self.cursor = (self.cursor + 1) % N;
                }
                self.capture.ReleaseBuffer(frames)?;
            }
        }
        let mut levels = [0.; 25];
        if received {
            analyse(&self.ring, self.cursor, self.rate, &mut levels)
        }
        for (prev, new) in out.iter_mut().zip(levels) {
            *prev += (new - *prev) * if new > *prev { 0.6 } else { 0.32 };
            if *prev < 0.002 {
                *prev = 0.
            }
        }
        Ok(())
    }
}
impl Drop for Output {
    fn drop(&mut self) {
        // The client is exclusively used and stopped on its creating thread.
        unsafe {
            let _ = self.client.Stop();
        }
    }
}
fn analyse(samples: &[f32; N], cursor: usize, rate: f32, out: &mut [f32; 25]) {
    use std::f32::consts::TAU;
    let mut fft = [(0f32, 0f32); N];
    for i in 0..N {
        let j = i.reverse_bits() >> (usize::BITS - N.ilog2());
        fft[j].0 = samples[(cursor + i) % N] * (0.5 - 0.5 * (TAU * i as f32 / N as f32).cos());
    }
    for stage in 1..=N.ilog2() {
        let n = 1 << stage;
        let (si, co) = (-TAU / n as f32).sin_cos();
        for group in fft.chunks_exact_mut(n) {
            let (mut re, mut im) = (1., 0.);
            let (left, right) = group.split_at_mut(n / 2);
            for (a, b) in left.iter_mut().zip(right) {
                let (x, y) = (b.0 * re - b.1 * im, b.0 * im + b.1 * re);
                *b = (a.0 - x, a.1 - y);
                a.0 += x;
                a.1 += y;
                (re, im) = (re * co - im * si, re * si + im * co);
            }
        }
    }
    for (i, (a, b)) in fft.iter().enumerate().take(N / 2).skip(1) {
        let hz = i as f32 * rate / N as f32;
        let bin = ((hz / 25.).log2() * 25. / (18000f32 / 25.).log2()) as usize;
        if let Some(level) = out.get_mut(bin) {
            *level = level.max((1. + 0.5 * (a.hypot(*b) * 4. / N as f32).log10()).clamp(0., 1.));
        }
    }
}
#[test]
fn separates_tones() {
    let peak = |hz: f32| {
        let samples =
            std::array::from_fn(|i| (std::f32::consts::TAU * hz * i as f32 / 48000.).sin());
        let mut bars = [0.; 25];
        analyse(&samples, 0, 48000., &mut bars);
        bars.iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .unwrap()
            .0
    };
    assert!(peak(120.) + 8 < peak(4000.));
}
