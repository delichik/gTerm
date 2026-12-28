//! External public-key signing for SSH authentication.
//!
//! `yshell-ssh` never receives the plugin's private key. A plugin implements
//! [`ExternalSigner`] over its own key material; the transport hands it the raw
//! SSH challenge and accepts only the bare signature bytes back.

use std::fmt;

/// The only SSH public-key algorithm supported by the external signer path.
pub const SUPPORTED_EXTERNAL_KEY_ALGORITHM: &str = "ssh-ed25519";

/// Public key presented to the server for external signing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalPublicKey {
    /// SSH public-key algorithm name (must be `ssh-ed25519` for now).
    pub algorithm: String,
    /// Public key in SSH wire format: `string algorithm` + `string key`.
    pub public_key_blob: Vec<u8>,
}

impl ExternalPublicKey {
    pub fn new(algorithm: impl Into<String>, public_key_blob: Vec<u8>) -> Self {
        Self {
            algorithm: algorithm.into(),
            public_key_blob,
        }
    }

    /// Convenience constructor for the supported `ssh-ed25519` algorithm.
    pub fn ssh_ed25519(public_key_blob: Vec<u8>) -> Self {
        Self::new(SUPPORTED_EXTERNAL_KEY_ALGORITHM, public_key_blob)
    }

    /// Checks the algorithm and the SSH wire blob before any network I/O.
    ///
    /// Only `ssh-ed25519` is accepted. The blob must be exactly
    /// `string "ssh-ed25519"` followed by a 32-byte `string` public key.
    /// Unsupported algorithms return [`SignerError::UnsupportedAlgorithm`];
    /// a malformed blob returns [`SignerError::Failed`].
    pub fn validate(&self) -> Result<(), SignerError> {
        if self.algorithm != SUPPORTED_EXTERNAL_KEY_ALGORITHM {
            return Err(SignerError::UnsupportedAlgorithm(self.algorithm.clone()));
        }
        let mut offset = 0;
        let method = read_ssh_string(&self.public_key_blob, &mut offset, "key type")
            .map_err(SignerError::Failed)?;
        if method != self.algorithm.as_bytes() {
            return Err(SignerError::Failed(format!(
                "public key blob key type `{}` does not match configured algorithm `{}`",
                String::from_utf8_lossy(method),
                self.algorithm
            )));
        }
        let key = read_ssh_string(&self.public_key_blob, &mut offset, "ed25519 public key")
            .map_err(SignerError::Failed)?;
        if offset != self.public_key_blob.len() {
            return Err(SignerError::Failed(format!(
                "public key blob has {} trailing byte(s)",
                self.public_key_blob.len() - offset
            )));
        }
        if key.len() != 32 {
            return Err(SignerError::Failed(format!(
                "ssh-ed25519 public key must be 32 bytes, got {}",
                key.len()
            )));
        }
        Ok(())
    }
}

fn read_ssh_string<'a>(
    blob: &'a [u8],
    offset: &mut usize,
    field: &str,
) -> Result<&'a [u8], String> {
    let remaining = blob.len().saturating_sub(*offset);
    if remaining < 4 {
        return Err(format!(
            "invalid external public key blob: truncated {field} length"
        ));
    }
    let length = u32::from_be_bytes([
        blob[*offset],
        blob[*offset + 1],
        blob[*offset + 2],
        blob[*offset + 3],
    ]) as usize;
    let start = *offset + 4;
    let end = start
        .checked_add(length)
        .ok_or_else(|| format!("invalid external public key blob: {field} length overflow"))?;
    if end > blob.len() {
        return Err(format!(
            "invalid external public key blob: {field} of {length} byte(s) exceeds the remaining {} byte(s)",
            blob.len().saturating_sub(start)
        ));
    }
    *offset = end;
    Ok(&blob[start..end])
}

/// Failure returned by an [`ExternalSigner`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignerError {
    /// The user or caller cancelled; authentication must stop.
    Cancelled,
    /// The signer could not produce a signature.
    Failed(String),
    /// The signer does not support the requested algorithm.
    UnsupportedAlgorithm(String),
}

impl SignerError {
    pub fn failed(message: impl Into<String>) -> Self {
        Self::Failed(message.into())
    }

    pub fn unsupported(algorithm: impl Into<String>) -> Self {
        Self::UnsupportedAlgorithm(algorithm.into())
    }

    pub fn is_cancelled(&self) -> bool {
        matches!(self, Self::Cancelled)
    }
}

impl fmt::Display for SignerError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Cancelled => formatter.write_str("external signer cancelled the request"),
            Self::Failed(message) if message.trim().is_empty() => {
                formatter.write_str("external signer failed")
            }
            Self::Failed(message) => write!(formatter, "external signer failed: {message}"),
            Self::UnsupportedAlgorithm(algorithm) if algorithm.trim().is_empty() => {
                formatter.write_str("external signer does not support the requested algorithm")
            }
            Self::UnsupportedAlgorithm(algorithm) => {
                write!(
                    formatter,
                    "external signer does not support algorithm `{algorithm}`"
                )
            }
        }
    }
}

impl std::error::Error for SignerError {}

/// Plugin-side signer that holds the private key.
///
/// `data` is the raw byte string libssh2 asks to be signed (the SSH
/// `session_id` followed by the public-key authentication request). Return the
/// bare signature bytes **without** any SSH string length prefix: libssh2
/// wraps the signature and its algorithm name itself.
///
/// `sign` runs on the connecting thread while the SSH session lock is held. Do
/// not call back into the SSH session. Poll `cancel` cooperatively for
/// long-running work and return [`SignerError::Cancelled`] when it reports
/// `true`.
pub trait ExternalSigner: Send {
    fn sign(
        &mut self,
        algorithm: &str,
        data: &[u8],
        cancel: &dyn Fn() -> bool,
    ) -> Result<Vec<u8>, SignerError>;
}

#[allow(unsafe_code)]
mod ffi {
    use super::{ExternalPublicKey, ExternalSigner, SignerError, SUPPORTED_EXTERNAL_KEY_ALGORITHM};
    use libssh2_sys::LIBSSH2_SESSION;
    use std::ffi::{c_char, c_int, c_void, CString};
    use std::panic::{catch_unwind, AssertUnwindSafe};

    /// `LIBSSH2_ERROR_PUBLICKEY_UNVERIFIED` from libssh2.h. Any non-zero
    /// callback return aborts the public-key exchange without libssh2
    /// retrying the signer.
    const LIBSSH2_ERROR_PUBLICKEY_UNVERIFIED: c_int = -19;

    type PublicKeySignCallback = unsafe extern "C" fn(
        session: *mut LIBSSH2_SESSION,
        sig: *mut *mut u8,
        sig_len: *mut usize,
        data: *const u8,
        data_len: usize,
        abstract_ptr: *mut *mut c_void,
    ) -> c_int;

    extern "C" {
        /// `libssh2_userauth_publickey` from libssh2.h (libssh2-sys 0.3.3 does
        /// not declare the callback-based variant).
        fn libssh2_userauth_publickey(
            session: *mut LIBSSH2_SESSION,
            username: *const c_char,
            pubkeydata: *const u8,
            pubkeydata_len: usize,
            sign_callback: Option<PublicKeySignCallback>,
            abstract_ptr: *mut *mut c_void,
        ) -> c_int;
    }

    struct SignerContext<'a> {
        algorithm: &'a str,
        signer: &'a mut dyn ExternalSigner,
        cancel: &'a dyn Fn() -> bool,
        error: Option<SignerError>,
    }

    /// libssh2 sign callback: `LIBSSH2_USERAUTH_PUBLICKEY_SIGN_FUNC` from
    /// libssh2.h.
    ///
    /// The returned `sig` must come from the allocator the session frees with.
    /// `ssh2::Session::new()` initializes libssh2 with
    /// `libssh2_session_init_ex(None, None, None, null)`, so the session uses
    /// libssh2's default `malloc`/`free` pair (`session.c`). libssh2 frees
    /// `sig` through `LIBSSH2_FREE` (`session->free` -> `free()`) after copying
    /// it into the userauth packet (`userauth.c`). `libc::malloc` therefore
    /// matches the session allocator; `libssh2_alloc` is not exported by
    /// libssh2-sys, so it cannot be used here.
    unsafe extern "C" fn sign_callback(
        _session: *mut LIBSSH2_SESSION,
        sig: *mut *mut u8,
        sig_len: *mut usize,
        data: *const u8,
        data_len: usize,
        abstract_ptr: *mut *mut c_void,
    ) -> c_int {
        if sig.is_null()
            || sig_len.is_null()
            || data.is_null()
            || abstract_ptr.is_null()
            || (*abstract_ptr).is_null()
        {
            return LIBSSH2_ERROR_PUBLICKEY_UNVERIFIED;
        }
        // SAFETY: libssh2 passes through the `abstract` argument supplied by
        // `userauth_publickey_with_external_signer`, which points at a live
        // `SignerContext` for the entire blocking call.
        let context = unsafe { &mut *((*abstract_ptr) as *mut SignerContext<'_>) };
        // SAFETY: libssh2 owns the challenge buffer and guarantees `data` is
        // valid for `data_len` bytes for the duration of this callback.
        let challenge = unsafe { std::slice::from_raw_parts(data, data_len) };
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            if (context.cancel)() {
                Err(SignerError::Cancelled)
            } else {
                context
                    .signer
                    .sign(context.algorithm, challenge, context.cancel)
            }
        }));
        let signature = match outcome {
            Ok(Ok(signature)) => signature,
            Ok(Err(error)) => {
                context.error = Some(error);
                return LIBSSH2_ERROR_PUBLICKEY_UNVERIFIED;
            }
            Err(_) => {
                context.error = Some(SignerError::Failed(
                    "external signer panicked while signing".to_owned(),
                ));
                return LIBSSH2_ERROR_PUBLICKEY_UNVERIFIED;
            }
        };
        if signature.is_empty() {
            context.error = Some(SignerError::Failed(
                "external signer returned an empty signature".to_owned(),
            ));
            return LIBSSH2_ERROR_PUBLICKEY_UNVERIFIED;
        }
        if context.algorithm == SUPPORTED_EXTERNAL_KEY_ALGORITHM && signature.len() != 64 {
            context.error = Some(SignerError::Failed(format!(
                "ssh-ed25519 signature must be 64 bytes, got {}",
                signature.len()
            )));
            return LIBSSH2_ERROR_PUBLICKEY_UNVERIFIED;
        }
        let len = signature.len();
        // SAFETY: allocator contract documented on `sign_callback`: the
        // session's default allocator is C `malloc`/`free`, and libssh2 takes
        // ownership of the returned pointer and frees it via `session->free`.
        let buffer = unsafe { libc::malloc(len) }.cast::<u8>();
        if buffer.is_null() {
            context.error = Some(SignerError::Failed(
                "out of memory while allocating the SSH signature buffer".to_owned(),
            ));
            return LIBSSH2_ERROR_PUBLICKEY_UNVERIFIED;
        }
        // SAFETY: `buffer` holds `len` writable bytes and does not overlap
        // `signature`; `sig` and `sig_len` were null-checked above and are
        // owned by libssh2 for this call.
        unsafe {
            std::ptr::copy_nonoverlapping(signature.as_ptr(), buffer, len);
            *sig = buffer;
            *sig_len = len;
        }
        0
    }

    /// Runs `libssh2_userauth_publickey` with a callback bridged to `signer`.
    ///
    /// The caller must have completed the handshake and host-key verification
    /// before calling this; the signer is only invoked by libssh2 after the
    /// server accepts the offered public key (PK_OK).
    ///
    /// Returns libssh2's return code plus the signer's own failure, if any.
    pub(crate) fn userauth_publickey_with_external_signer(
        session: &ssh2::Session,
        username: &str,
        public_key: &ExternalPublicKey,
        signer: &mut dyn ExternalSigner,
        cancel: &dyn Fn() -> bool,
    ) -> (c_int, Option<SignerError>) {
        let Ok(username_c) = CString::new(username) else {
            return (
                LIBSSH2_ERROR_PUBLICKEY_UNVERIFIED,
                Some(SignerError::Failed(
                    "username contains a NUL byte".to_owned(),
                )),
            );
        };
        // The raw libssh2 call has no ssh2 blocking loop: run it in blocking
        // mode so a would-block return is never mistaken for a signing result.
        let was_blocking = session.is_blocking();
        if !was_blocking {
            session.set_blocking(true);
        }
        let mut context = SignerContext {
            algorithm: public_key.algorithm.as_str(),
            signer,
            cancel,
            error: None,
        };
        let mut context_ptr: *mut c_void =
            (&mut context as *mut SignerContext<'_>).cast::<c_void>();
        let return_code = {
            let mut session_guard = session.raw();
            let session_ptr: *mut LIBSSH2_SESSION = &mut *session_guard as *mut LIBSSH2_SESSION;
            // SAFETY: `session_ptr` is the live libssh2 session pointer owned
            // by `ssh2::Session`; the guard keeps its lock held for the whole
            // blocking call. `username_c` is NUL-terminated, `public_key_blob`
            // stays alive for the call, and `context_ptr` points at the live
            // `context` on this stack frame.
            unsafe {
                libssh2_userauth_publickey(
                    session_ptr,
                    username_c.as_ptr(),
                    public_key.public_key_blob.as_ptr(),
                    public_key.public_key_blob.len(),
                    Some(sign_callback),
                    &mut context_ptr,
                )
            }
        };
        if !was_blocking {
            session.set_blocking(false);
        }
        (return_code, context.error.take())
    }
}

pub(crate) use ffi::userauth_publickey_with_external_signer;

#[cfg(test)]
mod tests {
    use super::*;

    fn ed25519_blob() -> Vec<u8> {
        let mut blob = Vec::new();
        let algorithm = b"ssh-ed25519";
        blob.extend_from_slice(&(algorithm.len() as u32).to_be_bytes());
        blob.extend_from_slice(algorithm);
        blob.extend_from_slice(&32u32.to_be_bytes());
        blob.extend_from_slice(&[7u8; 32]);
        blob
    }

    #[test]
    fn validates_ssh_ed25519_public_key_blob() {
        let key = ExternalPublicKey::ssh_ed25519(ed25519_blob());
        assert_eq!(key.validate(), Ok(()));
        assert_eq!(key.algorithm, SUPPORTED_EXTERNAL_KEY_ALGORITHM);
        assert_eq!(ExternalPublicKey::new("ssh-ed25519", ed25519_blob()), key);
    }

    #[test]
    fn rejects_unsupported_or_mismatched_algorithms() {
        let rsa = ExternalPublicKey::new("ssh-rsa", ed25519_blob());
        assert_eq!(
            rsa.validate().expect_err("ssh-rsa is not supported yet"),
            SignerError::UnsupportedAlgorithm("ssh-rsa".to_owned())
        );

        let mismatched = ExternalPublicKey::new("ssh-ed25519", {
            let mut blob = Vec::new();
            let algorithm = b"ssh-rsa";
            blob.extend_from_slice(&(algorithm.len() as u32).to_be_bytes());
            blob.extend_from_slice(algorithm);
            blob.extend_from_slice(&[0u8; 8]);
            blob
        });
        let error = mismatched
            .validate()
            .expect_err("blob key type must match the configured algorithm");
        assert!(error
            .to_string()
            .contains("does not match configured algorithm"));
    }

    #[test]
    fn rejects_malformed_ed25519_public_key_blobs() {
        let truncated = ExternalPublicKey::ssh_ed25519(vec![0, 0, 0]);
        assert!(truncated
            .validate()
            .expect_err("truncated length")
            .to_string()
            .contains("truncated key type length"));

        let too_short = ExternalPublicKey::ssh_ed25519(vec![
            0, 0, 0, 11, b's', b's', b'h', b'-', b'e', b'd', b'2', b'5', b'5', b'1', b'9', 0, 0, 0,
            31,
        ]);
        assert!(too_short
            .validate()
            .expect_err("declared key exceeds blob")
            .to_string()
            .contains("exceeds the remaining"));

        let wrong_key_length = ExternalPublicKey::ssh_ed25519({
            let mut blob = Vec::new();
            let algorithm = b"ssh-ed25519";
            blob.extend_from_slice(&(algorithm.len() as u32).to_be_bytes());
            blob.extend_from_slice(algorithm);
            blob.extend_from_slice(&31u32.to_be_bytes());
            blob.extend_from_slice(&[0u8; 31]);
            blob
        });
        assert!(wrong_key_length
            .validate()
            .expect_err("ed25519 keys are 32 bytes")
            .to_string()
            .contains("must be 32 bytes"));

        let mut trailing = ed25519_blob();
        trailing.push(0);
        let error = ExternalPublicKey::ssh_ed25519(trailing)
            .validate()
            .expect_err("trailing bytes are rejected");
        assert!(error.to_string().contains("trailing byte"));
    }

    #[test]
    fn signer_errors_are_distinguishable_and_readable() {
        assert!(SignerError::Cancelled.is_cancelled());
        assert!(!SignerError::failed("key locked").is_cancelled());
        assert_eq!(
            SignerError::failed("key locked"),
            SignerError::Failed("key locked".to_owned())
        );
        assert_eq!(
            SignerError::unsupported("ssh-rsa"),
            SignerError::UnsupportedAlgorithm("ssh-rsa".to_owned())
        );
        assert_eq!(
            SignerError::Cancelled.to_string(),
            "external signer cancelled the request"
        );
        assert_eq!(
            SignerError::failed("key locked").to_string(),
            "external signer failed: key locked"
        );
        assert_eq!(
            SignerError::unsupported("ssh-rsa").to_string(),
            "external signer does not support algorithm `ssh-rsa`"
        );
    }
}
