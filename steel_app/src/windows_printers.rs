//! The receipt printer on a Windows machine, reached through the print spooler.
//!
//! **Not a serial port**, whatever the plugin's own header suggests. Looked at on a machine with
//! the printer plugged in: `Win32_SerialPort` is empty, so is
//! `HKLM\HARDWARE\DEVICEMAP\SERIALCOMM`, and the printer is a queue with its vendor's driver
//! behind it:
//!
//! ```text
//! Name    DriverName          PortName   Type
//! POS-58  POS-58 11.3.0.1     USB001     Local
//! ```
//!
//! So there is nothing to open by path. The queue is the only way to the device, and the way to
//! put *our* bytes through it without the driver rendering them is the spooler's **`RAW`
//! datatype**: `StartDocPrinter` is told the job is raw, and every byte `WritePrinter` is given
//! reaches the printer unaltered. That is what makes ESC/POS work through a driver that knows
//! nothing about it.
//!
//! **Every printer is listed, unfiltered.** No property says "this one is a till roll" — the
//! driver name is the vendor's free text and the port is `USB001` whatever is on the end of it —
//! so a filter would be a guess whose failure mode is the one printer somebody wanted being
//! missing. The operator knows which is theirs; this hands them the names Windows shows elsewhere.
//!
//! **The other desktops** have neither this API nor a queue model that takes raw bytes, so they
//! keep the plugin's `NotThisPlatform` and print through the window's own dialog.

use tauri_plugin_bt_print::Printer;
use windows::Win32::Graphics::Printing::{
    ClosePrinter, DOC_INFO_1W, EndDocPrinter, EndPagePrinter, EnumPrintersW, GetPrinterW, OpenPrinterW,
    PRINTER_ENUM_CONNECTIONS, PRINTER_ENUM_LOCAL, PRINTER_HANDLE, PRINTER_INFO_2W, PRINTER_INFO_4W,
    StartDocPrinterW, StartPagePrinter, WritePrinter,
};
use windows::core::{PCWSTR, PWSTR};

/// A `Vec<u16>` ending in a nul, which is what every `W` function here wants.
fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Reads a nul-terminated wide string back out of a buffer the spooler filled in.
///
/// # Safety
///
/// `ptr` must be a nul-terminated wide string inside a buffer that outlives the call, which
/// is what `EnumPrintersW` leaves behind in the block it was handed.
unsafe fn from_wide(ptr: PWSTR) -> String {
    if ptr.is_null() {
        return String::new();
    }
    unsafe { ptr.to_string() }.unwrap_or_default()
}

/// The printers this machine has, as the picker offers them.
///
/// `PRINTER_INFO_4` is the cheap level — a name, a server and some flags, no driver or
/// port details — and the two-call shape is the API's own: ask with no buffer to be told
/// how many bytes are needed, then ask again with them.
pub fn list() -> Result<Vec<Printer>, String> {
    let flags = PRINTER_ENUM_LOCAL | PRINTER_ENUM_CONNECTIONS;
    let mut needed = 0u32;
    let mut returned = 0u32;

    // The first call is *expected* to fail with ERROR_INSUFFICIENT_BUFFER; what is wanted
    // from it is `needed`. A machine with no printers at all asks for nothing, which is an
    // empty list rather than a failure.
    unsafe { EnumPrintersW(flags, PCWSTR::null(), 4, None, &mut needed, &mut returned) }.ok();
    if needed == 0 {
        return Ok(Vec::new());
    }

    let mut buffer = vec![0u8; needed as usize];
    unsafe {
        EnumPrintersW(flags, PCWSTR::null(), 4, Some(&mut buffer), &mut needed, &mut returned)
    }
    .map_err(|e| format!("Windows could not list its printers: {e}"))?;

    // The buffer holds `returned` structs at its front and their strings behind them; the
    // pointers inside point into this same block, which is why the strings are copied out
    // before it is dropped.
    let entries =
        unsafe { std::slice::from_raw_parts(buffer.as_ptr() as *const PRINTER_INFO_4W, returned as usize) };
    Ok(entries
        .iter()
        .map(|entry| {
            let name = unsafe { from_wide(entry.pPrinterName) };
            Printer {
                // The queue's name is both what it is called and how it is opened, so the
                // two fields the picker knows about carry the same string. A Bluetooth
                // printer's address is not its name; a queue's is.
                address: name.clone(),
                sportident: name.to_lowercase().contains("sportident"),
                name,
            }
        })
        .filter(|printer| !printer.name.is_empty())
        .collect::<Vec<_>>())
    .map(|mut printers| {
        printers.sort_by_key(|p| !p.sportident);
        printers
    })
}

/// Spooler status bits that mean a slip would not come out (`PRINTER_STATUS_*`), and what to
/// say about each.
const STOPPERS: [(u32, &str); 7] = [
    (0x0000_0010, "the printer is out of paper"),
    (0x0000_0008, "the printer has a paper jam"),
    (0x0000_0040, "the printer has a paper problem"),
    (0x0040_0000, "the printer's cover is open"),
    (0x0000_0080, "the printer is offline"),
    (0x0000_1000, "the printer is not available"),
    (0x0000_0002, "the printer is in an error state"),
];
/// `PRINTER_STATUS_PAPER_OUT`'s near relative: some drivers say the roll is nearly done.
const PAPER_LOW: u32 = 0x0002_0000; // PRINTER_STATUS_TONER_LOW, which receipt drivers use for paper
/// `PRINTER_ATTRIBUTE_WORK_OFFLINE`: somebody set the queue to "use printer offline".
const WORK_OFFLINE: u32 = 0x0000_0400;

/// What the spooler says about the queue: why it might not print, or the paper's state.
/// Many receipt drivers report nothing at all, which reads as fine.
///
/// **Advice, never a refusal** ([`print`] sends the slip whatever this says): Windows marks a
/// USB receipt printer "offline" or "error" when it is fine — off at boot, replugged — and a
/// slip refused on its word at a finish is worse than a slip that does not come out, which
/// somebody sees.
fn spooler_status(handle: PRINTER_HANDLE) -> Result<&'static str, String> {
    let mut needed = 0u32;
    unsafe { GetPrinterW(handle, 2, None, &mut needed) }.ok();
    if needed == 0 {
        return Ok("unknown");
    }
    let mut buffer = vec![0u8; needed as usize];
    if unsafe { GetPrinterW(handle, 2, Some(&mut buffer), &mut needed) }.is_err() {
        return Ok("unknown");
    }
    let info = unsafe { &*(buffer.as_ptr() as *const PRINTER_INFO_2W) };
    if info.Attributes & WORK_OFFLINE != 0 {
        return Err("the printer is set to \"use printer offline\" in Windows".into());
    }
    if let Some((_, why)) = STOPPERS.iter().find(|(bit, _)| info.Status & bit != 0) {
        return Err((*why).into());
    }
    Ok(if info.Status & PAPER_LOW != 0 { "low" } else { "unknown" })
}

/// Sends bytes to one queue, unaltered.
///
/// `RAW` is the whole of it: without that datatype the driver would treat the ESC/POS as a
/// document to render and print a page of nothing, which is the failure this is written to
/// avoid and one that looks like the printer working.
///
/// Sent whatever the spooler says about the printer (see [`spooler_status`]), which is logged;
/// answers the paper's state where the driver reports one.
pub fn print(queue: &str, bytes: &[u8]) -> Result<&'static str, String> {
    let name = wide(queue);
    let mut handle = PRINTER_HANDLE::default();
    unsafe { OpenPrinterW(PCWSTR(name.as_ptr()), &mut handle, None) }
        .map_err(|e| format!("could not open {queue}: {e}"))?;

    // Everything past this point has to reach `ClosePrinter`, including the failures — a
    // handle left open holds a spooler job that never ends, and the next slip queues behind
    // a job nobody can see.
    let status = spooler_status(handle);
    if let Err(why) = &status {
        tracing::warn!(queue, "printing although the spooler says: {why}");
    }
    let result = write_job(handle, bytes).map(|()| status.unwrap_or("unknown"));
    // The name has to outlive the open above, and does: it is dropped at the end of this
    // function, after the handle it was used to get is closed.
    drop(name);
    let _ = unsafe { ClosePrinter(handle) };
    result
}

fn write_job(handle: PRINTER_HANDLE, bytes: &[u8]) -> Result<(), String> {
    let mut doc_name = wide("steel slip");
    let mut datatype = wide("RAW");
    let info = DOC_INFO_1W {
        pDocName: PWSTR(doc_name.as_mut_ptr()),
        // Nowhere: the job goes to the printer rather than to a file.
        pOutputFile: PWSTR::null(),
        pDatatype: PWSTR(datatype.as_mut_ptr()),
    };
    // Zero is the failure here, not an error code — the API reports the job id it started.
    let job = unsafe { StartDocPrinterW(handle, 1, &info) };
    if job == 0 {
        return Err(format!("the printer refused the job: {}", windows::core::Error::from_thread()));
    }

    let sent = (|| -> Result<(), String> {
        unsafe { StartPagePrinter(handle) }
            .ok()
            .map_err(|e| format!("the printer refused the page: {e}"))?;
        let mut written = 0u32;
        unsafe {
            WritePrinter(
                handle,
                bytes.as_ptr() as *const core::ffi::c_void,
                bytes.len() as u32,
                &mut written,
            )
        }
        .ok()
        .map_err(|e| format!("the printer did not take the slip: {e}"))?;
        if written as usize != bytes.len() {
            // Short writes are worth reporting rather than hoping about: half a slip is
            // half a runner's splits, and it comes out looking like a printer fault.
            return Err(format!("only {written} of {} bytes reached the printer", bytes.len()));
        }
        unsafe { EndPagePrinter(handle) }.ok().map_err(|e| format!("the page did not end: {e}"))?;
        Ok(())
    })();

    let _ = unsafe { EndDocPrinter(handle) };
    sent
}
