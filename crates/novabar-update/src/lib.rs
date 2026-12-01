//! Signed auto-update.
//!
//! A release publishes `latest.json`:
//!
//! ```json
//! { "version": "0.2.0",
//!   "url": "https://…/NovaBar-0.2.0-x64.msi",
//!   "sha256": "<hex of the MSI>",
//!   "notes": "…",
//!   "signature": "<base64 Ed25519 signature>" }
//! ```
//!
//! The signature covers `novabar-update-v1\n{version}\n{url}\n{sha256}` and is
//! checked against a public key compiled into the app, so neither the feed
//! host nor anyone in the middle can push a different installer. The MSI is
//! then verified against the signed SHA-256 before it may be installed.
//!
//! Updates are **disabled** unless the build sets both `NOVABAR_UPDATE_FEED`
//! (an https URL) and `NOVABAR_UPDATE_PUBKEY` (base64 Ed25519 public key).

use std::path::{Path, PathBuf};

use base64::Engine;
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use novabar_integrations::{check_status, transport_error, Http};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use url::Url;

const DOMAIN: &str = "novabar-update-v1";
const MAX_MANIFEST: usize = 64 * 1024;
const MAX_INSTALLER: u64 = 200 * 1024 * 1024;
const B64: base64::engine::GeneralPurpose = base64::engine::general_purpose::STANDARD;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum UpdateError {
    #[error("updates are not configured in this build")]
    NotConfigured,
    #[error("network: {0}")]
    Network(String),
    #[error("invalid manifest: {0}")]
    BadManifest(String),
    #[error("signature check failed — update rejected")]
    BadSignature,
    #[error("download does not match the signed checksum — update rejected")]
    HashMismatch,
    #[error("download too large")]
    TooLarge,
    #[error("file error: {0}")]
    Io(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub version: String,
    pub url: String,
    pub sha256: String,
    #[serde(default)]
    pub notes: String,
    pub signature: String,
}

/// Where to look for updates and whom to trust.
#[derive(Debug, Clone)]
pub struct UpdateConfig {
    pub feed: Url,
    pub key: VerifyingKey,
}

impl UpdateConfig {
    /// Read the compile-time configuration; `None` = updates disabled.
    pub fn from_build() -> Option<Self> {
        Self::new(option_env!("NOVABAR_UPDATE_FEED")?, option_env!("NOVABAR_UPDATE_PUBKEY")?).ok()
    }

    pub fn new(feed: &str, public_key_b64: &str) -> Result<Self, UpdateError> {
        let feed = Url::parse(feed).map_err(|e| UpdateError::BadManifest(e.to_string()))?;
        if feed.scheme() != "https" {
            return Err(UpdateError::BadManifest("feed must be https".into()));
        }
        Ok(Self { feed, key: decode_public_key(public_key_b64)? })
    }
}

pub fn decode_public_key(b64: &str) -> Result<VerifyingKey, UpdateError> {
    let bytes: [u8; 32] = B64
        .decode(b64.trim())
        .ok()
        .and_then(|v| v.try_into().ok())
        .ok_or_else(|| UpdateError::BadManifest("public key must be 32 bytes of base64".into()))?;
    VerifyingKey::from_bytes(&bytes).map_err(|_| UpdateError::BadManifest("invalid public key".into()))
}

fn message(version: &str, url: &str, sha256: &str) -> Vec<u8> {
    format!("{DOMAIN}\n{version}\n{url}\n{sha256}").into_bytes()
}

/// Versions are `MAJOR.MINOR.PATCH[-pre]`, digits/letters/dots/hyphens only.
pub fn valid_version(v: &str) -> bool {
    let core = v.split('-').next().unwrap_or("");
    let parts: Vec<&str> = core.split('.').collect();
    parts.len() == 3
        && parts.iter().all(|p| !p.is_empty() && p.len() <= 6 && p.bytes().all(|b| b.is_ascii_digit()))
        && v.len() <= 40
        && v.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
}

fn parse_version(v: &str) -> Option<([u64; 3], Option<&str>)> {
    if !valid_version(v) {
        return None;
    }
    let (core, pre) = match v.split_once('-') {
        Some((c, p)) => (c, Some(p)),
        None => (v, None),
    };
    let mut n = [0u64; 3];
    for (i, p) in core.split('.').enumerate() {
        n[i] = p.parse().ok()?;
    }
    Some((n, pre))
}

/// `candidate > current` by semantic-version precedence (pre-release < release).
pub fn is_newer(candidate: &str, current: &str) -> bool {
    let (Some((a, ap)), Some((b, bp))) = (parse_version(candidate), parse_version(current)) else {
        return false;
    };
    match a.cmp(&b) {
        std::cmp::Ordering::Greater => true,
        std::cmp::Ordering::Less => false,
        std::cmp::Ordering::Equal => match (ap, bp) {
            (None, Some(_)) => true,
            (Some(x), Some(y)) => x > y,
            _ => false,
        },
    }
}

/// Create a signed manifest (release tooling).
pub fn sign(key: &SigningKey, version: &str, url: &str, sha256: &str, notes: &str) -> Result<Manifest, UpdateError> {
    let m = Manifest {
        version: version.into(),
        url: url.into(),
        sha256: sha256.to_ascii_lowercase(),
        notes: notes.into(),
        signature: String::new(),
    };
    validate_fields(&m)?;
    let sig = key.sign(&message(&m.version, &m.url, &m.sha256));
    Ok(Manifest { signature: B64.encode(sig.to_bytes()), ..m })
}

fn validate_fields(m: &Manifest) -> Result<(), UpdateError> {
    if !valid_version(&m.version) {
        return Err(UpdateError::BadManifest("bad version".into()));
    }
    let url = Url::parse(&m.url).map_err(|e| UpdateError::BadManifest(e.to_string()))?;
    if url.scheme() != "https" {
        return Err(UpdateError::BadManifest("installer URL must be https".into()));
    }
    if m.sha256.len() != 64 || !m.sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(UpdateError::BadManifest("sha256 must be 64 hex characters".into()));
    }
    Ok(())
}

/// Check fields and the Ed25519 signature (strict verification).
pub fn verify(m: &Manifest, key: &VerifyingKey) -> Result<(), UpdateError> {
    validate_fields(m)?;
    let sig_bytes: [u8; 64] = B64
        .decode(m.signature.trim())
        .ok()
        .and_then(|v| v.try_into().ok())
        .ok_or(UpdateError::BadSignature)?;
    key.verify_strict(&message(&m.version, &m.url, &m.sha256.to_ascii_lowercase()), &Signature::from_bytes(&sig_bytes))
        .map_err(|_| UpdateError::BadSignature)
}

/// Fetch the feed; return a verified manifest if it is newer than `current`.
pub async fn check(http: &Http, cfg: &UpdateConfig, current: &str) -> Result<Option<Manifest>, UpdateError> {
    let resp = http.inner().get(cfg.feed.clone()).send().await.map_err(|e| UpdateError::Network(transport_error(e).summary()))?;
    let resp = check_status(resp).map_err(|e| UpdateError::Network(e.summary()))?;
    if resp.content_length().is_some_and(|n| n as usize > MAX_MANIFEST) {
        return Err(UpdateError::BadManifest("manifest too large".into()));
    }
    let bytes = resp.bytes().await.map_err(|e| UpdateError::Network(transport_error(e).summary()))?;
    if bytes.len() > MAX_MANIFEST {
        return Err(UpdateError::BadManifest("manifest too large".into()));
    }
    let m: Manifest = serde_json::from_slice(&bytes).map_err(|e| UpdateError::BadManifest(e.to_string()))?;
    verify(&m, &cfg.key)?;
    Ok(is_newer(&m.version, current).then_some(m))
}

pub fn sha256_hex(data: &[u8]) -> String {
    hex(&Sha256::digest(data))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Download the installer into `dir`, verifying size and the signed SHA-256.
/// Writes to a temporary name and renames only after verification, so a
/// partial or tampered file is never left looking like a valid installer.
pub async fn download(http: &Http, m: &Manifest, dir: &Path) -> Result<PathBuf, UpdateError> {
    validate_fields(m)?;
    download_inner(http, m, dir).await
}

async fn download_inner(http: &Http, m: &Manifest, dir: &Path) -> Result<PathBuf, UpdateError> {
    if !valid_version(&m.version) {
        return Err(UpdateError::BadManifest("bad version".into()));
    }
    std::fs::create_dir_all(dir).map_err(|e| UpdateError::Io(e.to_string()))?;
    let final_path = dir.join(format!("NovaBar-{}-x64.msi", m.version));
    let part = dir.join(format!("NovaBar-{}-x64.msi.part", m.version));
    let url = Url::parse(&m.url).map_err(|e| UpdateError::BadManifest(e.to_string()))?;
    let resp = http.inner().get(url).send().await.map_err(|e| UpdateError::Network(transport_error(e).summary()))?;
    let mut resp = check_status(resp).map_err(|e| UpdateError::Network(e.summary()))?;
    if resp.content_length().is_some_and(|n| n > MAX_INSTALLER) {
        return Err(UpdateError::TooLarge);
    }
    let mut file = tokio::fs::File::create(&part).await.map_err(|e| UpdateError::Io(e.to_string()))?;
    let mut hasher = Sha256::new();
    let mut total = 0u64;
    let result: Result<(), UpdateError> = async {
        use tokio::io::AsyncWriteExt;
        while let Some(chunk) = resp.chunk().await.map_err(|e| UpdateError::Network(transport_error(e).summary()))? {
            total += chunk.len() as u64;
            if total > MAX_INSTALLER {
                return Err(UpdateError::TooLarge);
            }
            hasher.update(&chunk);
            file.write_all(&chunk).await.map_err(|e| UpdateError::Io(e.to_string()))?;
        }
        file.flush().await.map_err(|e| UpdateError::Io(e.to_string()))?;
        Ok(())
    }
    .await;
    drop(file);
    let verified = result.and_then(|()| {
        if hex(&hasher.finalize()) == m.sha256.to_ascii_lowercase() {
            Ok(())
        } else {
            Err(UpdateError::HashMismatch)
        }
    });
    match verified {
        Ok(()) => {
            std::fs::rename(&part, &final_path).map_err(|e| UpdateError::Io(e.to_string()))?;
            Ok(final_path)
        }
        Err(e) => {
            let _ = std::fs::remove_file(&part);
            Err(e)
        }
    }
}

/// Generate a signing key from OS randomness (release tooling).
pub fn generate_key() -> Result<SigningKey, String> {
    let mut seed = [0u8; 32];
    getrandom::fill(&mut seed).map_err(|e| e.to_string())?;
    Ok(SigningKey::from_bytes(&seed))
}

pub fn encode_public_key(key: &VerifyingKey) -> String {
    B64.encode(key.to_bytes())
}

pub fn encode_secret_key(key: &SigningKey) -> String {
    B64.encode(key.to_bytes())
}

pub fn decode_secret_key(b64: &str) -> Result<SigningKey, String> {
    let bytes: [u8; 32] = B64
        .decode(b64.trim())
        .ok()
        .and_then(|v| v.try_into().ok())
        .ok_or("signing key must be 32 bytes of base64")?;
    Ok(SigningKey::from_bytes(&bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use novabar_integrations::testserver::{client, serve, Canned};

    fn key() -> SigningKey {
        SigningKey::from_bytes(&[7u8; 32])
    }

    const HASH: &str = "2c26b46b68ffc68ff99b453c1d30413413422d706483bfa0f98a5e886266e7ae"; // sha256("foo")

    #[test]
    fn versions() {
        assert!(is_newer("0.2.0", "0.1.9"));
        assert!(is_newer("1.0.0", "0.99.99"));
        assert!(is_newer("0.2.0", "0.2.0-beta.1"));
        assert!(is_newer("0.2.0-rc2", "0.2.0-rc1"));
        assert!(!is_newer("0.1.0", "0.1.0"));
        assert!(!is_newer("0.1.0", "0.2.0"));
        assert!(!is_newer("0.2.0-beta", "0.2.0"));
        assert!(!is_newer("../../evil", "0.1.0"));
        assert!(!valid_version("1.2"));
        assert!(!valid_version("1.2.3/../x"));
        assert_eq!(sha256_hex(b"foo"), HASH);
    }

    #[test]
    fn sign_verify_and_tamper() {
        let k = key();
        let m = sign(&k, "0.2.0", "https://example.com/NovaBar-0.2.0-x64.msi", HASH, "notes").unwrap();
        assert_eq!(verify(&m, &k.verifying_key()), Ok(()));
        // Notes are informational and not signed; everything else is.
        let mut t = m.clone();
        t.notes = "different".into();
        assert_eq!(verify(&t, &k.verifying_key()), Ok(()));
        for tamper in [
            |m: &mut Manifest| m.version = "9.9.9".into(),
            |m: &mut Manifest| m.url = "https://evil.example/x.msi".into(),
            |m: &mut Manifest| m.sha256 = "0".repeat(64),
        ] {
            let mut t = m.clone();
            tamper(&mut t);
            assert_eq!(verify(&t, &k.verifying_key()), Err(UpdateError::BadSignature));
        }
        let other = SigningKey::from_bytes(&[9u8; 32]);
        assert_eq!(verify(&m, &other.verifying_key()), Err(UpdateError::BadSignature));
        assert!(matches!(sign(&k, "0.2.0", "http://plain.example/x.msi", HASH, ""), Err(UpdateError::BadManifest(_))));
        assert!(UpdateConfig::new("http://feed.example/latest.json", &encode_public_key(&k.verifying_key())).is_err());
    }

    #[tokio::test]
    async fn check_and_download_end_to_end() {
        let k = key();
        let installer = b"pretend MSI bytes".to_vec();
        let hash = sha256_hex(&installer);
        // The test server is plain http; the signed URL is https, so point the
        // download at the server through a manifest whose URL we rewrite below.
        let signed = sign(&k, "0.9.0", "https://updates.example/NovaBar-0.9.0-x64.msi", &hash, "Faster").unwrap();
        let (base, _) = serve(vec![
            Canned::json("/latest.json", &serde_json::to_string(&signed).unwrap()),
            Canned::json("/NovaBar-0.9.0-x64.msi", std::str::from_utf8(&installer).unwrap()),
        ])
        .await;
        let http = client();
        let cfg = UpdateConfig { feed: Url::parse(&format!("{base}/latest.json")).unwrap(), key: k.verifying_key() };
        let found = check(&http, &cfg, "0.1.0").await.unwrap().expect("newer version");
        assert_eq!(found.version, "0.9.0");
        assert_eq!(check(&http, &cfg, "0.9.0").await.unwrap(), None, "not newer");

        // Download (test-only: swap the https URL for the local server after verification).
        let dir = std::env::temp_dir().join(format!("novabar-upd-{}", std::process::id()));
        assert!(generate_key().is_ok());
        let mut local = found.clone();
        local.url = format!("{base}/NovaBar-0.9.0-x64.msi");
        let path = download_unchecked_scheme(&http, &local, &dir).await.unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), installer);

        // A tampered download is rejected and leaves nothing behind.
        let mut wrong = local.clone();
        wrong.sha256 = "0".repeat(64);
        wrong.version = "0.9.1".into();
        assert_eq!(download_unchecked_scheme(&http, &wrong, &dir).await, Err(UpdateError::HashMismatch));
        assert!(!dir.join("NovaBar-0.9.1-x64.msi").exists());
        assert!(!dir.join("NovaBar-0.9.1-x64.msi.part").exists());
        std::fs::remove_dir_all(&dir).ok();

        // A manifest signed by someone else is refused at check time.
        let (base2, _) = serve(vec![Canned::json(
            "/latest.json",
            &serde_json::to_string(&sign(&SigningKey::from_bytes(&[1u8; 32]), "9.0.0", "https://evil.example/x.msi", HASH, "").unwrap())
                .unwrap(),
        )])
        .await;
        let cfg2 = UpdateConfig { feed: Url::parse(&format!("{base2}/latest.json")).unwrap(), key: k.verifying_key() };
        assert_eq!(check(&http, &cfg2, "0.1.0").await, Err(UpdateError::BadSignature));
    }

    /// Test helper: production `download` requires an https URL, but the
    /// local test server speaks http; exercise the same streaming/verification code.
    async fn download_unchecked_scheme(http: &Http, m: &Manifest, dir: &Path) -> Result<PathBuf, UpdateError> {
        download_inner(http, m, dir).await
    }
}
