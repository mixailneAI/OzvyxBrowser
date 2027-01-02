fn encode_hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut output = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(&mut output, "{:02x}", byte);
    }
    output
}

pub fn token() -> String {
    let mut bytes = [0u8; 32];
    let random_filled = {
        #[cfg(windows)]
        {
            use windows_sys::Win32::Security::Cryptography::{
                BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom,
            };
            let status = unsafe {
                BCryptGenRandom(
                    std::ptr::null_mut(),
                    bytes.as_mut_ptr(),
                    bytes.len() as u32,
                    BCRYPT_USE_SYSTEM_PREFERRED_RNG,
                )
            };
            status >= 0
        }
        #[cfg(unix)]
        {
            use std::io::Read as _;
            std::fs::File::open("/dev/urandom")
                .and_then(|mut file| file.read_exact(&mut bytes))
                .is_ok()
        }
        #[cfg(not(any(windows, unix)))]
        {
            false
        }
    };
    if !random_filled {
        panic!("A cryptographically secure random source is required");
    }
    encode_hex(&bytes)
}

#[cfg(test)]
mod tests {
    use super::token;

    #[test]
    fn tokens_are_long_hex_values() {
        let first = token();
        let second = token();
        assert_eq!(first.len(), 64);
        assert!(first.bytes().all(|byte| byte.is_ascii_hexdigit()));
        assert_ne!(first, second);
    }
}
