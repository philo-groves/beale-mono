#![cfg(target_os = "windows")]

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};

#[test]
fn desktop_executable_reserves_enough_main_thread_stack() {
    let mut executable = File::open(env!("CARGO_BIN_EXE_beale-desktop-app")).unwrap();
    let mut dos = [0_u8; 64];
    executable.read_exact(&mut dos).unwrap();
    assert_eq!(&dos[..2], b"MZ");
    let pe_offset = u32::from_le_bytes(dos[60..64].try_into().unwrap());
    executable.seek(SeekFrom::Start(pe_offset.into())).unwrap();
    let mut pe = [0_u8; 112];
    executable.read_exact(&mut pe).unwrap();
    assert_eq!(&pe[..4], b"PE\0\0");
    // The optional header follows the 24-byte PE signature and COFF header.
    let (reserve, commit) = match u16::from_le_bytes(pe[24..26].try_into().unwrap()) {
        0x20b => (
            u64::from_le_bytes(pe[96..104].try_into().unwrap()),
            u64::from_le_bytes(pe[104..112].try_into().unwrap()),
        ),
        0x10b => (
            u64::from(u32::from_le_bytes(pe[96..100].try_into().unwrap())),
            u64::from(u32::from_le_bytes(pe[100..104].try_into().unwrap())),
        ),
        magic => panic!("unexpected PE optional header: {magic:#x}"),
    };
    assert!(
        reserve >= 8 * 1024 * 1024,
        "Desktop stack reserve is {reserve}"
    );
    assert!(commit < reserve, "the stack must grow on demand");
}
