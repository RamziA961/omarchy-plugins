// Lists what OpenRGB's server reports, without changing anything. It
// connects to the server in fanlight's config, as the service does.
use fanlight::config;
use fanlight::openrgb::Client;

fn main() -> std::io::Result<()> {
    let config = config::load(&config::path());
    println!("OpenRGB at {}", config.openrgb);
    let mut client = Client::connect(&config.openrgb)?;
    println!("protocol {}", client.version);
    for i in 0..client.controller_count()? {
        let c = client.controller(i)?;
        println!(
            "[{i}] {} kind={} fan_light={} modes={:?} leds={}",
            c.name,
            c.kind,
            c.is_fan_light(),
            c.modes,
            c.leds
        );
        for z in &c.zones {
            println!(
                "    {} {} ({}-{})",
                z.name, z.leds_count, z.leds_min, z.leds_max
            );
        }
    }
    Ok(())
}
