//! SPORTident's CP2110 HID units on **Windows**, through the Windows HID API.
//!
//! On Windows the HID class driver owns the device, so `nusb` (which speaks WinUSB) cannot open
//! it; `hid.dll` can. Same packaging as [`cp2110`](super::cp2110) — length-led data reports,
//! the UART enabled and configured with feature reports — reached with `HidD_SetFeature`,
//! `WriteFile` and `ReadFile` on the device's interface path.
//!
//! Two handles on the device: one for a blocking read thread, one for writes and feature
//! reports. On a synchronous handle a read in progress would hold every write behind it, and a
//! station answers only what it is asked.

use std::collections::VecDeque;
use std::ffi::c_void;

use tokio::sync::mpsc;
use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
    DIGCF_DEVICEINTERFACE, DIGCF_PRESENT, SP_DEVICE_INTERFACE_DATA, SP_DEVICE_INTERFACE_DETAIL_DATA_W,
    SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInterfaces, SetupDiGetClassDevsW, SetupDiGetDeviceInterfaceDetailW,
};
use windows_sys::Win32::Devices::HumanInterfaceDevice::{
    HIDP_CAPS, HidD_FreePreparsedData, HidD_GetHidGuid, HidD_GetPreparsedData, HidD_SetFeature, HidP_GetCaps,
    PHIDP_PREPARSED_DATA,
};
use windows_sys::Win32::Foundation::{CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING, ReadFile, WriteFile,
};
use windows_sys::Win32::System::IO::CancelIoEx;
use windows_sys::core::GUID;

use super::cp2110::{config_report, data_reports, report_data};
use crate::error::{Error, Result};

/// A handle that may cross to the read thread; closed by whoever owns it.
#[derive(Clone, Copy)]
struct Handle(HANDLE);
unsafe impl Send for Handle {}
unsafe impl Sync for Handle {}

fn os_error(what: &str) -> Error {
    Error::Usb(format!("{what}: {}", std::io::Error::last_os_error()))
}

/// The interface path of the first HID device whose ids are `vendor_id:product_id`.
fn device_path(vendor_id: u16, product_id: u16) -> Result<Vec<u16>> {
    let wanted = format!("vid_{vendor_id:04x}&pid_{product_id:04x}");
    unsafe {
        let mut guid: GUID = std::mem::zeroed();
        HidD_GetHidGuid(&mut guid);
        let set = SetupDiGetClassDevsW(&guid, std::ptr::null(), std::ptr::null_mut(), DIGCF_PRESENT | DIGCF_DEVICEINTERFACE);
        if set as isize == -1 {
            return Err(os_error("Windows would not list its HID devices"));
        }
        let mut found = None;
        let mut index = 0;
        loop {
            let mut data: SP_DEVICE_INTERFACE_DATA = std::mem::zeroed();
            data.cbSize = size_of::<SP_DEVICE_INTERFACE_DATA>() as u32;
            if SetupDiEnumDeviceInterfaces(set, std::ptr::null(), &guid, index, &mut data) == 0 {
                break;
            }
            index += 1;
            let mut needed = 0u32;
            SetupDiGetDeviceInterfaceDetailW(set, &data, std::ptr::null_mut(), 0, &mut needed, std::ptr::null_mut());
            if needed == 0 {
                continue;
            }
            // A u32-aligned buffer holding the struct's size field and the path behind it.
            let mut buffer = vec![0u32; (needed as usize).div_ceil(4)];
            let detail = buffer.as_mut_ptr() as *mut SP_DEVICE_INTERFACE_DETAIL_DATA_W;
            (*detail).cbSize = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
            if SetupDiGetDeviceInterfaceDetailW(set, &data, detail, needed, std::ptr::null_mut(), std::ptr::null_mut()) == 0 {
                continue;
            }
            let start = std::ptr::addr_of!((*detail).DevicePath) as *const u16;
            let mut len = 0;
            while *start.add(len) != 0 {
                len += 1;
            }
            let path: Vec<u16> = std::slice::from_raw_parts(start, len).to_vec();
            if String::from_utf16_lossy(&path).to_lowercase().contains(&wanted) {
                let mut with_nul = path;
                with_nul.push(0);
                found = Some(with_nul);
                break;
            }
        }
        SetupDiDestroyDeviceInfoList(set);
        found.ok_or_else(|| Error::Usb(format!("no HID device {vendor_id:04x}:{product_id:04x}")))
    }
}

fn open(path: &[u16]) -> Result<Handle> {
    let handle = unsafe {
        CreateFileW(
            path.as_ptr(),
            GENERIC_READ | GENERIC_WRITE,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            std::ptr::null(),
            OPEN_EXISTING,
            0,
            std::ptr::null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return Err(os_error("Windows would not open the unit"));
    }
    Ok(Handle(handle))
}

/// The unit's report sizes: input, output, feature.
fn report_sizes(handle: Handle) -> Result<(usize, usize, usize)> {
    unsafe {
        let mut parsed: PHIDP_PREPARSED_DATA = 0;
        if HidD_GetPreparsedData(handle.0, &mut parsed) == 0 {
            return Err(os_error("the unit did not describe its reports"));
        }
        let mut caps: HIDP_CAPS = std::mem::zeroed();
        let status = HidP_GetCaps(parsed, &mut caps);
        HidD_FreePreparsedData(parsed);
        if status < 0 {
            return Err(Error::Usb(format!("the unit's report description is unreadable ({status:#x})")));
        }
        Ok((caps.InputReportByteLength as usize, caps.OutputReportByteLength as usize, caps.FeatureReportByteLength as usize))
    }
}

pub struct Cp2110WindowsTransport {
    write: Handle,
    read: Handle,
    output_len: usize,
    incoming: mpsc::Receiver<Vec<u8>>,
    held: VecDeque<u8>,
}

impl Cp2110WindowsTransport {
    pub fn open(vendor_id: u16, product_id: u16, baud: u32) -> Result<Self> {
        let path = device_path(vendor_id, product_id)?;
        let write = open(&path)?;
        let read = match open(&path) {
            Ok(read) => read,
            Err(e) => {
                unsafe { CloseHandle(write.0) };
                return Err(e);
            }
        };
        let (input_len, output_len, feature_len) = report_sizes(write)?;

        let feature = |report: &[u8]| -> Result<()> {
            let mut buffer = vec![0u8; feature_len.max(report.len())];
            buffer[..report.len()].copy_from_slice(report);
            if unsafe { HidD_SetFeature(write.0, buffer.as_ptr() as *const c_void, buffer.len() as u32) } != 0 {
                Ok(())
            } else {
                Err(os_error(&format!("the unit refused feature report {:#04x}", report[0])))
            }
        };
        feature(&[0x41, 0x01])?;
        feature(&config_report(baud))?;
        feature(&[0x43, 0x03])?;

        // The read thread: one input report at a time, its data handed over; it ends when the
        // handle is cancelled and closed, which closes the channel and ends the reader's loop.
        let (tx, incoming) = mpsc::channel(64);
        std::thread::spawn(move || {
            // The whole wrapper, not its field: the closure must own something `Send`.
            let read: Handle = read;
            let mut buffer = vec![0u8; input_len.max(64)];
            loop {
                let mut got = 0u32;
                let ok = unsafe {
                    ReadFile(read.0, buffer.as_mut_ptr(), buffer.len() as u32, &mut got, std::ptr::null_mut())
                };
                if ok == 0 {
                    break;
                }
                let data = report_data(&buffer[..got as usize]).to_vec();
                if !data.is_empty() && tx.blocking_send(data).is_err() {
                    break;
                }
            }
        });
        Ok(Self { write, read, output_len: output_len.max(64), incoming, held: VecDeque::new() })
    }

    pub async fn read(&mut self, buf: &mut [u8]) -> Result<usize> {
        while self.held.is_empty() {
            match self.incoming.recv().await {
                Some(data) => self.held.extend(data),
                // The device went away: end of stream, as a pulled serial cable is.
                None => return Ok(0),
            }
        }
        let n = buf.len().min(self.held.len());
        for (slot, byte) in buf.iter_mut().zip(self.held.drain(..n)) {
            *slot = byte;
        }
        Ok(n)
    }

    pub async fn write_all(&mut self, data: &[u8]) -> Result<()> {
        for report in data_reports(data) {
            let mut buffer = vec![0u8; self.output_len.max(report.len())];
            buffer[..report.len()].copy_from_slice(&report);
            let mut written = 0u32;
            let ok = unsafe {
                WriteFile(self.write.0, buffer.as_ptr(), buffer.len() as u32, &mut written, std::ptr::null_mut())
            };
            if ok == 0 {
                return Err(os_error("writing to the unit"));
            }
        }
        Ok(())
    }
}

impl Drop for Cp2110WindowsTransport {
    fn drop(&mut self) {
        unsafe {
            CancelIoEx(self.read.0, std::ptr::null());
            CloseHandle(self.read.0);
            CloseHandle(self.write.0);
        }
    }
}
