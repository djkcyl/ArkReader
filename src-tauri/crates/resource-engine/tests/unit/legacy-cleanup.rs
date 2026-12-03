use super::*;
use tokio_util::sync::CancellationToken;

#[test]
fn legacy_cleanup_is_explicit_and_preserves_current_data() -> Result<()> {
    let workspace = tempfile::tempdir()?;
    let data = workspace.path().join("library");
    let runtime = workspace.path().join("runtime");
    fs::create_dir_all(data.join("cache/bundles"))?;
    fs::create_dir_all(&runtime)?;
    fs::write(data.join("cache/bundles/current.ab"), b"original")?;
    fs::write(data.join("story-cache.json"), b"download records")?;
    fs::write(data.join("text-cache.keep"), b"story text")?;
    fs::write(runtime.join("pack.json"), b"active session")?;
    let legacy = data.join("derived-cache");
    let _artifacts = crate::artifacts::Artifacts::default();
    assert!(!legacy.exists());
    fs::create_dir_all(legacy.join("ui/empty"))?;
    fs::hard_link(
        data.join("cache/bundles/current.ab"),
        legacy.join("ui/shared.png"),
    )?;
    fs::write(legacy.join("ui/old.png"), b"obsolete")?;

    let inventory = cache_inventory(&data, &runtime)?;
    assert!(inventory.files.keys().all(|p| !p.starts_with(&legacy)));
    assert!(legacy.join("ui/old.png").is_file());
    let plan = CleanupPlan::legacy(&data)?;
    let cancelled = CancellationToken::new();
    cancelled.cancel();
    assert!(plan
        .remove(&Progress::new(
            "cancelled".into(),
            Kind::Storage,
            false,
            cancelled
        ))
        .is_err());
    assert!(legacy.join("ui/old.png").is_file());
    let progress = Progress::new(
        "manual".into(),
        Kind::Storage,
        false,
        CancellationToken::new(),
    );
    assert_eq!(plan.remove(&progress)?, 2);
    assert!(!legacy.exists());
    assert_eq!(
        fs::read(data.join("cache/bundles/current.ab"))?,
        b"original"
    );
    assert_eq!(
        fs::read(data.join("story-cache.json"))?,
        b"download records"
    );
    assert_eq!(fs::read(data.join("text-cache.keep"))?, b"story text");
    assert_eq!(fs::read(runtime.join("pack.json"))?, b"active session");
    assert_eq!(CleanupPlan::legacy(&data)?.remove(&progress)?, 0);
    Ok(())
}
