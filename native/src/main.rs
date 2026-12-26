use std::io::{self, Read, Write};
use wasapi::*;
fn run() -> Result<(), Box<dyn std::error::Error>> {
    let rate: usize = std::env::args().nth(1).ok_or("rate")?.parse()?;
    if ![44100, 48000, 88200, 96000, 176400, 192000].contains(&rate) {
        return Err("rate".into());
    }
    initialize_mta().ok()?;
    let device = DeviceEnumerator::new()?.get_default_device(Direction::Render)?;
    let mut client = device.get_iaudioclient()?;
    let format = [(32, 24), (24, 24), (32, 32), (16, 16)]
        .into_iter()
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
    if !(2..=4).contains(&width) || frames == 0 {
        return Err("format".into());
    }
    let mut pcm = vec![0u8; frames * 8];
    let mut out = vec![0u8; frames * width * 2];
    println!("ready {}", width * 8);
    io::stdout().flush()?;
    let mut input = io::stdin().lock();
    let mut started = false;
    while input.read_exact(&mut pcm).is_ok() {
        for (pair, buf) in pcm.chunks_exact(4).zip(out.chunks_exact_mut(width)) {
            let value = f32::from_le_bytes(pair.try_into()?).clamp(-1., 1.);
            let sample = (value * i32::MAX as f32) as i32;
            buf.copy_from_slice(&sample.to_le_bytes()[4 - width..]);
        }
        if started {
            ready.wait_for_event(1000)?;
        }
        render.write_to_device(&out, None)?;
        if !started {
            client.start_stream()?;
            started = true;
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
