//! Trusted host Fleet pairing authority: per-peer control tokens issued by
//! authenticator pairing, and the persisted pairing lockout state.
//!
//! Only SHA-256 digests of issued tokens are stored; the plaintext is returned
//! once to the pairing caller. A peer token authenticates the Fleet control
//! routes (descriptor, inventory, settings, allocation, execution and
//! accounting) but never the master-token-only routes such as authenticator
//! provisioning or pairing administration.
use crate::HostDatabase;
use anyhow::{Context, Result, ensure};
use rusqlite::{OptionalExtension, TransactionBehavior, params};
use sha2::{Digest, Sha256};

/// Upper bound on concurrently valid peer tokens. Pairing fails closed above
/// it until the operator revokes tokens.
pub const MAX_ACTIVE_TOKENS: usize = 128;
/// Default label for tokens issued by authenticator pairing.
pub const PAIRED_CLIENT_LABEL: &str = "paired-client";

const SCHEMA: &str = "
CREATE TABLE fleet_pairing_tokens(id TEXT PRIMARY KEY, digest BLOB NOT NULL UNIQUE CHECK(length(digest) = 32),
 label TEXT NOT NULL, created_ms INTEGER NOT NULL);
CREATE TABLE fleet_pairing_state(id INTEGER PRIMARY KEY CHECK(id = 1), failures INTEGER NOT NULL,
 locked INTEGER NOT NULL CHECK(locked IN (0, 1)), used_steps TEXT NOT NULL);
";

/// Issued-token metadata. It never carries the token or its digest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PairedToken {
    pub id: String,
    pub label: String,
    pub created_ms: i64,
}

/// Persisted authenticator pairing state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PairingGuard {
    /// Consecutive failed pairing attempts since the last success or re-arm.
    pub failures: u32,
    /// Set after too many consecutive failures; only the local operator clears it.
    pub locked: bool,
    /// Authenticator time steps already redeemed inside the acceptance window.
    pub used_steps: Vec<u64>,
}

#[derive(Clone)]
pub struct FleetPairingStore {
    db: HostDatabase,
}

fn valid_token(token: &str) -> bool {
    token.len() == 64 && token.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn valid_label(label: &str) -> bool {
    !label.is_empty()
        && label.len() <= 160
        && label
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._:-".contains(&c))
}

fn digest(token: &str) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(b"Beale Fleet peer token v1\0");
    hasher.update(token.as_bytes());
    hasher.finalize().into()
}

/// Length-checked constant-time comparison for the master control token.
fn same_secret(left: &str, right: &str) -> bool {
    left.len() == right.len()
        && left
            .bytes()
            .zip(right.bytes())
            .fold(0_u8, |difference, (a, b)| difference | (a ^ b))
            == 0
}

/// Authenticates a Fleet control request from its raw `Authorization` header.
/// The master token is compared in constant time; any other bearer must be an
/// unrevoked peer token. Peer tokens are matched by SHA-256 digest, so lookup
/// timing reveals nothing usable about a stored token. Storage failures deny.
pub fn authorize_bearer(db: &HostDatabase, master: &str, authorization: Option<&str>) -> bool {
    let Some(presented) = authorization.and_then(|value| value.strip_prefix("Bearer ")) else {
        return false;
    };
    if same_secret(presented, master) {
        return true;
    }
    valid_token(presented)
        && FleetPairingStore::open(db.clone())
            .and_then(|store| store.authorize(presented))
            .unwrap_or(false)
}

impl FleetPairingStore {
    pub fn open(db: HostDatabase) -> Result<Self> {
        db.migrate_schema("fleet-pairing", &[SCHEMA])?;
        Ok(Self { db })
    }

    /// True when `token` is a currently valid peer token.
    pub fn authorize(&self, token: &str) -> Result<bool> {
        if !valid_token(token) {
            return Ok(false);
        }
        let digest = digest(token);
        self.db.with_connection(|db| {
            Ok(db
                .query_row(
                    "SELECT 1 FROM fleet_pairing_tokens WHERE digest = ?1",
                    [digest.as_slice()],
                    |_| Ok(()),
                )
                .optional()?
                .is_some())
        })
    }

    /// Inspect a valid token's label for host-only membership operations.
    /// The token and digest are never returned to the caller.
    pub fn label(&self, token: &str) -> Result<Option<String>> {
        if !valid_token(token) {
            return Ok(None);
        }
        let digest = digest(token);
        self.db.with_connection(|db| {
            Ok(db
                .query_row(
                    "SELECT label FROM fleet_pairing_tokens WHERE digest = ?1",
                    [digest.as_slice()],
                    |row| row.get(0),
                )
                .optional()?)
        })
    }

    /// Records a newly generated peer token. With `replace`, earlier tokens
    /// carrying the same label are revoked in the same transaction.
    pub fn issue(
        &self,
        token: &str,
        label: &str,
        replace: bool,
        created_ms: i64,
    ) -> Result<PairedToken> {
        ensure!(valid_token(token), "invalid peer token");
        ensure!(valid_label(label), "invalid peer token label");
        let id = uuid::Uuid::new_v4().to_string();
        let digest = digest(token);
        self.db.with_connection(|db| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            if replace {
                tx.execute("DELETE FROM fleet_pairing_tokens WHERE label = ?1", [label])?;
            }
            let active: i64 =
                tx.query_row("SELECT count(*) FROM fleet_pairing_tokens", [], |row| {
                    row.get(0)
                })?;
            ensure!(
                usize::try_from(active).unwrap_or(usize::MAX) < MAX_ACTIVE_TOKENS,
                "peer token limit reached"
            );
            tx.execute(
                "INSERT INTO fleet_pairing_tokens(id, digest, label, created_ms) VALUES (?1, ?2, ?3, ?4)",
                params![id, digest.as_slice(), label, created_ms],
            )?;
            tx.commit()?;
            Ok(())
        })?;
        Ok(PairedToken {
            id,
            label: label.to_owned(),
            created_ms,
        })
    }

    pub fn tokens(&self) -> Result<Vec<PairedToken>> {
        self.db.with_connection(|db| {
            let mut query = db.prepare(
                "SELECT id, label, created_ms FROM fleet_pairing_tokens ORDER BY created_ms, id",
            )?;
            let rows = query.query_map([], |row| {
                Ok(PairedToken {
                    id: row.get(0)?,
                    label: row.get(1)?,
                    created_ms: row.get(2)?,
                })
            })?;
            Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
        })
    }

    pub fn revoke(&self, id: &str) -> Result<bool> {
        self.db.with_connection(|db| {
            Ok(db.execute("DELETE FROM fleet_pairing_tokens WHERE id = ?1", [id])? > 0)
        })
    }

    pub fn revoke_label(&self, label: &str) -> Result<usize> {
        ensure!(valid_label(label), "invalid peer token label");
        self.db.with_connection(|db| {
            Ok(db.execute("DELETE FROM fleet_pairing_tokens WHERE label = ?1", [label])?)
        })
    }

    pub fn revoke_all(&self) -> Result<usize> {
        self.db
            .with_connection(|db| Ok(db.execute("DELETE FROM fleet_pairing_tokens", [])?))
    }

    pub fn guard(&self) -> Result<PairingGuard> {
        let row = self.db.with_connection(|db| {
            Ok(db
                .query_row(
                    "SELECT failures, locked, used_steps FROM fleet_pairing_state WHERE id = 1",
                    [],
                    |row| {
                        Ok((
                            row.get::<_, i64>(0)?,
                            row.get::<_, bool>(1)?,
                            row.get::<_, String>(2)?,
                        ))
                    },
                )
                .optional()?)
        })?;
        let Some((failures, locked, used_steps)) = row else {
            return Ok(PairingGuard::default());
        };
        Ok(PairingGuard {
            failures: u32::try_from(failures).unwrap_or(u32::MAX),
            locked,
            used_steps: serde_json::from_str(&used_steps)
                .context("invalid stored pairing steps")?,
        })
    }

    pub fn save_guard(&self, guard: &PairingGuard) -> Result<()> {
        ensure!(guard.used_steps.len() <= 8, "too many pairing steps");
        let used_steps = serde_json::to_string(&guard.used_steps)?;
        self.db.with_connection(|db| {
            db.execute(
                "INSERT INTO fleet_pairing_state(id, failures, locked, used_steps) VALUES (1, ?1, ?2, ?3)
                 ON CONFLICT(id) DO UPDATE SET failures = excluded.failures, locked = excluded.locked,
                 used_steps = excluded.used_steps",
                params![i64::from(guard.failures), guard.locked, used_steps],
            )?;
            Ok(())
        })
    }

    /// Operator re-arm: clears the lockout and failure count. Redeemed steps
    /// stay recorded so a recently observed code cannot be replayed.
    pub fn rearm(&self) -> Result<()> {
        let mut guard = self.guard()?;
        guard.failures = 0;
        guard.locked = false;
        self.save_guard(&guard)
    }

    /// After the authenticator secret rotates, earlier steps no longer apply.
    pub fn reset_guard(&self) -> Result<()> {
        self.save_guard(&PairingGuard::default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open() -> (std::path::PathBuf, HostDatabase) {
        let root = std::env::temp_dir().join(format!(
            "beale-fleet-pairing-example-{}",
            uuid::Uuid::new_v4()
        ));
        let db = HostDatabase::open(&root).unwrap();
        (root, db)
    }

    #[test]
    fn peer_tokens_authenticate_until_revoked_and_store_only_digests() {
        let (root, db) = open();
        let store = FleetPairingStore::open(db.clone()).unwrap();
        let master = "a".repeat(64);
        let peer = "b".repeat(64);
        let other = "c".repeat(64);
        let bearer = |token: &str| format!("Bearer {token}");
        assert!(authorize_bearer(&db, &master, Some(&bearer(&master))));
        assert!(!authorize_bearer(&db, &master, Some(&bearer(&peer))));
        assert!(!authorize_bearer(&db, &master, None));
        assert!(!authorize_bearer(&db, &master, Some(&master)));
        let issued = store.issue(&peer, PAIRED_CLIENT_LABEL, false, 1).unwrap();
        store.issue(&other, PAIRED_CLIENT_LABEL, false, 2).unwrap();
        assert!(authorize_bearer(&db, &master, Some(&bearer(&peer))));
        assert!(authorize_bearer(&db, &master, Some(&bearer(&other))));
        assert!(!authorize_bearer(
            &db,
            &master,
            Some(&bearer(&"d".repeat(64)))
        ));
        assert!(!authorize_bearer(&db, &master, Some("Bearer short")));
        let stored: Vec<u8> = db
            .with_connection(|c| {
                Ok(c.query_row(
                    "SELECT digest FROM fleet_pairing_tokens WHERE id = ?1",
                    [&issued.id],
                    |row| row.get(0),
                )?)
            })
            .unwrap();
        assert_eq!(stored.len(), 32);
        assert_ne!(stored, peer.as_bytes()[..32]);
        assert_eq!(store.tokens().unwrap().len(), 2);
        assert!(store.revoke(&issued.id).unwrap());
        assert!(!store.revoke(&issued.id).unwrap());
        assert!(!authorize_bearer(&db, &master, Some(&bearer(&peer))));
        assert!(authorize_bearer(&db, &master, Some(&bearer(&other))));
        assert_eq!(store.revoke_all().unwrap(), 1);
        assert!(!authorize_bearer(&db, &master, Some(&bearer(&other))));
        assert!(authorize_bearer(&db, &master, Some(&bearer(&master))));
        drop(store);
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn labeled_reissue_replaces_and_active_tokens_are_bounded() {
        let (root, db) = open();
        let store = FleetPairingStore::open(db).unwrap();
        let first = "1".repeat(64);
        let second = "2".repeat(64);
        store.issue(&first, "host-example", true, 1).unwrap();
        store.issue(&second, "host-example", true, 2).unwrap();
        assert!(!store.authorize(&first).unwrap());
        assert!(store.authorize(&second).unwrap());
        assert!(store.issue(&"3".repeat(64), "bad label", false, 3).is_err());
        assert!(
            store
                .issue("not-a-token", "host-example", false, 3)
                .is_err()
        );
        for index in 1..MAX_ACTIVE_TOKENS {
            store
                .issue(&format!("{index:064x}"), PAIRED_CLIENT_LABEL, false, 4)
                .unwrap();
        }
        assert!(
            store
                .issue(&"f".repeat(64), PAIRED_CLIENT_LABEL, false, 5)
                .is_err()
        );
        drop(store);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn pairing_guard_persists_and_rearm_keeps_redeemed_steps() {
        let (root, db) = open();
        let store = FleetPairingStore::open(db.clone()).unwrap();
        assert_eq!(store.guard().unwrap(), PairingGuard::default());
        store
            .save_guard(&PairingGuard {
                failures: 10,
                locked: true,
                used_steps: vec![41, 42],
            })
            .unwrap();
        drop(store);
        let store = FleetPairingStore::open(db).unwrap();
        assert!(store.guard().unwrap().locked);
        store.rearm().unwrap();
        assert_eq!(
            store.guard().unwrap(),
            PairingGuard {
                failures: 0,
                locked: false,
                used_steps: vec![41, 42],
            }
        );
        store.reset_guard().unwrap();
        assert_eq!(store.guard().unwrap(), PairingGuard::default());
        drop(store);
        std::fs::remove_dir_all(root).unwrap();
    }
}
