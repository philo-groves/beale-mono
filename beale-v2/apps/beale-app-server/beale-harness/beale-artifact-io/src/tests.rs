use super::*;
struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let root =
            std::env::temp_dir().join(format!("beale-artifact-example-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&root).unwrap();
        Self(root)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
#[test]
fn directory_snapshot_empty_directories_and_atomic_install() {
    let temp = Temp::new();
    let source = temp.0.join("source");
    directory(&source).unwrap();
    directory(&source.join("empty")).unwrap();
    fs::write(source.join("example.txt"), b"example").unwrap();
    let spool = temp.0.join("spool");
    let entries = capture(&source, &spool).unwrap();
    assert_eq!(entries.len(), 3);
    let destination = temp.0.join("destination");
    install(&spool, &entries, &destination).unwrap();
    assert!(destination.join("empty").is_dir());
    assert_eq!(
        fs::read(destination.join("example.txt")).unwrap(),
        b"example"
    );
    install(&spool, &entries, &destination).unwrap();
    fs::write(destination.join("example.txt"), b"changed").unwrap();
    assert!(install(&spool, &entries, &destination).is_err());
}
#[test]
fn snapshot_restarts_use_copies_even_when_original_is_removed() {
    let temp = Temp::new();
    let source = temp.0.join("example.bin");
    fs::write(&source, b"first").unwrap();
    let spool = temp.0.join("spool");
    let entries = capture(&source, &spool).unwrap();
    fs::remove_file(&source).unwrap();
    assert_eq!(capture(&source, &spool).unwrap(), entries);
    verify(&spool, &entries).unwrap();
}
#[test]
fn changed_uncopied_sources_are_not_silently_resnapshotted() {
    let temp = Temp::new();
    let source = temp.0.join("source");
    directory(&source).unwrap();
    fs::write(source.join("example.txt"), b"first").unwrap();
    let spool = temp.0.join("spool");
    let checks = std::cell::Cell::new(0);
    assert!(
        capture_checked(&source, &spool, || {
            checks.set(checks.get() + 1);
            ensure!(checks.get() < 3, "interrupted");
            Ok(())
        })
        .is_err()
    );
    fs::write(
        source.join("example.txt"),
        b"replacement with different size",
    )
    .unwrap();
    assert!(capture(&source, &spool).is_err());
}
#[test]
fn chunk_replay_partial_write_and_large_offsets() {
    let temp = Temp::new();
    let path = temp.0.join("data");
    assert_eq!(write(&path, 8, 0, b"abcd").unwrap(), 4);
    assert_eq!(write(&path, 8, 0, b"abcdefgh").unwrap(), 8);
    assert_eq!(write(&path, 8, 0, b"abcdefgh").unwrap(), 8);
    assert!(write(&path, 8, 0, b"changed!").is_err());
    assert!(write(&path, 9, 9, b"x").is_err());
    let sparse = temp.0.join("large");
    let mut file = File::create(&sparse).unwrap();
    file.seek(SeekFrom::Start(5 << 30)).unwrap();
    file.write_all(b"example").unwrap();
    file.sync_all().unwrap();
    assert_eq!(read(&sparse, 5 << 30, 7).unwrap(), b"example");
}
#[test]
fn files_larger_than_old_blob_limit_stream_and_validate() {
    let temp = Temp::new();
    let source = temp.0.join("large.bin");
    let mut file = File::create(&source).unwrap();
    let chunk = vec![0x41; CHUNK_BYTES];
    for _ in 0..34 {
        file.write_all(&chunk).unwrap();
    }
    file.sync_all().unwrap();
    let spool = temp.0.join("spool");
    let entries = capture(&source, &spool).unwrap();
    assert_eq!(entries[0].size, 34 * CHUNK_BYTES as u64);
    verify(&spool, &entries).unwrap();
}
#[test]
fn private_paths_traversal_and_existing_destinations_are_rejected() {
    let temp = Temp::new();
    assert!(resolve(&temp.0, "../outside", false).is_err());
    assert!(resolve(&temp.0, ".beale/credentials", false).is_err());
    let source = temp.0.join("example");
    fs::write(&source, b"example").unwrap();
    let spool = temp.0.join("spool");
    let entries = capture(&source, &spool).unwrap();
    assert!(install(&spool, &entries, &source).is_err());
    assert_eq!(fs::read(source).unwrap(), b"example");
}
#[cfg(unix)]
#[test]
fn links_and_special_files_are_not_followed() {
    let temp = Temp::new();
    let source = temp.0.join("source");
    directory(&source).unwrap();
    std::os::unix::fs::symlink("/dev/null", source.join("link")).unwrap();
    assert!(capture(&source, &temp.0.join("spool")).is_err());
}
