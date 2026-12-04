use super::*;
use crate::{
    catalog::Metadata,
    source::{Entry, Origin, Platform},
};

#[test]
fn catalog_cache_tracks_inputs_without_invalidating_on_unrelated_updates() {
    let route = Route {
        bundle: "tables.ab".into(),
        container: Some("tables".into()),
        name: None,
    };
    let entry = |name: &str| Entry {
        name: name.into(),
        md5: "0123456789abcdef0123456789abcdef".into(),
        ab_size: 10,
        total_size: 10,
        extra: Default::default(),
    };
    let mut index = Index {
        format: 1,
        generator: crate::RESOURCE_REVISION.into(),
        source: Manifest {
            platform: Platform::Android,
            origin: Origin::Official,
            version: "before".into(),
            client_version: "client".into(),
            base_url: "https://example.invalid/".into(),
            entries: ["tables.ab", "dependency.ab", "unrelated.ab"]
                .into_iter()
                .map(|name| (name.into(), entry(name)))
                .collect(),
            downloads: Default::default(),
        },
        routing: RoutingManifest {
            bundle: "routes.ab".into(),
            sha256: "routing".into(),
            bundle_count: 3,
            asset_count: 8,
        },
        routes: [
            "character_table",
            "handbook_info_table",
            "handbook_team_table",
            "roguelike_topic_table",
            "sandbox_perm_table",
            "activity_table",
            "stage_table",
            "zone_table",
        ]
        .into_iter()
        .map(|name| (format!("gamedata/excel/{name}"), route.clone()))
        .collect(),
        dependencies: BTreeMap::from([("tables.ab".into(), vec!["dependency.ab".into()])]),
        stories: BTreeMap::from([("first".into(), route.clone())]),
        summaries: Default::default(),
        media: Default::default(),
        variables: Default::default(),
        review: Binding {
            route: route.clone(),
            sha256: "review".into(),
        },
        entries: Binding {
            route,
            sha256: "entry".into(),
        },
    };
    let key = Metadata::cache_key(&index).unwrap();
    index.source.version = "after".into();
    index
        .source
        .entries
        .get_mut("unrelated.ab")
        .unwrap()
        .ab_size += 1;
    assert_eq!(key, Metadata::cache_key(&index).unwrap());
    index
        .source
        .entries
        .get_mut("dependency.ab")
        .unwrap()
        .ab_size += 1;
    assert_ne!(key, Metadata::cache_key(&index).unwrap());
    index
        .source
        .entries
        .get_mut("dependency.ab")
        .unwrap()
        .ab_size -= 1;
    index
        .stories
        .insert("new-story".into(), index.entries.route.clone());
    assert_ne!(key, Metadata::cache_key(&index).unwrap());
    index.stories.remove("new-story");
    index
        .routes
        .get_mut("gamedata/excel/stage_table")
        .unwrap()
        .container = Some("replacement".into());
    assert_ne!(key, Metadata::cache_key(&index).unwrap());
    index.source.entries.remove("dependency.ab");
    assert!(Metadata::cache_key(&index).is_err());
}
