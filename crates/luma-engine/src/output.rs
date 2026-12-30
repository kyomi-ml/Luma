//! The shared-mode device callback only reads a lock-free ring and converts
//! sample formats. Disk, networking, decoding, FFT and DSP stay off it.
use super::{AudioError, Frame, OutputDevice, Result};
use rtrb::{Consumer, Producer, RingBuffer};
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
};
use std::time::Instant;

#[derive(Default)]
struct Status {
    epoch: AtomicU32,
    failed: AtomicBool,
    xruns: AtomicU64,
    playing: AtomicBool,
}

#[derive(Clone, Copy)]
struct Sample {
    epoch: u32,
    pair: Frame,
}

struct Reader {
    input: Consumer<Sample>,
    status: Arc<Status>,
    epoch: u32,
    ramp: f32,
    step: f32,
    previous: Frame,
    starved: bool,
}

impl Reader {
    fn sync_epoch(&mut self) {
        let epoch = self.status.epoch.load(Ordering::Acquire);
        if epoch != self.epoch {
            self.epoch = epoch;
            self.ramp = 0.;
            self.previous = [0.; 2];
        }
    }

    fn take(&mut self) -> Frame {
        while let Ok(sample) = self.input.pop() {
            // A seek can land in the middle of a hardware callback. Compare
            // after popping so fresh samples never get dropped as stale.
            self.sync_epoch();
            if sample.epoch != self.epoch {
                continue;
            }
            self.starved = false;
            self.ramp = (self.ramp + self.step).min(1.);
            self.previous = sample.pair;
            return sample.pair.map(|v| v * self.ramp);
        }
        self.sync_epoch();
        if !self.starved && self.status.playing.load(Ordering::Relaxed) {
            self.status.xruns.fetch_add(1, Ordering::Relaxed);
        }
        self.starved = true;
        self.ramp = (self.ramp - self.step).max(0.);
        self.previous.map(|v| v * self.ramp)
    }
}

enum Sink {
    Silent {
        reader: Reader,
        tick: Instant,
        carry: f64,
    },
    #[cfg(windows)]
    Shared(cpal::Stream),
}

pub(crate) struct Output {
    pub device: OutputDevice,
    pub rate: u32,
    capacity: usize,
    producer: Producer<Sample>,
    status: Arc<Status>,
    sink: Sink,
    started: bool,
    last_underrun: u64,
    reserve: Option<(Instant, usize)>,
}

fn ring(rate: u32) -> (Producer<Sample>, Reader, usize) {
    // 36 ms normally, 72 ms after one stall, 144 ms only after repeated stalls.
    let capacity = rate as usize * 144 / 1000;
    let (producer, input) = RingBuffer::new(capacity);
    let status = Arc::<Status>::default();
    let reader = Reader {
        input,
        status,
        epoch: 0,
        ramp: 0.,
        step: 1. / (rate as f32 * 0.003),
        previous: [0.; 2],
        starved: false,
    };
    (producer, reader, capacity)
}

fn virtual_device() -> OutputDevice {
    OutputDevice {
        id: "luma.silent".into(),
        name: "Виртуальный выход".into(),
        is_default: true,
    }
}

pub(crate) fn devices(silent: Option<u32>) -> Result<Vec<OutputDevice>> {
    if silent.is_some() {
        return Ok(vec![virtual_device()]);
    }
    #[cfg(windows)]
    return platform::devices();
    #[cfg(not(windows))]
    Err(AudioError::Device)
}

impl Output {
    pub fn open(silent: Option<u32>, id: Option<&str>) -> Result<Self> {
        if let Some(rate) = silent {
            let device = virtual_device();
            if id.is_some_and(|s| s != device.id) {
                return Err(AudioError::Device);
            }
            let (producer, reader, capacity) = ring(rate);
            let status = reader.status.clone();
            return Ok(Self {
                device,
                rate,
                capacity,
                producer,
                status,
                sink: Sink::Silent {
                    reader,
                    tick: Instant::now(),
                    carry: 0.,
                },
                started: false,
                last_underrun: 0,
                reserve: None,
            });
        }
        #[cfg(windows)]
        return platform::open(id);
        #[cfg(not(windows))]
        Err(AudioError::Device)
    }

    pub fn invalidate(&mut self) {
        self.status.playing.store(false, Ordering::Relaxed);
        self.status.epoch.fetch_add(1, Ordering::Release);
    }

    pub fn advance(&mut self) {
        #[allow(irrefutable_let_patterns)]
        if let Sink::Silent {
            reader,
            tick,
            carry,
        } = &mut self.sink
        {
            let now = Instant::now();
            let elapsed = now.duration_since(*tick).as_secs_f64() * self.rate as f64 + *carry;
            *tick = now;
            *carry = elapsed.fract();
            for _ in 0..(elapsed as usize).min(self.capacity + 1) {
                reader.take();
            }
        }
    }

    /// A missed callback should not turn into a series of gaps under CPU
    /// contention. Only the producer changes watermarks. The hardware
    /// callback remains lock-free and never resizes the ring or discards PCM.
    pub fn refill(&mut self, now: Instant) -> usize {
        let mut target = self
            .reserve
            .filter(|(until, _)| now < *until)
            .map_or(self.capacity / 4, |(_, frames)| frames);
        let count = self.underruns();
        if count != self.last_underrun {
            self.last_underrun = count;
            target = (target * 2).min(self.capacity);
            self.reserve = Some((now + std::time::Duration::from_secs(8), target));
        }
        target.saturating_sub(self.pending())
    }
    fn room(&self) -> usize {
        self.producer.slots()
    }
    pub fn pending(&self) -> usize {
        self.capacity - self.room()
    }
    pub fn active(&self, active: bool) {
        self.status.playing.store(active, Ordering::Relaxed);
    }
    pub fn failed(&self) -> bool {
        self.status.failed.load(Ordering::Acquire)
    }
    pub fn underruns(&self) -> u64 {
        self.status.xruns.load(Ordering::Relaxed)
    }

    pub fn write(&mut self, frames: &[Frame]) -> Result<()> {
        if frames.is_empty() {
            return Ok(());
        }
        let epoch = self.status.epoch.load(Ordering::Relaxed);
        for &pair in frames {
            self.producer
                .push(Sample { epoch, pair })
                .map_err(|_| AudioError::Busy)?;
        }
        if !self.started {
            #[cfg(windows)]
            if let Sink::Shared(stream) = &self.sink {
                use cpal::traits::StreamTrait;
                stream.play().map_err(|_| AudioError::Device)?;
            }
            self.started = true;
        }
        Ok(())
    }
}

#[cfg(windows)]
mod platform {
    use super::*;
    use cpal::{
        Device, ErrorKind, FromSample, I24, SampleFormat, SizedSample, Stream, StreamConfig, U24,
        traits::{DeviceTrait, HostTrait},
    };

    // Keep the underlying endpoint ID from Luma 3.4 outputSound keys.
    fn describe(device: &Device, default: Option<&str>) -> Option<OutputDevice> {
        let id = device.id().ok()?.id().to_owned();
        let name = device
            .description()
            .ok()
            .map(|d| d.name().to_owned())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| "Аудиовыход".to_owned());
        let is_default = default == Some(id.as_str());
        Some(OutputDevice {
            id,
            name,
            is_default,
        })
    }

    pub(super) fn devices() -> Result<Vec<OutputDevice>> {
        let host = cpal::default_host();
        let default = host.default_output_device().and_then(|d| d.id().ok());
        let mut items: Vec<_> = host
            .output_devices()
            .map_err(|_| AudioError::Device)?
            .filter_map(|d| describe(&d, default.as_ref().map(|id| id.id())))
            .collect();
        items.sort_by(|a, b| {
            b.is_default
                .cmp(&a.is_default)
                .then_with(|| a.name.cmp(&b.name))
        });
        Ok(items)
    }

    fn build<T: SizedSample + FromSample<f32>>(
        device: &Device,
        config: StreamConfig,
        mut reader: Reader,
    ) -> Result<Stream> {
        let status = reader.status.clone();
        let channels = config.channels as usize;
        device
            .build_output_stream(
                config,
                move |data: &mut [T], _| {
                    for frame in data.chunks_exact_mut(channels) {
                        let [left, right] = reader.take();
                        if channels == 1 {
                            frame[0] = T::from_sample((left + right) * 0.5);
                        } else {
                            frame[0] = T::from_sample(left);
                            frame[1] = T::from_sample(right);
                            frame[2..].fill(T::EQUILIBRIUM);
                        }
                    }
                },
                move |err| match err.kind() {
                    ErrorKind::RealtimeDenied => {}
                    ErrorKind::Xrun => {
                        status.xruns.fetch_add(1, Ordering::Relaxed);
                    }
                    _ => status.failed.store(true, Ordering::Release),
                },
                None,
            )
            .map_err(|_| AudioError::Device)
    }

    pub(super) fn open(id: Option<&str>) -> Result<Output> {
        let host = cpal::default_host();
        let default = host.default_output_device();
        let default_id = default.as_ref().and_then(|d| d.id().ok());
        let handle = if let Some(id) = id {
            host.output_devices()
                .map_err(|_| AudioError::Device)?
                .find(|d| d.id().is_ok_and(|v| v.id() == id))
        } else {
            default
        }
        .ok_or(AudioError::Device)?;
        let device =
            describe(&handle, default_id.as_ref().map(|v| v.id())).ok_or(AudioError::Device)?;
        let supported = handle
            .default_output_config()
            .map_err(|_| AudioError::Device)?;
        let config = supported.config();
        let rate = config.sample_rate;
        if !(8000..=384000).contains(&rate) || !(1..=64).contains(&config.channels) {
            return Err(AudioError::Device);
        }
        let (producer, reader, capacity) = ring(rate);
        let status = reader.status.clone();
        let stream = match supported.sample_format() {
            SampleFormat::I8 => build::<i8>(&handle, config, reader),
            SampleFormat::I16 => build::<i16>(&handle, config, reader),
            SampleFormat::I24 => build::<I24>(&handle, config, reader),
            SampleFormat::I32 => build::<i32>(&handle, config, reader),
            SampleFormat::I64 => build::<i64>(&handle, config, reader),
            SampleFormat::U8 => build::<u8>(&handle, config, reader),
            SampleFormat::U16 => build::<u16>(&handle, config, reader),
            SampleFormat::U24 => build::<U24>(&handle, config, reader),
            SampleFormat::U32 => build::<u32>(&handle, config, reader),
            SampleFormat::U64 => build::<u64>(&handle, config, reader),
            SampleFormat::F32 => build::<f32>(&handle, config, reader),
            SampleFormat::F64 => build::<f64>(&handle, config, reader),
            _ => Err(AudioError::Device),
        }?;
        Ok(Output {
            device,
            rate,
            capacity,
            producer,
            status,
            sink: Sink::Shared(stream),
            started: false,
            last_underrun: 0,
            reserve: None,
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_real_underrun_extends_the_output_queue_then_it_drains_in_order() {
        let mut output = Output::open(Some(48000), None).unwrap();
        let now = Instant::now();
        let initial = output.refill(now);
        assert_eq!(initial, 1728);
        output.write(&vec![[0.25, 0.25]; initial]).unwrap();
        assert_eq!(output.refill(now), 0);
        output.active(true);
        #[allow(irrefutable_let_patterns)]
        if let Sink::Silent { reader, .. } = &mut output.sink {
            for _ in 0..=initial {
                reader.take();
            }
        }
        assert_eq!(output.underruns(), 1);
        assert_eq!(output.refill(now), 2 * initial);
        output.write(&vec![[0.5, 0.5]; initial + 9]).unwrap();
        assert_eq!(output.refill(now), initial - 9);
        let later = now + std::time::Duration::from_secs(9);
        assert_eq!(output.refill(later), 0);
        assert_eq!(output.pending(), initial + 9);
        #[allow(irrefutable_let_patterns)]
        if let Sink::Silent { reader, .. } = &mut output.sink {
            for _ in 0..19 {
                reader.take();
            }
        }
        assert_eq!(output.refill(later), 10);
    }
    #[test]
    fn repeated_stalls_cover_a_long_callback_then_return_to_normal() {
        let mut output = Output::open(Some(48000), None).unwrap();
        let now = Instant::now();
        let base = output.refill(now);
        output.active(true);
        for (misses, target) in [(1, base), (2, base * 2)] {
            assert_eq!(output.refill(now), target);
            output.write(&vec![[0.5; 2]; target]).unwrap();
            #[allow(irrefutable_let_patterns)]
            if let Sink::Silent { reader, .. } = &mut output.sink {
                for _ in 0..=target {
                    reader.take();
                }
            }
            assert_eq!(output.underruns(), misses);
        }
        let max = output.refill(now);
        assert_eq!(max, base * 4);
        output.write(&vec![[0.5; 2]; max]).unwrap();
        // Simulate 100 ms of missed producer time, then a late callback.
        #[allow(irrefutable_let_patterns)]
        if let Sink::Silent { reader, .. } = &mut output.sink {
            for _ in 0..4800 {
                reader.take();
            }
        }
        assert_eq!(output.underruns(), 2);
        assert_eq!(output.refill(now), 4800);
        let later = now + std::time::Duration::from_secs(8);
        // The extra 8 ms of queued music must drain without being cut.
        assert_eq!(output.refill(later), 0);
        assert_eq!(output.pending(), max - 4800);
        #[allow(irrefutable_let_patterns)]
        if let Sink::Silent { reader, .. } = &mut output.sink {
            for _ in 4800..max {
                reader.take();
            }
        }
        assert_eq!(output.refill(later), base);
        assert_eq!(output.underruns(), 2);
    }
    #[test]
    fn ring_cutover_discards_stale_samples_without_replaying_or_losing_fresh_frames() {
        let (mut output, mut reader, capacity) = ring(48000);
        for _ in 0..capacity / 2 {
            output
                .push(Sample {
                    epoch: 0,
                    pair: [1., 1.],
                })
                .ok()
                .unwrap();
        }
        reader.status.epoch.store(1, Ordering::Release);
        for _ in 0..capacity / 2 {
            output
                .push(Sample {
                    epoch: 1,
                    pair: [-1., -1.],
                })
                .ok()
                .unwrap();
        }
        for _ in 0..capacity / 2 {
            assert!(reader.take()[0] < 0.);
        }
        assert_eq!(output.slots(), capacity);
        reader.status.playing.store(true, Ordering::Relaxed);
        for _ in 0..512 {
            reader.take();
        }
        assert_eq!(reader.status.xruns.load(Ordering::Relaxed), 1);
        assert_eq!(reader.take(), [0.; 2]);
    }
}
