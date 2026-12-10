use std::io::Write;
use std::path::Path;
#[cfg(unix)]
use std::sync::atomic::{AtomicU64, Ordering};

#[cfg(unix)]
static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

pub trait PrivateFsStrategy: Send + Sync {
    fn name(&self) -> &'static str;
    fn write_private_file(&self, path: &Path, contents: &[u8]) -> std::io::Result<()>;
    fn write_private_file_atomic(&self, path: &Path, contents: &[u8]) -> std::io::Result<()>;
    fn ensure_private_file(&self, path: &Path) -> std::io::Result<()>;
    fn ensure_private_dir(&self, path: &Path) -> std::io::Result<()>;
}

#[cfg(unix)]
pub struct UnixPrivateFs;

#[cfg(unix)]
impl PrivateFsStrategy for UnixPrivateFs {
    fn name(&self) -> &'static str {
        "unix-posix-mode"
    }

    fn write_private_file(&self, path: &Path, contents: &[u8]) -> std::io::Result<()> {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};

        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .mode(0o600)
            .open(path)?;
        file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
        file.write_all(contents)?;
        file.sync_all()?;
        Ok(())
    }

    fn write_private_file_atomic(&self, path: &Path, contents: &[u8]) -> std::io::Result<()> {
        use std::os::unix::fs::OpenOptionsExt;

        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let seq = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let tmp_name = format!(
            ".{}.{}.{seq}.tmp",
            path.file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("mxr"),
            std::process::id(),
        );
        let tmp = path.with_file_name(tmp_name);
        let write_result = (|| -> std::io::Result<()> {
            let mut file = std::fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .mode(0o600)
                .open(&tmp)?;
            file.write_all(contents)?;
            file.sync_all()?;
            std::fs::rename(&tmp, path)?;
            if let Some(parent) = path.parent() {
                if let Ok(dir) = std::fs::File::open(parent) {
                    let _ = dir.sync_all();
                }
            }
            Ok(())
        })();
        if write_result.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        write_result
    }

    fn ensure_private_file(&self, path: &Path) -> std::io::Result<()> {
        use std::os::unix::fs::PermissionsExt;

        let metadata = std::fs::metadata(path)?;
        if (metadata.permissions().mode() & 0o777) == 0o600 {
            return Ok(());
        }
        let mut perms = metadata.permissions();
        perms.set_mode(0o600);
        std::fs::set_permissions(path, perms)
    }

    fn ensure_private_dir(&self, path: &Path) -> std::io::Result<()> {
        use std::os::unix::fs::PermissionsExt;

        std::fs::create_dir_all(path)?;
        let metadata = std::fs::metadata(path)?;
        if (metadata.permissions().mode() & 0o777) == 0o700 {
            return Ok(());
        }
        let mut perms = metadata.permissions();
        perms.set_mode(0o700);
        std::fs::set_permissions(path, perms)
    }
}

#[cfg(not(unix))]
pub struct FallbackPrivateFs;

#[cfg(not(unix))]
impl FallbackPrivateFs {
    fn unsupported() -> std::io::Error {
        std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "private file permissions are not implemented on this platform yet",
        )
    }
}

#[cfg(not(unix))]
impl PrivateFsStrategy for FallbackPrivateFs {
    fn name(&self) -> &'static str {
        "fallback-unsupported"
    }

    fn write_private_file(&self, _path: &Path, _contents: &[u8]) -> std::io::Result<()> {
        Err(Self::unsupported())
    }

    fn write_private_file_atomic(&self, _path: &Path, _contents: &[u8]) -> std::io::Result<()> {
        Err(Self::unsupported())
    }

    fn ensure_private_file(&self, _path: &Path) -> std::io::Result<()> {
        Err(Self::unsupported())
    }

    fn ensure_private_dir(&self, _path: &Path) -> std::io::Result<()> {
        Err(Self::unsupported())
    }
}

pub fn default_private_fs() -> &'static dyn PrivateFsStrategy {
    #[cfg(unix)]
    {
        &UnixPrivateFs
    }
    #[cfg(not(unix))]
    {
        &FallbackPrivateFs
    }
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::unwrap_used,
        reason = "tests use unwrap for direct fixture failures"
    )]

    use super::*;
    use tempfile::TempDir;

    #[test]
    fn write_private_file_atomic_creates_mode_0600_file() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("nested").join("secret.txt");
        default_private_fs()
            .write_private_file_atomic(&path, b"secret-value\n")
            .unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "secret-value\n");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
    }

    #[test]
    fn ensure_private_file_tightens_loose_permissions() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("loose.txt");
        std::fs::write(&path, "hello").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        }
        default_private_fs().ensure_private_file(&path).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
    }
}
