//! Linux: the dongle through hidraw. Unlike Windows, one hidraw node covers a whole USB
//! interface, so the node is picked by its report descriptor declaring usage page FFC0.
//! Access needs a udev rule (packaging/linux/70-g435-hub.rules).

use super::{Error, FEATURE_LEN, INPUT_LEN, Result};
use std::fs::{self, File, OpenOptions};
use std::io::Read;
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;

/// The original G435 receiver (0ACB) and the newer one (0ADF).
const HID_IDS: [&str; 2] = ["HID_ID=0003:0000046D:00000ACB", "HID_ID=0003:0000046D:00000ADF"];
/// Usage Page (Vendor 0xFFC0), a two-byte global item.
const VENDOR_PAGE: [u8; 3] = [0x06, 0xc0, 0xff];

/// `_IOC(_IOC_READ|_IOC_WRITE, 'H', nr, len)` from linux/hidraw.h.
fn hidioc(nr: u64, len: usize) -> libc::c_ulong {
    ((3u64 << 30) | ((len as u64) << 16) | ((b'H' as u64) << 8) | nr) as libc::c_ulong
}

fn has_vendor_page(desc: &[u8]) -> bool {
    desc.windows(3).any(|w| w == VENDOR_PAGE)
}

/// /dev/hidrawN of the dongle's FFC0 collection.
pub fn find_vendor_path() -> Option<PathBuf> {
    let mut entries: Vec<_> = fs::read_dir("/sys/class/hidraw").ok()?.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    entries.into_iter().find_map(|e| {
        let dev = e.path().join("device");
        let uevent = fs::read_to_string(dev.join("uevent")).ok()?;
        if !uevent.lines().any(|l| HID_IDS.iter().any(|id| l.eq_ignore_ascii_case(id))) {
            return None;
        }
        let desc = fs::read(dev.join("report_descriptor")).ok()?;
        has_vendor_page(&desc).then(|| PathBuf::from("/dev").join(e.file_name()))
    })
}

pub struct Dongle {
    file: File,
    pub seq: u8,
}

impl Dongle {
    pub fn open() -> Result<Self> {
        let path = find_vendor_path().ok_or(Error::NotFound)?;
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC)
            .open(&path)
            .map_err(|e| {
                if e.kind() == std::io::ErrorKind::PermissionDenied {
                    Error::Os(format!("no permission for {} (install the udev rule)", path.display()))
                } else {
                    e.into()
                }
            })?;
        Ok(Dongle { file, seq: 1 })
    }

    pub fn read_input(&self, timeout_ms: u32) -> Option<[u8; INPUT_LEN]> {
        let mut pfd = libc::pollfd { fd: self.file.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        let n = unsafe { libc::poll(&mut pfd, 1, timeout_ms as i32) };
        if n <= 0 || pfd.revents & libc::POLLIN == 0 {
            return None;
        }
        let mut raw = [0u8; 64];
        let got = (&self.file).read(&mut raw).ok()?;
        if got == 0 {
            return None;
        }
        let mut buf = [0u8; INPUT_LEN];
        let len = got.min(INPUT_LEN);
        buf[..len].copy_from_slice(&raw[..len]);
        Some(buf)
    }

    pub fn set_feature(&self, report: &[u8; FEATURE_LEN]) -> Result<()> {
        let r = unsafe { libc::ioctl(self.file.as_raw_fd(), hidioc(0x06, FEATURE_LEN), report.as_ptr()) };
        if r < 0 { Err(std::io::Error::last_os_error().into()) } else { Ok(()) }
    }

    /// `buf[0]` holds the report ID on entry; the reply keeps it at `buf[0]`, as on Windows.
    pub fn get_feature(&self, buf: &mut [u8; FEATURE_LEN]) -> Result<()> {
        let r = unsafe { libc::ioctl(self.file.as_raw_fd(), hidioc(0x07, FEATURE_LEN), buf.as_mut_ptr()) };
        if r < 0 { Err(std::io::Error::last_os_error().into()) } else { Ok(()) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ioctl_numbers() {
        // HIDIOCSFEATURE(64) and HIDIOCGFEATURE(64) as compiled from linux/hidraw.h
        assert_eq!(hidioc(0x06, 64), 0xC0404806);
        assert_eq!(hidioc(0x07, 64), 0xC0404807);
    }

    #[test]
    fn vendor_page() {
        assert!(has_vendor_page(&[0x05, 0x0c, 0x06, 0xc0, 0xff, 0x09, 0x01]));
        assert!(!has_vendor_page(&[0x05, 0x0c, 0x09, 0x01]));
    }
}
