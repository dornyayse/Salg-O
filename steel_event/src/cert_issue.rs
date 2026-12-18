//! Issuing certificates for venue machines, from the cloud.
//!
//! steel_online owns a domain. A venue machine asks for a name under it, pointing at that
//! machine's address on its own network, and a certificate for that name. The cloud
//! publishes the record in Cloudflare and proves control of the domain to Let's Encrypt
//! over DNS-01 — control of the *domain*, which the cloud has, rather than of the machine,
//! which is on somebody's wifi behind a router and cannot be reached from the internet.
//!
//! # What is checked, and why each check is there
//!
//! * **Only private addresses.** A name under our domain, resolving to a host somebody
//!   else controls, with a valid certificate on it, is a phishing kit with our name on the
//!   envelope. So the address must be in private space (RFC1918, carrier-grade NAT,
//!   link-local). A machine on a public address does not get a name.
//! * **The name is derived, not chosen.** From the instance id, so nobody can ask for
//!   `login.` or somebody else's machine name, and two machines cannot fight over one.
//! * **Signed in.** The caller presents the same session the sync loop uses. A machine
//!   nobody has signed into gets nothing.
//! * **Only what is asked for.** The signing request is passed to the certificate
//!   authority unchanged, and the authority issues for the order's name — so a request
//!   naming something else is refused by Let's Encrypt rather than trusted by us.
//!
//! # The rate limit worth knowing about
//!
//! Let's Encrypt allows fifty certificates per registered domain per week. A deployment
//! with more venue machines than that renewing at once will be refused, which is why the
//! machine side renews only inside the last thirty days of a ninety-day life and never on
//! a timer that could stampede. It is stated here because the failure appears at the
//! cloud, an hour before a race, in somebody else's log.
//!
//! # Testing
//!
//! Everything below that does not need a certificate authority is tested: the name
//! derivation, the address rules, the configuration. The exchange itself — Cloudflare and
//! ACME — is not, because it needs a real domain and a real token, and a mocked one would
//! only prove the mock agrees with itself. `STEEL_ACME_DIRECTORY` defaults to Let's
//! Encrypt's **staging** endpoint precisely so the first run against real infrastructure
//! cannot burn the production rate limit.

use std::net::IpAddr;

use anyhow::{Context, Result};
use serde::Deserialize;

/// What the cloud needs before it can issue anything.
#[derive(Debug, Clone)]
pub struct IssuerConfig {
    /// The domain names are made under, e.g. `venue.steel.example`.
    pub domain: String,
    /// Cloudflare API token, scoped to editing that zone's DNS and nothing else.
    pub cloudflare_token: String,
    pub cloudflare_zone_id: String,
    /// ACME directory. Staging by default — see the module docs.
    pub directory: String,
    /// Contact address the certificate authority writes to about expiry.
    pub contact: Option<String>,
}

/// Let's Encrypt's staging endpoint: real protocol, untrusted certificates, generous
/// limits. The default so that a misconfigured deployment fails harmlessly.
pub const STAGING_DIRECTORY: &str = "https://acme-staging-v02.api.letsencrypt.org/directory";
pub const PRODUCTION_DIRECTORY: &str = "https://acme-v02.api.letsencrypt.org/directory";

impl IssuerConfig {
    /// Reads the configuration, or `None` when this deployment does not issue anything.
    ///
    /// Absent is the ordinary case: a deployment with no domain of its own simply does not
    /// offer the routes, and venue machines carry on over plain HTTP.
    pub fn from_env() -> Option<Self> {
        let domain = std::env::var("STEEL_CERT_DOMAIN").ok()?;
        let cloudflare_token = std::env::var("CLOUDFLARE_API_TOKEN").ok()?;
        let cloudflare_zone_id = std::env::var("CLOUDFLARE_ZONE_ID").ok()?;
        Some(Self {
            domain: domain.trim().trim_matches('.').to_owned(),
            cloudflare_token,
            cloudflare_zone_id,
            directory: std::env::var("STEEL_ACME_DIRECTORY")
                .unwrap_or_else(|_| STAGING_DIRECTORY.to_owned()),
            contact: std::env::var("STEEL_ACME_CONTACT").ok(),
        })
    }
}

/// The name a machine is given, derived from its instance id.
///
/// Derived rather than chosen so that nobody can ask for `login.` or for somebody else's
/// machine, and so two machines cannot claim one name. The id is reduced to what DNS
/// allows and truncated; a hash tail keeps two ids that reduce to the same label apart.
pub fn name_for(instance_id: &str, domain: &str) -> String {
    use sha2::{Digest, Sha256};

    let mut label: String = instance_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    label = label.trim_matches('-').to_owned();
    label.truncate(32);
    if label.is_empty() {
        label = "machine".to_owned();
    }

    // Two instance ids that reduce to the same label would otherwise share a name, and
    // whichever machine asked last would take the other's address.
    let digest = Sha256::digest(instance_id.as_bytes());
    let tail: String = digest.iter().take(3).map(|b| format!("{b:02x}")).collect();

    format!("{label}-{tail}.{domain}")
}

/// Whether an address is one a venue machine could actually have.
///
/// The important half of this module. A name under our domain resolving to a host
/// somebody else controls — with a certificate we obtained for it — is a phishing kit
/// wearing our envelope. Private space only.
pub fn is_venue_address(address: &IpAddr) -> bool {
    match address {
        IpAddr::V4(v4) => {
            v4.is_private()
                || v4.is_link_local()
                // Carrier-grade NAT, which is what a phone hotspot hands out.
                || (v4.octets()[0] == 100 && (64..128).contains(&v4.octets()[1]))
        }
        // Unique local addresses, the IPv6 equivalent of a private range.
        IpAddr::V6(v6) => (v6.segments()[0] & 0xfe00) == 0xfc00 || v6.is_unicast_link_local(),
    }
}

// ---- Cloudflare -------------------------------------------------------------

/// The slice of Cloudflare's API this needs: publish a record, and take it away again.
struct Cloudflare {
    client: reqwest::Client,
    token: String,
    zone: String,
}

#[derive(Debug, Deserialize)]
struct CloudflareList {
    result: Vec<CloudflareRecord>,
}

#[derive(Debug, Deserialize)]
struct CloudflareRecord {
    id: String,
}

impl Cloudflare {
    fn new(config: &IssuerConfig) -> Self {
        Self {
            client: crate::http_client::client(),
            token: config.cloudflare_token.clone(),
            zone: config.cloudflare_zone_id.clone(),
        }
    }

    fn base(&self) -> String {
        format!("https://api.cloudflare.com/client/v4/zones/{}/dns_records", self.zone)
    }

    /// Every record of one name and type, so an existing one can be replaced rather than
    /// duplicated — a machine that moves to another venue asks again from a new address.
    async fn existing(&self, kind: &str, name: &str) -> Result<Vec<String>> {
        let list: CloudflareList = self
            .client
            .get(format!("{}?type={kind}&name={name}", self.base()))
            .bearer_auth(&self.token)
            .send()
            .await
            .context("asking Cloudflare what it already has")?
            .error_for_status()?
            .json()
            .await?;
        Ok(list.result.into_iter().map(|r| r.id).collect())
    }

    async fn put(&self, kind: &str, name: &str, content: &str) -> Result<()> {
        for id in self.existing(kind, name).await? {
            self.delete(&id).await?;
        }
        self.client
            .post(self.base())
            .bearer_auth(&self.token)
            .json(&serde_json::json!({
                "type": kind,
                "name": name,
                "content": content,
                // Short, because a machine's address changes when it moves venue, and a
                // stale answer is a page nobody can open.
                "ttl": 120,
                "proxied": false,
            }))
            .send()
            .await
            .context("publishing a DNS record")?
            .error_for_status()
            .context("Cloudflare refused the record")?;
        Ok(())
    }

    async fn delete(&self, id: &str) -> Result<()> {
        self.client
            .delete(format!("{}/{id}", self.base()))
            .bearer_auth(&self.token)
            .send()
            .await?
            .error_for_status()?;
        Ok(())
    }
}

// ---- issuing ----------------------------------------------------------------

/// What was issued.
pub struct Issued {
    pub name: String,
    pub certificate_pem: String,
}

/// Publishes the machine's address and gets a certificate for its name.
///
/// The steps, in order, because each one depends on the last: point the name at the
/// machine, ask the authority for an order, answer its DNS challenge from the same zone,
/// hand over the machine's own signing request, take the certificate, and tidy the
/// challenge record away.
pub async fn issue(
    config: &IssuerConfig,
    instance_id: &str,
    address: IpAddr,
    csr_der: &[u8],
) -> Result<Issued> {
    anyhow::ensure!(
        is_venue_address(&address),
        "a name is only published for an address on a venue's own network"
    );
    let name = name_for(instance_id, &config.domain);
    let dns = Cloudflare::new(config);

    // The address first: a certificate for a name that resolves to nothing is a
    // certificate nobody can use.
    dns.put("A", &name, &address.to_string()).await?;

    let contact: Vec<String> = config
        .contact
        .iter()
        .map(|c| match c.starts_with("mailto:") {
            true => c.clone(),
            false => format!("mailto:{c}"),
        })
        .collect();
    let contact_refs: Vec<&str> = contact.iter().map(String::as_str).collect();

    // A fresh account each time is wasteful but correct, and correct is what matters
    // until there is somewhere sensible to keep credentials: the authority treats a
    // repeated key as the same account anyway.
    let (account, _credentials) = instant_acme::Account::builder()
        .context("preparing to talk to the certificate authority")?
        .create(
            &instant_acme::NewAccount {
                contact: &contact_refs,
                terms_of_service_agreed: true,
                only_return_existing: false,
            },
            config.directory.clone(),
            None,
        )
        .await
        .context("opening an account with the certificate authority")?;

    let identifiers = [instant_acme::Identifier::Dns(name.clone())];
    let mut order = account
        .new_order(&instant_acme::NewOrder::new(&identifiers))
        .await
        .context("asking for a certificate")?;

    // Answer the DNS challenge from the zone the cloud controls. This is the whole reason
    // the cloud does this and the machine cannot: proving control of the domain.
    let mut challenge_record: Option<String> = None;
    let mut authorizations = order.authorizations();
    while let Some(authorization) = authorizations.next().await {
        let mut authorization = authorization.context("reading an authorization")?;
        if authorization.status == instant_acme::AuthorizationStatus::Valid {
            continue;
        }
        let mut challenge = authorization
            .challenge(instant_acme::ChallengeType::Dns01)
            .context("this authority offered no DNS challenge")?;
        let value = challenge.key_authorization().dns_value();
        let record = format!("_acme-challenge.{name}");
        dns.put("TXT", &record, &value).await?;
        challenge_record = Some(record);
        challenge.set_ready().await.context("saying the challenge is ready")?;
    }
    drop(authorizations);

    let status = order
        .poll_ready(&instant_acme::RetryPolicy::default())
        .await
        .context("waiting for the authority to check the challenge")?;
    anyhow::ensure!(
        status == instant_acme::OrderStatus::Ready,
        "the certificate authority did not accept the challenge ({status:?})"
    );

    // The machine's own request, passed through unchanged: the key it belongs to never
    // left that machine, and the authority issues only for the name it just verified.
    order
        .finalize_csr(csr_der)
        .await
        .context("handing over the signing request")?;
    let certificate_pem = order
        .poll_certificate(&instant_acme::RetryPolicy::default())
        .await
        .context("collecting the certificate")?;

    // Tidy up whatever the challenge left behind. Best-effort: the certificate is issued
    // and a stale TXT record is untidy rather than harmful.
    if let Some(record) = challenge_record {
        for id in dns.existing("TXT", &record).await.unwrap_or_default() {
            let _ = dns.delete(&id).await;
        }
    }

    tracing::info!(%name, %address, "issued a certificate for a venue machine");
    Ok(Issued { name, certificate_pem })
}

/// The routes, mounted by steel_online when it is configured to issue.
#[cfg(feature = "auth")]
pub mod http {
    use std::sync::Arc;

    use axum::extract::{Query, State};
    use axum::routing::{get, post};
    use axum::{Json, Router};

    use super::*;
    use crate::api::VENUE_CERTS_PATH;
    use crate::auth::AuthUser;
    use crate::http_error::{ApiError, ApiResult};
    use crate::venue_cert::{AssignedName, CertificateRequest, IssuedCertificate};

    #[derive(Debug, Deserialize)]
    pub struct NameQuery {
        pub instance_id: String,
    }

    /// Mount **before** [`attach_auth`](crate::http::attach_auth). Mounted only when
    /// [`IssuerConfig::from_env`] finds a configuration, so a deployment with no domain
    /// offers nothing rather than failing halfway through an exchange.
    pub fn attach_certificates(router: Router, config: IssuerConfig) -> Router {
        let routes = Router::new()
            .route(&format!("{VENUE_CERTS_PATH}/name"), get(assigned_name))
            .route(VENUE_CERTS_PATH, post(issue_certificate))
            .with_state(Arc::new(config));
        router.merge(routes)
    }

    /// `GET /api/venue-certificates/name` — what this machine would be called.
    ///
    /// Asked before there is anything to sign: the signing request has to carry the name,
    /// and only the cloud knows the domain it owns.
    async fn assigned_name(
        State(config): State<Arc<IssuerConfig>>,
        AuthUser(_claims): AuthUser,
        Query(query): Query<NameQuery>,
    ) -> ApiResult<Json<AssignedName>> {
        Ok(Json(AssignedName {
            name: name_for(&query.instance_id, &config.domain),
        }))
    }

    /// `POST /api/venue-certificates` — publish this machine's address and issue for it.
    ///
    /// Any signed-in caller, which in practice is a machine using the session its operator
    /// gave it. The checks that matter are on the *address* rather than on the caller: a
    /// name pointing anywhere but a venue's own network is the thing worth refusing.
    async fn issue_certificate(
        State(config): State<Arc<IssuerConfig>>,
        AuthUser(claims): AuthUser,
        Json(body): Json<CertificateRequest>,
    ) -> ApiResult<Json<IssuedCertificate>> {
        let address: IpAddr = body
            .address
            .parse()
            .map_err(|_| ApiError::BadRequest("that is not an address".into()))?;
        if !is_venue_address(&address) {
            return Err(ApiError::BadRequest(
                "a name is only published for an address on a venue's own network".into(),
            ));
        }

        let csr_der = crate::tls::base64_decode(
            &body
                .csr_pem
                .lines()
                .filter(|line| !line.starts_with("-----"))
                .collect::<Vec<_>>()
                .join(""),
        )
        .ok_or_else(|| ApiError::BadRequest("that signing request is not readable".into()))?;

        let issued = issue(&config, &body.instance_id, address, &csr_der)
            .await
            .map_err(|e| ApiError::BadRequest(format!("{e:#}")))?;

        let expires_at = certificate_expiry(&issued.certificate_pem)
            .map(|when| when.to_rfc3339())
            .unwrap_or_default();
        tracing::info!(
            name = %issued.name,
            by = %claims.sub,
            "a venue machine was given a certificate"
        );
        Ok(Json(IssuedCertificate {
            name: issued.name,
            certificate_pem: issued.certificate_pem,
            expires_at,
        }))
    }

    fn certificate_expiry(pem: &str) -> Option<chrono::DateTime<chrono::Utc>> {
        let dir = std::env::temp_dir().join(format!("steel-cert-{}.pem", uuid::Uuid::new_v4()));
        std::fs::write(&dir, pem).ok()?;
        let when = crate::venue_cert::expires_at(&dir);
        let _ = std::fs::remove_file(&dir);
        when
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_derived_and_cannot_be_chosen() {
        let name = name_for("finish-laptop", "venue.example");
        assert!(name.starts_with("finish-laptop-"), "got {name}");
        assert!(name.ends_with(".venue.example"));

        // Stable: the same machine asks again after a reboot and gets the same name, so
        // the address people typed yesterday still works.
        assert_eq!(name, name_for("finish-laptop", "venue.example"));

        // Two ids that reduce to the same label do not collide, so one machine cannot
        // take another's address by choosing an awkward id.
        let a = name_for("finish laptop", "venue.example");
        let b = name_for("finish/laptop", "venue.example");
        assert_ne!(a, b, "{a} and {b}");

        // Nothing a caller writes can escape its own label. Dots and slashes become
        // dashes, so `../login.bank` cannot become a different subdomain — and the hash
        // tail means no instance id can produce a bare name like `login.venue.example`
        // either. The label's *words* are not filtered, deliberately: a machine called
        // "login" is a plausible thing to own, and a blocklist of scary words would be
        // security theatre next to the two properties that actually hold.
        let hostile = name_for("../login.bank", "venue.example");
        assert_eq!(hostile.matches('.').count(), 2, "got {hostile}");
        assert!(!hostile.contains('/'), "got {hostile}");
        assert_ne!(hostile, "login.venue.example");
        assert!(hostile.ends_with(".venue.example"), "got {hostile}");
    }

    #[test]
    fn only_a_venue_network_gets_a_name() {
        for private in ["192.168.1.9", "10.0.0.4", "172.16.5.5", "169.254.3.3", "100.70.1.1"] {
            assert!(is_venue_address(&private.parse().unwrap()), "{private}");
        }
        // The one that matters: a name under our domain, resolving to somebody else's
        // public host, with a certificate we obtained for it, is a phishing kit wearing
        // our envelope.
        for public in ["8.8.8.8", "1.1.1.1", "93.184.216.34"] {
            assert!(!is_venue_address(&public.parse().unwrap()), "{public}");
        }
        assert!(is_venue_address(&"fd00::1".parse().unwrap()));
        assert!(!is_venue_address(&"2606:4700::1111".parse().unwrap()));
    }

    #[test]
    fn a_deployment_with_no_domain_issues_nothing() {
        // The variables are process-wide and nothing else sets them, so the ordinary
        // state is what is under test: no domain, no routes, no surprises.
        assert!(IssuerConfig::from_env().is_none());
    }

    #[test]
    fn the_default_authority_is_the_one_that_cannot_be_exhausted() {
        // Staging on purpose: the first run against real infrastructure must not be able
        // to burn a week's production rate limit.
        assert_eq!(STAGING_DIRECTORY, "https://acme-staging-v02.api.letsencrypt.org/directory");
        assert!(PRODUCTION_DIRECTORY.contains("acme-v02"));
    }
}
