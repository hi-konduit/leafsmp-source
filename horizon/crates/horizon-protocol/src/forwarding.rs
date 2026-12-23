//! Velocity modern forwarding version 1. The first 32 bytes authenticate the
//! entire remaining payload; never parse or trust identity before verification.
use crate::{
    Error, Result,
    buf::Reader,
    packets::login::{GameProfile, Property},
};
use hmac::{Hmac, Mac};
use sha2::Sha256;
use std::net::IpAddr;

pub struct Forwarded {
    pub address: IpAddr,
    pub profile: GameProfile,
}

pub fn verify(secret: &[u8], data: &[u8]) -> Result<Forwarded> {
    if secret.is_empty() || data.len() < 32 || data.len() > 1_048_576 {
        return Err(Error::new(
            "invalid forwarding payload size or empty secret",
        ));
    }
    let (signature, body) = data.split_at(32);
    let mut mac = Hmac::<Sha256>::new_from_slice(secret)
        .map_err(|_| Error::new("invalid forwarding secret"))?;
    mac.update(body);
    mac.verify_slice(signature)
        .map_err(|_| Error::new("forwarding HMAC mismatch"))?;
    let mut r = Reader::new(body);
    if r.varint()? != 1 {
        return Err(Error::new("unsupported forwarding version"));
    }
    let address = r
        .string(45)?
        .parse()
        .map_err(|_| Error::new("invalid forwarded IP address"))?;
    let uuid = r.uuid()?;
    let name = r.string(16)?;
    let count = r.varint()?;
    if !(0..=16).contains(&count) {
        return Err(Error::new("too many forwarded properties"));
    }
    let mut properties = Vec::new();
    for _ in 0..count {
        properties.push(Property {
            name: r.string(64)?,
            value: r.string(32767)?,
            signature: if r.bool()? {
                Some(r.string(1024)?)
            } else {
                None
            },
        });
    }
    if r.remaining() != 0 {
        return Err(Error::new("trailing forwarding data"));
    }
    Ok(Forwarded {
        address,
        profile: GameProfile {
            uuid,
            name,
            properties,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::buf::Writer;
    fn body() -> Vec<u8> {
        let mut w = Writer::new();
        w.varint(1);
        w.string("2001:db8::1");
        w.uuid(0x0000000000000000000462d53c8abac0);
        w.string(".FloodProof");
        w.varint(1);
        w.string("textures");
        w.string("e30=");
        w.bool(true);
        w.string("signature");
        w.data
    }
    fn signed(body: &[u8]) -> Vec<u8> {
        let mut mac = Hmac::<Sha256>::new_from_slice(b"test-secret").unwrap();
        mac.update(body);
        [mac.finalize().into_bytes().as_slice(), body].concat()
    }
    #[test]
    fn preserves_authenticated_identity_address_and_properties() {
        let f = verify(b"test-secret", &signed(&body())).unwrap();
        assert_eq!(f.address.to_string(), "2001:db8::1");
        assert_eq!(f.profile.uuid, 0x0000000000000000000462d53c8abac0);
        assert_eq!(f.profile.name, ".FloodProof");
        assert_eq!(
            f.profile.properties[0].signature.as_deref(),
            Some("signature")
        );
    }
    #[test]
    fn rejects_wrong_secret_tampering_and_truncation() {
        let packet = signed(&body());
        assert!(verify(b"wrong", &packet).is_err());
        assert!(verify(b"", &packet).is_err());
        for n in 0..packet.len() {
            assert!(verify(b"test-secret", &packet[..n]).is_err());
        }
        for i in 0..packet.len() {
            let mut changed = packet.clone();
            changed[i] ^= 1;
            assert!(verify(b"test-secret", &changed).is_err());
        }
    }
    #[test]
    fn rejects_signed_malformed_data() {
        let mut b = body();
        b[0] = 2;
        assert!(verify(b"test-secret", &signed(&b)).is_err());
        b[0] = 1;
        b.push(0);
        assert!(verify(b"test-secret", &signed(&b)).is_err());
        let b = body();
        for n in 0..b.len() {
            assert!(verify(b"test-secret", &signed(&b[..n])).is_err());
        }
    }
}
