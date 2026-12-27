//! Single-recording transport. The path travels over the private parent pipe, never argv.
//! A closed input pipe or an expired arm window cannot leave music running in the background.
use crate::wave::{UNITY, Wave};
use std::fs::{File, OpenOptions};
use std::io::{self, BufRead, Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::path::Path;
use std::sync::mpsc::{self, TryRecvError};
use std::time::Duration;
use wasapi::*;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn line(input: &mut impl BufRead, limit: u64) -> Result<String> {
    let mut value = String::new();
    if input.take(limit).read_line(&mut value)? == 0 || !value.ends_with('\n') {
        return Err("closed".into());
    }
    value.pop();
    if value.is_empty() || value.chars().any(|c| c.is_control()) {
        return Err("invalid".into());
    }
    Ok(value)
}

pub struct Direct {
    file: File,
    pub wave: Wave,
    pub device: String,
    frame: u64,
    gain: u32,
}

impl Direct {
    pub fn open(inspect: bool) -> Result<Self> {
        let mut input = io::stdin().lock();
        let name = line(&mut input, 131072)?;
        let path = Path::new(&name);
        if !path.is_absolute()
            || !path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("wav"))
        {
            return Err("path".into());
        }
        let mut file = OpenOptions::new().read(true).share_mode(1).open(path)?;
        if !file.metadata()?.is_file() {
            return Err("file".into());
        }
        let wave = Wave::parse(&mut file)?;
        let mut device = String::new();
        let mut frame = 0;
        let mut gain = 0;
        if !inspect {
            device = line(&mut input, 4096)?;
            let ms = line(&mut input, 32)?.parse::<u64>()?;
            gain = line(&mut input, 32)?.parse::<u32>()?;
            if gain > UNITY / 4 {
                return Err("gain".into());
            }
            frame = ms.checked_mul(wave.rate as u64).ok_or("time")? / 1000;
            if frame >= wave.frames {
                frame = 0;
            }
            wave.seek(&mut file, frame)?;
        }
        println!(
            "wave {} {} {} {} {}",
            wave.rate, wave.bits, wave.valid, wave.frames, frame
        );
        io::stdout().flush()?;
        Ok(Self {
            file,
            wave,
            device,
            frame,
            gain,
        })
    }

    pub fn render(
        mut self,
        client: AudioClient,
        format: WaveFormat,
        signal: Handle,
        sink: AudioRenderClient,
    ) -> Result<()> {
        let frames = client.get_buffer_size()? as usize;
        let bits = format.get_bitspersample();
        let valid = format.get_validbitspersample();
        if !(1..=self.wave.rate).contains(&frames) || valid < self.wave.valid {
            return Err("format".into());
        }
        let src = usize::from(self.wave.bits / 4);
        let dst = usize::from(bits / 4);
        let mut input = vec![0; src * frames];
        let mut out = vec![0; dst * frames];
        let (tx, rx) = mpsc::sync_channel(32);
        std::thread::Builder::new()
            .name("control".into())
            .spawn(move || {
                let mut reader = io::stdin().lock();
                while let Ok(command) = line(&mut reader, 64) {
                    if tx.send(command).is_err() {
                        break;
                    }
                }
            })?;
        let mut playing = false;
        let mut started = false;
        let mut drain = 0;
        let mut previous = self.frame;
        let mut armed = false;
        'playback: loop {
            let command = if playing {
                match rx.try_recv() {
                    Ok(v) => Some(v),
                    Err(TryRecvError::Disconnected) => break,
                    Err(TryRecvError::Empty) => None,
                }
            } else {
                let wait = Duration::from_secs(if armed { 300 } else { 10 });
                match rx.recv_timeout(wait) {
                    Ok(v) => Some(v),
                    Err(mpsc::RecvTimeoutError::Timeout) if armed => {
                        println!("released");
                        io::stdout().flush()?;
                        break;
                    }
                    Err(_) => break,
                }
            };
            if let Some(cmd) = command {
                // Drain a bounded burst of seek/gain edits before submitting the next block.
                for cmd in std::iter::once(cmd).chain(rx.try_iter().take(31)) {
                    match cmd.as_str() {
                        "stop" => break 'playback,
                        "pause" => {
                            if playing && started {
                                client.stop_stream()?;
                                // No buffered audio at the previous level may survive a muted pause.
                                client.reset_stream()?;
                                started = false;
                            }
                            playing = false;
                        }
                        "play" => {
                            playing = true;
                            armed = true;
                        }
                        _ if cmd.starts_with("seek ") => {
                            let frame = cmd[5..].parse::<u64>()?;
                            if frame >= self.wave.frames {
                                return Err("seek".into());
                            }
                            if started {
                                if playing {
                                    client.stop_stream()?;
                                }
                                client.reset_stream()?;
                            }
                            self.wave.seek(&mut self.file, frame)?;
                            self.frame = frame;
                            started = false;
                            drain = 0;
                        }
                        _ if cmd.starts_with("gain ") => {
                            let gain = cmd[5..].parse::<u32>()?;
                            if gain > UNITY || !armed {
                                return Err("gain".into());
                            }
                            self.gain = gain;
                        }
                        _ => return Err("command".into()),
                    }
                }
                if !playing || started {
                    self.status(playing)?;
                    previous = self.frame;
                }
                if !playing {
                    continue;
                }
            }
            if started {
                signal.wait_for_event(1000)?;
            }
            // Exclusive event mode alternates two buffers. Flush the tail before releasing the device.
            if self.frame == self.wave.frames {
                if drain == 2 {
                    client.stop_stream()?;
                    println!("ended");
                    io::stdout().flush()?;
                    return Ok(());
                }
                drain += 1;
                out.fill(0);
            } else {
                let n = frames.min((self.wave.frames - self.frame) as usize);
                self.file.read_exact(&mut input[..n * src])?;
                self.wave.render(
                    &input[..n * src],
                    &mut out[..n * dst],
                    bits,
                    valid,
                    self.gain,
                )?;
                out[n * dst..].fill(0);
                self.frame += n as u64;
            }
            sink.write_to_device(&out, None)?;
            if !started {
                client.start_stream()?;
                started = true;
                self.status(true)?;
                previous = self.frame;
            } else if self.frame.abs_diff(previous) >= self.wave.rate as u64 / 6 {
                self.status(true)?;
                previous = self.frame;
            }
        }
        if playing && started {
            client.stop_stream()?;
        }
        Ok(())
    }

    fn status(&self, playing: bool) -> Result<()> {
        println!(
            "state {} {} {}",
            if playing { 1 } else { 0 },
            self.frame,
            self.gain
        );
        io::stdout().flush()?;
        Ok(())
    }
}
