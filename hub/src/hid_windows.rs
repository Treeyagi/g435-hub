//! Windows: путь к коллекции FFC0 через SetupAPI, обмен через HidD_* и overlapped ReadFile.

use super::{Error, FEATURE_LEN, INPUT_LEN, Result};
use std::ffi::c_void;
use windows::Win32::Devices::DeviceAndDriverInstallation::*;
use windows::Win32::Devices::HumanInterfaceDevice::*;
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::IO::*;
use windows::Win32::System::Threading::*;
use windows::core::PCWSTR;

/// Путь к коллекции FFC0 донгла 0ACB или 0ADF (на Windows каждая TLC — отдельный путь).
pub fn find_vendor_path() -> Option<Vec<u16>> {
    unsafe {
        let guid = HidD_GetHidGuid();
        let info =
            SetupDiGetClassDevsW(Some(&guid), PCWSTR::null(), None, DIGCF_PRESENT | DIGCF_DEVICEINTERFACE).ok()?;
        let mut found = None;
        let mut index = 0;
        loop {
            let mut iface =
                SP_DEVICE_INTERFACE_DATA { cbSize: size_of::<SP_DEVICE_INTERFACE_DATA>() as u32, ..Default::default() };
            if SetupDiEnumDeviceInterfaces(info, None, &guid, index, &mut iface).is_err() {
                break;
            }
            index += 1;
            let mut needed = 0u32;
            let _ = SetupDiGetDeviceInterfaceDetailW(info, &iface, None, 0, Some(&mut needed), None);
            let mut buf = vec![0u8; needed as usize];
            let detail = buf.as_mut_ptr() as *mut SP_DEVICE_INTERFACE_DETAIL_DATA_W;
            (*detail).cbSize = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
            if SetupDiGetDeviceInterfaceDetailW(info, &iface, Some(detail), needed, None, None).is_err() {
                continue;
            }
            let path_ptr = std::ptr::addr_of!((*detail).DevicePath) as *const u16;
            let len = (0..).take_while(|&i| *path_ptr.add(i) != 0).count();
            let path: Vec<u16> = std::slice::from_raw_parts(path_ptr, len + 1).to_vec();
            let lower = String::from_utf16_lossy(&path).to_lowercase();
            if !["vid_046d&pid_0acb", "vid_046d&pid_0adf"].iter().any(|id| lower.contains(id)) {
                continue;
            }
            let Ok(h) = CreateFileW(
                PCWSTR(path.as_ptr()),
                0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                None,
                OPEN_EXISTING,
                FILE_FLAGS_AND_ATTRIBUTES(0),
                None,
            ) else {
                continue;
            };
            let mut ppd = PHIDP_PREPARSED_DATA::default();
            let mut caps = HIDP_CAPS::default();
            let ok = HidD_GetPreparsedData(h, &mut ppd) && HidP_GetCaps(ppd, &mut caps).is_ok();
            if ok {
                let _ = HidD_FreePreparsedData(ppd);
            }
            let _ = CloseHandle(h);
            if ok && caps.UsagePage == 0xffc0 {
                found = Some(path);
                break;
            }
        }
        let _ = SetupDiDestroyDeviceInfoList(info);
        found
    }
}

pub struct Dongle {
    handle: HANDLE,
    event: HANDLE,
    pub seq: u8,
}

impl Drop for Dongle {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.event);
            let _ = CloseHandle(self.handle);
        }
    }
}

impl Dongle {
    pub fn open() -> Result<Self> {
        let path = find_vendor_path().ok_or(Error::NotFound)?;
        unsafe {
            let handle = CreateFileW(
                PCWSTR(path.as_ptr()),
                (GENERIC_READ | GENERIC_WRITE).0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                None,
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED,
                None,
            )?;
            let event = CreateEventW(None, true, false, PCWSTR::null())?;
            Ok(Dongle { handle, event, seq: 1 })
        }
    }

    pub fn read_input(&self, timeout_ms: u32) -> Option<[u8; INPUT_LEN]> {
        let mut buf = [0u8; INPUT_LEN];
        let mut ov = OVERLAPPED { hEvent: self.event, ..Default::default() };
        let mut n = 0u32;
        unsafe {
            if ReadFile(self.handle, Some(&mut buf), None, Some(&mut ov)).is_err() {
                if GetLastError() != ERROR_IO_PENDING {
                    return None;
                }
                if WaitForSingleObject(self.event, timeout_ms) != WAIT_OBJECT_0 {
                    let _ = CancelIo(self.handle);
                    let _ = GetOverlappedResult(self.handle, &ov, &mut n, true);
                    return None;
                }
            }
            GetOverlappedResult(self.handle, &ov, &mut n, true).ok()?;
        }
        Some(buf)
    }

    pub fn set_feature(&self, report: &[u8; FEATURE_LEN]) -> Result<()> {
        unsafe {
            if !HidD_SetFeature(self.handle, report.as_ptr() as *const c_void, FEATURE_LEN as u32) {
                return Err(windows::core::Error::from_thread().into());
            }
        }
        Ok(())
    }

    pub fn get_feature(&self, buf: &mut [u8; FEATURE_LEN]) -> Result<()> {
        unsafe {
            if !HidD_GetFeature(self.handle, buf.as_mut_ptr() as *mut c_void, FEATURE_LEN as u32) {
                return Err(windows::core::Error::from_thread().into());
            }
        }
        Ok(())
    }
}
