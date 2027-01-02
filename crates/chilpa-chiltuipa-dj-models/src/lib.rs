//! Finds and verifies the packaged DJ model files in one place per system.
//!
//! Order:
//! 1. A folder the listener names (explicit argument, or [`ENV_DIR`]).
//! 2. The package data folder (`share/chiltuipa/models` relative to the program prefix and
//!    `/usr/share/chiltuipa/models` on Linux, `share/chiltuipa/models` relative to the program
//!    prefix on macOS, `%ProgramData%\chiltuipa\models` on Windows).
//! 3. Beside the program (`<exe_dir>/share/chiltuipa/models` for the unpacked Linux archive,
//!    then `<exe_dir>/models`).
//!
//! This crate makes no network requests and carries no weights.
#![forbid(unsafe_code)]
#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

use sha2::{Digest, Sha256};
use std::fmt;
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

/// The separate rpm and deb package that ships the default DJ models.
pub const PACKAGE_NAME: &str = "chiltuipa-dj-models";

/// Optional environment variable naming the listener's model folder.
pub const ENV_DIR: &str = "CHILTUIPA_MODELS_DIR";

pub type Result<T> = core::result::Result<T, Error>;

/// The target system layout used by [`search_dirs_for_os`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Os {
    Linux,
    Macos,
    Windows,
}

impl Os {
    /// Returns the operating system this binary was built for.
    pub const fn current() -> Self {
        if cfg!(target_os = "macos") {
            Self::Macos
        } else if cfg!(target_os = "windows") {
            Self::Windows
        } else {
            Self::Linux
        }
    }
}

/// The four DJ models known to `packaging/models.toml`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Model {
    Beats,
    Voices,
    Separator,
    SeparatorSmall,
}

/// Static description of one model file. Matches `packaging/models.toml`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Spec {
    pub id: &'static str,
    pub file_name: &'static str,
    pub size_bytes: u64,
    /// Expected lowercase 64-character SHA-256 hex string, or `None` while conversion is pending.
    pub sha256: Option<&'static str>,
    pub licence: &'static str,
}

impl Model {
    /// All known DJ models.
    pub const ALL: [Self; 4] = [Self::Beats, Self::Voices, Self::Separator, Self::SeparatorSmall];

    pub const fn id(self) -> &'static str {
        match self {
            Self::Beats => "beats",
            Self::Voices => "voices",
            Self::Separator => "separator",
            Self::SeparatorSmall => "separator-small",
        }
    }

    pub const fn file_name(self) -> &'static str {
        match self {
            Self::Beats => "small0.ckpt",
            Self::Voices => "frame_mn10_strong_1.pt",
            Self::Separator => "scformer-4stem-8s-int8.onnx",
            Self::SeparatorSmall => "spleeter-2stems-f16.bin",
        }
    }

    pub const fn expected_size(self) -> u64 {
        match self {
            Self::Beats => 8_451_101,
            Self::Voices => 15_537_114,
            Self::Separator => 49_535_987,
            Self::SeparatorSmall => 39_305_036,
        }
    }

    pub const fn expected_sha256(self) -> Option<&'static str> {
        match self {
            Self::Beats => Some("6074be2c4d490c5f6101fcc374a1ec72ae93456e23bb6019783b849f5dc7d47b"),
            Self::Voices => Some("4a0fe320d5369987b772394c51881fb20a602967e6842f72f3e5c8181065ece7"),
            // Repeatable int8 sep_rope + Loop(7) graph produced by scripts/convert-scformer.py.
            Self::Separator => Some("d4b5e9ee3d59fa6cc438e7384174de4a8d77df413047b083a1d1bbafd2034af0"),
            Self::SeparatorSmall => Some("6def0e6d81b9ac60dee3987112edad06cd5d7b39c338216478ffeee72b57c1f8"),
        }
    }

    pub const fn licence(self) -> &'static str { "MIT" }

    pub const fn spec(self) -> Spec {
        Spec {
            id: self.id(),
            file_name: self.file_name(),
            size_bytes: self.expected_size(),
            sha256: self.expected_sha256(),
            licence: self.licence(),
        }
    }

    /// One plain sentence naming the package to install and how DJ mode goes on without this model.
    pub fn missing_message(self) -> String {
        match self {
            Self::Beats => format!("The beat model is not installed (install {PACKAGE_NAME}); the DJ goes on with the plain beat finder."),
            Self::Voices => format!("The voice model is not installed (install {PACKAGE_NAME}); the DJ goes on with changes that do not look for voices."),
            Self::Separator => format!("The voice separator model is not installed (install {PACKAGE_NAME}); the DJ goes on without separating voices."),
            Self::SeparatorSmall => format!("The small voice separator model is not installed (install {PACKAGE_NAME}); the DJ goes on without separating voices."),
        }
    }
}

/// A verified model file loaded into memory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Loaded {
    pub path: PathBuf,
    pub bytes: Vec<u8>,
}

/// What went wrong while locating or reading a model file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    Missing { model: &'static str, file_name: &'static str, message: String },
    Unreadable { path: PathBuf, reason: String },
    Truncated { path: PathBuf, got: u64, expected: u64 },
    Oversized { path: PathBuf, got: u64, expected: u64 },
    ChecksumMismatch { path: PathBuf, got: String, expected: &'static str },
    Unpinned { model: &'static str, path: PathBuf },
    UnsafeName { file_name: &'static str },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing { message, .. } => f.write_str(message),
            Self::Unreadable { path, reason } => write!(f, "cannot read model path {}: {reason}", path.display()),
            Self::Truncated { path, got, expected } => {
                write!(f, "model file {} is cut off ({got} bytes, expected {expected} bytes)", path.display())
            }
            Self::Oversized { path, got, expected } => {
                write!(f, "model file {} is larger than expected ({got} bytes, expected {expected} bytes)", path.display())
            }
            Self::ChecksumMismatch { path, got, expected } => {
                write!(f, "model file {} has the wrong checksum (got {got}, expected {expected})", path.display())
            }
            Self::Unpinned { model, path } => {
                write!(f, "model '{model}' at {} has no pinned checksum yet", path.display())
            }
            Self::UnsafeName { file_name } => write!(f, "unsafe model file name: {file_name}"),
        }
    }
}

impl std::error::Error for Error {}

/// Builds the ordered list of folders searched for DJ models on the current system.
pub fn search_dirs(listener_dir: Option<&Path>, exe_path: Option<&Path>) -> Vec<PathBuf> {
    let program_data = if cfg!(target_os = "windows") {
        std::env::var_os("ProgramData").map(PathBuf::from)
    } else {
        None
    };
    search_dirs_for_os(Os::current(), listener_dir, exe_path, program_data.as_deref())
}

/// Builds the ordered list of folders searched for DJ models for an explicit system layout.
pub fn search_dirs_for_os(
    os: Os,
    listener_dir: Option<&Path>,
    exe_path: Option<&Path>,
    program_data: Option<&Path>,
) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    let push_unique = |list: &mut Vec<PathBuf>, p: PathBuf| {
        if !p.as_os_str().is_empty() && !list.iter().any(|existing| existing == &p) {
            list.push(p);
        }
    };

    // 1. Folder named by the listener.
    if let Some(dir) = listener_dir {
        push_unique(&mut dirs, dir.to_path_buf());
    }

    let exe_dir = exe_path.and_then(Path::parent);
    let prefix_share = exe_dir
        .and_then(Path::parent)
        .map(|prefix| prefix.join("share").join("chiltuipa").join("models"));

    // 2. Data folder of the package.
    match os {
        Os::Linux => {
            if let Some(dir) = prefix_share {
                push_unique(&mut dirs, dir);
            }
            push_unique(&mut dirs, PathBuf::from("/usr/share/chiltuipa/models"));
        }
        Os::Macos => {
            if let Some(dir) = prefix_share {
                push_unique(&mut dirs, dir);
            }
        }
        Os::Windows => {
            if let Some(pd) = program_data {
                if !pd.as_os_str().is_empty() {
                    push_unique(&mut dirs, pd.join("chiltuipa").join("models"));
                }
            }
        }
    }

    // 3. Beside the program (including the unpacked Linux archive layout share/chiltuipa/models).
    if let Some(dir) = exe_dir {
        if !dir.as_os_str().is_empty() {
            if os == Os::Linux {
                push_unique(&mut dirs, dir.join("share").join("chiltuipa").join("models"));
            }
            push_unique(&mut dirs, dir.join("models"));
        }
    }

    dirs
}

/// Resolves the search dirs using an explicit listener folder or [`ENV_DIR`], and the current executable.
pub fn default_search_dirs(listener_dir: Option<&Path>) -> Vec<PathBuf> {
    let env_dir = if listener_dir.is_none() {
        std::env::var_os(ENV_DIR).filter(|v| !v.is_empty()).map(PathBuf::from)
    } else {
        None
    };
    let exe = std::env::current_exe().ok();
    search_dirs(listener_dir.or(env_dir.as_deref()), exe.as_deref())
}

fn is_safe_file_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.contains('/')
        && !name.contains('\\')
        && !name.bytes().any(|b| b < 0x20 || b == 0x7f)
}

fn missing_error(spec: Spec) -> Error {
    let message = Model::ALL
        .iter()
        .copied()
        .find(|m| m.id() == spec.id)
        .map_or_else(
            || format!("Model '{}' is not installed (install {PACKAGE_NAME}); the DJ goes on without it.", spec.id),
            Model::missing_message,
        );
    Error::Missing { model: spec.id, file_name: spec.file_name, message }
}

/// Finds the first accessible path matching `spec` inside `dirs`.
///
/// The returned path is not size- or checksum-verified; callers that open a model
/// should use [`load_spec`] instead.
pub fn find_spec(spec: Spec, dirs: &[PathBuf]) -> Result<PathBuf> {
    if !is_safe_file_name(spec.file_name) {
        return Err(Error::UnsafeName { file_name: spec.file_name });
    }
    let mut first_perm_err: Option<Error> = None;
    for dir in dirs {
        match std::fs::metadata(dir) {
            Ok(meta) if !meta.is_dir() => continue,
            Ok(_) => {}
            Err(err) if err.kind() == io::ErrorKind::NotFound => continue,
            Err(err) => {
                if first_perm_err.is_none() {
                    first_perm_err = Some(Error::Unreadable { path: dir.clone(), reason: err.to_string() });
                }
                continue;
            }
        }
        let candidate = dir.join(spec.file_name);
        match std::fs::metadata(&candidate) {
            Ok(meta) if meta.is_file() => return Ok(candidate),
            Ok(_) => continue,
            Err(err) if err.kind() == io::ErrorKind::NotFound => continue,
            Err(err) => {
                if first_perm_err.is_none() {
                    first_perm_err = Some(Error::Unreadable { path: candidate, reason: err.to_string() });
                }
            }
        }
    }
    Err(first_perm_err.unwrap_or_else(|| missing_error(spec)))
}

/// Locates `model` using [`default_search_dirs`].
///
/// The returned path is not size- or checksum-verified; callers that open a model
/// should use [`load`] instead.
pub fn find(model: Model, listener_dir: Option<&Path>) -> Result<PathBuf> {
    find_spec(model.spec(), &default_search_dirs(listener_dir))
}

/// Locates and reads `spec` from `dirs`, verifying permissions, exact byte size, and SHA-256.
pub fn load_spec(spec: Spec, dirs: &[PathBuf]) -> Result<Loaded> {
    let path = find_spec(spec, dirs)?;
    let expected_sha = spec.sha256.ok_or_else(|| Error::Unpinned { model: spec.id, path: path.clone() })?;
    let file = File::open(&path).map_err(|err| Error::Unreadable { path: path.clone(), reason: err.to_string() })?;
    let limit = spec.size_bytes.saturating_add(1);
    let mut bytes = Vec::new();
    file.take(limit)
        .read_to_end(&mut bytes)
        .map_err(|err| Error::Unreadable { path: path.clone(), reason: err.to_string() })?;
    let got_size = bytes.len() as u64;
    if got_size < spec.size_bytes {
        return Err(Error::Truncated { path, got: got_size, expected: spec.size_bytes });
    }
    if got_size > spec.size_bytes {
        return Err(Error::Oversized { path, got: got_size, expected: spec.size_bytes });
    }
    let got_sha = hex_sha256(&bytes);
    if got_sha != expected_sha {
        return Err(Error::ChecksumMismatch { path, got: got_sha, expected: expected_sha });
    }
    Ok(Loaded { path, bytes })
}

/// Locates, reads, and verifies `model` using [`default_search_dirs`].
pub fn load(model: Model, listener_dir: Option<&Path>) -> Result<Loaded> {
    load_spec(model.spec(), &default_search_dirs(listener_dir))
}

fn hex_sha256(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for byte in digest {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}
