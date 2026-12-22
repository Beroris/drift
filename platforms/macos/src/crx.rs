//! Chrome Web Store packages (CRX, version 3): reading one, checking its signature, unpacking it.
//!
//! The same steps as the Windows host's ext.rs, with the Mac's own cryptography: CommonCrypto
//! for SHA-256 and the Security framework for the RSA signature.

use std::ffi::c_void;
use std::io::Read;
use std::path::Path;

/// How a step went: done, or what to tell the person.
pub type Result<T> = std::result::Result<T, String>;

/// The most a package may unpack to.
const UNPACKED_LIMIT: u64 = 600 * 1024 * 1024;

/// The length-delimited fields of a protobuf message: each one's number and bytes.
pub fn fields(mut data: &[u8]) -> Option<Vec<(u64, &[u8])>> {
    fn varint(data: &mut &[u8]) -> Option<u64> {
        let mut value = 0u64;
        for shift in (0..64).step_by(7) {
            let (&byte, rest) = data.split_first()?;
            *data = rest;
            value |= u64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return Some(value);
            }
        }
        None
    }
    let mut found = Vec::new();
    while !data.is_empty() {
        let key = varint(&mut data)?;
        match key & 7 {
            0 => {
                varint(&mut data)?;
            }
            1 => data = data.get(8..)?,
            5 => data = data.get(4..)?,
            2 => {
                let length = usize::try_from(varint(&mut data)?).ok()?;
                let (field, rest) = data.split_at_checked(length)?;
                found.push((key >> 3, field));
                data = rest;
            }
            _ => return None,
        }
    }
    Some(found)
}

fn field<'a>(fields: &[(u64, &'a [u8])], number: u64) -> Option<&'a [u8]> {
    fields.iter().find(|(found, _)| *found == number).map(|(_, data)| *data)
}

#[link(name = "System")]
unsafe extern "C" {
    fn CC_SHA256(data: *const c_void, len: u32, md: *mut u8) -> *mut u8;
}

/// SHA-256 of some parts, one after the other.
pub fn sha256(parts: &[&[u8]]) -> [u8; 32] {
    let all = parts.concat();
    let mut hash = [0u8; 32];
    // CC_SHA256 takes a 32-bit length; nothing hashed here is that large.
    let length = u32::try_from(all.len()).unwrap_or(u32::MAX);
    unsafe {
        CC_SHA256(all.as_ptr().cast(), length, hash.as_mut_ptr());
    }
    hash
}

/// The name an extension goes by, which follows from its public key: the first half of the key's
/// SHA-256, written with the letters a to p.
pub fn id_of(key: &[u8]) -> String {
    sha256(&[key])[..16].iter().flat_map(|byte| [byte >> 4, byte & 15]).map(|half| (b'a' + half) as char).collect()
}

pub fn valid(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|byte| (b'a'..=b'p').contains(&byte))
}

// ---------- DER, as little as an RSA public key needs ----------

/// One DER element at the start of `data`: its tag, what's inside it, and what follows it.
fn element(data: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let (&tag, rest) = data.split_first()?;
    let (&first, mut rest) = rest.split_first()?;
    let length = if first < 0x80 {
        usize::from(first)
    } else {
        let count = usize::from(first & 0x7f);
        if count == 0 || count > 4 {
            return None;
        }
        let (bytes, after) = rest.split_at_checked(count)?;
        rest = after;
        bytes.iter().fold(0usize, |length, byte| (length << 8) | usize::from(*byte))
    };
    let (inside, after) = rest.split_at_checked(length)?;
    Some((tag, inside, after))
}

/// The RSA key inside a SubjectPublicKeyInfo, which is how a package carries its key, in the
/// PKCS #1 form the Security framework takes.
pub fn rsa_key(info: &[u8]) -> Option<&[u8]> {
    let (0x30, outer, _) = element(info)? else { return None };
    let (0x30, algorithm, rest) = element(outer)? else { return None };
    // rsaEncryption, 1.2.840.113549.1.1.1.
    const RSA: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x01];
    let (0x06, oid, _) = element(algorithm)? else { return None };
    if oid != RSA {
        return None;
    }
    let (0x03, bits, _) = element(rest)? else { return None };
    let (&0, key) = bits.split_first()? else { return None };
    Some(key)
}

/// Wraps a PKCS #1 RSA key in a SubjectPublicKeyInfo: the reverse of [`rsa_key`].
#[cfg(test)]
pub fn key_info(rsa: &[u8]) -> Vec<u8> {
    fn wrap(tag: u8, inside: &[u8]) -> Vec<u8> {
        let mut out = vec![tag];
        let length = inside.len();
        if length < 0x80 {
            out.push(length as u8);
        } else {
            let bytes: Vec<u8> = length.to_be_bytes().into_iter().skip_while(|byte| *byte == 0).collect();
            out.push(0x80 | bytes.len() as u8);
            out.extend(bytes);
        }
        out.extend_from_slice(inside);
        out
    }
    let algorithm = [0x30, 0x0d, 0x06, 0x09, 0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x01, 0x05, 0x00];
    let mut bits = vec![0u8];
    bits.extend_from_slice(rsa);
    let mut inside = algorithm.to_vec();
    inside.extend(wrap(0x03, &bits));
    wrap(0x30, &inside)
}

// ---------- The signature ----------

type CFTypeRef = *const c_void;

#[link(name = "Security", kind = "framework")]
unsafe extern "C" {
    static kSecAttrKeyType: CFTypeRef;
    static kSecAttrKeyTypeRSA: CFTypeRef;
    static kSecAttrKeyClass: CFTypeRef;
    static kSecAttrKeyClassPublic: CFTypeRef;
    static kSecKeyAlgorithmRSASignatureMessagePKCS1v15SHA256: CFTypeRef;
    fn SecKeyCreateWithData(data: CFTypeRef, attributes: CFTypeRef, error: *mut CFTypeRef) -> CFTypeRef;
    fn SecKeyVerifySignature(key: CFTypeRef, algorithm: CFTypeRef, signed: CFTypeRef, signature: CFTypeRef, error: *mut CFTypeRef) -> u8;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFTypeDictionaryKeyCallBacks: c_void;
    static kCFTypeDictionaryValueCallBacks: c_void;
    fn CFDataCreate(allocator: CFTypeRef, bytes: *const u8, length: isize) -> CFTypeRef;
    fn CFDictionaryCreate(allocator: CFTypeRef, keys: *const CFTypeRef, values: *const CFTypeRef, count: isize, key_callbacks: *const c_void, value_callbacks: *const c_void) -> CFTypeRef;
    fn CFRelease(object: CFTypeRef);
}

/// A CoreFoundation object that's let go of when it goes.
struct Owned(CFTypeRef);

impl Drop for Owned {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { CFRelease(self.0) }
        }
    }
}

fn data(bytes: &[u8]) -> Owned {
    Owned(unsafe { CFDataCreate(std::ptr::null(), bytes.as_ptr(), bytes.len() as isize) })
}

/// Whether `signature` is `key`'s (a SubjectPublicKeyInfo) over `message`, with RSA PKCS #1 v1.5
/// and SHA-256.
pub fn verify(key: &[u8], message: &[u8], signature: &[u8]) -> bool {
    let Some(rsa) = rsa_key(key) else { return false };
    unsafe {
        let keys = [kSecAttrKeyType, kSecAttrKeyClass];
        let values = [kSecAttrKeyTypeRSA, kSecAttrKeyClassPublic];
        let attributes = Owned(CFDictionaryCreate(std::ptr::null(), keys.as_ptr(), values.as_ptr(), 2, &kCFTypeDictionaryKeyCallBacks, &kCFTypeDictionaryValueCallBacks));
        let (rsa, message, signature) = (data(rsa), data(message), data(signature));
        if attributes.0.is_null() || rsa.0.is_null() || message.0.is_null() || signature.0.is_null() {
            return false;
        }
        let mut error: CFTypeRef = std::ptr::null();
        let secure = Owned(SecKeyCreateWithData(rsa.0, attributes.0, &mut error));
        let _error = Owned(error);
        if secure.0.is_null() {
            return false;
        }
        let mut error: CFTypeRef = std::ptr::null();
        let genuine = SecKeyVerifySignature(secure.0, kSecKeyAlgorithmRSASignatureMessagePKCS1v15SHA256, message.0, signature.0, &mut error) != 0;
        let _error = Owned(error);
        genuine
    }
}

/// What a package's signature is over: a fixed prefix, the signed header and the files.
pub fn signed_message(signed: &[u8], archive: &[u8]) -> Vec<u8> {
    [b"CRX3 SignedData\0".as_slice(), &(signed.len() as u32).to_le_bytes(), signed, archive].concat()
}

/// Opens a store package meant to be the extension `id`: its public key and its files, as a zip.
/// Refuses one that isn't signed with that extension's key.
pub fn open_package<'a>(bytes: &'a [u8], id: &str) -> Result<(&'a [u8], &'a [u8])> {
    let bad = || "That isn't an extension package.".to_string();
    if bytes.len() < 12 || &bytes[..4] != b"Cr24" || bytes[4..8] != 3u32.to_le_bytes() {
        return Err(bad());
    }
    let size = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]) as usize;
    let (header, archive) = bytes[12..].split_at_checked(size).ok_or_else(bad)?;
    let top = fields(header).ok_or_else(bad)?;
    let signed = field(&top, 10000).ok_or_else(bad)?;
    let named = fields(signed).and_then(|inside| field(&inside, 1).map(<[u8]>::to_vec)).ok_or_else(bad)?;
    for (number, proof) in &top {
        if *number != 2 {
            continue;
        }
        let Some(parts) = fields(proof) else { continue };
        let (Some(key), Some(signature)) = (field(&parts, 1), field(&parts, 2)) else { continue };
        if id_of(key) != id {
            continue;
        }
        if named != sha256(&[key])[..16] || !verify(key, &signed_message(signed, archive), signature) {
            return Err("The package's signature doesn't match. It wasn't installed.".into());
        }
        return Ok((key, archive));
    }
    Err("The package isn't signed for that extension. It wasn't installed.".into())
}

/// Unpacks a package's files into `into`. A name that would land outside it is left out.
pub fn unpack(archive: &[u8], into: &Path) -> Result<()> {
    let failed = |_| "The package couldn't be unpacked.".to_string();
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(archive)).map_err(|_| "The package couldn't be unpacked.".to_string())?;
    let mut room = UNPACKED_LIMIT;
    for index in 0..zip.len() {
        let mut file = zip.by_index(index).map_err(|_| "The package couldn't be unpacked.".to_string())?;
        let Some(inside) = file.enclosed_name() else { continue };
        let path = into.join(inside);
        if file.is_dir() {
            std::fs::create_dir_all(&path).map_err(failed)?;
            continue;
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(failed)?;
        }
        let mut out = std::fs::File::create(&path).map_err(failed)?;
        let wrote = std::io::copy(&mut (&mut file).take(room + 1), &mut out).map_err(failed)?;
        if wrote > room {
            return Err("The package is larger than expected.".into());
        }
        room -= wrote;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[link(name = "Security", kind = "framework")]
    unsafe extern "C" {
        static kSecAttrKeySizeInBits: CFTypeRef;
        fn SecKeyCreateRandomKey(parameters: CFTypeRef, error: *mut CFTypeRef) -> CFTypeRef;
        fn SecKeyCopyPublicKey(key: CFTypeRef) -> CFTypeRef;
        fn SecKeyCopyExternalRepresentation(key: CFTypeRef, error: *mut CFTypeRef) -> CFTypeRef;
        fn SecKeyCreateSignature(key: CFTypeRef, algorithm: CFTypeRef, data: CFTypeRef, error: *mut CFTypeRef) -> CFTypeRef;
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFDataGetLength(data: CFTypeRef) -> isize;
        fn CFDataGetBytePtr(data: CFTypeRef) -> *const u8;
        fn CFNumberCreate(allocator: CFTypeRef, kind: isize, value: *const c_void) -> CFTypeRef;
    }

    fn bytes(data: &Owned) -> Vec<u8> {
        unsafe { std::slice::from_raw_parts(CFDataGetBytePtr(data.0), CFDataGetLength(data.0) as usize).to_vec() }
    }

    /// A fresh RSA key: the private key, and the public one as a SubjectPublicKeyInfo.
    fn key() -> (Owned, Vec<u8>) {
        unsafe {
            let bits = 2048i32;
            let size = Owned(CFNumberCreate(std::ptr::null(), 3, (&bits as *const i32).cast()));
            let keys = [kSecAttrKeyType, kSecAttrKeySizeInBits];
            let values = [kSecAttrKeyTypeRSA, size.0];
            let parameters = Owned(CFDictionaryCreate(std::ptr::null(), keys.as_ptr(), values.as_ptr(), 2, &kCFTypeDictionaryKeyCallBacks, &kCFTypeDictionaryValueCallBacks));
            let mut error = std::ptr::null();
            let private = Owned(SecKeyCreateRandomKey(parameters.0, &mut error));
            assert!(!private.0.is_null());
            let public = Owned(SecKeyCopyPublicKey(private.0));
            let rsa = Owned(SecKeyCopyExternalRepresentation(public.0, &mut error));
            (private, key_info(&bytes(&rsa)))
        }
    }

    fn sign(private: &Owned, message: &[u8]) -> Vec<u8> {
        unsafe {
            let message = data(message);
            let mut error = std::ptr::null();
            let signature = Owned(SecKeyCreateSignature(private.0, kSecKeyAlgorithmRSASignatureMessagePKCS1v15SHA256, message.0, &mut error));
            assert!(!signature.0.is_null());
            bytes(&signature)
        }
    }

    fn proto(number: u64, inside: &[u8]) -> Vec<u8> {
        fn varint(mut value: u64, out: &mut Vec<u8>) {
            loop {
                let byte = (value & 0x7f) as u8;
                value >>= 7;
                if value == 0 {
                    out.push(byte);
                    return;
                }
                out.push(byte | 0x80);
            }
        }
        let mut out = Vec::new();
        varint((number << 3) | 2, &mut out);
        varint(inside.len() as u64, &mut out);
        out.extend_from_slice(inside);
        out
    }

    /// A package as the store makes them, signed by `private`.
    fn package(private: &Owned, public: &[u8], archive: &[u8]) -> Vec<u8> {
        let signed = proto(1, &sha256(&[public])[..16]);
        let signature = sign(private, &signed_message(&signed, archive));
        let header = [proto(2, &[proto(1, public), proto(2, &signature)].concat()), proto(10000, &signed)].concat();
        [b"Cr24".as_slice(), &3u32.to_le_bytes(), &(header.len() as u32).to_le_bytes(), &header, archive].concat()
    }

    #[test]
    fn sha256_of_abc() {
        let hash = sha256(&[b"ab", b"c"]);
        assert_eq!(hash[..4], [0xba, 0x78, 0x16, 0xbf]);
    }

    #[test]
    fn key_round_trip() {
        let (_, info) = key();
        let rsa = rsa_key(&info).expect("an RSA key");
        assert_eq!(key_info(rsa), info);
        assert_eq!(rsa_key(b"\x30\x03\x02\x01\x00"), None);
    }

    #[test]
    fn ids() {
        let id = id_of(b"some key");
        assert!(valid(&id));
        assert!(!valid("abc"));
        assert!(!valid("zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz"));
    }

    #[test]
    fn a_genuine_package_opens() {
        let (private, public) = key();
        let id = id_of(&public);
        let bytes = package(&private, &public, b"PK\x05\x06 the files");
        let (key, archive) = open_package(&bytes, &id).expect("opens");
        assert_eq!(key, public.as_slice());
        assert_eq!(archive, b"PK\x05\x06 the files");
    }

    #[test]
    fn a_changed_package_is_refused() {
        let (private, public) = key();
        let id = id_of(&public);
        let mut bytes = package(&private, &public, b"PK the files");
        let last = bytes.len() - 1;
        bytes[last] ^= 1;
        assert!(open_package(&bytes, &id).unwrap_err().contains("signature"));
    }

    #[test]
    fn a_package_for_another_extension_is_refused() {
        let (private, public) = key();
        let bytes = package(&private, &public, b"PK");
        let other = id_of(b"another key");
        assert!(open_package(&bytes, &other).unwrap_err().contains("isn't signed"));
        assert!(open_package(b"not a package", &other).is_err());
    }
}
