//! Authenticated storage bound to the client business id. The first 24
//! bytes are the random XChaCha20 nonce.
use chacha20poly1305::{
    AeadCore, KeyInit, XChaCha20Poly1305,
    aead::{Aead, Error, OsRng, Payload},
};

#[derive(Clone)]
pub struct TokenKey(XChaCha20Poly1305);

impl TokenKey {
    pub fn new(key: [u8; 32]) -> Self {
        Self(XChaCha20Poly1305::new(&key.into()))
    }
    pub fn encrypt(&self, business: &str, token: &str) -> Result<Vec<u8>, Error> {
        let nonce = XChaCha20Poly1305::generate_nonce(&mut OsRng);
        let mut data = nonce.to_vec();
        data.extend(self.0.encrypt(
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
        String::from_utf8(self.0.decrypt(
            nonce.into(),
            Payload {
                msg,
                aad: business.as_bytes(),
            },
        )?)
        .map_err(|_| Error)
    }
}
