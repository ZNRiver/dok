// Added for Dok. Licensed under Apache-2.0.
use std::num::NonZeroU32;

use ring::{aead, pbkdf2};
use zeroize::Zeroizing;

const PLAIN: &[u8; 8] = b"DOKBK\x01\0\0";
const ENCRYPTED: &[u8; 8] = b"DOKBK\x01\0\x01";
const SALT_LEN: usize = 16;
const HEADER_LEN: usize = ENCRYPTED.len() + SALT_LEN + aead::NONCE_LEN;
const ITERATIONS: NonZeroU32 = NonZeroU32::new(600_000).unwrap();
pub(super) const MAX_FILE: usize = 64 * 1024 * 1024;

pub(super) fn is_encrypted(bytes: &[u8]) -> Result<bool, String> {
    if bytes.starts_with(ENCRYPTED) && bytes.len() >= HEADER_LEN + aead::MAX_TAG_LEN {
        Ok(true)
    } else if bytes.starts_with(PLAIN) && bytes.len() > PLAIN.len() {
        Ok(false)
    } else {
        Err("Invalid or unsupported Dok backup file.".into())
    }
}

fn key(password: &str, salt: &[u8]) -> Result<aead::LessSafeKey, String> {
    if password.is_empty() || password.len() > 1024 {
        return Err("Enter a backup password up to 1 KB.".into());
    }
    let mut derived = Zeroizing::new([0; 32]);
    pbkdf2::derive(
        pbkdf2::PBKDF2_HMAC_SHA256,
        ITERATIONS,
        salt,
        password.as_bytes(),
        &mut *derived,
    );
    let key = aead::UnboundKey::new(&aead::AES_256_GCM, &*derived)
        .map_err(|_| "Could not derive the backup key.")?;
    Ok(aead::LessSafeKey::new(key))
}

pub(super) fn encode(data: &[u8], password: Option<&str>) -> Result<Vec<u8>, String> {
    if data.len() > MAX_FILE - HEADER_LEN - aead::MAX_TAG_LEN {
        return Err("The backup exceeds the 64 MB limit.".into());
    }
    let Some(password) = password else {
        return Ok([PLAIN.as_slice(), data].concat());
    };
    let mut header = [0; HEADER_LEN];
    header[..ENCRYPTED.len()].copy_from_slice(ENCRYPTED);
    getrandom::fill(&mut header[ENCRYPTED.len()..])
        .map_err(|_| "Could not generate backup encryption parameters.")?;
    let (salt, nonce) = header[ENCRYPTED.len()..].split_at(SALT_LEN);
    let nonce = aead::Nonce::try_assume_unique_for_key(nonce).map_err(|_| "Invalid nonce.")?;
    let mut body = Zeroizing::new(data.to_vec());
    key(password, salt)?
        .seal_in_place_append_tag(nonce, aead::Aad::from(header), &mut *body)
        .map_err(|_| "Could not encrypt the backup.")?;
    Ok([header.as_slice(), &body].concat())
}

pub(super) fn decode(bytes: &[u8], password: Option<&str>) -> Result<Zeroizing<Vec<u8>>, String> {
    if bytes.len() > MAX_FILE {
        return Err("The backup exceeds the 64 MB limit.".into());
    }
    if !is_encrypted(bytes)? {
        return Ok(Zeroizing::new(bytes[PLAIN.len()..].to_vec()));
    }
    let password = password.ok_or("Enter the password for this backup.")?;
    let (header, ciphertext) = bytes.split_at(HEADER_LEN);
    let (salt, nonce) = header[ENCRYPTED.len()..].split_at(SALT_LEN);
    let nonce = aead::Nonce::try_assume_unique_for_key(nonce).map_err(|_| "Invalid nonce.")?;
    let mut body = Zeroizing::new(ciphertext.to_vec());
    let length = key(password, salt)?
        .open_in_place(nonce, aead::Aad::from(header), &mut body)
        .map_err(|_| "Incorrect password or damaged backup.")?
        .len();
    body.truncate(length);
    Ok(body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backup_authenticates_content_and_rejects_wrong_password() {
        let content = b"sample sensitive SSH credential";
        let mut encoded = encode(content, Some("a long backup password")).unwrap();
        assert!(is_encrypted(&encoded).unwrap());
        assert!(!encoded.windows(content.len()).any(|part| part == content));
        assert_eq!(
            &**decode(&encoded, Some("a long backup password")).unwrap(),
            content
        );
        assert!(decode(&encoded, None).is_err());
        assert!(decode(&encoded, Some("wrong password")).is_err());
        encoded[HEADER_LEN] ^= 1;
        assert!(decode(&encoded, Some("a long backup password")).is_err());
    }

    #[test]
    fn backup_plain_format_preserves_content_and_rejects_unknown_version() {
        let mut encoded = encode(b"preferences", None).unwrap();
        assert!(!is_encrypted(&encoded).unwrap());
        assert_eq!(&**decode(&encoded, None).unwrap(), b"preferences");
        encoded[5] = 2;
        assert!(is_encrypted(&encoded).is_err());
    }
}
