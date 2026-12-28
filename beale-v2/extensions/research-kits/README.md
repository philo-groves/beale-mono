# Beale Research Kits

The built-in Research Kits are native Rust crates compiled into the app-server:

- [`hackerone-kit`](hackerone-kit/src/lib.rs) (`beale-hackerone-kit`) fetches public HackerOne policy and paginated structured scope, reconciles repeated or conflicting assets, and imports the program logo.
- [`bugcrowd-kit`](bugcrowd-kit/src/lib.rs) (`beale-bugcrowd-kit`) fetches public in-progress engagement briefs, parses grouped scope, preserves exclusions and conflicts, and imports the engagement logo.

Each crate owns its identifier normalization, catalog definition, source metadata,
policy filename, fetching, parsing, and provider-specific tests.

The shared [`beale-research-kit-api`](../../apps/beale-app-server/beale-harness/beale-research-kit-api/src/lib.rs)
crate defines candidate import data and catalog metadata plus bounded text and
logo helpers. It has no dependency on workspace storage or the app-server router.

The app-server's `beale-workspaces` crate registers these kits and owns HTTP routes,
global enablement, canonical surface validation before model review, streamed model
review, workspace creation, and durable policy snapshots. Research Kits require
Security Mode. Their runtime toggles and default enabled state are unchanged.
These directories are compiled workspace members; they are not dynamically loaded
Agent Plugins.

From `beale-v2/`, run:

```sh
cargo test -p beale-research-kit-api -p beale-hackerone-kit -p beale-bugcrowd-kit -p beale-workspaces
```

The Bugcrowd live acceptance test remains ignored by default. Normal tests use
synthetic data and do not contact public programs or model providers.
