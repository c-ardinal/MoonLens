//! Playback of synthesized speech through the default output device.
//!
//! The samples are written into a queue from any thread ([`Feed`]);
//! the device's callback plays them, and silence while the queue is
//! empty, until the feed is closed and the device has played the last of
//! the queue.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{anyhow, Context, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample, StreamConfig, StreamError};
use parking_lot::Mutex;

#[derive(Default)]
struct Queue {
    samples: Mutex<VecDeque<f32>>,
    /// Nothing more will be written.
    closed: AtomicBool,
    /// Closed and played to the end.
    done: AtomicBool,
    /// The device went away: nothing more will be played.
    lost: AtomicBool,
}

impl Queue {
    fn ended(&self) -> bool {
        self.done.load(Ordering::SeqCst) || self.lost.load(Ordering::SeqCst)
    }

    /// A stream error. Only a device that is gone ends the playback; the
    /// stream goes on after the others (an underrun and the like).
    fn failed(&self, e: &StreamError) {
        tracing::warn!("speech: output stream error: {e}");
        if matches!(e, StreamError::DeviceNotAvailable) {
            self.lost.store(true, Ordering::SeqCst);
        }
    }
}

/// Writes mono samples, at [`Feed::rate`], into a playback.
#[derive(Clone)]
pub struct Feed {
    queue: Arc<Queue>,
    rate: u32,
}

impl Feed {
    pub fn rate(&self) -> u32 {
        self.rate
    }

    pub fn push(&self, mono: &[f32]) {
        self.queue.samples.lock().extend(mono);
    }

    /// Nothing more follows: the playback ends once what was written is
    /// played.
    pub fn close(&self) {
        self.queue.closed.store(true, Ordering::SeqCst);
    }

    /// A feed that no device plays, and what was written into it.
    #[cfg(test)]
    pub fn detached(rate: u32) -> Self {
        Self {
            queue: Arc::default(),
            rate,
        }
    }

    #[cfg(test)]
    pub fn written(&self) -> (Vec<f32>, bool) {
        let samples = self.queue.samples.lock().iter().copied().collect();
        (samples, self.queue.closed.load(Ordering::SeqCst))
    }
}

/// An open output stream. Dropping it stops the sound at once.
pub struct Playback {
    queue: Arc<Queue>,
    rate: u32,
    _stream: cpal::Stream,
}

impl Playback {
    pub fn open() -> Result<Self> {
        let device = cpal::default_host()
            .default_output_device()
            .context("no output device")?;
        let config = device.default_output_config().context("no output format")?;
        let rate = config.sample_rate().0;
        let channels = usize::from(config.channels()).max(1);
        let format = config.sample_format();
        let config: StreamConfig = config.into();
        let queue = Arc::new(Queue::default());
        let stream = match format {
            SampleFormat::F32 => build::<f32>(&device, &config, channels, &queue)?,
            SampleFormat::I16 => build::<i16>(&device, &config, channels, &queue)?,
            SampleFormat::U16 => build::<u16>(&device, &config, channels, &queue)?,
            other => return Err(anyhow!("unsupported sample format {other:?}")),
        };
        stream.play()?;
        Ok(Self {
            queue,
            rate,
            _stream: stream,
        })
    }

    pub fn feed(&self) -> Feed {
        Feed {
            queue: self.queue.clone(),
            rate: self.rate,
        }
    }

    /// Everything written was played and the feed is closed, or the
    /// device is gone.
    pub fn finished(&self) -> bool {
        self.queue.ended()
    }
}

fn build<T: SizedSample + FromSample<f32>>(
    device: &cpal::Device,
    config: &StreamConfig,
    channels: usize,
    queue: &Arc<Queue>,
) -> Result<cpal::Stream> {
    let (queue, errors) = (queue.clone(), queue.clone());
    let rate = f64::from(config.sample_rate.0);
    let mut end = None;
    let stream = device.build_output_stream(
        config,
        move |data: &mut [T], info: &cpal::OutputCallbackInfo| {
            let mut samples = queue.samples.lock();
            let sound = samples.len().min(data.len() / channels);
            for frame in data.chunks_mut(channels) {
                frame.fill(T::from_sample(samples.pop_front().unwrap_or(0.0)));
            }
            let drained = samples.is_empty() && queue.closed.load(Ordering::SeqCst);
            drop(samples);
            let at = info.timestamp();
            let heard = played(&mut end, drained, at.callback, || {
                let length = Duration::from_secs_f64(sound as f64 / rate);
                at.playback.add(length).unwrap_or(at.playback)
            });
            if heard {
                queue.done.store(true, Ordering::SeqCst);
            }
        },
        move |e| errors.failed(&e),
        None,
    )?;
    Ok(stream)
}

/// The device has played the last of the sound: the queue ran dry
/// (`drained`) in an earlier callback, and the device's clock (`now`) has
/// passed the end of what that callback wrote (`ends`, kept in `end`).
/// An empty queue alone is not enough: its last samples may still wait in
/// the device's buffer.
fn played<I: Ord + Copy>(
    end: &mut Option<I>,
    drained: bool,
    now: I,
    ends: impl FnOnce() -> I,
) -> bool {
    if !drained {
        *end = None;
        return false;
    }
    match *end {
        Some(end) => now >= end,
        None => {
            *end = Some(ends());
            false
        }
    }
}

/// `input` at `from` Hz -> at `to` Hz, by linear interpolation.
pub fn resample(input: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to || input.is_empty() || from == 0 || to == 0 {
        return input.to_vec();
    }
    let count = (input.len() as u64 * u64::from(to) / u64::from(from)) as usize;
    (0..count)
        .map(|i| {
            let at = i as f64 * f64::from(from) / f64::from(to);
            let k = at as usize;
            let frac = (at - k as f64) as f32;
            let a = input[k];
            let b = input.get(k + 1).copied().unwrap_or(a);
            a + (b - a) * frac
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resample_keeps_the_length_in_time() {
        let input = vec![0.0; 24_000];
        assert_eq!(resample(&input, 24_000, 48_000).len(), 48_000);
        assert_eq!(resample(&input, 24_000, 44_100).len(), 44_100);
        assert_eq!(resample(&input, 24_000, 24_000).len(), 24_000);
    }

    #[test]
    fn the_playback_ends_once_the_device_has_played_the_last_buffer() {
        let mut end = None;
        // Sound still queued.
        assert!(!played(&mut end, false, 0, || unreachable!()));
        // The last samples go to the device; they end at 30.
        assert!(!played(&mut end, true, 10, || 30));
        assert!(!played(&mut end, true, 20, || unreachable!()));
        assert!(played(&mut end, true, 30, || unreachable!()));
    }

    #[test]
    fn a_lost_device_ends_the_playback() {
        let queue = Queue::default();
        queue.failed(&StreamError::BackendSpecific {
            err: cpal::BackendSpecificError {
                description: "underrun".into(),
            },
        });
        assert!(!queue.ended());
        queue.failed(&StreamError::DeviceNotAvailable);
        assert!(queue.ended());
    }

    #[test]
    fn resample_interpolates_between_samples() {
        assert_eq!(resample(&[0.0, 1.0], 1, 2), [0.0, 0.5, 1.0, 1.0]);
    }
}
