//! Authenticated storage bound to the client business id. The first 24
//! bytes are the random XChaCha20 nonce. Button signatures use a separate
//! signing key derived from the same instance key.
use chacha20poly1305::{
    AeadCore, KeyInit, XChaCha20Poly1305,
    aead::{Aead, Error, OsRng, Payload},
};

use hmac::{Hmac, Mac};
use sha2::Sha256;
use uuid::Uuid;

#[derive(Clone)]
pub struct TokenKey {
    cipher: XChaCha20Poly1305,
    tap_mac: Hmac<Sha256>,
}

/// An entry point in the immutable version that produced the message.
pub struct Tap {
    pub run_id: Uuid,
    pub flow_version_id: Uuid,
    pub node_id: Uuid,
    pub button_id: Uuid,
}

impl TokenKey {
    pub fn new(key: [u8; 32]) -> Self {
        let mut derive = <Hmac<Sha256> as Mac>::new_from_slice(&key).expect("valid HMAC key");
        derive.update(b"dmchat/button/v1");
        Self {
            cipher: XChaCha20Poly1305::new(&key.into()),
            tap_mac: <Hmac<Sha256> as Mac>::new_from_slice(&derive.finalize().into_bytes())
                .expect("valid HMAC key"),
        }
    }

    pub fn sign_tap(&self, tap: Tap) -> String {
        let data = format!(
            "{}.{}.{}.{}",
            tap.run_id, tap.flow_version_id, tap.node_id, tap.button_id
        );
        let mut mac = self.tap_mac.clone();
        mac.update(data.as_bytes());
        format!("{data}.{}", hex::encode(mac.finalize().into_bytes()))
    }

    pub fn verify_tap(&self, payload: &str) -> Option<Tap> {
        let (data, signature) = payload.rsplit_once('.')?;
        if data.len() != 4 * 36 + 3
            || signature.len() != 64
            || signature.bytes().any(|b| b.is_ascii_uppercase())
        {
            return None;
        }
        let mut mac = self.tap_mac.clone();
        mac.update(data.as_bytes());
        mac.verify_slice(&hex::decode(signature).ok()?).ok()?;
        let mut ids = data.split('.');
        Some(Tap {
            run_id: ids.next()?.parse().ok()?,
            flow_version_id: ids.next()?.parse().ok()?,
            node_id: ids.next()?.parse().ok()?,
            button_id: ids.next()?.parse().ok()?,
        })
    }

    pub fn encrypt(&self, business: &str, token: &str) -> Result<Vec<u8>, Error> {
        let nonce = XChaCha20Poly1305::generate_nonce(&mut OsRng);
        let mut data = nonce.to_vec();
        data.extend(self.cipher.encrypt(
            &nonce,
            Payload {
                msg: token.as_bytes(),
                aad: business.as_bytes(),
            },
        )?);
        Ok(data)
    }
    pub fn decrypt(&self, business: &str, data: &[u8]) -> Result<String, Error> {
        let (nonce, msg) = data.split_at_checked(24).ok_or(Error)?;
        String::from_utf8(self.cipher.decrypt(
            nonce.into(),
            Payload {
                msg,
                aad: business.as_bytes(),
            },
        )?)
        .map_err(|_| Error)
    }
}
