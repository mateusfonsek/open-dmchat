//! Webhook signature: `X-Hub-Signature-256: sha256=<hex>` where `<hex>` is the
//! HMAC-SHA256 of the raw request body keyed with the Meta app secret.

use hmac::{Hmac, Mac};
use sha2::Sha256;

/// Name of the header carrying the signature.
pub const SIGNATURE_HEADER: &str = "x-hub-signature-256";

const PREFIX: &str = "sha256=";

type HmacSha256 = Hmac<Sha256>;

fn mac(app_secret: &[u8], body: &[u8]) -> HmacSha256 {
    let mut mac = HmacSha256::new_from_slice(app_secret).expect("HMAC accepts keys of any length");
    mac.update(body);
    mac
}

/// Computes the header value Meta would send for `body`.
pub fn sign(app_secret: &[u8], body: &[u8]) -> String {
    let digest = mac(app_secret, body).finalize().into_bytes();
    format!("{PREFIX}{}", hex::encode(digest))
}

/// Returns `true` when `header` is a valid signature of `body`.
///
/// The comparison is constant-time. A missing, malformed or wrong header is
/// rejected.
pub fn verify(app_secret: &[u8], body: &[u8], header: Option<&str>) -> bool {
    let Some(hex_digest) = header.and_then(|h| h.trim().strip_prefix(PREFIX)) else {
        return false;
    };
    let Ok(expected) = hex::decode(hex_digest) else {
        return false;
    };
    mac(app_secret, body).verify_slice(&expected).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECRET: &[u8] = b"test-app-secret";
    const BODY: &[u8] = br#"{"object":"instagram","entry":[]}"#;

    #[test]
    fn accepts_its_own_signature() {
        assert!(verify(SECRET, BODY, Some(&sign(SECRET, BODY))));
    }

    #[test]
    fn rejects_missing_malformed_and_wrong_signatures() {
        assert!(!verify(SECRET, BODY, None));
        assert!(!verify(SECRET, BODY, Some("")));
        assert!(!verify(SECRET, BODY, Some("sha256=not-hex")));
        assert!(!verify(
            SECRET,
            BODY,
            Some(&sign(SECRET, BODY)[PREFIX.len()..])
        ));
        assert!(!verify(SECRET, BODY, Some(&sign(b"other-secret", BODY))));
        assert!(!verify(SECRET, b"tampered", Some(&sign(SECRET, BODY))));
    }

    #[test]
    fn matches_a_known_vector() {
        // HMAC-SHA256("key", "The quick brown fox jumps over the lazy dog")
        assert_eq!(
            sign(b"key", b"The quick brown fox jumps over the lazy dog"),
            "sha256=f7bc83f430538424b13298e6aa6fb143ef4d59a14946175997479dbc2d1a3cd8"
        );
    }
}
