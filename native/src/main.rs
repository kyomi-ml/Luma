use std::io::{self, Read, Write};
use wasapi::*;
mod direct;
mod pcm;
mod realtime;
mod wave;
fn run() -> Result<(), Box<dyn std::error::Error>> {
    let arg = std::env::args().nth(1).ok_or("rate")?;
    let source = match arg.as_str() {
        "--inspect-wav" => {
            direct::Direct::open(true)?;
            return Ok(());
        }
        "--direct" => Some(direct::Direct::open(false)?),
        _ => None,
    };
    let (rate, minimum) = match source.as_ref() {
        Some(s) => (s.wave.rate, s.wave.valid),
        None => (arg.parse()?, 0),
    };
    if !wave::RATES.contains(&rate) {
        return Err("rate".into());
    }
    initialize_mta().ok()?;
    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            // SAFETY: balances initialize_mta on the render thread after all COM objects have dropped.
            unsafe { wasapi::deinitialize() }
        }
    }
    let _apartment = Apartment;
    let device = DeviceEnumerator::new()?.get_default_device(Direction::Render)?;
    if let Some(s) = &source
        && device.get_id()? != s.device
    {
        return Err("device changed".into());
    }
    let mut client = device.get_iaudioclient()?;
    let candidates = if source.is_some() {
        [(16, 16), (24, 24), (32, 24), (32, 32)]
    } else {
        [(32, 24), (24, 24), (32, 32), (16, 16)]
    };
    let format = candidates
        .into_iter()
        .filter(|&(_, valid)| valid >= minimum as usize)
        .find_map(|(bits, valid)| {
            client
                .is_supported_exclusive_with_quirks(&WaveFormat::new(
                    bits,
                    valid,
                    SampleType::Int,
                    rate,
                    2,
                    None,
                ))
                .ok()
        })
        .ok_or("unsupported")?;
    let (_, min) = client.get_device_period()?;
    let period = client.calculate_aligned_period_near(min.max(150000), Some(128), &format)?;
    client.initialize_client(
        &format,
        Direction::Render,
        StreamMode::EventsExclusive { period_hns: period },
        None,
    )?;
    let ready = client.set_get_eventhandle()?;
    let render = client.get_audiorenderclient()?;
    let frames = client.get_available_space_in_frames()? as usize;
    let width = format.get_blockalign() as usize / 2;
    let bits = format.get_bitspersample();
    let valid = format.get_validbitspersample();
    if !matches!((bits, valid), (16, 16) | (24, 24) | (32, 24) | (32, 32))
        || width * 8 != usize::from(bits)
        || format.get_nchannels() != 2
        || format.get_samplespersec() as usize != rate
        || !(1..=rate).contains(&frames)
    {
        return Err("format".into());
    }
    let name: String = device
        .get_friendlyname()
        .unwrap_or_default()
        .chars()
        .filter(|ch| !ch.is_control())
        .take(160)
        .collect();
    println!("ready {rate} {bits} {valid} {frames} {period} {name}");
    io::stdout().flush()?;
    // Both output modes render on this thread. Never boost the process, UI,
    // command reader or library workers. Playback still works without MMCSS.
    let _audio_task = realtime::AudioTask::enter();
    if let Some(s) = source {
        return s.render(client, format, ready, render);
    }
    let mut pcm = vec![0u8; frames * 8];
    let mut out = vec![0u8; frames * width * 2];
    let mut input = io::stdin().lock();
    let mut started = false;
    while input.read_exact(&mut pcm).is_ok() {
        for (pair, buf) in pcm.chunks_exact(4).zip(out.chunks_exact_mut(width)) {
            let sample = pcm::integer(f32::from_le_bytes(pair.try_into()?), valid);
            buf.copy_from_slice(&sample.to_le_bytes()[4 - width..]);
        }
        if started {
            ready.wait_for_event(1000)?;
        }
        render.write_to_device(&out, None)?;
        if !started {
            client.start_stream()?;
            started = true;
            println!("started");
            io::stdout().flush()?;
        }
    }
    if started {
        client.stop_stream()?;
    }
    Ok(())
}
fn main() {
    if run().is_err() {
        eprintln!("unavailable");
        std::process::exit(1)
    }
}
