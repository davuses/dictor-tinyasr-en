use std::f32::consts::PI;
use std::sync::OnceLock;

static START_WAV: OnceLock<Vec<u8>> = OnceLock::new();
static STOP_WAV: OnceLock<Vec<u8>> = OnceLock::new();

fn build_tone_wav(freq_start: f32, freq_end: f32, duration_ms: u32, amplitude: f32) -> Vec<u8> {
    let sample_rate = 22_050_u32;
    let total_samples = ((sample_rate * duration_ms) / 1000).max(1);
    let data_bytes = total_samples * 2;
    let mut wav = Vec::with_capacity(44 + data_bytes as usize);

    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    wav.extend_from_slice(b"WAVE");
    wav.extend_from_slice(b"fmt ");
    wav.extend_from_slice(&16_u32.to_le_bytes());
    wav.extend_from_slice(&1_u16.to_le_bytes()); // PCM
    wav.extend_from_slice(&1_u16.to_le_bytes()); // mono
    wav.extend_from_slice(&sample_rate.to_le_bytes());
    wav.extend_from_slice(&(sample_rate * 2).to_le_bytes());
    wav.extend_from_slice(&2_u16.to_le_bytes());
    wav.extend_from_slice(&16_u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_bytes.to_le_bytes());

    let mut phase = 0.0_f32;
    for i in 0..total_samples {
        let t = (i as f32) / (total_samples as f32);
        let freq = freq_start + (freq_end - freq_start) * t;
        phase += 2.0 * PI * freq / (sample_rate as f32);
        // Плавная колоколообразная огибающая без щелчков
        let env = (PI * t).sin().powf(1.4);
        let s = (phase.sin() * env * amplitude).clamp(-1.0, 1.0);
        let pcm = (s * 32767.0) as i16;
        wav.extend_from_slice(&pcm.to_le_bytes());
    }
    wav
}

#[cfg(target_os = "windows")]
fn play_wav_bytes(bytes: &'static [u8]) {
    use windows::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT};
    use windows::core::PCWSTR;

    unsafe {
        let _ = PlaySoundW(
            PCWSTR(bytes.as_ptr() as *const u16),
            None,
            SND_MEMORY | SND_ASYNC | SND_NODEFAULT,
        );
    }
}

#[cfg(target_os = "macos")]
fn play_wav_bytes(bytes: &'static [u8]) {
    use std::cell::RefCell;

    use dispatch2::DispatchQueue;
    use objc2::AnyThread;
    use objc2::rc::Retained;
    use objc2_app_kit::NSSound;
    use objc2_foundation::NSData;

    // Удерживаем последний NSSound на главном потоке, чтобы воспроизведение не оборвалось при drop.
    thread_local! {
        static ACTIVE_CHIME: RefCell<Option<Retained<NSSound>>> = const { RefCell::new(None) };
    }

    DispatchQueue::main().exec_async(move || {
        let data = NSData::with_bytes(bytes);
        if let Some(sound) = NSSound::initWithData(NSSound::alloc(), &data) {
            let _ = sound.play();
            ACTIVE_CHIME.with(|slot| *slot.borrow_mut() = Some(sound));
        }
    });
}

#[cfg(target_os = "linux")]
fn play_wav_bytes(bytes: &'static [u8]) {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::thread;
    use std::time::Duration;

    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    use cpal::{FromSample, Sample, SizedSample};

    static CHIME_BUSY: AtomicBool = AtomicBool::new(false);

    if bytes.len() <= 44 {
        return;
    }
    if CHIME_BUSY
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return;
    }

    let pcm_bytes = &bytes[44..];
    let samples: Vec<f32> = pcm_bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0)
        .collect();
    if samples.is_empty() {
        CHIME_BUSY.store(false, Ordering::Release);
        return;
    }

    fn build_and_play<T>(
        device: &cpal::Device,
        config: cpal::StreamConfig,
        samples: Vec<f32>,
    ) -> Result<cpal::Stream, String>
    where
        T: SizedSample + FromSample<f32> + Sample,
    {
        let channels = config.channels.max(1) as usize;
        let out_rate = config.sample_rate.max(1) as f64;
        let in_rate = 22_050.0_f64;
        let out_frames = ((samples.len() as f64) * out_rate / in_rate).ceil() as usize;
        let cursor = AtomicUsize::new(0);

        device
            .build_output_stream(
                config,
                move |data: &mut [T], _| {
                    let mut pos = cursor.load(Ordering::Relaxed);
                    for frame in data.chunks_mut(channels) {
                        let val = if pos < out_frames {
                            let src_pos = (pos as f64) * in_rate / out_rate;
                            let i0 = (src_pos.floor() as usize).min(samples.len() - 1);
                            let i1 = (i0 + 1).min(samples.len() - 1);
                            let frac = (src_pos - src_pos.floor()) as f32;
                            samples[i0] + (samples[i1] - samples[i0]) * frac
                        } else {
                            0.0
                        };
                        let sample = T::from_sample(val);
                        for slot in frame.iter_mut() {
                            *slot = sample;
                        }
                        pos = pos.saturating_add(1);
                    }
                    cursor.store(pos, Ordering::Relaxed);
                },
                |_| {},
                None,
            )
            .map_err(|e| e.to_string())
    }

    let spawn_res = thread::Builder::new()
        .name("dictor-chime".into())
        .spawn(move || {
            let host = cpal::default_host();
            let Some(device) = host.default_output_device() else {
                CHIME_BUSY.store(false, Ordering::Release);
                return;
            };
            let Ok(supported) = device.default_output_config() else {
                CHIME_BUSY.store(false, Ordering::Release);
                return;
            };
            let fmt = supported.sample_format();
            let config = supported.config();
            let duration_ms = ((samples.len() as u64) * 1000 / 22_050).saturating_add(90);

            let stream = match fmt {
                cpal::SampleFormat::F32 => build_and_play::<f32>(&device, config, samples),
                cpal::SampleFormat::I16 => build_and_play::<i16>(&device, config, samples),
                cpal::SampleFormat::U16 => build_and_play::<u16>(&device, config, samples),
                _ => {
                    CHIME_BUSY.store(false, Ordering::Release);
                    return;
                }
            };
            if let Ok(stream) = stream
                && stream.play().is_ok()
            {
                thread::sleep(Duration::from_millis(duration_ms));
            }
            CHIME_BUSY.store(false, Ordering::Release);
        });
    if spawn_res.is_err() {
        CHIME_BUSY.store(false, Ordering::Release);
    }
}

#[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
fn play_wav_bytes(_bytes: &'static [u8]) {}

pub fn play_start(enabled: bool) {
    if !enabled {
        return;
    }
    let bytes = START_WAV.get_or_init(|| build_tone_wav(520.0, 740.0, 48, 0.14));
    play_wav_bytes(bytes);
}

pub fn play_stop(enabled: bool) {
    if !enabled {
        return;
    }
    let bytes = STOP_WAV.get_or_init(|| build_tone_wav(660.0, 460.0, 52, 0.12));
    play_wav_bytes(bytes);
}
