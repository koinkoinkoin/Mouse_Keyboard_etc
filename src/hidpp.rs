//! Logitech HID++ 2.0 over long reports.

use crate::hid::{self, Link};
use anyhow::{anyhow, bail, Result};
use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

pub const LOGITECH: u16 = 0x046D;
const LONG: u8 = 0x11;
const SHORT: u8 = 0x10;
/// Non-zero tag that separates our replies from notifications and other software.
const SW_ID: u8 = 0x0B;

pub mod feature {
    pub const ROOT: u16 = 0x0000;
    pub const FIRMWARE: u16 = 0x0003;
    pub const NAME: u16 = 0x0005;
    pub const BATTERY: u16 = 0x1004;
    pub const CHANGE_HOST: u16 = 0x1814;
    pub const HOSTS_INFO: u16 = 0x1815;
    pub const HAPTIC: u16 = 0x19B0;
    pub const FORCE_BUTTON: u16 = 0x19C0;
    pub const BUTTONS: u16 = 0x1B04;
    pub const WIRELESS_STATUS: u16 = 0x1D4B;
    pub const SMART_SHIFT: u16 = 0x2111;
    pub const HIRES_WHEEL: u16 = 0x2121;
    pub const THUMB_WHEEL: u16 = 0x2150;
    pub const DPI: u16 = 0x2201;
}

/// An unsolicited message: feature index, event number, payload.
#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    pub index: u8,
    pub event: u8,
    pub data: [u8; 16],
}

pub struct Hidpp {
    long: Box<dyn Link>,
    short: Option<Box<dyn Link>>,
    dev: u8,
    features: HashMap<u16, u8>,
    events: VecDeque<Event>,
    pub via_receiver: bool,
}

impl Hidpp {
    pub fn new(long: Box<dyn Link>, short: Option<Box<dyn Link>>, dev: u8, via_receiver: bool) -> Self {
        let features = HashMap::from([(feature::ROOT, 0)]);
        Self { long, short, dev, features, events: VecDeque::new(), via_receiver }
    }

    /// Feature index on this device, or None when it is not supported.
    pub fn index(&mut self, id: u16) -> Result<Option<u8>> {
        if let Some(&i) = self.features.get(&id) {
            return Ok((i != 0 || id == 0).then_some(i));
        }
        let r = self.raw(0, 0, &id.to_be_bytes())?;
        self.features.insert(id, r[0]);
        Ok((r[0] != 0).then_some(r[0]))
    }

    pub fn has(&mut self, id: u16) -> bool {
        matches!(self.index(id), Ok(Some(_)))
    }

    pub fn call(&mut self, id: u16, func: u8, params: &[u8]) -> Result<[u8; 16]> {
        let i = self.index(id)?.ok_or_else(|| anyhow!("feature {id:04X} not supported"))?;
        self.raw(i, func, params)
    }

    /// Send without waiting: used when the device disconnects instead of answering.
    pub fn send_only(&mut self, id: u16, func: u8, params: &[u8]) -> Result<()> {
        let i = self.index(id)?.ok_or_else(|| anyhow!("feature {id:04X} not supported"))?;
        self.write(i, func, params)
    }

    fn write(&mut self, index: u8, func: u8, params: &[u8]) -> Result<()> {
        let mut m = [0u8; 20];
        m[..4].copy_from_slice(&[LONG, self.dev, index, func << 4 | SW_ID]);
        m[4..4 + params.len()].copy_from_slice(params);
        self.long.write(&m)
    }

    fn raw(&mut self, index: u8, func: u8, params: &[u8]) -> Result<[u8; 16]> {
        self.write(index, func, params)?;
        let tag = func << 4 | SW_ID;
        let deadline = Instant::now() + Duration::from_millis(1200);
        let mut buf = [0u8; 64];
        while Instant::now() < deadline {
            let n = self.long.read(&mut buf, 20)?;
            if n >= 7 && buf[0] == LONG && buf[1] == self.dev {
                if buf[2] == index && buf[3] == tag {
                    return Ok(buf[4..20].try_into().unwrap());
                }
                if buf[2] == 0xFF && buf[3] == index && buf[4] == tag {
                    bail!("mouse refused the request (code {})", buf[5]);
                }
                self.queue(&buf);
            }
            if let Some(short) = &mut self.short {
                let n = short.read(&mut buf, 0)?;
                // The receiver itself answers when the device is asleep or out of range.
                if n >= 6 && buf[0] == SHORT && buf[1] == self.dev && buf[2] == 0x8F && buf[3] == index && buf[4] == tag {
                    bail!("mouse is asleep or out of range");
                }
            }
        }
        bail!("mouse did not answer")
    }

    fn queue(&mut self, buf: &[u8]) {
        if buf[3] & 0x0F == 0 && self.events.len() < 256 {
            self.events.push_back(Event {
                index: buf[2],
                event: buf[3] >> 4,
                data: buf[4..20].try_into().unwrap(),
            });
        }
    }

    /// Next notification, waiting up to `timeout_ms`.
    pub fn poll(&mut self, timeout_ms: i32) -> Result<Option<Event>> {
        if let Some(e) = self.events.pop_front() {
            return Ok(Some(e));
        }
        let mut buf = [0u8; 64];
        let n = self.long.read(&mut buf, timeout_ms)?;
        if n >= 7 && buf[0] == LONG && buf[1] == self.dev {
            self.queue(&buf);
        }
        if let Some(short) = &mut self.short {
            short.read(&mut buf, 0)?; // keep the queue from filling up
        }
        Ok(self.events.pop_front())
    }

    pub fn ping(&mut self) -> Result<()> {
        self.raw(0, 1, &[0, 0, 0x5A]).map(|_| ())
    }

    pub fn name(&mut self) -> Result<String> {
        let len = self.call(feature::NAME, 0, &[])?[0] as usize;
        let mut out = Vec::new();
        while out.len() < len {
            let part = self.call(feature::NAME, 1, &[out.len() as u8])?;
            out.extend_from_slice(&part[..16.min(len - out.len())]);
        }
        Ok(String::from_utf8_lossy(&out).trim_end_matches('\0').to_string())
    }
}

/// Find an MX Master mouse, on a receiver or directly over Bluetooth.
pub fn find_mouse() -> Result<Option<(Hidpp, String)>> {
    let all = hid::enumerate(LOGITECH)?;
    let mut fallback = None;
    for info in &all {
        let receiver = info.usage_page == 0xFF00 && info.usage == 2;
        let direct = info.usage_page == 0xFF43 && info.usage & 0xFF == 2;
        if !receiver && !direct {
            continue;
        }
        let slots: Vec<u8> = if receiver { (1..=6).collect() } else { vec![0xFF] };
        for dev in slots {
            let Ok(long) = hid::open(info) else { break };
            let short = all
                .iter()
                .find(|s| s.pid == info.pid && s.interface == info.interface && s.usage_page == info.usage_page && s.usage == info.usage - 1)
                .and_then(|s| hid::open(s).ok());
            let mut h = Hidpp::new(long, short, dev, receiver);
            if h.ping().is_err() {
                continue;
            }
            let Ok(name) = h.name() else { continue };
            if name.contains("MX Master 4") {
                return Ok(Some((h, name)));
            }
            if name.contains("MX Master") && fallback.is_none() {
                fallback = Some((h, name));
            }
        }
    }
    Ok(fallback)
}

/// Decode the DPI list: plain values, or `start, 0xE000 | step, end` ranges.
pub fn parse_dpi_range(r: &[u8]) -> Option<(u16, u16, u16)> {
    let v: Vec<u16> = r
        .chunks_exact(2)
        .map(|c| u16::from_be_bytes([c[0], c[1]]))
        .take_while(|&v| v != 0)
        .collect();
    let step = v.iter().find(|&&x| x >= 0xE000).map(|x| x - 0xE000).filter(|&s| s > 0).unwrap_or(50);
    let plain = v.iter().copied().filter(|&x| x < 0xE000);
    Some((plain.clone().min()?, plain.max()?, step))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dpi_range() {
        assert_eq!(parse_dpi_range(&[0, 200, 0xE0, 50, 0x1F, 0x40, 0, 0]), Some((200, 8000, 50)));
        assert_eq!(parse_dpi_range(&[0, 0]), None);
    }
}
