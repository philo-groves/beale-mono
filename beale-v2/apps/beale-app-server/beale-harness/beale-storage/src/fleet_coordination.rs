//! Trusted host Hive membership and identity.
use crate::HostDatabase;
use anyhow::{Context, Result, ensure};
use beale_contracts::valid_id;
use rusqlite::{OptionalExtension, Transaction, TransactionBehavior, params};

#[derive(Clone)]
pub struct FleetCoordinationStore {
    db: HostDatabase,
}

impl FleetCoordinationStore {
    pub fn open(db: HostDatabase) -> Result<Self> {
        db.migrate_schema(
            "fleet-coordination",
            &[SCHEMA, INTRODUCERS, INTRODUCER_BACKFILL, HOST_NAME],
        )?;
        db.with_connection(|connection| {
            connection.execute_batch("CREATE TABLE IF NOT EXISTS fleet_execution_identity(singleton INTEGER PRIMARY KEY CHECK(singleton=1), id TEXT NOT NULL);")?;
            connection.execute("INSERT OR IGNORE INTO fleet_execution_identity VALUES(1,?1)", [uuid::Uuid::new_v4().to_string()])?;
            Ok(())
        })?;
        Ok(Self { db })
    }
    fn transaction<T>(&self, f: impl FnOnce(&Transaction<'_>) -> Result<T>) -> Result<T> {
        self.db.with_connection(|db| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let result = f(&tx)?;
            tx.commit()?;
            Ok(result)
        })
    }
}

const SCHEMA: &str = "
CREATE TABLE fleet_coordination_peers(id TEXT PRIMARY KEY, endpoint TEXT NOT NULL, control_token TEXT NOT NULL,
 enabled INTEGER NOT NULL, protocol_major INTEGER NOT NULL);
";

// The caller that first introduced each Hive host to this app server. Only
// that caller, the host itself or the local operator may later replace the
// host's saved pairing or its inbound token.
const INTRODUCERS: &str = "
CREATE TABLE fleet_coordination_introducers(host_id TEXT PRIMARY KEY, introducer TEXT NOT NULL);
";

// Hosts paired before introducers were recorded have no known introducer.
// They are assigned to the local operator, so another member can no longer
// claim one by being the first to replace it.
const INTRODUCER_BACKFILL: &str = "
INSERT OR IGNORE INTO fleet_coordination_introducers SELECT id,'master' FROM fleet_coordination_peers;
";

const HOST_NAME: &str = "CREATE TABLE fleet_host_display_name(singleton INTEGER PRIMARY KEY CHECK(singleton=1), name TEXT NOT NULL);";

/// Trusted-host connection material; intentionally has no Serialize or Debug.
/// The pairing protocol provides the token.
pub struct FleetPeer {
    pub id: String,
    pub endpoint: String,
    pub control_token: String,
    pub enabled: bool,
    pub protocol_major: u32,
}

impl FleetCoordinationStore {
    pub fn validate_peer(peer: &FleetPeer) -> Result<()> {
        let endpoint = url::Url::parse(&peer.endpoint).context("invalid peer origin")?;
        ensure!(
            valid_id(&peer.id)
                && endpoint.scheme() == "https"
                && endpoint.host_str().is_some_and(|h| h.ends_with(".ts.net")
                    && h.split('.').all(|part| !part.is_empty()
                        && !part.starts_with('-')
                        && !part.ends_with('-')
                        && part
                            .bytes()
                            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')))
                && endpoint
                    .port_or_known_default()
                    .is_some_and(|port| port > 0)
                && endpoint.username().is_empty()
                && endpoint.password().is_none()
                && endpoint.path() == "/"
                && endpoint.query().is_none()
                && endpoint.fragment().is_none(),
            "peer must use a paired Tailscale HTTPS origin"
        );
        ensure!(
            peer.control_token.len() == 64
                && peer.control_token.bytes().all(|c| c.is_ascii_hexdigit())
                && peer.protocol_major == beale_contracts::PROTOCOL_MAJOR,
            "invalid peer pairing"
        );
        Ok(())
    }

    pub fn save_peer(&self, peer: &FleetPeer) -> Result<()> {
        Self::validate_peer(peer)?;
        let endpoint = url::Url::parse(&peer.endpoint)?;
        self.transaction(|tx| {
            tx.execute("INSERT INTO fleet_coordination_peers VALUES(?1,?2,?3,?4,?5) ON CONFLICT(id) DO UPDATE SET endpoint=excluded.endpoint,control_token=excluded.control_token,enabled=excluded.enabled,protocol_major=excluded.protocol_major", params![peer.id, endpoint.as_str(), peer.control_token, peer.enabled, peer.protocol_major])?;
            Ok(())
        })
    }

    /// Check ownership and save the peer in one write transaction. A caller
    /// that passed an earlier HTTP check cannot replace a host introduced by
    /// another request while peer identity was being verified over the network.
    pub fn save_peer_as(&self, peer: &FleetPeer, caller: &str) -> Result<bool> {
        Self::validate_peer(peer)?;
        let endpoint = url::Url::parse(&peer.endpoint)?;
        self.transaction(|tx| {
            if !introduction_allowed_on(tx, &peer.id, caller)? {
                return Ok(false);
            }
            tx.execute("INSERT INTO fleet_coordination_peers VALUES(?1,?2,?3,?4,?5) ON CONFLICT(id) DO UPDATE SET endpoint=excluded.endpoint,control_token=excluded.control_token,enabled=excluded.enabled,protocol_major=excluded.protocol_major", params![peer.id, endpoint.as_str(), peer.control_token, peer.enabled, peer.protocol_major])?;
            record_introducer_on(tx, &peer.id, caller)?;
            Ok(true)
        })
    }

    /// Resolve one saved pairing without decoding unrelated peers.
    pub fn peer(&self, id: &str) -> Result<Option<FleetPeer>> {
        self.db.with_connection(|db| {
            Ok(db.query_row("SELECT id,endpoint,control_token,enabled,protocol_major FROM fleet_coordination_peers WHERE id=?1", [id], |r| Ok(FleetPeer {
                id:r.get(0)?, endpoint:r.get(1)?, control_token:r.get(2)?, enabled:r.get(3)?, protocol_major:r.get(4)?,
            })).optional()?)
        })
    }

    pub fn peers(&self) -> Result<Vec<FleetPeer>> {
        self.db.with_connection(|db| {
            let mut query = db.prepare("SELECT id,endpoint,control_token,enabled,protocol_major FROM fleet_coordination_peers ORDER BY id")?;
            Ok(query.query_map([], |r| Ok(FleetPeer { id: r.get(0)?, endpoint: r.get(1)?, control_token: r.get(2)?, enabled: r.get(3)?, protocol_major: r.get(4)? }))?.collect::<rusqlite::Result<Vec<_>>>()?)
        })
    }

    pub fn remove_peer(&self, id: &str) -> Result<bool> {
        ensure!(valid_id(id), "invalid Hive host id");
        self.transaction(|tx| {
            tx.execute(
                "DELETE FROM fleet_coordination_introducers WHERE host_id=?1",
                [id],
            )?;
            Ok(tx.execute("DELETE FROM fleet_coordination_peers WHERE id=?1", [id])? > 0)
        })
    }

    /// The caller recorded as having introduced `host_id`, if any.
    pub fn introducer(&self, host_id: &str) -> Result<Option<String>> {
        self.db.with_connection(|db| {
            Ok(db
                .query_row(
                    "SELECT introducer FROM fleet_coordination_introducers WHERE host_id=?1",
                    [host_id],
                    |r| r.get(0),
                )
                .optional()?)
        })
    }

    /// Records the first introducer of `host_id`; later calls keep it.
    pub fn record_introducer(&self, host_id: &str, introducer: &str) -> Result<()> {
        ensure!(valid_id(host_id), "invalid Hive host id");
        self.transaction(|tx| {
            tx.execute(
                "INSERT OR IGNORE INTO fleet_coordination_introducers VALUES(?1,?2)",
                params![host_id, introducer],
            )?;
            Ok(())
        })
    }
}

/// This check must run inside the same immediate transaction as the pairing
/// or token write. A disabled member cannot renew even its own introduction.
pub(crate) fn introduction_allowed_on(
    tx: &Transaction<'_>,
    host_id: &str,
    caller: &str,
) -> Result<bool> {
    ensure!(valid_id(host_id), "invalid Hive host id");
    if let Some(member_id) = caller.strip_prefix("peer:") {
        let enabled: Option<bool> = tx
            .query_row(
                "SELECT enabled FROM fleet_coordination_peers WHERE id=?1",
                [member_id],
                |row| row.get(0),
            )
            .optional()?;
        if enabled != Some(true) {
            return Ok(false);
        }
    }
    if caller == "master" || caller.starts_with("client:") || caller == format!("peer:{host_id}") {
        return Ok(true);
    }
    let introducer: Option<String> = tx
        .query_row(
            "SELECT introducer FROM fleet_coordination_introducers WHERE host_id=?1",
            [host_id],
            |row| row.get(0),
        )
        .optional()?;
    Ok(introducer.is_none_or(|introducer| introducer == caller))
}

pub(crate) fn record_introducer_on(
    tx: &Transaction<'_>,
    host_id: &str,
    caller: &str,
) -> Result<()> {
    tx.execute(
        "INSERT OR IGNORE INTO fleet_coordination_introducers VALUES(?1,?2)",
        params![host_id, caller],
    )?;
    Ok(())
}

impl FleetCoordinationStore {
    pub fn host_id(&self) -> Result<String> {
        self.db.with_connection(|connection| {
            Ok(connection.query_row(
                "SELECT id FROM fleet_execution_identity WHERE singleton=1",
                [],
                |row| row.get(0),
            )?)
        })
    }

    pub fn host_display_name(&self) -> Result<String> {
        self.db.with_connection(|db| {
            Ok(db
                .query_row(
                    "SELECT name FROM fleet_host_display_name WHERE singleton=1",
                    [],
                    |row| row.get(0),
                )
                .optional()?
                .unwrap_or_default())
        })
    }

    pub fn set_host_display_name(&self, name: &str) -> Result<()> {
        ensure!(
            name.len() <= 80 && !name.chars().any(char::is_control),
            "invalid Hive host display name"
        );
        self.db.with_connection(|db| {
            db.execute("INSERT INTO fleet_host_display_name(singleton,name) VALUES(1,?1) ON CONFLICT(singleton) DO UPDATE SET name=excluded.name", [name])?;
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hosts_paired_before_introducers_were_recorded_belong_to_the_local_operator() {
        let root = std::env::temp_dir().join(format!(
            "beale-fleet-coordination-example-{}",
            uuid::Uuid::new_v4()
        ));
        let db = HostDatabase::open(&root).unwrap();
        db.migrate_schema("fleet-coordination", &[SCHEMA, INTRODUCERS])
            .unwrap();
        db.with_connection(|db| {
            db.execute(
                "INSERT INTO fleet_coordination_peers VALUES('host-example','https://host-example.example.ts.net/',?1,1,?2)",
                params!["a".repeat(64), beale_contracts::PROTOCOL_MAJOR],
            )?;
            Ok(())
        })
        .unwrap();
        let store = FleetCoordinationStore::open(db.clone()).unwrap();
        assert_eq!(
            store.introducer("host-example").unwrap().as_deref(),
            Some("master")
        );
        // A later introduction does not replace the recorded one.
        store
            .record_introducer("host-example", "peer:host-other")
            .unwrap();
        assert_eq!(
            store.introducer("host-example").unwrap().as_deref(),
            Some("master")
        );
        assert_eq!(store.introducer("host-new").unwrap(), None);
        drop(store);
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }
}
