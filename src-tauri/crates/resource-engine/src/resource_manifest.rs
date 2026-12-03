use crate::flat::Flat;
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Bundle {
    pub name: String,
    pub props: i32,
    pub scc_index: i32,
    pub all_dependencies: Vec<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Asset {
    pub asset_name: String,
    pub bundle_index: usize,
    pub name: Option<String>,
    pub path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    pub raw_count: i32,
    pub bundles: Vec<Bundle>,
    pub assets: Vec<Asset>,
}

/// Pre-flatbuffer clients serialize the same routing data and dependency graph
/// in two Unity bundles. Keep the authored object names when no path was stored.
pub fn legacy(index: &crate::unity::Unity, dependencies: &crate::unity::Unity) -> Result<Manifest> {
    fn tree(env: &crate::unity::Unity, class: i32) -> Result<serde_json::Value> {
        let rows = env
            .primary_objects()
            .filter(|o| o.class_id() == class)
            .collect::<Vec<_>>();
        ensure!(
            rows.len() == 1,
            "Historical routing object is missing or ambiguous"
        );
        env.tree(crate::unity::ObjectId {
            file: rows[0].file_index(),
            path: rows[0].path_id(),
        })
    }
    let index = tree(index, 114)?;
    let manifest = tree(dependencies, 290)?;
    let names = manifest["AssetBundleNames"]
        .as_array()
        .context("Historical bundle names missing")?
        .iter()
        .map(|row| {
            Ok((
                row["key"].as_u64().context("Invalid bundle number")?,
                row["value"]
                    .as_str()
                    .context("Invalid bundle name")?
                    .to_owned(),
            ))
        })
        .collect::<Result<BTreeMap<_, _>>>()?;
    let mut bundles = Vec::new();
    let mut lookup = BTreeMap::new();
    for row in index["bundles"]
        .as_array()
        .context("Historical routing bundles missing")?
    {
        let name = row["name"]
            .as_str()
            .context("Historical bundle name missing")?
            .to_owned();
        ensure!(
            lookup.insert(name.clone(), bundles.len()).is_none(),
            "Duplicate historical bundle"
        );
        bundles.push(Bundle {
            name,
            props: 0,
            scc_index: 0,
            all_dependencies: Vec::new(),
        });
    }
    for row in manifest["AssetBundleInfos"]
        .as_array()
        .context("Historical dependencies missing")?
    {
        let name = names
            .get(&row["key"].as_u64().context("Invalid dependency owner")?)
            .context("Unknown dependency owner")?;
        let owner = *lookup
            .get(name)
            .context("Dependency owner absent from routing")?;
        bundles[owner].all_dependencies = row["value"]["AssetBundleDependencies"]
            .as_array()
            .context("Invalid dependency list")?
            .iter()
            .map(|v| {
                let name = names
                    .get(&v.as_u64().context("Invalid dependency number")?)
                    .context("Unknown dependency")?;
                lookup
                    .get(name)
                    .copied()
                    .context("Dependency absent from routing")
            })
            .collect::<Result<_>>()?;
    }
    let mut seen = BTreeSet::new();
    let assets = index["assetToBundleList"]
        .as_array()
        .context("Historical asset routes missing")?
        .iter()
        .map(|row| {
            let asset_name = row["assetName"]
                .as_str()
                .context("Historical asset name missing")?
                .to_lowercase();
            ensure!(
                seen.insert(asset_name.clone()),
                "Duplicate historical asset route"
            );
            Ok(Asset {
                asset_name,
                bundle_index: *lookup
                    .get(
                        row["bundleName"]
                            .as_str()
                            .context("Historical asset bundle missing")?,
                    )
                    .context("Historical asset bundle is unknown")?,
                name: row["name"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .or_else(|| {
                        row["assetName"]
                            .as_str()
                            .and_then(|s| s.rsplit('/').next())
                            .filter(|s| !s.is_empty())
                            .map(str::to_owned)
                    }),
                path: row["path"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned),
            })
        })
        .collect::<Result<Vec<_>>>()?;
    ensure!(!assets.is_empty(), "Empty historical routing");
    Ok(Manifest {
        raw_count: index["rawCount"].as_i64().unwrap_or(0) as i32,
        bundles,
        assets,
    })
}

pub fn parse(bytes: &[u8]) -> Result<Manifest> {
    let flat = Flat::new(bytes)?;
    let root = flat.root()?;
    let mut names = BTreeSet::new();
    let mut bundles = Vec::new();
    for row in flat.vector(root, 6)? {
        let name = flat.string(row, 4)?;
        ensure!(
            !name.is_empty() && names.insert(name.clone()),
            "Missing or duplicate bundle name"
        );
        let mut dependencies = Vec::new();
        for value in flat.integers(row, 10)? {
            ensure!(value >= 0, "Negative bundle dependency index");
            dependencies.push(value as usize);
        }
        bundles.push(Bundle {
            name,
            props: flat.scalar(row, 6)?,
            scc_index: flat.scalar(row, 8)?,
            all_dependencies: dependencies,
        });
    }
    for bundle in &bundles {
        ensure!(
            bundle.all_dependencies.iter().all(|&i| i < bundles.len()),
            "Bundle dependency outside manifest"
        );
    }
    names.clear();
    let mut assets = Vec::new();
    for row in flat.vector(root, 8)? {
        let name = flat.string(row, 4)?;
        let index = flat.scalar(row, 6)?;
        ensure!(
            !name.is_empty() && names.insert(name.to_lowercase()),
            "Missing or duplicate asset route"
        );
        ensure!(
            index >= 0 && (index as usize) < bundles.len(),
            "Asset refers outside bundle list"
        );
        let mut asset = Asset {
            asset_name: name,
            bundle_index: index as usize,
            name: flat.optional_string(row, 8)?,
            path: flat.optional_string(row, 10)?,
        };
        if asset.name.as_ref().is_none_or(|s| s.is_empty())
            && asset.path.as_ref().is_none_or(|s| s.is_empty())
        {
            asset.name = asset
                .asset_name
                .rsplit('/')
                .next()
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
        }
        ensure!(
            bundles[asset.bundle_index].name.starts_with("raw/")
                || asset.path.as_ref().is_some_and(|s| !s.is_empty())
                || asset.name.as_ref().is_some_and(|s| !s.is_empty()),
            "Unity asset has neither a container nor an object name: {}",
            asset.asset_name
        );
        assets.push(asset);
    }
    ensure!(
        !bundles.is_empty() && !assets.is_empty(),
        "Empty official resource manifest"
    );
    Ok(Manifest {
        raw_count: flat.scalar(root, 4)?,
        bundles,
        assets,
    })
}

impl Manifest {
    pub fn routes(&self) -> BTreeMap<String, (&str, &str)> {
        self.assets
            .iter()
            .map(|asset| {
                (
                    asset.asset_name.to_lowercase(),
                    (
                        self.bundles[asset.bundle_index].name.as_str(),
                        asset.path.as_deref().unwrap_or_default(),
                    ),
                )
            })
            .collect()
    }
}
