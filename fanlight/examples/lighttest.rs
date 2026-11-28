// Lights the fans blue, red, a red-to-blue fade, then off, to check the
// whole path to the hardware by eye.
use fanlight::color::{BLACK, Rgb};
use fanlight::config;
use fanlight::openrgb::Client;
use std::time::{Duration, Instant};

fn hold(
    client: &mut Client,
    targets: &[fanlight::openrgb::Target],
    secs: f64,
    color: impl Fn(f64) -> Rgb,
) -> std::io::Result<()> {
    let start = Instant::now();
    let mut frames = 0;
    while start.elapsed().as_secs_f64() < secs {
        let c = color(start.elapsed().as_secs_f64() / secs);
        for t in targets {
            client.update_leds(t.index, c, t.leds)?;
        }
        client.poll()?;
        frames += 1;
        std::thread::sleep(Duration::from_millis(33));
    }
    println!("  {frames} frames");
    Ok(())
}

fn main() -> std::io::Result<()> {
    // The server and LED count from fanlight's config, as the service uses.
    let config = config::load(&config::path());
    let mut client = Client::connect(&config.openrgb)?;
    let targets = client.prepare(config.leds)?;
    println!("targets: {targets:?}");
    let blue = Rgb::new(0x7a, 0xa2, 0xf7);
    let red = Rgb::new(0xf7, 0x76, 0x8e);
    println!("blue");
    hold(&mut client, &targets, 4.0, |_| blue)?;
    println!("red");
    hold(&mut client, &targets, 4.0, |_| red)?;
    println!("fade red -> blue");
    hold(&mut client, &targets, 4.0, |t| red.mix(blue, t))?;
    println!("off");
    hold(&mut client, &targets, 0.5, |_| BLACK)?;
    let c = client.controller(targets[0].index)?;
    println!(
        "zones now: {:?}",
        c.zones
            .iter()
            .map(|z| (&z.name, z.leds_count))
            .collect::<Vec<_>>()
    );
    Ok(())
}
