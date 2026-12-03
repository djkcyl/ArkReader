use super::*;

#[test]
fn renamed_mirror_archive_requires_matching_content_digest() -> Result<()> {
    let root = tempfile::tempdir()?;
    let cache = Cache::new(root.path().to_owned())?;
    let archive = root.path().join("mirror.zip");
    let payload = b"same official asset bundle";
    let mut writer = zip::ZipWriter::new(File::create(&archive)?);
    writer.start_file("avg/common.ab", zip::write::SimpleFileOptions::default())?;
    writer.write_all(payload)?;
    writer.finish()?;
    let entry = Entry {
        name: "avg/common.a1b2c3.ab".into(),
        md5: format!("{:x}", Md5::digest(payload)),
        ab_size: payload.len() as u64,
        total_size: archive.metadata()?.len() + 14,
        extra: Default::default(),
    };
    let cancel = CancellationToken::new();
    let target = root.path().join("bundle.ab");
    let digest = format!("{:x}", Sha256::digest(payload));
    // Official downloads require the physical member name. Only a mirror
    // with its own full content digest may reuse an older ZIP member name.
    assert!(cache
        .unpack(&archive, &target, &entry, &cancel, None)
        .is_err());
    assert!(cache
        .unpack(&archive, &target, &entry, &cancel, Some(&"0".repeat(64)))
        .is_err());
    cache.unpack(&archive, &target, &entry, &cancel, Some(&digest))?;
    assert_eq!(fs::read(&target)?, payload);
    let unrelated = Entry {
        name: "avg/other.a1b2c3.ab".into(),
        ..entry
    };
    assert!(cache
        .unpack(&archive, &target, &unrelated, &cancel, Some(&digest))
        .is_err());
    Ok(())
}
