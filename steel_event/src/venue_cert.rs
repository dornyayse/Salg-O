//! Asking the cloud for a certificate this machine can serve.
//!
//! A venue machine wants HTTPS for two reasons — what crosses the venue's wifi, and the
//! browser features that are secure-context only — and the hard part is never TLS itself
//! but getting a browser to believe the certificate. This is the path that produces one a
//! browser already believes: steel_online owns a domain, publishes a name for this
//! machine pointing at its address on the venue network, and gets a certificate for that
//! name from Let's Encrypt by proving control of the *domain* rather than of the machine.
//!
//! # The private key never leaves this machine
//!
//! The machine generates its own key and sends a **certificate signing request**. The
//! cloud performs the exchange and sends back the certificate, which is public. So a
//! laptop that is stolen or a cloud that is compromised costs one machine's name, not a
//! key that unlocks every venue machine ever issued to. A design that shipped a wildcard
//! key to every laptop would be simpler and would be the wrong trade by a wide margin.
//!
//! # What it cannot do
//!
//! The name is resolved through public DNS, so a venue with no working uplink cannot look
//! it up — and there the machine is reached by address over plain HTTP exactly as before.
//! This is worth the trouble because most venues have *some* connectivity; it is not a
//! solution for a forest with no signal, and nothing here pretends otherwise.
//!
//! Certificates last ninety days. A laptop that sat in a cupboard since the spring starts
//! with a dead one, which is why [`needs_renewal`] treats "expired" and "absent" the same
//! and why serving falls back rather than refusing.

use std::net::IpAddr;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::tls::tls_dir;

/// Renew when this much life is left. Let's Encrypt's own advice, and it leaves room for
/// a machine that is only switched on at weekends to catch up.
pub const RENEW_WITHIN_DAYS: i64 = 30;

/// Where the issued pair lives. The same names [`crate::tls`] serves, so a machine that
/// obtains one starts serving it with nothing else to configure.
pub fn certificate_path() -> PathBuf {
    tls_dir().join("venue.crt")
}
pub fn key_path() -> PathBuf {
    tls_dir().join("venue.key")
}
/// What the cloud called this machine, kept so the interface can show the address people
/// should be typing.
pub fn name_path() -> PathBuf {
    tls_dir().join("venue.name")
}

/// What this machine asks for.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CertificateRequest {
    pub instance_id: String,
    /// The address on the venue network the name should point at.
    pub address: String,
    /// PEM, and only ever a request: the key stays here.
    pub csr_pem: String,
}

/// What it gets back.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IssuedCertificate {
    /// The name the certificate is for, which is also the address to open.
    pub name: String,
    /// The full chain, PEM.
    pub certificate_pem: String,
    pub expires_at: String,
}

/// The name a machine would be given, asked before there is anything to sign.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssignedName {
    pub name: String,
}

/// Whether this machine should ask for a certificate now.
///
/// Absent, unreadable and expiring within [`RENEW_WITHIN_DAYS`] are all the same answer:
/// ask. An unreadable certificate is the interesting case — a half-written file, a disk
/// that lost a sector — and treating it as "no certificate" is what stops a machine from
/// serving something no browser will accept.
pub fn needs_renewal(certificate: &Path) -> bool {
    match expires_at(certificate) {
        Some(when) => {
            let left = when - chrono::Utc::now();
            left.num_days() < RENEW_WITHIN_DAYS
        }
        None => true,
    }
}

/// When a certificate file stops being valid.
pub fn expires_at(certificate: &Path) -> Option<chrono::DateTime<chrono::Utc>> {
    let pem = std::fs::read_to_string(certificate).ok()?;
    let der = first_certificate_der(&pem)?;
    let (_, parsed) = x509_parser::parse_x509_certificate(&der).ok()?;
    let seconds = parsed.validity().not_after.timestamp();
    chrono::DateTime::from_timestamp(seconds, 0)
}

/// The first certificate in a PEM chain, as DER. The chain's own order puts the leaf
/// first, which is the one whose expiry matters.
fn first_certificate_der(pem: &str) -> Option<Vec<u8>> {
    let mut body = String::new();
    let mut inside = false;
    for line in pem.lines() {
        if line.starts_with("-----BEGIN CERTIFICATE") {
            inside = true;
            continue;
        }
        if line.starts_with("-----END CERTIFICATE") {
            break;
        }
        if inside {
            body.push_str(line.trim());
        }
    }
    crate::tls::base64_decode(&body)
}

/// This machine's key, made once and kept.
///
/// Reused across renewals on purpose: the key is what identifies the machine, and a new
/// one every ninety days would be churn with no benefit. It is written with the same
/// permissions as any other private key here.
pub fn key_pair() -> Result<rcgen::KeyPair> {
    let path = key_path();
    if let Ok(pem) = std::fs::read_to_string(&path)
        && let Ok(key) = rcgen::KeyPair::from_pem(&pem)
    {
        return Ok(key);
    }

    let key = rcgen::KeyPair::generate().context("generating this machine's key")?;
    std::fs::create_dir_all(tls_dir())?;
    crate::tls::write_private(&path, &key.serialize_pem())
        .with_context(|| format!("writing {}", path.display()))?;
    Ok(key)
}

/// A signing request for `name`, from this machine's own key.
pub fn signing_request(name: &str) -> Result<String> {
    let key = key_pair()?;
    let mut params = rcgen::CertificateParams::new(vec![name.to_owned()])
        .context("building a signing request")?;
    params.distinguished_name = rcgen::DistinguishedName::new();
    params
        .distinguished_name
        .push(rcgen::DnType::CommonName, name);
    let csr = params.serialize_request(&key).context("signing the request")?;
    Ok(csr.pem().context("encoding the signing request")?)
}

/// Asks the cloud for a certificate and writes what comes back.
///
/// The token is the machine's own, the same one the sync loop uses: the cloud decides
/// whether this caller may have a name at all, and a machine nobody has signed into does
/// not get one.
pub async fn obtain(
    cloud_url: &str,
    token: &str,
    instance_id: &str,
    address: IpAddr,
) -> Result<IssuedCertificate> {
    let client = crate::http_client::client();
    let base = cloud_url.trim_end_matches('/');

    // What will this machine be called? Asked first, because the request has to carry the
    // name and only the cloud knows the domain it owns.
    let assigned: AssignedName = client
        .get(format!(
            "{base}{}/name?instance_id={}",
            crate::api::VENUE_CERTS_PATH,
            url_encode(instance_id)
        ))
        .bearer_auth(token)
        .send()
        .await
        .context("asking the cloud what this machine would be called")?
        .error_for_status()
        .context("the cloud would not name this machine")?
        .json()
        .await?;

    let csr_pem = signing_request(&assigned.name)?;
    let issued: IssuedCertificate = client
        .post(format!("{base}{}", crate::api::VENUE_CERTS_PATH))
        .bearer_auth(token)
        .json(&CertificateRequest {
            instance_id: instance_id.to_owned(),
            address: address.to_string(),
            csr_pem,
        })
        .send()
        .await
        .context("asking the cloud for a certificate")?
        .error_for_status()
        .context("the cloud would not issue a certificate")?
        .json()
        .await?;

    std::fs::create_dir_all(tls_dir())?;
    std::fs::write(certificate_path(), &issued.certificate_pem)
        .with_context(|| format!("writing {}", certificate_path().display()))?;
    std::fs::write(name_path(), &issued.name)?;

    tracing::info!(
        name = %issued.name,
        expires = %issued.expires_at,
        "this machine has a certificate the world already trusts"
    );
    Ok(issued)
}

/// Percent-encodes what goes in a query string, rather than a dependency for one call.
fn url_encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*byte as char)
            }
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}

/// The name this machine was last given, for an interface that wants to show it.
pub fn assigned_name() -> Option<String> {
    std::fs::read_to_string(name_path()).ok().map(|n| n.trim().to_owned())
}

/// Keeps the certificate fresh, for as long as the process runs.
///
/// One pass a day plus one at startup: certificates last ninety days and renewal opens
/// thirty days out, so there is no hurry — and a failure is a warning rather than
/// anything louder, because the machine goes on serving whatever it has.
pub async fn keep_fresh(
    cloud_url: String,
    instance_id: String,
    token: std::sync::Arc<dyn Fn() -> Option<String> + Send + Sync>,
) {
    loop {
        if needs_renewal(&certificate_path()) {
            match (token(), crate::http::lan_address()) {
                (Some(token), Some(address)) => {
                    if let Err(e) = obtain(&cloud_url, &token, &instance_id, address).await {
                        tracing::warn!("could not get a certificate for this machine: {e:#}");
                    }
                }
                (None, _) => tracing::debug!("no cloud session yet; not asking for a certificate"),
                (_, None) => tracing::debug!(
                    "this machine has no address on a network, so a name would point nowhere"
                ),
            }
        }
        tokio::time::sleep(std::time::Duration::from_secs(24 * 3600)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_or_expired_certificate_is_asked_for_again() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("nothing.crt");
        assert!(needs_renewal(&missing), "there is nothing to serve");

        // Something that is not a certificate at all: a half-written file, or a disk that
        // lost a sector. Treated as "no certificate", which is what stops a machine
        // serving bytes no browser will accept.
        let rubbish = dir.path().join("rubbish.crt");
        std::fs::write(&rubbish, "-----BEGIN CERTIFICATE-----\nnonsense\n").unwrap();
        assert!(needs_renewal(&rubbish));
    }

    #[test]
    fn a_fresh_certificate_is_left_alone_and_its_expiry_is_read_back() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("fresh.crt");
        // rcgen's default validity is comfortably beyond the renewal window.
        let made = rcgen::generate_simple_self_signed(vec!["laptop.example".to_owned()]).unwrap();
        std::fs::write(&path, made.cert.pem()).unwrap();

        let when = expires_at(&path).expect("an expiry");
        assert!(when > chrono::Utc::now(), "it has not expired yet");
        assert!(!needs_renewal(&path), "nothing to do for weeks");
    }

    #[test]
    fn a_signing_request_names_the_machine_and_keeps_the_key() {
        let dir = tempfile::tempdir().unwrap();
        // SAFETY: this test owns the variable for its duration; no other test reads it.
        unsafe { std::env::set_var("STEEL_TLS_DIR", dir.path()) };

        let csr = signing_request("finish-laptop.venue.example").unwrap();
        assert!(csr.contains("BEGIN CERTIFICATE REQUEST"));
        // The key is here, and is what a second request reuses: a new key every ninety
        // days would be churn with no benefit.
        let key = std::fs::read_to_string(dir.path().join("venue.key")).unwrap();
        let again = signing_request("finish-laptop.venue.example").unwrap();
        assert_eq!(std::fs::read_to_string(dir.path().join("venue.key")).unwrap(), key);
        assert!(again.contains("BEGIN CERTIFICATE REQUEST"));

        unsafe { std::env::remove_var("STEEL_TLS_DIR") };
    }
}
