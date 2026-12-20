# Surface scalability

Status: implemented storage/API/runtime/Desktop path in protocol 3.56; see the app-server README for exact contracts and portability limits. The supported map limit remains 8,192. The performance targets below remain gates for expanding capacity, rather than a claim of 100k-record Desktop support.

## Decision and scope

The app-server's existing SQLite database will own surface records, relationships, approval state, revision history, retired records, threat models, and surface mutation receipts. Records remain scoped to a workspace. Desktop and other clients access them through the app-server.

Explicit export/import supplies portability. `workspace.json` becomes a small workspace descriptor; it is no longer a surface database or a continuously synchronized second authority. Copying that descriptor alone does not transfer surface records.

The work covers storage, model tools, concurrent edits, bulk operations, activity reporting, and the map UI. Security surfaces and other research-mode entities retain their existing typed semantics. Authorization remains available when the optional surface tools are disabled.

## Current constraints

The current implementation has several independent scaling costs:

- `WorkspaceStore::read_manifest` decodes, normalizes, and validates the complete map, including retired records and lineage, for ordinary reads.
- Single-surface model edits build a whole-map replacement. The store validates it, computes lineage, and rewrites the manifest. Some comparisons repeatedly scan the prior map.
- Edits use a workspace-wide revision, so changes to unrelated surfaces conflict.
- Surface mutation and retry receipts are persisted together in files; later receipt cleanup can rewrite those files again.
- Model queries return at most 50 matches without a continuation cursor. Record reads include lineage.
- Desktop loads full surface DTOs and submits whole-map saves. Both inventory and graph rendering construct map-wide analysis structures.
- Surface activity polling loads the map even when the client's map revision is current.
- Review context reconstruction loads workspace details and serializes complete scope. Metadata enrichment should not force authorization data to be rebuilt.

Relevant implementation boundaries:

- [Workspace persistence](../beale-v2/apps/beale-app-server/beale-harness/beale-workspaces/src/lib.rs)
- [Surface operation receipts](../beale-v2/apps/beale-app-server/beale-harness/beale-workspaces/src/surface_operations.rs)
- [Surface tools](../beale-v2/extensions/features/beale-surfaces/src/lib.rs)
- [Findings persistence precedent](../beale-v2/extensions/features/beale-findings/src/store.rs)
- [Surface activity](../beale-v2/apps/beale-app-server/beale-harness/beale-sessions/src/surface_activity.rs)
- [Desktop transport](../beale-v2/apps/beale-desktop-app/src/workspaces.rs)
- [Desktop graph analysis](../beale-v2/apps/beale-desktop-app/src/workspace_surface_layout.rs)

## Storage model

Use relational columns for identity, ordering, revision checks, filters, and graph traversal. Typed JSON can hold extensible definition content within one record; never store the entire map or a record's entire history in one mutable blob.

Proposed logical tables, with final names chosen during implementation:

| Table | Responsibility |
| --- | --- |
| `surface_workspaces` | Workspace migration version, next surface ID, change sequence, and scope revision |
| `surface_records` | Current definition, surface revision, scope state, timestamps, and retirement marker |
| `surface_relationships` | Typed directed edges, labels, evidence, and relationship identity/revision |
| `surface_revisions` | Immutable changes with original actor, timestamps, and revision numbers |
| `surface_threat_models` | Surface-owned threat scenarios and model revisions |
| `surface_operation_receipts` | Operation identity, request digest, and exact committed response for safe retries |
| `surface_changes` | Ordered changes for incremental client synchronization |
| Search index | Rebuildable text index over current records |

All primary identities include workspace ownership. Index current records by ID, type, scope state, and supported sort keys; index edges by source and destination. Preserve original locator strings. Any normalized lookup keys have explicit type-specific rules and cannot silently merge records.

Retirement preserves IDs, history, and existing references. IDs are never recycled. Approval state remains independent of research classification and display hierarchy; containment does not grant authorization.

## Transaction and concurrency contract

1. Validate a bounded command before entering the write transaction where possible.
2. Check workspace ownership, affected record revisions, and relevant scope dependencies inside the transaction.
3. Apply the record/edge changes and append lineage, change events, and the operation receipt in the same transaction.
4. Commit before publishing client notifications or reporting success.
5. A retry with the same operation identity and request digest returns the original result. Reusing an identity with different content fails.

Ordinary edits check the affected surface revision, not the entire map revision. Multi-record commands carry all required revision preconditions. Reparenting validates the old and new parent relationships and prevents containment cycles atomically. Unrelated edits do not conflict merely because the workspace changed.

Metadata and relationship edits preserve approval state under the existing rules. Changes to target identity or scope continue to use the established review behavior. Scope revision changes only when authorization-relevant inputs change, including applicable workspace rules.

SQLite commits remain serialized. Thirty agents do not require thirty simultaneous SQLite writers: they require short transactions, bounded admission, correct conflict reporting, and readers that do not wait for unrelated history processing. Use the existing snapshot-read facilities where appropriate. Do not nest a new surface write connection inside an existing host write transaction; adapt transaction-aware feature boundaries explicitly. Keep model inference, filesystem export, and large serialization outside write transactions.

## Bounded reads and model tools

- Query returns lightweight summaries, a stable sort order, a continuation cursor, and the observed change sequence. Limits apply to bytes as well as record count.
- Get returns the current record and its revision. History and large relationship sets have separate paginated reads.
- Add and edit operate on individual records. Relationship additions/removals have explicit operations instead of requiring replacement of every edge.
- Batch read and mutation commands have bounded item and byte limits, typed per-item results, and documented atomicity. A single transactional batch either commits completely or fails completely.
- Long imports, regrouping, and bulk approval use durable jobs composed of bounded transactions. Progress reports committed items; cancellation stops subsequent batches and retains completed work.
- Stable enumeration for research coverage uses a persisted work set or a defined snapshot mechanism. A live search cursor alone must not imply complete coverage while records change.

Version the shared protocol and model-tool contracts together. Do not silently reinterpret the existing workspace-wide `expected_revision` field as a per-record revision. Preserve legacy behavior through an explicit adapter during transition, then retire whole-map replacement from normal editing paths.

## Runtime and UI

Desktop initially fetches workspace counts, category summaries, and the visible page or graph neighborhood. Record details, history, and distant edges load on demand. Render only visible rows/nodes; update cached graph indexes when graph data changes rather than on every render.

Apply ordered changes since the last cursor. If retained change history cannot satisfy that cursor, return an explicit resynchronization response and fetch a fresh bounded snapshot. Distinguish an empty result from a stale or unavailable index. Keep local draft edits separate from incoming canonical changes and expose conflicts without overwriting either version.

Activity updates carry active surface IDs and counts independently of map content. An unchanged map must not require decoding or transferring the map again. Transcript labels use recorded display metadata or bounded batch lookup, including retired records.

Compile authorization views from current scope data and cache by scope revision. Validate that revision at the operation boundary. Complete exclusions and rules must remain available; top-ranked search matches or category summaries cannot substitute for authorization scope. Any future selective review context needs separate correctness tests for broad commands and conflicting scope rules.

Expose migration, indexing, export/import, and bulk-job progress and failures. Bound background work so health checks, stop requests, and interactive queries remain responsive.

## Migration and portability

1. Add the SQLite schema and a durable, per-workspace migration state.
2. Stop accepting surface mutations for the workspace while taking a consistent legacy snapshot; keep unrelated workspaces available.
3. Validate the legacy manifest and threat-model files once. Record their digests and preserve a recoverable backup.
4. Import into staging or otherwise unpublished rows. Preserve active and retired IDs, next-ID counter, approval state, relationships, evidence references, complete lineage, threat-model revisions, and outstanding file receipts.
5. Verify counts and canonical content equivalence before an atomic database publication transaction marks SQLite authoritative. A failed migration leaves the legacy source authoritative and reports a specific failure.
6. Rewrite the descriptor to the new format only after database publication. If interrupted between these steps, the database migration marker governs recovery and descriptor cleanup can safely resume. New code must never reimport the stale manifest over committed database records.
7. Require compatible app-server/client versions. Older binaries must reject the new descriptor format rather than editing a stale surface snapshot.

Migration rollback before publication is straightforward. After new SQLite writes occur, reverting to the old manifest would lose work; recovery must use a current database backup or an explicit reverse export, not silent fallback.

Provide a versioned, streaming export bundle with a snapshot sequence, records, edges, history, threat models, checksums, and referenced artifact metadata. Avoid recreating the old single-document size ceiling. State whether referenced evidence bytes are included or external. Exclude credentials and unrelated workspaces.

Import validates into staging before publication. Restoring the same workspace preserves IDs; importing a fork uses explicit workspace identity and reference-remapping rules. Never silently merge conflicting workspace identities. Workspace removal/re-registration must distinguish removing a registry entry from deleting canonical data.

## Delivery sequence

| Phase | Deliverable | Exit condition |
| --- | --- | --- |
| 1 | Storage/schema, transaction-aware repository, migration, export/import, compatibility adapters | Lossless migration and crash/retry tests pass; current operations use one authority |
| 2 | Per-record edits, indexed paginated reads, history endpoints, bounded batch/job APIs | Independent edits avoid workspace-wide conflicts; normal operations do not materialize the whole map |
| 3 | Runtime scope/label projections and incremental activity feeds | Health/stop remain responsive under load; metadata edits do not rebuild unchanged scope |
| 4 | Incremental Desktop transport, virtualized inventory, bounded graph navigation | Visible interactions remain responsive while background edits arrive |
| 5 | Load, restart, migration, and compatibility gates; retire legacy write paths | Release criteria below pass on documented hardware |

Each phase includes relevant tests and documentation. Storage migration alone is not completion of the surface-scaling effort.

## Verification and performance gates

Use synthetic fixtures only. Measure at 1,000, 10,000, and 100,000 active records, with separate variations for deep hierarchy, high-degree nodes, large descriptions, retired records, and accumulated history. Exercise 30 concurrent agents with both independent and conflicting edits. Record hardware, build profile, cold/warm state, and fixture shape with results.

Provisional targets to confirm against the initial benchmark:

- Warm single-record reads and 50-result indexed query pages: p95 below 100 ms at 100,000 records.
- Independent single-record edits: p95 below 250 ms under the defined 30-agent workload, with no conflict caused solely by edits to other records.
- Health and stop-request acknowledgement: p95 below 250 ms during import, checkpointing, and history reads. Agent termination latency is measured separately.
- UI first useful content: below one second warm; scrolling/selection work stays within a 16 ms frame budget for the rendered viewport on the reference machine.
- Normal read/edit cost does not grow in proportion to total lineage size. Record memory, bytes read/written, lock wait, transaction time, and response bytes alongside latency.

Correctness gates include approval preservation, scope-change invalidation, stable IDs, cross-workspace isolation, exact lineage migration, pagination under edits, atomic multi-record changes, idempotent retries, crash injection around every migration/commit boundary, and export/import round trips. Verify builds with surface tools enabled and disabled. Test that a full backup can restore findings and their surface references together.

Performance limits remain explicit. Increase supported map size only after bounded transport, indexing, and workload tests demonstrate that the new limit is supportable.


## Implementation verification

The synthetic debug-profile storage gate passed at 1,000, 10,000 and 100,000 current records with one initial revision per record, indexed text matching all records, and 30 writers each making five metadata edits to independent records. At 100k, observed warm p95 was 0.08 ms for one-record reads, 7.14 ms for 50-record indexed queries, and 24.56 ms for concurrent edits. These measurements cover storage commands, not HTTP latency or complete UI frames. The normal supported capacity remains 8,192; deeper/history-heavy fixtures and UI profiling remain necessary before raising it.

Desktop currently loads category records first, then the complete current map through bounded background pages. It caches topology and renders bounded pages/neighborhoods; it does not keep an unbounded history copy. This preserves existing traversal/search behavior at the supported limit. A fully remote, neighborhood-only cache is not enabled. Bulk jobs are explicit client-driven batches and do not start agents. Coverage sets and jobs remain host-local and are not included in surface-only export bundles.
