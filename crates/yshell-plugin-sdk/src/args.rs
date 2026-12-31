//! Parsing the launch arguments the yshell Host passes to a plugin process.

use std::net::SocketAddr;
use std::path::PathBuf;

use yshell_plugin_wire::{validate_manifest, PluginManifest};

/// Maximum size of a `plugin.json` manifest read from the plugin directory.
const MAX_MANIFEST_BYTES: usize = 1024 * 1024;
/// File name of the manifest inside the install directory.
const MANIFEST_FILE_NAME: &str = "plugin.json";

/// Launch arguments passed by the yshell Host to a plugin process.
///
/// The Host always appends these four options after the manifest's own `args`:
///
/// ```text
/// --gterm-plugin-endpoint <host:port>
/// --gterm-plugin-token <hex>
/// --gterm-plugin-dir <dir>
/// --gterm-plugin-data-dir <dir>
/// ```
///
/// [`LaunchArgs::parse`] accepts `--flag value` and `--flag=value` and ignores
/// unrecognised arguments, because the manifest may prepend its own `args`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchArgs {
    /// Loopback address (`host:port`) of the Host's plugin endpoint.
    pub endpoint: SocketAddr,
    /// One-time launch token; sent back verbatim in `hello`.
    pub token: String,
    /// Installed plugin directory that contains `plugin.json`.
    pub plugin_dir: PathBuf,
    /// Per-plugin data directory reserved for the plugin's own state.
    pub data_dir: PathBuf,
}

impl LaunchArgs {
    /// `--gterm-plugin-endpoint` launch flag.
    pub const ENDPOINT_FLAG: &'static str = "--gterm-plugin-endpoint";
    /// `--gterm-plugin-token` launch flag.
    pub const TOKEN_FLAG: &'static str = "--gterm-plugin-token";
    /// `--gterm-plugin-dir` launch flag.
    pub const PLUGIN_DIR_FLAG: &'static str = "--gterm-plugin-dir";
    /// `--gterm-plugin-data-dir` launch flag.
    pub const DATA_DIR_FLAG: &'static str = "--gterm-plugin-data-dir";
    /// All launch flags the Host passes, in the order it appends them.
    pub const FLAGS: [&'static str; 4] = [
        Self::ENDPOINT_FLAG,
        Self::TOKEN_FLAG,
        Self::PLUGIN_DIR_FLAG,
        Self::DATA_DIR_FLAG,
    ];

    /// Parses arguments without the program name (like `std::env::args().skip(1)`).
    ///
    /// Returns a human-readable error when a known flag is duplicated, is
    /// missing its value, has an invalid value, or is absent. Zero-argument
    /// options are not defined, so every flag consumes a value.
    pub fn parse<I, S>(args: I) -> Result<Self, String>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let mut endpoint: Option<String> = None;
        let mut token: Option<String> = None;
        let mut plugin_dir: Option<String> = None;
        let mut data_dir: Option<String> = None;
        let mut args = args.into_iter();
        while let Some(argument) = args.next() {
            let argument = argument.as_ref();
            let (flag, inline_value) = match argument.split_once('=') {
                Some((flag, value)) if flag.starts_with("--") => (flag, Some(value)),
                _ => (argument, None),
            };
            let slot = match flag {
                Self::ENDPOINT_FLAG => &mut endpoint,
                Self::TOKEN_FLAG => &mut token,
                Self::PLUGIN_DIR_FLAG => &mut plugin_dir,
                Self::DATA_DIR_FLAG => &mut data_dir,
                _ => continue,
            };
            let value = match inline_value {
                Some(value) => value.to_owned(),
                None => match args.next() {
                    Some(value) if !is_known_flag(value.as_ref()) => value.as_ref().to_owned(),
                    _ => return Err(format!("launch argument `{flag}` is missing its value")),
                },
            };
            if slot.is_some() {
                return Err(format!("launch argument `{flag}` was given more than once"));
            }
            if value.is_empty() {
                return Err(format!(
                    "launch argument `{flag}` requires a non-empty value"
                ));
            }
            *slot = Some(value);
        }

        let missing: Vec<&str> = [
            (endpoint.is_none(), Self::ENDPOINT_FLAG),
            (token.is_none(), Self::TOKEN_FLAG),
            (plugin_dir.is_none(), Self::PLUGIN_DIR_FLAG),
            (data_dir.is_none(), Self::DATA_DIR_FLAG),
        ]
        .into_iter()
        .filter_map(|(is_missing, flag)| is_missing.then_some(flag))
        .collect();
        if !missing.is_empty() {
            return Err(format!(
                "missing required launch argument(s): {}",
                missing.join(", ")
            ));
        }
        let endpoint = required(endpoint, Self::ENDPOINT_FLAG)?;
        let token = required(token, Self::TOKEN_FLAG)?;
        let plugin_dir = required(plugin_dir, Self::PLUGIN_DIR_FLAG)?;
        let data_dir = required(data_dir, Self::DATA_DIR_FLAG)?;

        let args = Self {
            endpoint: endpoint.parse::<SocketAddr>().map_err(|_| {
                format!(
                    "launch argument `{}` has invalid value `{endpoint}`: expected host:port such as 127.0.0.1:12345",
                    Self::ENDPOINT_FLAG
                )
            })?,
            token,
            plugin_dir: PathBuf::from(plugin_dir),
            data_dir: PathBuf::from(data_dir),
        };
        args.validate()?;
        Ok(args)
    }

    /// Parses the process command line (`--gterm-plugin-*` flags).
    ///
    /// Errors on non-UTF-8 arguments and on everything [`LaunchArgs::parse`]
    /// rejects. Extra arguments from the manifest are ignored.
    pub fn from_env() -> Result<Self, String> {
        let mut args = Vec::new();
        for (index, argument) in std::env::args_os().skip(1).enumerate() {
            match argument.into_string() {
                Ok(argument) => args.push(argument),
                Err(argument) => {
                    return Err(format!(
                        "launch argument #{} is not valid UTF-8: {}",
                        index + 1,
                        argument.to_string_lossy()
                    ));
                }
            }
        }
        Self::parse(args)
    }

    /// Validates the endpoint, token, and directory fields.
    ///
    /// The endpoint must be a loopback socket address (the Host binds the
    /// plugin endpoint on loopback), the token must be non-empty hexadecimal,
    /// and both directories must be non-empty.
    pub fn validate(&self) -> Result<(), String> {
        if !self.endpoint.ip().is_loopback() {
            return Err(format!(
                "launch argument `{}` must be a loopback address, got {}",
                Self::ENDPOINT_FLAG,
                self.endpoint
            ));
        }
        if self.token.is_empty() || !self.token.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(format!(
                "launch argument `{}` must be a non-empty hexadecimal token",
                Self::TOKEN_FLAG
            ));
        }
        if self.plugin_dir.as_os_str().is_empty() {
            return Err(format!(
                "launch argument `{}` must not be empty",
                Self::PLUGIN_DIR_FLAG
            ));
        }
        if self.data_dir.as_os_str().is_empty() {
            return Err(format!(
                "launch argument `{}` must not be empty",
                Self::DATA_DIR_FLAG
            ));
        }
        Ok(())
    }

    /// Reads and validates `plugin.json` from [`LaunchArgs::plugin_dir`].
    ///
    /// Applies the same rules as the Host's installed-plugin scan: a bounded
    /// JSON manifest, [`yshell_plugin_wire::validate_manifest`], and a plugin
    /// id that matches the install directory name (when the directory has a
    /// UTF-8 file name).
    pub fn load_manifest(&self) -> Result<PluginManifest, String> {
        let path = self.plugin_dir.join(MANIFEST_FILE_NAME);
        let bytes = std::fs::read(&path).map_err(|error| {
            format!("failed to read plugin manifest {}: {error}", path.display())
        })?;
        if bytes.len() > MAX_MANIFEST_BYTES {
            return Err(format!(
                "plugin manifest {} exceeds the {MAX_MANIFEST_BYTES}-byte limit",
                path.display()
            ));
        }
        let manifest: PluginManifest = serde_json::from_slice(&bytes)
            .map_err(|error| format!("invalid plugin manifest {}: {error}", path.display()))?;
        validate_manifest(&manifest)
            .map_err(|error| format!("invalid plugin manifest {}: {error}", path.display()))?;
        if let Some(directory) = self.plugin_dir.file_name().and_then(|name| name.to_str()) {
            if directory != manifest.id {
                return Err(format!(
                    "plugin id `{}` does not match its install directory `{directory}`",
                    manifest.id
                ));
            }
        }
        Ok(manifest)
    }

    /// Reads `plugin.json` and returns its validated plugin id.
    pub fn plugin_id(&self) -> Result<String, String> {
        self.load_manifest().map(|manifest| manifest.id)
    }
}

fn required(value: Option<String>, flag: &str) -> Result<String, String> {
    value.ok_or_else(|| format!("missing required launch argument `{flag}`"))
}

fn is_known_flag(flag: &str) -> bool {
    LaunchArgs::FLAGS.contains(&flag)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host_args() -> Vec<&'static str> {
        vec![
            "--gterm-plugin-endpoint",
            "127.0.0.1:47000",
            "--gterm-plugin-token",
            "0123456789abcdef",
            "--gterm-plugin-dir",
            "C:/plugins/session-demo",
            "--gterm-plugin-data-dir",
            "C:/plugins/data/session-demo",
        ]
    }

    #[test]
    fn parses_the_flags_the_host_passes() {
        let args = LaunchArgs::parse(host_args()).expect("host arguments parse");
        assert_eq!(
            args.endpoint,
            "127.0.0.1:47000".parse::<SocketAddr>().expect("endpoint")
        );
        assert_eq!(args.token, "0123456789abcdef");
        assert_eq!(args.plugin_dir, PathBuf::from("C:/plugins/session-demo"));
        assert_eq!(args.data_dir, PathBuf::from("C:/plugins/data/session-demo"));
        assert_eq!(args.validate(), Ok(()));
    }

    #[test]
    fn parses_equals_form_any_order_and_ignores_manifest_args() {
        let args = LaunchArgs::parse([
            "--stdio",
            "--gterm-plugin-token=DEADBEEF",
            "--gterm-plugin-data-dir=C:/data/demo",
            "--gterm-plugin-endpoint=[::1]:47001",
            "--gterm-plugin-dir",
            "C:/plugins/demo",
        ])
        .expect("flags parse in any order");
        assert_eq!(
            args.endpoint,
            "[::1]:47001".parse::<SocketAddr>().expect("ipv6")
        );
        assert_eq!(args.token, "DEADBEEF");
        assert_eq!(args.plugin_dir, PathBuf::from("C:/plugins/demo"));
        assert_eq!(args.data_dir, PathBuf::from("C:/data/demo"));
    }

    #[test]
    fn reports_all_missing_required_flags() {
        let error = LaunchArgs::parse(Vec::<&str>::new()).expect_err("missing flags");
        for flag in LaunchArgs::FLAGS {
            assert!(
                error.contains(flag),
                "error {error:?} should name missing flag {flag}"
            );
        }

        let error = LaunchArgs::parse([
            "--gterm-plugin-endpoint",
            "127.0.0.1:47000",
            "--gterm-plugin-token",
            "abcd",
        ])
        .expect_err("missing directories");
        assert!(error.contains(LaunchArgs::PLUGIN_DIR_FLAG));
        assert!(error.contains(LaunchArgs::DATA_DIR_FLAG));
        assert!(!error.contains(LaunchArgs::ENDPOINT_FLAG));
        assert!(!error.contains(LaunchArgs::TOKEN_FLAG));
    }

    #[test]
    fn rejects_missing_values_duplicates_and_empty_values() {
        let error = LaunchArgs::parse([
            "--gterm-plugin-token",
            "abcd",
            "--gterm-plugin-dir",
            "C:/plugins/demo",
            "--gterm-plugin-data-dir",
            "C:/data/demo",
            "--gterm-plugin-endpoint",
        ])
        .expect_err("dangling endpoint flag");
        assert!(error.contains("missing its value"), "{error}");
        assert!(error.contains(LaunchArgs::ENDPOINT_FLAG), "{error}");

        let error = LaunchArgs::parse([
            "--gterm-plugin-endpoint",
            "127.0.0.1:47000",
            "--gterm-plugin-token",
            "--gterm-plugin-dir",
            "C:/plugins/demo",
            "--gterm-plugin-data-dir",
            "C:/data/demo",
        ])
        .expect_err("token flag cannot double as a value");
        assert!(error.contains(LaunchArgs::TOKEN_FLAG), "{error}");

        let mut duplicated = host_args();
        duplicated.push("--gterm-plugin-token");
        duplicated.push("abcd");
        let error = LaunchArgs::parse(duplicated).expect_err("duplicate token flag");
        assert!(error.contains("more than once"), "{error}");
        assert!(error.contains(LaunchArgs::TOKEN_FLAG), "{error}");

        let error = LaunchArgs::parse([
            "--gterm-plugin-endpoint=127.0.0.1:47000",
            "--gterm-plugin-token=abcd",
            "--gterm-plugin-dir=",
            "--gterm-plugin-data-dir=C:/data/demo",
        ])
        .expect_err("empty directory value");
        assert!(error.contains("non-empty value"), "{error}");
        assert!(error.contains(LaunchArgs::PLUGIN_DIR_FLAG), "{error}");
    }

    #[test]
    fn rejects_invalid_endpoint_tokens_and_non_loopback_endpoints() {
        let invalid_endpoint = |endpoint: &'static str| {
            let mut args = host_args();
            args[1] = endpoint;
            LaunchArgs::parse(args).expect_err("invalid endpoint")
        };
        let error = invalid_endpoint("not-an-address");
        assert!(error.contains(LaunchArgs::ENDPOINT_FLAG), "{error}");
        assert!(error.contains("host:port"), "{error}");
        let error = invalid_endpoint("192.0.2.10:47000");
        assert!(error.contains("loopback"), "{error}");

        let mut args = host_args();
        args[3] = "not-hex!";
        let error = LaunchArgs::parse(args).expect_err("non hex token");
        assert!(error.contains(LaunchArgs::TOKEN_FLAG), "{error}");
        assert!(error.contains("hexadecimal"), "{error}");
        let mut args = host_args();
        args[3] = "";
        let error = LaunchArgs::parse(args).expect_err("empty token");
        assert!(error.contains("non-empty value"), "{error}");
    }

    #[test]
    fn validate_rejects_a_mutated_non_loopback_endpoint() {
        let mut args = LaunchArgs::parse(host_args()).expect("host arguments parse");
        args.endpoint = "192.0.2.10:47000".parse::<SocketAddr>().expect("endpoint");
        let error = args.validate().expect_err("non-loopback endpoint");
        assert!(error.contains("loopback"), "{error}");
    }
}
