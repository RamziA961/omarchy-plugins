// Lists what OpenRGB's server reports, without changing anything.
use fanlight::openrgb::{Client, DEFAULT_ADDR};

fn main() -> std::io::Result<()> {
    let mut client = Client::connect(DEFAULT_ADDR)?;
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
