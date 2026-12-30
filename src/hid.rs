//! Thin layer over hidapi so the protocol code can also run against simulated devices.

use anyhow::{anyhow, Result};
use std::sync::Mutex;

/// A bidirectional HID channel. The first byte of a written buffer is the report id.
pub trait Link: Send {
    fn write(&mut self, data: &[u8]) -> Result<()>;
    /// Returns the number of bytes read, 0 on timeout.
    fn read(&mut self, buf: &mut [u8], timeout_ms: i32) -> Result<usize>;
}

struct HidLink(hidapi::HidDevice);

impl Link for HidLink {
    fn write(&mut self, data: &[u8]) -> Result<()> {
        self.0.write(data)?;
        Ok(())
    }
    fn read(&mut self, buf: &mut [u8], timeout_ms: i32) -> Result<usize> {
        Ok(self.0.read_timeout(buf, timeout_ms)?)
    }
}

#[derive(Clone, Debug)]
pub struct Info {
    pub path: std::ffi::CString,
    pub vid: u16,
    pub pid: u16,
    pub usage_page: u16,
    pub usage: u16,
    pub interface: i32,
    pub product: String,
}

// Both device threads enumerate; the C library is not documented as safe for that in parallel.
static ENUM: Mutex<()> = Mutex::new(());

pub fn enumerate(vid: u16) -> Result<Vec<Info>> {
    let _guard = ENUM.lock().unwrap_or_else(|e| e.into_inner());
    let api = hidapi::HidApi::new()?;
    Ok(api
        .device_list()
        .filter(|d| d.vendor_id() == vid)
        .map(|d| Info {
            path: d.path().to_owned(),
            vid: d.vendor_id(),
            pid: d.product_id(),
            usage_page: d.usage_page(),
            usage: d.usage(),
            interface: d.interface_number(),
            product: d.product_string().unwrap_or_default().to_string(),
        })
        .collect())
}

pub fn open(info: &Info) -> Result<Box<dyn Link>> {
    let _guard = ENUM.lock().unwrap_or_else(|e| e.into_inner());
    let api = hidapi::HidApi::new()?;
    let dev = api
        .open_path(&info.path)
        .map_err(|e| anyhow!("cannot open {}: {e}", info.product))?;
    Ok(Box::new(HidLink(dev)))
}
