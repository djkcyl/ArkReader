use super::*;
fn entry(name: &str) -> Entry {
    Entry {
        name: name.into(),
        md5: "publisher-tag".into(),
        ab_size: 1,
        total_size: 2,
        extra: BTreeMap::new(),
    }
}
fn manifest(names: &[&str]) -> Manifest {
    Manifest {
        platform: Platform::Android,
        origin: Origin::Official,
        version: "test-version".into(),
        client_version: "test-client".into(),
        base_url: String::new(),
        entries: names
            .iter()
            .map(|name| (name.to_string(), entry(name)))
            .collect(),
        downloads: BTreeMap::new(),
    }
}
#[test]
fn ambiguous_logical_names_are_rejected() {
    assert!(manifest(&["avg/item.a1b2c3.ab", "avg/item.d4e5f6.ab"])
        .normalize_bundle_names()
        .is_err());
}
#[test]
fn renamed_bundle_reuses_only_matching_publisher_digest() -> Result<()> {
    let root = tempfile::tempdir()?;
    std::fs::create_dir_all(root.path().join("bundles/avg"))?;
    std::fs::write(root.path().join("bundles/avg/item.ab"), b"abc")?;
    let mut data = manifest(&["avg/item.a1b2c3.ab"]);
    let entry = data.entries.values_mut().next().unwrap();
    entry.md5 = "900150983cd24fb0d6963f7d28e17f72".into();
    entry.ab_size = 3;
    let source = Source::new(
        root.path().to_owned(),
        data.normalize_bundle_names()?,
        CancellationToken::new(),
    )?;
    let entry = &source.manifest.entries["avg/item.ab"];
    let path = source.cached_bundle("avg/item.ab", entry)?.unwrap();
    assert_eq!(std::fs::read(&path)?, b"abc");
    assert_eq!(
        std::fs::read(root.path().join("bundles/avg/item.ab"))?,
        b"abc"
    );
    let mut different = entry.clone();
    different.md5 = "00000000000000000000000000000000".into();
    assert!(source.cached_bundle("avg/item.ab", &different)?.is_none());
    Ok(())
}
