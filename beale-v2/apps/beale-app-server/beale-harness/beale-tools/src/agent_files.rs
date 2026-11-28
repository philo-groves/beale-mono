use anyhow::{Context, Result, ensure};
use std::{
    fs,
    io::Write,
    path::{Component, Path, PathBuf},
    time::{Duration, SystemTime},
};

/// Directory beneath the system temporary directory that holds one tree of
/// turn directories per session.
const SESSIONS_DIRECTORY: &str = "beale-agent-sessions";
/// Prefix of the standalone per-turn directories earlier builds created.
const LEGACY_PREFIX: &str = "beale-agent-";
/// Total size of one session's turn directories before the oldest are removed.
const SESSION_FILES_MAX_BYTES: u64 = 256 * 1024 * 1024;
/// Session trees with no turn this recent are removed by [`AgentFiles::sweep`].
const SESSION_FILES_MAX_AGE: Duration = Duration::from_secs(14 * 24 * 60 * 60);

/// A per-turn snapshot of model-readable files, separate from private host state.
/// Kept after the turn because persisted provider context can still reference it.
///
/// Session turns live in one tree per session, so their lifetime follows the
/// session: earlier turns stay readable while the tree is under
/// [`SESSION_FILES_MAX_BYTES`], archiving removes the tree, and
/// [`AgentFiles::sweep`] removes trees idle for [`SESSION_FILES_MAX_AGE`].
pub struct AgentFiles {
    root: PathBuf,
}

impl AgentFiles {
    /// A standalone directory owned by the caller, which removes it.
    pub fn new() -> Result<Self> {
        let root = std::env::temp_dir().join(format!("{LEGACY_PREFIX}{}", uuid::Uuid::new_v4()));
        private_builder()
            .create(&root)
            .context("create agent temporary directory")?;
        Ok(Self { root })
    }

    /// A new turn directory in the session's tree under the system temporary
    /// directory.
    pub fn for_session(session_id: &str) -> Result<Self> {
        Self::for_session_in(&sessions_base(), session_id, SESSION_FILES_MAX_BYTES)
    }

    /// A new turn directory in `base/<session_id>`. Earlier turn directories
    /// of the session are kept, oldest removed first, until the session's
    /// total fits `max_bytes`.
    pub fn for_session_in(base: &Path, session_id: &str, max_bytes: u64) -> Result<Self> {
        let session = session_tree(base, session_id)?;
        ensure_private_directory(base)?;
        ensure_private_directory(&session)?;
        let root = session.join(format!("turn-{}", uuid::Uuid::new_v4()));
        private_builder()
            .create(&root)
            .context("create agent turn directory")?;
        prune_turns(&session, &root, max_bytes);
        Ok(Self { root })
    }

    /// Removes a session's tree, such as when the session is archived.
    pub fn remove_session(session_id: &str) -> Result<()> {
        Self::remove_session_in(&sessions_base(), session_id)
    }

    pub fn remove_session_in(base: &Path, session_id: &str) -> Result<()> {
        let session = session_tree(base, session_id)?;
        match fs::symlink_metadata(&session) {
            Ok(metadata) if metadata.is_dir() => {
                fs::remove_dir_all(&session).context("remove session agent files")
            }
            Ok(_) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error).context("inspect session agent files"),
        }
    }

    /// Removes session trees whose newest turn is older than
    /// [`SESSION_FILES_MAX_AGE`], and standalone per-turn directories of
    /// earlier builds older than that. Returns how many were removed.
    pub fn sweep() -> usize {
        let temp = std::env::temp_dir();
        Self::sweep_in(
            &sessions_base(),
            Some(&temp),
            SESSION_FILES_MAX_AGE,
            SystemTime::now(),
        )
    }

    pub fn sweep_in(
        base: &Path,
        legacy_parent: Option<&Path>,
        max_age: Duration,
        now: SystemTime,
    ) -> usize {
        let Some(cutoff) = now.checked_sub(max_age) else {
            return 0;
        };
        let mut removed = 0;
        for session in child_directories(base) {
            let newest = child_directories(&session.path)
                .into_iter()
                .map(|turn| turn.modified)
                .chain(std::iter::once(session.modified))
                .max();
            if newest.is_some_and(|newest| newest < cutoff)
                && fs::remove_dir_all(&session.path).is_ok()
            {
                removed += 1;
            }
        }
        for legacy in legacy_parent.map(child_directories).unwrap_or_default() {
            let legacy_turn = legacy
                .path
                .file_name()
                .and_then(|name| name.to_str())
                .and_then(|name| name.strip_prefix(LEGACY_PREFIX))
                .is_some_and(|id| uuid::Uuid::parse_str(id).is_ok());
            if legacy_turn && legacy.modified < cutoff && fs::remove_dir_all(&legacy.path).is_ok() {
                removed += 1;
            }
        }
        removed
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn write(&self, relative: &str, bytes: &[u8]) -> Result<PathBuf> {
        let relative = Path::new(relative);
        ensure!(
            !relative.as_os_str().is_empty()
                && relative
                    .components()
                    .all(|c| matches!(c, Component::Normal(_))),
            "invalid agent file path"
        );
        let path = relative
            .components()
            .fold(self.root.clone(), |mut path, part| {
                path.push(part.as_os_str());
                path
            });
        let parent = path.parent().context("agent file has no parent")?;
        fs::create_dir_all(parent).context("create agent file directory")?;
        ensure!(
            parent
                .canonicalize()?
                .starts_with(self.root.canonicalize()?),
            "agent file escapes temporary directory"
        );
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&path).context("create agent file")?;
        file.write_all(bytes).context("write agent file")?;
        file.sync_all().context("sync agent file")?;
        Ok(path)
    }
}

fn sessions_base() -> PathBuf {
    std::env::temp_dir().join(SESSIONS_DIRECTORY)
}

fn private_builder() -> fs::DirBuilder {
    #[allow(unused_mut)]
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder
}

/// The session's tree; the identity is a host-issued ID, never a path.
fn session_tree(base: &Path, session_id: &str) -> Result<PathBuf> {
    ensure!(
        !session_id.is_empty()
            && session_id.len() <= 64
            && session_id
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-'),
        "invalid agent files session"
    );
    Ok(base.join(session_id))
}

/// Creates a directory, or accepts an existing one only when it is a real
/// directory (not a link) private to this user. The shared base can sit in
/// a system-wide temporary directory.
fn ensure_private_directory(path: &Path) -> Result<()> {
    match private_builder().create(path) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(error).context("create agent files directory"),
    }
    let metadata = fs::symlink_metadata(path).context("inspect agent files directory")?;
    ensure!(
        metadata.is_dir() && !metadata.file_type().is_symlink(),
        "agent files directory is not a directory"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        // SAFETY: geteuid takes no arguments, cannot fail, and touches no memory.
        let user = unsafe { libc::geteuid() };
        ensure!(
            metadata.uid() == user && metadata.mode() & 0o077 == 0,
            "agent files directory is not private to this user"
        );
    }
    Ok(())
}

struct ChildDirectory {
    path: PathBuf,
    modified: SystemTime,
}

/// Real child directories (links skipped) with their modification times.
fn child_directories(parent: &Path) -> Vec<ChildDirectory> {
    let Ok(entries) = fs::read_dir(parent) else {
        return Vec::new();
    };
    entries
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let metadata = fs::symlink_metadata(entry.path()).ok()?;
            (metadata.is_dir() && !metadata.file_type().is_symlink()).then_some(ChildDirectory {
                path: entry.path(),
                modified: metadata.modified().ok()?,
            })
        })
        .collect()
}

/// Bytes of regular files under `path`, without following links.
fn tree_bytes(path: &Path) -> u64 {
    let mut total = 0_u64;
    let mut pending = vec![path.to_path_buf()];
    while let Some(next) = pending.pop() {
        let Ok(entries) = fs::read_dir(&next) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(metadata) = fs::symlink_metadata(entry.path()) else {
                continue;
            };
            if metadata.is_dir() && !metadata.file_type().is_symlink() {
                pending.push(entry.path());
            } else if metadata.is_file() {
                total = total.saturating_add(metadata.len());
            }
        }
    }
    total
}

/// Removes the oldest turn directories other than `current` until the
/// session's turns fit `max_bytes`. Removal is best effort.
fn prune_turns(session: &Path, current: &Path, max_bytes: u64) {
    let mut turns: Vec<(SystemTime, u64, PathBuf)> = child_directories(session)
        .into_iter()
        .filter(|turn| turn.path != current)
        .map(|turn| (turn.modified, tree_bytes(&turn.path), turn.path))
        .collect();
    let mut total = turns
        .iter()
        .fold(0_u64, |sum, (_, bytes, _)| sum.saturating_add(*bytes));
    turns.sort_by(|left, right| left.0.cmp(&right.0).then_with(|| left.2.cmp(&right.2)));
    for (_, bytes, path) in turns {
        if total <= max_bytes {
            break;
        }
        if fs::remove_dir_all(&path).is_ok() {
            total = total.saturating_sub(bytes);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> PathBuf {
        std::env::temp_dir().join(format!(
            "beale-agent-files-example-{}",
            uuid::Uuid::new_v4()
        ))
    }

    #[test]
    fn session_turns_share_a_tree_and_the_oldest_go_first_past_the_cap() {
        let base = base();
        let session = "00000000-0000-4000-8000-000000000001";
        let first = AgentFiles::for_session_in(&base, session, 1_024).unwrap();
        first.write("results/a.txt", &[b'a'; 600]).unwrap();
        // Distinct modification times order the turns.
        std::thread::sleep(Duration::from_millis(20));
        let second = AgentFiles::for_session_in(&base, session, 1_024).unwrap();
        second.write("results/b.txt", &[b'b'; 600]).unwrap();
        assert_eq!(first.root().parent(), second.root().parent());
        assert!(first.root().is_dir());
        // A third turn pushes the earlier turns past the cap: the oldest goes.
        std::thread::sleep(Duration::from_millis(20));
        let third = AgentFiles::for_session_in(&base, session, 1_024).unwrap();
        assert!(!first.root().exists());
        assert!(second.root().is_dir());
        assert!(third.root().is_dir());
        // Session identities never become paths.
        for invalid in ["", "../escape", "a/b", "a\\b", "."] {
            assert!(AgentFiles::for_session_in(&base, invalid, 1_024).is_err());
            assert!(AgentFiles::remove_session_in(&base, invalid).is_err());
        }
        AgentFiles::remove_session_in(&base, session).unwrap();
        assert!(!second.root().exists());
        AgentFiles::remove_session_in(&base, session).unwrap();
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn sweep_removes_only_idle_sessions_and_legacy_turn_directories() {
        let base = base();
        let legacy_parent = base.join("legacy");
        fs::create_dir_all(&legacy_parent).unwrap();
        let legacy = legacy_parent.join(format!("{LEGACY_PREFIX}{}", uuid::Uuid::new_v4()));
        let unrelated = legacy_parent.join(format!("{LEGACY_PREFIX}notes"));
        fs::create_dir(&legacy).unwrap();
        fs::create_dir(&unrelated).unwrap();
        let session = AgentFiles::for_session_in(
            &base.join("sessions"),
            "00000000-0000-4000-8000-000000000002",
            SESSION_FILES_MAX_BYTES,
        )
        .unwrap();
        let now = SystemTime::now();
        // Nothing is idle yet.
        assert_eq!(
            AgentFiles::sweep_in(
                &base.join("sessions"),
                Some(&legacy_parent),
                SESSION_FILES_MAX_AGE,
                now
            ),
            0
        );
        assert!(session.root().is_dir());
        // From far enough in the future both idle directories go; the
        // unrelated name stays.
        let later = now + SESSION_FILES_MAX_AGE + Duration::from_secs(60);
        assert_eq!(
            AgentFiles::sweep_in(
                &base.join("sessions"),
                Some(&legacy_parent),
                SESSION_FILES_MAX_AGE,
                later
            ),
            2
        );
        assert!(!session.root().exists());
        assert!(!legacy.exists());
        assert!(unrelated.is_dir());
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn files_are_unique_and_cannot_replace_or_escape() {
        let files = AgentFiles::new().unwrap();
        let other = AgentFiles::new().unwrap();
        assert_ne!(files.root(), other.root());
        let path = files
            .write("features/example/FEATURE.md", b"Example guidance")
            .unwrap();
        assert_eq!(fs::read(path).unwrap(), b"Example guidance");
        assert!(
            files
                .write("features/example/FEATURE.md", b"overwrite")
                .is_err()
        );
        assert!(files.write("../escape", b"escape").is_err());
        assert!(files.write("/escape", b"escape").is_err());
        fs::remove_dir_all(files.root()).unwrap();
        fs::remove_dir_all(other.root()).unwrap();
    }
}
