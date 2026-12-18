//! What a machine calls itself — the name a person sees in "Changes go to … at the finish".
//!
//! In order: `STEEL_INSTANCE_NAME` if somebody set one; on a phone its maker and model
//! ("Google Pixel 9 Pro XL"), because an Android hostname is `localhost`; the computer's own
//! name elsewhere ("DESKTOP-4F2K", or whatever its owner called it); and only failing all of
//! those the instance id, which is unambiguous but means nothing to anybody. Followed by the
//! operating system where it can be read — "Google Pixel 9 Pro XL · Android 16",
//! "FINISH-PC · Windows 11" — which tells two similar machines apart at a glance. Carried in the
//! name rather than a field of its own, so neither the lease nor an older cloud has to know.

/// This machine's name, for a lease, a join and a peer list.
pub fn machine_name(instance_id: &str) -> String {
    let name = configured().or_else(device_model).or_else(host_name).unwrap_or_else(|| instance_id.to_owned());
    match operating_system() {
        Some(os) => format!("{name} · {os}"),
        None => name,
    }
}

/// "Android 16", "Windows 11", "Ubuntu 24.04 LTS" — or nothing where it cannot be read.
pub fn operating_system() -> Option<String> {
    os()
}

#[cfg(target_os = "android")]
fn os() -> Option<String> {
    getprop("ro.build.version.release").map(|release| format!("Android {release}"))
}

#[cfg(windows)]
fn os() -> Option<String> {
    // `RtlGetVersion` rather than `GetVersionEx`, which lies to an application without a
    // manifest naming the newer version. Windows 11 still says 10; its build number says 11.
    #[repr(C)]
    struct OsVersionInfoW {
        size: u32,
        major: u32,
        minor: u32,
        build: u32,
        platform: u32,
        service_pack: [u16; 128],
    }
    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn RtlGetVersion(info: *mut OsVersionInfoW) -> i32;
    }
    let mut info = OsVersionInfoW {
        size: std::mem::size_of::<OsVersionInfoW>() as u32,
        major: 0,
        minor: 0,
        build: 0,
        platform: 0,
        service_pack: [0; 128],
    };
    // SAFETY: `info` is a correctly sized, writable OSVERSIONINFOW with its size field set,
    // which is all RtlGetVersion requires; it returns STATUS_SUCCESS (0) or leaves it alone.
    if unsafe { RtlGetVersion(&mut info) } != 0 || info.major == 0 {
        return None;
    }
    Some(if info.major == 10 && info.build >= 22000 { "Windows 11".to_owned() } else { format!("Windows {}", info.major) })
}

#[cfg(all(target_os = "linux", not(target_os = "android")))]
fn os() -> Option<String> {
    let release = std::fs::read_to_string("/etc/os-release").ok()?;
    release
        .lines()
        .find_map(|line| line.strip_prefix("PRETTY_NAME="))
        .map(|v| v.trim().trim_matches('"').to_owned())
        .filter(|v| !v.is_empty())
}

#[cfg(target_os = "macos")]
fn os() -> Option<String> {
    Some("macOS".to_owned())
}

#[cfg(not(any(target_os = "android", windows, target_os = "linux", target_os = "macos")))]
fn os() -> Option<String> {
    None
}

#[cfg(target_os = "android")]
fn getprop(name: &str) -> Option<String> {
    std::process::Command::new("getprop")
        .arg(name)
        .output()
        .ok()
        .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_owned())
        .filter(|s| !s.is_empty())
}

/// `STEEL_INSTANCE_NAME`, when it says something.
pub fn configured() -> Option<String> {
    std::env::var("STEEL_INSTANCE_NAME").ok().map(|n| n.trim().to_owned()).filter(|n| !n.is_empty())
}

#[cfg(target_os = "android")]
fn device_model() -> Option<String> {
    let prop = getprop;
    let model = prop("ro.product.model")?;
    Some(match prop("ro.product.manufacturer") {
        // Some makers already start the model with their name ("SM-…" does not, "Pixel" does not,
        // "Redmi Note 12" does not; "Xiaomi 13" does).
        Some(maker) if !model.to_lowercase().starts_with(&maker.to_lowercase()) => {
            let mut maker = maker;
            if let Some(first) = maker.get_mut(0..1) {
                first.make_ascii_uppercase();
            }
            format!("{maker} {model}")
        }
        _ => model,
    })
}

#[cfg(not(target_os = "android"))]
fn device_model() -> Option<String> {
    None
}

#[cfg(feature = "discovery")]
fn host_name() -> Option<String> {
    let name = gethostname::gethostname().to_string_lossy().split('.').next()?.trim().to_owned();
    (!name.is_empty() && name != "localhost").then_some(name)
}

#[cfg(not(feature = "discovery"))]
fn host_name() -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_machine_always_has_a_name_and_never_an_empty_one() {
        let name = machine_name("fb19add3b7d54e95ba66bcb4ef64cf91");
        assert!(!name.trim().is_empty());
        if let Some(os) = operating_system() {
            assert!(name.ends_with(&format!(" · {os}")), "{name}");
        }
    }
}
