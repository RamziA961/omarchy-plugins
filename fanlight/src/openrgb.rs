//! A small client for OpenRGB's SDK server, the network protocol its own
//! tools use: https://gitlab.com/CalcProgrammer1/OpenRGB/-/wikis/OpenRGB-SDK-Documentation
//!
//! Only what fanlight needs is here: list the controllers, size empty zones,
//! switch to direct control, and send one color to every LED.

use crate::color::Rgb;
use std::io::{self, ErrorKind, Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

pub const DEFAULT_ADDR: &str = "127.0.0.1:6742";

/// Version 1 adds the vendor string and nothing fanlight needs beyond it.
/// Asking for it keeps the controller layout simple on any newer server.
const CLIENT_VERSION: u32 = 1;

const REQUEST_CONTROLLER_COUNT: u32 = 0;
const REQUEST_CONTROLLER_DATA: u32 = 1;
const REQUEST_PROTOCOL_VERSION: u32 = 40;
const SET_CLIENT_NAME: u32 = 50;
const DEVICE_LIST_UPDATED: u32 = 100;
const RESIZE_ZONE: u32 = 1000;
const UPDATE_LEDS: u32 = 1050;
const SET_CUSTOM_MODE: u32 = 1100;

const HEADER: usize = 16;
/// No real reply comes near this; a bigger size means a broken stream.
const MAX_PACKET: usize = 16 << 20;
const REPLY_TIMEOUT: Duration = Duration::from_secs(5);

/// OpenRGB device types whose LEDs are fan lights or sit beside them:
/// motherboard headers, coolers, and LED strips. Keyboards, mice, RAM and
/// GPUs keep their own lighting.
const FAN_KINDS: [i32; 3] = [0, 3, 4];

#[derive(Clone, Debug, PartialEq)]
pub struct Zone {
    pub name: String,
    pub leds_min: u32,
    pub leds_max: u32,
    pub leds_count: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Controller {
    pub name: String,
    pub kind: i32,
    pub modes: Vec<String>,
    pub zones: Vec<Zone>,
    pub leds: usize,
}

impl Controller {
    pub fn is_fan_light(&self) -> bool {
        FAN_KINDS.contains(&self.kind)
    }
}

/// A controller fanlight drives, and how many LEDs it was sized to.
#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    pub index: u32,
    pub name: String,
    pub leds: usize,
}

pub struct Client {
    stream: TcpStream,
    /// Bytes read but not yet taken as a whole packet. The server can send
    /// a device-list notice at any time, between or before replies.
    inbox: Vec<u8>,
    pub version: u32,
    /// Set when the server says its devices changed, so the caller rescans.
    pub devices_changed: bool,
}

impl Client {
    pub fn connect(addr: &str) -> io::Result<Client> {
        let socket = addr
            .parse()
            .map_err(|_| io::Error::new(ErrorKind::InvalidInput, "bad OpenRGB address"))?;
        let stream = TcpStream::connect_timeout(&socket, Duration::from_secs(2))?;
        // Each frame is one small packet; sending it at once is the point.
        stream.set_nodelay(true)?;
        let mut client = Client {
            stream,
            inbox: Vec::new(),
            version: 0,
            devices_changed: false,
        };
        client.send(0, REQUEST_PROTOCOL_VERSION, &CLIENT_VERSION.to_le_bytes())?;
        let reply = client.reply(REQUEST_PROTOCOL_VERSION)?;
        let server = Reader::new(&reply).u32()?;
        client.version = server.min(CLIENT_VERSION);
        client.send(0, SET_CLIENT_NAME, b"fanlight\0")?;
        Ok(client)
    }

    fn send(&mut self, device: u32, id: u32, payload: &[u8]) -> io::Result<()> {
        let mut packet = Vec::with_capacity(HEADER + payload.len());
        packet.extend_from_slice(b"ORGB");
        packet.extend_from_slice(&device.to_le_bytes());
        packet.extend_from_slice(&id.to_le_bytes());
        packet.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        packet.extend_from_slice(payload);
        self.stream.write_all(&packet)
    }

    /// Takes one whole packet out of the inbox, if one has arrived.
    fn take_packet(&mut self) -> io::Result<Option<(u32, Vec<u8>)>> {
        let Some((id, size)) = parse_header(&self.inbox)? else {
            return Ok(None);
        };
        if self.inbox.len() < HEADER + size {
            return Ok(None);
        }
        let payload = self.inbox[HEADER..HEADER + size].to_vec();
        self.inbox.drain(..HEADER + size);
        if id == DEVICE_LIST_UPDATED {
            self.devices_changed = true;
        }
        Ok(Some((id, payload)))
    }

    fn fill(&mut self) -> io::Result<()> {
        let mut buf = [0u8; 8192];
        let n = self.stream.read(&mut buf)?;
        if n == 0 {
            return Err(io::Error::new(
                ErrorKind::UnexpectedEof,
                "OpenRGB closed the connection",
            ));
        }
        self.inbox.extend_from_slice(&buf[..n]);
        Ok(())
    }

    /// Waits for the reply to a request, setting aside notices on the way.
    fn reply(&mut self, id: u32) -> io::Result<Vec<u8>> {
        let deadline = Instant::now() + REPLY_TIMEOUT;
        loop {
            while let Some((got, payload)) = self.take_packet()? {
                if got == id {
                    return Ok(payload);
                }
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(io::Error::new(ErrorKind::TimedOut, "OpenRGB didn't answer"));
            }
            self.stream.set_read_timeout(Some(left))?;
            self.fill()?;
        }
    }

    /// Reads whatever the server sent unasked, without waiting, so notices
    /// don't pile up while fanlight only writes. Returns whether the device
    /// list changed.
    pub fn poll(&mut self) -> io::Result<bool> {
        self.stream.set_nonblocking(true)?;
        let result = loop {
            match self.fill() {
                Ok(()) => continue,
                Err(e) if e.kind() == ErrorKind::WouldBlock => break Ok(()),
                Err(e) => break Err(e),
            }
        };
        self.stream.set_nonblocking(false)?;
        result?;
        while self.take_packet()?.is_some() {}
        Ok(std::mem::take(&mut self.devices_changed))
    }

    pub fn controller_count(&mut self) -> io::Result<u32> {
        self.send(0, REQUEST_CONTROLLER_COUNT, &[])?;
        Reader::new(&self.reply(REQUEST_CONTROLLER_COUNT)?).u32()
    }

    pub fn controller(&mut self, index: u32) -> io::Result<Controller> {
        self.send(index, REQUEST_CONTROLLER_DATA, &self.version.to_le_bytes())?;
        parse_controller(&self.reply(REQUEST_CONTROLLER_DATA)?, self.version)
    }

    pub fn resize_zone(&mut self, index: u32, zone: u32, size: u32) -> io::Result<()> {
        let mut payload = (zone as i32).to_le_bytes().to_vec();
        payload.extend_from_slice(&(size as i32).to_le_bytes());
        self.send(index, RESIZE_ZONE, &payload)
    }

    /// Switches to the controller's direct mode, the one meant for software
    /// that sends colors many times a second without saving them.
    pub fn set_custom_mode(&mut self, index: u32) -> io::Result<()> {
        self.send(index, SET_CUSTOM_MODE, &[])
    }

    pub fn update_leds(&mut self, index: u32, color: Rgb, leds: usize) -> io::Result<()> {
        self.send(index, UPDATE_LEDS, &leds_payload(color, leds))
    }

    /// Finds the fan-light controllers and gets each ready for direct color.
    ///
    /// A header OpenRGB has never been told the length of reports zero LEDs
    /// and shows nothing. Those zones get `zone_leds` LEDs (within what the
    /// header allows): every LED takes the same color, so LEDs beyond the
    /// real strip are simply unused. Zones already sized in OpenRGB are left
    /// as they are.
    pub fn prepare(&mut self, zone_leds: u32) -> io::Result<Vec<Target>> {
        let mut targets = Vec::new();
        for index in 0..self.controller_count()? {
            let mut controller = self.controller(index)?;
            if !controller.is_fan_light() {
                continue;
            }
            let mut resized = false;
            for (z, zone) in controller.zones.iter().enumerate() {
                if zone.leds_count == 0 && zone.leds_max > 0 {
                    let size = zone_leds.clamp(zone.leds_min.max(1), zone.leds_max);
                    self.resize_zone(index, z as u32, size)?;
                    resized = true;
                }
            }
            if resized {
                controller = self.controller(index)?;
            }
            if controller.leds == 0 {
                continue;
            }
            self.set_custom_mode(index)?;
            targets.push(Target {
                index,
                name: controller.name,
                leds: controller.leds,
            });
        }
        // The resizes above announce themselves; they're already handled.
        self.devices_changed = false;
        Ok(targets)
    }
}

fn parse_header(bytes: &[u8]) -> io::Result<Option<(u32, usize)>> {
    if bytes.len() < HEADER {
        return Ok(None);
    }
    if &bytes[..4] != b"ORGB" {
        return Err(io::Error::new(
            ErrorKind::InvalidData,
            "not an OpenRGB packet",
        ));
    }
    let id = u32::from_le_bytes(bytes[8..12].try_into().unwrap());
    let size = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    if size > MAX_PACKET {
        return Err(io::Error::new(
            ErrorKind::InvalidData,
            "OpenRGB packet too large",
        ));
    }
    Ok(Some((id, size)))
}

fn leds_payload(color: Rgb, leds: usize) -> Vec<u8> {
    let leds = leds.min(u16::MAX as usize);
    let size = 4 + 2 + 4 * leds;
    let mut payload = Vec::with_capacity(size);
    payload.extend_from_slice(&(size as u32).to_le_bytes());
    payload.extend_from_slice(&(leds as u16).to_le_bytes());
    for _ in 0..leds {
        payload.extend_from_slice(&[color.r, color.g, color.b, 0]);
    }
    payload
}

/// Reads little-endian fields, failing cleanly on a short or bad packet
/// instead of trusting the sizes inside it.
struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Reader { bytes, at: 0 }
    }

    fn take(&mut self, n: usize) -> io::Result<&'a [u8]> {
        let end = self
            .at
            .checked_add(n)
            .filter(|&end| end <= self.bytes.len());
        let end =
            end.ok_or_else(|| io::Error::new(ErrorKind::InvalidData, "OpenRGB packet cut short"))?;
        let slice = &self.bytes[self.at..end];
        self.at = end;
        Ok(slice)
    }

    fn u16(&mut self) -> io::Result<u16> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }

    fn u32(&mut self) -> io::Result<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }

    fn i32(&mut self) -> io::Result<i32> {
        Ok(self.u32()? as i32)
    }

    /// A length that counts the closing NUL, then the text.
    fn string(&mut self) -> io::Result<String> {
        let len = self.u16()? as usize;
        let raw = self.take(len)?;
        let raw = raw.strip_suffix(&[0]).unwrap_or(raw);
        Ok(String::from_utf8_lossy(raw).into_owned())
    }
}

fn parse_controller(bytes: &[u8], version: u32) -> io::Result<Controller> {
    let mut r = Reader::new(bytes);
    r.u32()?; // total size
    let kind = r.i32()?;
    let name = r.string()?;
    if version >= 1 {
        r.string()?; // vendor
    }
    for _ in 0..4 {
        r.string()?; // description, version, serial, location
    }
    let mode_count = r.u16()?;
    r.i32()?; // active mode
    let mut modes = Vec::with_capacity(mode_count as usize);
    for _ in 0..mode_count {
        modes.push(r.string()?);
        // value, flags, speed min/max, colors min/max, speed, direction, color mode
        r.take(4 * 9)?;
        let colors = r.u16()? as usize;
        r.take(4 * colors)?;
    }
    let zone_count = r.u16()?;
    let mut zones = Vec::with_capacity(zone_count as usize);
    for _ in 0..zone_count {
        let name = r.string()?;
        r.i32()?; // zone type
        let leds_min = r.u32()?;
        let leds_max = r.u32()?;
        let leds_count = r.u32()?;
        let matrix = r.u16()? as usize;
        r.take(matrix)?;
        zones.push(Zone {
            name,
            leds_min,
            leds_max,
            leds_count,
        });
    }
    let leds = r.u16()? as usize;
    Ok(Controller {
        name,
        kind,
        modes,
        zones,
        leds,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    fn string(out: &mut Vec<u8>, s: &str) {
        out.extend_from_slice(&((s.len() + 1) as u16).to_le_bytes());
        out.extend_from_slice(s.as_bytes());
        out.push(0);
    }

    /// A version 1 controller blob, laid out as OpenRGB sends it.
    fn controller_blob(name: &str, kind: i32, zone_sizes: &[u32]) -> Vec<u8> {
        let mut b = Vec::new();
        b.extend_from_slice(&0u32.to_le_bytes());
        b.extend_from_slice(&kind.to_le_bytes());
        for s in [name, "MSI", "desc", "1.0", "", "HID: /dev/hidraw0"] {
            string(&mut b, s);
        }
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&0i32.to_le_bytes());
        string(&mut b, "Direct");
        b.extend_from_slice(&[0; 36]);
        b.extend_from_slice(&0u16.to_le_bytes());
        b.extend_from_slice(&(zone_sizes.len() as u16).to_le_bytes());
        for (i, size) in zone_sizes.iter().enumerate() {
            string(&mut b, &format!("JARGB {i}"));
            b.extend_from_slice(&1i32.to_le_bytes());
            for v in [0u32, 240, *size] {
                b.extend_from_slice(&v.to_le_bytes());
            }
            b.extend_from_slice(&0u16.to_le_bytes());
        }
        let leds: u32 = zone_sizes.iter().sum();
        b.extend_from_slice(&(leds as u16).to_le_bytes());
        b
    }

    #[test]
    fn parses_a_controller_and_rejects_a_cut_one() {
        let blob = controller_blob("MSI MYSTIC LIGHT", 0, &[0, 30]);
        let c = parse_controller(&blob, 1).unwrap();
        assert_eq!(c.name, "MSI MYSTIC LIGHT");
        assert_eq!(c.modes, vec!["Direct"]);
        assert_eq!(
            c.zones[1],
            Zone {
                name: "JARGB 1".into(),
                leds_min: 0,
                leds_max: 240,
                leds_count: 30
            }
        );
        assert_eq!(c.leds, 30);
        assert!(c.is_fan_light());
        assert!(parse_controller(&blob[..blob.len() - 3], 1).is_err());
    }

    #[test]
    fn leds_payload_sizes_itself() {
        let p = leds_payload(Rgb::new(1, 2, 3), 2);
        assert_eq!(p.len(), 14);
        assert_eq!(u32::from_le_bytes(p[..4].try_into().unwrap()), 14);
        assert_eq!(&p[6..10], &[1, 2, 3, 0]);
    }

    fn packet(device: u32, id: u32, payload: &[u8]) -> Vec<u8> {
        let mut p = b"ORGB".to_vec();
        for v in [device, id, payload.len() as u32] {
            p.extend_from_slice(&v.to_le_bytes());
        }
        p.extend_from_slice(payload);
        p
    }

    /// A stand-in server with one motherboard whose two headers start empty
    /// and a keyboard that must be left alone. It records what it's asked.
    #[test]
    fn prepare_sizes_empty_zones_and_skips_keyboards() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        let log = Arc::new(Mutex::new(Vec::<(u32, u32, Vec<u8>)>::new()));
        let seen = log.clone();
        std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let mut sizes = [0u32, 0u32];
            // A notice before any reply, as a real server may send.
            s.write_all(&packet(0, DEVICE_LIST_UPDATED, &[])).unwrap();
            loop {
                let mut h = [0u8; 16];
                if s.read_exact(&mut h).is_err() {
                    return;
                }
                let dev = u32::from_le_bytes(h[4..8].try_into().unwrap());
                let id = u32::from_le_bytes(h[8..12].try_into().unwrap());
                let mut body = vec![0; u32::from_le_bytes(h[12..16].try_into().unwrap()) as usize];
                s.read_exact(&mut body).unwrap();
                seen.lock().unwrap().push((dev, id, body.clone()));
                let reply = match id {
                    REQUEST_PROTOCOL_VERSION => Some(6u32.to_le_bytes().to_vec()),
                    REQUEST_CONTROLLER_COUNT => Some(2u32.to_le_bytes().to_vec()),
                    REQUEST_CONTROLLER_DATA if dev == 0 => {
                        Some(controller_blob("MSI MYSTIC LIGHT", 0, &sizes))
                    }
                    REQUEST_CONTROLLER_DATA => Some(controller_blob("Keyboard", 5, &[84])),
                    RESIZE_ZONE => {
                        let zone = i32::from_le_bytes(body[..4].try_into().unwrap()) as usize;
                        sizes[zone] = i32::from_le_bytes(body[4..8].try_into().unwrap()) as u32;
                        None
                    }
                    _ => None,
                };
                if let Some(reply) = reply {
                    s.write_all(&packet(dev, id, &reply)).unwrap();
                }
            }
        });

        let mut client = Client::connect(&addr).unwrap();
        assert_eq!(client.version, 1);
        let targets = client.prepare(120).unwrap();
        assert_eq!(
            targets,
            vec![Target {
                index: 0,
                name: "MSI MYSTIC LIGHT".into(),
                leds: 240
            }]
        );
        client
            .update_leds(0, Rgb::new(0x7a, 0xa2, 0xf7), 240)
            .unwrap();
        drop(client);
        std::thread::sleep(Duration::from_millis(50));

        let log = log.lock().unwrap();
        let ids: Vec<(u32, u32)> = log.iter().map(|(d, i, _)| (*d, *i)).collect();
        assert!(ids.contains(&(0, RESIZE_ZONE)));
        assert!(ids.contains(&(0, SET_CUSTOM_MODE)));
        assert!(!ids.contains(&(1, SET_CUSTOM_MODE)), "keyboard left alone");
        let (_, _, leds) = log.iter().find(|(_, i, _)| *i == UPDATE_LEDS).unwrap();
        assert_eq!(&leds[6..10], &[0x7a, 0xa2, 0xf7, 0]);
    }
}
