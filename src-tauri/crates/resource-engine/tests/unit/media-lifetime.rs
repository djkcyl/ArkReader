use super::*;
#[test]
fn leases_share_resources_without_materializing_media() -> Result<()> {
    let root = tempfile::tempdir()?;
    let path = root.path().join("media");
    let store = MediaStore::new(&path)?;
    let plan = ImagePlan::new(&"lifetime-fixture", 2, 2, || {
        Ok(RgbaImage::from_pixel(2, 2, image::Rgba([5, 10, 15, 200])))
    })?;
    let file = store.image(&plan)?;
    let value = serde_json::json!({"image":file});
    store.retain("current", &value);
    store.retain("next", &value);
    store.named("base.json", b"{}")?;
    store.pin(&BTreeSet::from(["media/base.json".into()]));
    assert!(!path.exists(), "Preparing media created a disk directory");
    store.release("current");
    store.trim();
    assert!(store.available(&value));
    let Resource::Image(active) = store
        .resource(file.url.trim_start_matches("/media/"))
        .unwrap()
    else {
        panic!("image recipe")
    };
    store.release("next");
    store.trim();
    assert!(store.available(&value));
    assert_eq!(store.memory()["leases"], 0);
    assert!(store.contains("base.json"));
    store.clear_cached_indexes();
    assert!(!store.available(&value));
    assert_eq!(active.decode()?.get_pixel(0, 0).0, [5, 10, 15, 200]);
    assert!(!path.exists(), "Serving an image wrote decoded media");
    Ok(())
}
