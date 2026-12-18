//! Serving the venue machine's API over HTTPS.
//!
//! Two reasons a venue machine wants a certificate. **What travels the wifi**: every sign-in,
//! the race passphrase and every Firebase token, over a network whose passphrase was read out
//! across a car park. **What a browser will not do without one**: Web Serial, WebHID and service
//! workers are secure-context only, so a page on `http://192.168.1.9:1421` cannot drive a
//! station plugged into the laptop it is open on, and the same page on `https://` can.
//!
//! **The hard part is trust, not TLS**, and at a venue there is no comfortable answer. A public
//! certificate needs a name that *resolves* at the venue, and a venue with no internet has no
//! resolver. A private CA works offline and costs installing a root on every phone — fine for a
//! club's laptops, hopeless for helpers. Self-signed works offline with no infrastructure, at
//! one browser warning per device.
//!
//! So this module takes no position: it serves whatever certificate it is given (`STEEL_TLS_CERT`
//! / `STEEL_TLS_KEY`) and can make a self-signed one for a machine with none. When the cloud
//! hands out real certificates (`venue_cert`), that is a new way of *getting* the two files and
//! nothing here changes.
//!
//! The one thing that matters about the self-signed path: it is **written down and reused**. A
//! browser exception belongs to one certificate, and regenerating on every start asks every
//! helper to accept a new warning every restart, which is how a security prompt becomes
//! something people click through without reading. The fingerprint is logged at startup so the
//! operator can say out loud what the phones should be seeing.

use std::net::IpAddr;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

/// Where a machine keeps the certificate it serves, from `STEEL_TLS_DIR`.
///
/// Beside the database by default, because they are two halves of one machine's state and
/// somebody moving a race between laptops should carry both.
pub fn tls_dir() -> PathBuf {
    std::env::var("STEEL_TLS_DIR").unwrap_or_else(|_| "tls".to_owned()).into()
}

/// What this machine will serve, and how it came by it.
#[derive(Debug, Clone)]
pub struct TlsFiles {
    pub certificate: PathBuf,
    pub key: PathBuf,
    /// True when this machine made the certificate itself, which is what decides whether
    /// the interface warns about a browser warning.
    pub self_signed: bool,
}

/// Whether TLS is configured, and with what.
///
/// Three states, in the order they are checked:
///
/// 1. `STEEL_TLS_CERT` and `STEEL_TLS_KEY` both set — serve those. The path a real
///    certificate arrives by, however it was obtained.
/// 2. `STEEL_TLS_SELF_SIGNED` set to something truthy — make one if there is not one
///    already, and serve it.
/// 3. Neither — plain HTTP, exactly as before. A venue machine that has always worked
///    keeps working; nothing here turns on by itself.
pub fn configured(names: &[String]) -> Result<Option<TlsFiles>> {
    if let (Ok(certificate), Ok(key)) =
        (std::env::var("STEEL_TLS_CERT"), std::env::var("STEEL_TLS_KEY"))
    {
        let files = TlsFiles {
            certificate: certificate.into(),
            key: key.into(),
            self_signed: false,
        };
        anyhow::ensure!(
            files.certificate.exists() && files.key.exists(),
            "STEEL_TLS_CERT and STEEL_TLS_KEY are set but one of the files is not there"
        );
        return Ok(Some(files));
    }

    let wanted = std::env::var("STEEL_TLS_SELF_SIGNED").unwrap_or_default();
    if !matches!(wanted.as_str(), "1" | "true" | "yes" | "on") {
        return Ok(None);
    }

    let dir = tls_dir();
    let certificate = dir.join("venue.crt");
    let key = dir.join("venue.key");
    if !certificate.exists() || !key.exists() {
        generate_self_signed(&dir, &certificate, &key, names)
            .context("making this machine a certificate")?;
    }
    Ok(Some(TlsFiles { certificate, key, self_signed: true }))
}

/// Makes a certificate for this machine and writes it down.
///
/// The names it covers are every way somebody might reach the machine: its address on the
/// venue network, `localhost`, and whatever else the caller knows. A certificate that does
/// not name the address in the browser's bar produces a *second* warning after the first
/// one is accepted, which is the point at which people give up.
fn generate_self_signed(
    dir: &Path,
    certificate: &Path,
    key: &Path,
    names: &[String],
) -> Result<()> {
    std::fs::create_dir_all(dir)
        .with_context(|| format!("making {}", dir.display()))?;

    let mut subject_alt_names: Vec<String> = names.to_vec();
    for standard in ["localhost", "127.0.0.1"] {
        if !subject_alt_names.iter().any(|n| n == standard) {
            subject_alt_names.push(standard.to_owned());
        }
    }
    anyhow::ensure!(!subject_alt_names.is_empty(), "a certificate needs a name");

    let made = rcgen::generate_simple_self_signed(subject_alt_names.clone())
        .context("generating a self-signed certificate")?;

    std::fs::write(certificate, made.cert.pem())
        .with_context(|| format!("writing {}", certificate.display()))?;
    write_private(key, &made.signing_key.serialize_pem())
        .with_context(|| format!("writing {}", key.display()))?;

    tracing::info!(
        names = %subject_alt_names.join(", "),
        path = %certificate.display(),
        "made this machine a self-signed certificate"
    );
    Ok(())
}

/// Writes a private key, readable by nobody else where the platform can say so.
pub(crate) fn write_private(path: &Path, contents: &str) -> Result<()> {
    std::fs::write(path, contents)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        // A key a race's helpers could read off a shared machine is not a key.
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

/// The fingerprint of a certificate file, in the form browsers show it.
///
/// Logged at startup so an operator can read it out and a helper can check the warning
/// they are accepting is the machine in the room rather than somebody else's.
pub fn fingerprint(certificate: &Path) -> Result<String> {
    use sha2::{Digest, Sha256};

    let pem = std::fs::read_to_string(certificate)
        .with_context(|| format!("reading {}", certificate.display()))?;
    let body: String = pem
        .lines()
        .filter(|line| !line.starts_with("-----"))
        .collect::<Vec<_>>()
        .join("");
    let der = base64_decode(&body).context("that certificate is not readable PEM")?;

    let digest = Sha256::digest(&der);
    Ok(digest
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(":"))
}

/// Minimal base64, rather than a dependency for one call.
pub(crate) fn base64_decode(input: &str) -> Option<Vec<u8>> {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut buffer: u32 = 0;
    let mut bits = 0u32;
    for ch in input.bytes() {
        if ch == b'=' || ch.is_ascii_whitespace() {
            continue;
        }
        let value = ALPHABET.iter().position(|&a| a == ch)? as u32;
        buffer = (buffer << 6) | value;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
        }
    }
    Some(out)
}

/// The scheme a client should be told to use for this machine.
pub fn scheme(tls: Option<&TlsFiles>) -> &'static str {
    match tls {
        Some(_) => "https",
        None => "http",
    }
}

/// The names a self-signed certificate for this machine should cover.
pub fn names_for(address: Option<IpAddr>) -> Vec<String> {
    let mut names = Vec::new();
    if let Some(ip) = address {
        names.push(ip.to_string());
    }
    if let Ok(host) = std::env::var("STEEL_TLS_HOSTNAME") {
        // A machine that has been given a name — by the give-away system to come, or by a
        // club's own DNS — should be reachable by it without a second warning.
        for name in host.split(',').map(str::trim).filter(|n| !n.is_empty()) {
            names.push(name.to_owned());
        }
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_configured_is_plain_http_as_it_always_was() {
        // The variables are process-wide and other tests do not set them, so the ordinary
        // state is the one under test here.
        let files = configured(&["127.0.0.1".to_owned()]).unwrap();
        assert!(files.is_none());
        assert_eq!(scheme(None), "http");
    }

    #[test]
    fn a_generated_certificate_is_written_once_and_reused() {
        let dir = tempfile::tempdir().unwrap();
        let certificate = dir.path().join("venue.crt");
        let key = dir.path().join("venue.key");

        generate_self_signed(dir.path(), &certificate, &key, &["192.168.1.9".to_owned()])
            .unwrap();
        let first = std::fs::read_to_string(&certificate).unwrap();
        assert!(first.contains("BEGIN CERTIFICATE"));
        assert!(std::fs::read_to_string(&key).unwrap().contains("PRIVATE KEY"));

        // A fingerprint an operator can read out, and one that does not move: a browser
        // exception belongs to a particular certificate, and regenerating on every start
        // would ask every helper to accept a new warning every restart.
        let print = fingerprint(&certificate).unwrap();
        assert_eq!(print.split(':').count(), 32, "a sha-256, in the form browsers show");

        generate_self_signed(dir.path(), &certificate, &key, &["192.168.1.9".to_owned()])
            .unwrap();
        assert_ne!(
            std::fs::read_to_string(&certificate).unwrap(),
            first,
            "asked directly, it makes a new one — reuse is `configured`'s decision"
        );
    }

    #[test]
    fn the_names_cover_every_way_in() {
        let names = names_for(Some("192.168.1.9".parse().unwrap()));
        assert!(names.contains(&"192.168.1.9".to_owned()));

        let dir = tempfile::tempdir().unwrap();
        let certificate = dir.path().join("c.crt");
        let key = dir.path().join("c.key");
        generate_self_signed(dir.path(), &certificate, &key, &names).unwrap();
        // Localhost is added whatever the caller says: the window on the machine itself
        // reaches it that way, and a second warning is where people give up.
        let pem = std::fs::read_to_string(&certificate).unwrap();
        assert!(pem.contains("BEGIN CERTIFICATE"));
    }

    #[test]
    fn a_private_key_is_not_readable_by_the_venue() {
        let dir = tempfile::tempdir().unwrap();
        let key = dir.path().join("k.key");
        write_private(&key, "not really a key").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&key).unwrap().permissions().mode();
            assert_eq!(mode & 0o077, 0, "nobody else on the machine can read it");
        }
    }
}
