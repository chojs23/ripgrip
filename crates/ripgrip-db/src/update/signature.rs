//! The signatures that `ssh-keygen -Y sign` makes. It is on every system, and keeps the key behind a passphrase.
//!
//! What it signs is not the text itself, but a frame with the purpose and the hash of the text:
//! <https://github.com/openssh/openssh-portable/blob/master/PROTOCOL.sshsig>

use base64::prelude::{BASE64_STANDARD, Engine as _};
use ring::{
    digest::{SHA512, digest},
    signature::{ED25519, UnparsedPublicKey},
};

const MAGIC: &[u8] = b"SSHSIG";
const KIND: &[u8] = b"ssh-ed25519";
/// A signature of the same key for something else does not count.
const PURPOSE: &[u8] = b"ripgrip-update";

#[derive(Clone)]
pub struct PublicKey(Vec<u8>);

impl PublicKey {
    /// Reads a line such as `ssh-ed25519 AAAAC3… comment`.
    pub fn read(line: &str) -> Option<Self> {
        let encoded = line.split_whitespace().nth(1)?;
        let bytes = BASE64_STANDARD.decode(encoded).ok()?;
        let mut rest = bytes.as_slice();
        (string(&mut rest)? == KIND).then_some(())?;
        Some(Self(string(&mut rest)?.to_vec()))
    }

    pub fn has_signed(&self, text: &[u8], signature: &str) -> bool {
        self.verify(text, signature).is_some()
    }

    fn verify(&self, text: &[u8], signature: &str) -> Option<()> {
        let encoded: String = signature.lines().filter(|line| !line.starts_with("-----")).map(str::trim).collect();
        let bytes = BASE64_STANDARD.decode(encoded).ok()?;
        let mut rest = bytes.strip_prefix(MAGIC)?.strip_prefix(&1u32.to_be_bytes())?;
        // The key in there says nothing, as anybody can sign with their own.
        let (_key, purpose, reserved) = (string(&mut rest)?, string(&mut rest)?, string(&mut rest)?);
        let (hash, mut signed) = (string(&mut rest)?, string(&mut rest)?);
        (purpose == PURPOSE && hash == b"sha512" && string(&mut signed)? == KIND).then_some(())?;
        let mut frame = MAGIC.to_vec();
        for part in [purpose, reserved, hash, digest(&SHA512, text).as_ref()] {
            frame.extend(u32::try_from(part.len()).ok()?.to_be_bytes());
            frame.extend(part);
        }
        UnparsedPublicKey::new(&ED25519, &self.0).verify(&frame, string(&mut signed)?).ok()
    }
}

/// Takes the next one from `rest`. Its length comes first.
fn string<'a>(rest: &mut &'a [u8]) -> Option<&'a [u8]> {
    let (length, others) = rest.split_first_chunk()?;
    let (string, others) = others.split_at_checked(u32::from_be_bytes(*length) as usize)?;
    *rest = others;
    Some(string)
}
