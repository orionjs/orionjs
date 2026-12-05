//! Decryption of `orion-env` values. Mirrors packages/env/src/crypto.

use aes_gcm::{Aes256Gcm, KeyInit, Nonce, aead::Aead};
use base64::{Engine, engine::general_purpose::STANDARD};
use crypto_box::{PublicKey, SalsaBox, SecretKey};
use x_wing::{CIPHERTEXT_SIZE, DECAPSULATION_KEY_SIZE, Decapsulate, DecapsulationKey};

use crate::Error;

const POST_QUANTUM_PREFIX: &str = "pq1:";
const AES_NONCE_LENGTH: usize = 12;
const AES_TAG_LENGTH: usize = 16;
const BOX_NONCE_LENGTH: usize = 24;

pub fn is_post_quantum(value: &str) -> bool {
    value.starts_with(POST_QUANTUM_PREFIX)
}

/// Decrypts a value with the env file's secret key (post-quantum or legacy).
pub fn decrypt(secret_key: &str, encrypted: &str) -> Result<String, Error> {
    if is_post_quantum(secret_key) != is_post_quantum(encrypted) {
        return Err(Error::SchemeMismatch);
    }
    let bytes = if is_post_quantum(encrypted) {
        decrypt_post_quantum(secret_key, encrypted)?
    } else {
        decrypt_legacy(secret_key, encrypted)?
    };
    String::from_utf8(bytes).map_err(|_| Error::Decrypt)
}

fn decode_base64(value: &str) -> Result<Vec<u8>, Error> {
    STANDARD.decode(value).map_err(|_| Error::Decrypt)
}

/// X-Wing (ML-KEM-768 + X25519) shared secret as an AES-256-GCM key.
/// Payload: kemCipherText (1120) | nonce (12) | cipherText | authTag (16).
fn decrypt_post_quantum(secret_key: &str, encrypted: &str) -> Result<Vec<u8>, Error> {
    let key: [u8; DECAPSULATION_KEY_SIZE] = decode_base64(&secret_key[POST_QUANTUM_PREFIX.len()..])?
        .try_into()
        .map_err(|_| Error::InvalidKey)?;
    let payload = decode_base64(&encrypted[POST_QUANTUM_PREFIX.len()..])?;
    if payload.len() < CIPHERTEXT_SIZE + AES_NONCE_LENGTH + AES_TAG_LENGTH {
        return Err(Error::Decrypt);
    }
    let (kem_cipher_text, rest) = payload.split_at(CIPHERTEXT_SIZE);
    let (nonce, cipher_text_and_tag) = rest.split_at(AES_NONCE_LENGTH);
    let shared_secret = DecapsulationKey::from(key)
        .decapsulate_slice(kem_cipher_text)
        .map_err(|_| Error::Decrypt)?;
    let cipher = Aes256Gcm::new_from_slice(&shared_secret).map_err(|_| Error::Decrypt)?;
    cipher
        .decrypt(Nonce::from_slice(nonce), cipher_text_and_tag)
        .map_err(|_| Error::Decrypt)
}

/// tweetnacl box (X25519 + XSalsa20-Poly1305). Value: `ephemeralPublicKey:base64(nonce | box)`.
fn decrypt_legacy(secret_key: &str, encrypted: &str) -> Result<Vec<u8>, Error> {
    let secret: [u8; 32] = decode_base64(secret_key)?
        .try_into()
        .map_err(|_| Error::InvalidKey)?;
    let (public_key, message) = encrypted.split_once(':').ok_or(Error::Decrypt)?;
    let public: [u8; 32] = decode_base64(public_key)?
        .try_into()
        .map_err(|_| Error::Decrypt)?;
    let message = decode_base64(message)?;
    if message.len() < BOX_NONCE_LENGTH {
        return Err(Error::Decrypt);
    }
    let (nonce, cipher_text) = message.split_at(BOX_NONCE_LENGTH);
    SalsaBox::new(&PublicKey::from(public), &SecretKey::from(secret))
        .decrypt(nonce.into(), cipher_text)
        .map_err(|_| Error::Decrypt)
}
