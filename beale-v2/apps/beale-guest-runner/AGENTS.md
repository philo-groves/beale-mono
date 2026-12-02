Follow the repository privacy rules. This Rust executable runs only the shared
agent loop and guest-local tools. Provider credentials and canonical storage
remain in the app server. The local journal is a recovery cache, not canonical
research storage. Keep Swarm scheduling and Hive inventory out of this crate.

Use synthetic fixtures. Run Cargo formatting, check, Clippy and focused tests;
run workspace tests when changing shared contracts or host adapters. Cross-OS
process behavior must be verified on its native CI runner.
