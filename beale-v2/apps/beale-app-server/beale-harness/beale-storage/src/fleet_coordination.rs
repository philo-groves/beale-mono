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
        db.migrate_schema("fleet-coordination", &[SCHEMA])?;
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
            Ok(tx.execute("DELETE FROM fleet_coordination_peers WHERE id=?1", [id])? > 0)
        })
    }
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
}
