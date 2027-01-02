//! Insert Image with `Image on Disk`: the document has the name of the file only, as in files of live WP 8.1
//! (docs/re/42-menu-gate.md).

use wp_core::Document;

/// A bitmap of two by two pixels.
fn bitmap() -> Vec<u8> {
    let mut b = b"BM".to_vec();
    for v in [70u32, 0, 54, 40, 2, 2] {
        b.extend(v.to_le_bytes());
    }
    b.extend([1, 0, 24, 0]);
    for v in [0u32, 16, 2835, 2835, 0, 0] {
        b.extend(v.to_le_bytes());
    }
    b.extend([0, 0, 255, 0, 255, 0, 0, 0, 255, 0, 0, 255, 255, 255, 0, 0]);
    b
}

#[test]
fn the_document_has_the_name_only() {
    let file = std::env::temp_dir().join(format!("wordexact_on_disk_{}.bmp", std::process::id()));
    std::fs::write(&file, bitmap()).unwrap();
    let name = file.to_string_lossy().into_owned();
    let mut doc = Document::new();
    let at = doc.insert_box_named("Image").unwrap();
    assert!(doc.set_box_picture_on_disk(at, &name));
    let saved = doc.to_wpd_bytes();
    let doc = Document::from_wpd_bytes(&saved).unwrap();
    let at = (0..doc.tokens().len()).find(|&i| doc.box_at(i).is_some()).unwrap();
    let pid = doc.box_at(at).unwrap().image_pid;
    assert_eq!(doc.wpd_prefix().unwrap().picture_on_disk(pid).as_deref(), Some(&*name));
    assert!(!doc.wpd_prefix().unwrap().packets.iter().any(|p| p.packet_type == 0x6F));
    assert!(doc.graphics_packet(pid).is_some());
    std::fs::remove_file(&file).unwrap();
    // The place stays when the file is gone.
    assert!(doc.graphics_packet(pid).is_none());
}

/// Reading some files of the system waits for ever; they say that they are empty.
#[cfg(target_os = "linux")]
#[test]
fn a_name_in_a_document_does_not_make_it_wait() {
    for name in ["/proc/kmsg", "/dev/zero", "/dev/stdin", "/proc/self/mem", "/"] {
        assert!(wp_core::graphics::SharedGraphic::on_disk(name).is_none(), "{name}");
    }
}
